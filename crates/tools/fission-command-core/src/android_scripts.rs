use super::{
    android_bridge::fingerprint, android_library_name, read_optional_string, FissionProject,
};
use anyhow::{Context, Result};
use std::fs;
use std::path::Path;

// Fingerprints of the previous Gradle/native-entry templates with their
// project-specific values replaced by the generator's format placeholders.
// As for the generated Java bridge, never replace a user-edited script.
pub(super) fn upgrade_android_scripts(root: &Path, project: &FissionProject) -> Result<()> {
    let android = root.join("platforms/android");
    let lib = format!(r#"LIB_NAME="{}""#, android_library_name(project));
    let activity = format!(
        "-n {}/rs.fission.runtime.FissionActivity",
        project.app.app_id
    );
    for (name, legacy, render) in [
        (
            "package-apk.sh",
            "ead30a2392c56258b5d4ac187ca55512f72aef09",
            render_android_package_script as fn(&FissionProject) -> String,
        ),
        (
            "package-aab.sh",
            "4bcf02d8e6f99512640a63a0f425fb4503f98750",
            render_android_aab_package_script,
        ),
        (
            "run-emulator.sh",
            "f820fdbabe6a0bb969bfd9ec4cc41fca4525fdb7",
            render_android_run_script,
        ),
    ] {
        let path = android.join(name);
        let Some(existing) = read_optional_string(&path)? else {
            continue;
        };
        if existing.contains("FISSION_ANDROID_ABI") {
            continue;
        }
        let normalized = existing
            .replace("\r\n", "\n")
            .replacen(&lib, r#"LIB_NAME="{lib_name}""#, 1)
            .replacen(
                &activity,
                "-n {app_id}/rs.fission.runtime.FissionActivity",
                1,
            );
        if fingerprint(&normalized) == legacy {
            fs::write(&path, render(project))
                .with_context(|| format!("update generated Android script {}", path.display()))?;
        } else if (existing.contains("native-entry/Cargo.toml")
            && existing.contains("jniLibs/arm64-v8a"))
            || existing.contains("--abi \"google_apis/arm64-v8a\"")
        {
            let candidate = path.with_extension("sh.fission-new");
            super::write_file_with_policy(
                &candidate,
                &render(project),
                super::WritePolicy::PreserveExisting,
            )?;
            eprintln!(
                "Preserved customised {}. Review {} for multi-ABI support.",
                path.display(),
                candidate.display()
            );
        }
    }
    Ok(())
}

// Evaluate on the machine running the generated scripts, not the machine that
// scaffolded the project. The Android SDK can be shared by both target ABIs.
const ANDROID_SDK: &str = r#"ANDROID_HOME="${ANDROID_HOME:-${ANDROID_SDK_ROOT:-}}"
if [[ -z "$ANDROID_HOME" ]]; then
  case "$(uname -s)" in
    Darwin) ANDROID_HOME="$HOME/Library/Android/sdk" ;;
    *) ANDROID_HOME="$HOME/Android/Sdk" ;;
  esac
fi
export ANDROID_HOME"#;

const ANDROID_ABI: &str = r#"case "$TARGET" in
  aarch64-linux-android) FISSION_ANDROID_ABI=arm64-v8a ;;
  x86_64-linux-android) FISSION_ANDROID_ABI=x86_64 ;;
  *)
    printf 'Unsupported ANDROID_TARGET_TRIPLE: %s. Use aarch64-linux-android or x86_64-linux-android.\n' "$TARGET" >&2
    exit 1
    ;;
esac
export FISSION_ANDROID_ABI"#;

pub(super) fn render_android_package_script(project: &FissionProject) -> String {
    render_android_gradle_package_script(
        project,
        AndroidGradlePackageKind {
            task_prefix: "assemble",
            output_subdir: "apk",
            extension: "apk",
            label: "APK",
        },
    )
}

pub(super) fn render_android_aab_package_script(project: &FissionProject) -> String {
    render_android_gradle_package_script(
        project,
        AndroidGradlePackageKind {
            task_prefix: "bundle",
            output_subdir: "bundle",
            extension: "aab",
            label: "AAB",
        },
    )
}

struct AndroidGradlePackageKind {
    task_prefix: &'static str,
    output_subdir: &'static str,
    extension: &'static str,
    label: &'static str,
}

fn render_android_gradle_package_script(
    project: &FissionProject,
    kind: AndroidGradlePackageKind,
) -> String {
    let lib_name = android_library_name(project);
    format!(
        r#"#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR=$(cd -- "$(dirname "${{BASH_SOURCE[0]}}")" && pwd)
PROJECT_DIR=$(cd -- "$SCRIPT_DIR/../.." && pwd)
TARGET="${{ANDROID_TARGET_TRIPLE:-aarch64-linux-android}}"
{ANDROID_ABI}
LIB_NAME="{lib_name}"
PROFILE="${{ANDROID_PROFILE:-debug}}"
{ANDROID_SDK}
ANDROID_MIN_API_LEVEL="${{ANDROID_MIN_API_LEVEL:-${{ANDROID_API_LEVEL:-24}}}}"

find_android_ndk() {{
  if [[ -n "${{ANDROID_NDK:-}}" ]]; then
    printf '%s\n' "$ANDROID_NDK"
    return
  fi
  local ndk_root="$ANDROID_HOME/ndk"
  if [[ ! -d "$ndk_root" ]]; then
    printf 'Android NDK not found. Set ANDROID_NDK or install one under %s.\n' "$ndk_root" >&2
    return 1
  fi
  local ndk
  ndk=$(find "$ndk_root" -maxdepth 1 -mindepth 1 -type d | sort -V | tail -1)
  if [[ -z "$ndk" ]]; then
    printf 'Android NDK not found. Set ANDROID_NDK or install one under %s.\n' "$ndk_root" >&2
    return 1
  fi
  printf '%s\n' "$ndk"
}}

detect_android_toolchain() {{
  local prebuilt_root="$ANDROID_NDK/toolchains/llvm/prebuilt"
  local host
  for host in darwin-aarch64 darwin-x86_64 linux-x86_64 windows-x86_64; do
    if [[ -d "$prebuilt_root/$host/bin" ]]; then
      printf '%s\n' "$prebuilt_root/$host/bin"
      return
    fi
  done
  local fallback
  fallback=$(find "$prebuilt_root" -maxdepth 1 -mindepth 1 -type d 2>/dev/null | sort | head -1 || true)
  if [[ -n "$fallback" && -d "$fallback/bin" ]]; then
    printf '%s\n' "$fallback/bin"
    return
  fi
  printf 'No Android NDK LLVM prebuilt toolchain found under %s. Expected a prebuilt host directory such as darwin-x86_64 or linux-x86_64.\n' "$prebuilt_root" >&2
  return 1
}}

detect_latest_android_api() {{
  find "$ANDROID_HOME/platforms" -maxdepth 1 -type d -name 'android-*' 2>/dev/null \
    | sed 's#.*android-##' \
    | sort -n \
    | tail -1
}}

ANDROID_TARGET_API_LEVEL="${{ANDROID_TARGET_API_LEVEL:-$(detect_latest_android_api)}}"
if [[ -z "$ANDROID_TARGET_API_LEVEL" ]]; then
  printf 'No Android platform found under %s/platforms. Install one with sdkmanager "platforms;android-35" or newer.\n' "$ANDROID_HOME" >&2
  exit 1
fi

ANDROID_NDK=$(find_android_ndk)
ANDROID_TOOLCHAIN="${{ANDROID_TOOLCHAIN:-$(detect_android_toolchain)}}"
export ANDROID_NDK ANDROID_MIN_API_LEVEL ANDROID_TARGET_API_LEVEL ANDROID_TOOLCHAIN

# Configure cc-rs and Cargo for the same target, preserving per-target overrides.
CC_VAR="CC_${{TARGET//-/_}}"
CXX_VAR="CXX_${{TARGET//-/_}}"
AR_VAR="AR_${{TARGET//-/_}}"
CARGO_PREFIX="CARGO_TARGET_$(printf '%s' "${{TARGET//-/_}}" | tr '[:lower:]' '[:upper:]')"
LINKER_VAR="${{CARGO_PREFIX}}_LINKER"
CARGO_AR_VAR="${{CARGO_PREFIX}}_AR"
CLANG="$ANDROID_TOOLCHAIN/${{TARGET}}${{ANDROID_MIN_API_LEVEL}}-clang"
export "$CC_VAR=${{!CC_VAR:-$CLANG}}" "$CXX_VAR=${{!CXX_VAR:-$CLANG++}}" "$AR_VAR=${{!AR_VAR:-$ANDROID_TOOLCHAIN/llvm-ar}}"
export "$LINKER_VAR=${{!LINKER_VAR:-${{!CC_VAR}}}}" "$CARGO_AR_VAR=${{!CARGO_AR_VAR:-${{!AR_VAR}}}}"

if [[ -n "${{FISSION_GRADLE:-}}" ]]; then
  read -r -a GRADLE_CMD <<< "$FISSION_GRADLE"
elif [[ -x "$SCRIPT_DIR/gradlew" ]]; then
  GRADLE_CMD=("$SCRIPT_DIR/gradlew")
else
  if ! command -v gradle >/dev/null 2>&1; then
    printf 'Gradle is required for the generated Android project shell. Install Gradle or add a wrapper under %s.\n' "$SCRIPT_DIR" >&2
    exit 1
  fi
  GRADLE_CMD=(gradle)
fi

BUILD_ARGS=(build --manifest-path "$SCRIPT_DIR/native-entry/Cargo.toml" --lib --target "$TARGET")
ARTIFACT_DIR=debug
GRADLE_VARIANT=Debug
GRADLE_OUTPUT_DIR=debug
if [[ "$PROFILE" == "release" ]]; then
  BUILD_ARGS+=(--release)
  ARTIFACT_DIR=release
  GRADLE_VARIANT=Release
  GRADLE_OUTPUT_DIR=release
fi

SIGNING_TEMP_DIR=""
cleanup_android_signing_temp() {{
  if [[ -n "$SIGNING_TEMP_DIR" ]]; then
    rm -rf "$SIGNING_TEMP_DIR"
  fi
}}
trap cleanup_android_signing_temp EXIT

if [[ "$PROFILE" == "release" ]]; then
  if [[ -z "${{ANDROID_KEYSTORE:-}}" && -n "${{ANDROID_KEYSTORE_BASE64:-}}" ]]; then
    SIGNING_TEMP_DIR=$(mktemp -d)
    ANDROID_KEYSTORE="$SIGNING_TEMP_DIR/upload.jks"
    export ANDROID_KEYSTORE
    python3 - "$ANDROID_KEYSTORE" <<'PY'
import base64
import os
import sys

out_path = sys.argv[1]
raw = os.environ["ANDROID_KEYSTORE_BASE64"]
with open(out_path, "wb") as handle:
    handle.write(base64.b64decode(raw))
PY
  fi
  if [[ -z "${{ANDROID_KEYSTORE:-}}" ]]; then
    printf 'Release Android builds require ANDROID_KEYSTORE or ANDROID_KEYSTORE_BASE64 from a secret source.\n' >&2
    exit 1
  fi
  if [[ -z "${{ANDROID_KEYSTORE_PASSWORD:-}}" ]]; then
    printf 'Release Android builds require ANDROID_KEYSTORE_PASSWORD from a secret source.\n' >&2
    exit 1
  fi
  if [[ -z "${{ANDROID_KEYSTORE_ALIAS:-}}" ]]; then
    ANDROID_KEYSTORE_ALIAS=upload
    export ANDROID_KEYSTORE_ALIAS
  fi
  if [[ -z "${{ANDROID_KEY_PASSWORD:-}}" ]]; then
    ANDROID_KEY_PASSWORD="$ANDROID_KEYSTORE_PASSWORD"
    export ANDROID_KEY_PASSWORD
  fi
fi

cargo "${{BUILD_ARGS[@]}}" >&2
TARGET_DIR=$(python3 - <<'PY' "$SCRIPT_DIR/native-entry/Cargo.toml"
import json
import subprocess
import sys

manifest = sys.argv[1]
metadata = json.loads(
    subprocess.check_output(
        ["cargo", "metadata", "--manifest-path", manifest, "--format-version", "1", "--no-deps"]
    )
)
print(metadata["target_directory"])
PY
)

SO_PATH="$TARGET_DIR/$TARGET/$ARTIFACT_DIR/lib$LIB_NAME.so"
JNI_DIR="$SCRIPT_DIR/app/src/main/jniLibs/$FISSION_ANDROID_ABI"
GENERATED_RES_DIR="$SCRIPT_DIR/app/src/main/res/drawable-nodpi"
mkdir -p "$JNI_DIR" "$GENERATED_RES_DIR"
cp "$SO_PATH" "$JNI_DIR/lib$LIB_NAME.so"
shopt -s nullglob
APP_ICONS=("$SCRIPT_DIR"/res/drawable-nodpi/app_icon.* "$SCRIPT_DIR"/res/drawable/app_icon.*)
if (( ${{#APP_ICONS[@]}} == 0 )); then
  cp "$PROJECT_DIR/assets/app-icon.png" "$GENERATED_RES_DIR/app_icon.png"
fi
shopt -u nullglob
shopt -s nullglob
SPLASH_IMAGES=("$SCRIPT_DIR"/res/drawable-nodpi/fission_splash_image.*)
if (( ${{#SPLASH_IMAGES[@]}} == 0 )); then
  cp "$PROJECT_DIR/assets/app-icon.png" "$GENERATED_RES_DIR/fission_splash_image.png"
fi
shopt -u nullglob

"${{GRADLE_CMD[@]}}" -p "$SCRIPT_DIR" ":app:{task_prefix}$GRADLE_VARIANT" >&2

ARTIFACT="$SCRIPT_DIR/app/build/outputs/{output_subdir}/$GRADLE_OUTPUT_DIR/app-$GRADLE_OUTPUT_DIR.{extension}"
if [[ ! -f "$ARTIFACT" ]]; then
  printf 'Gradle did not produce the expected {label}: %s\n' "$ARTIFACT" >&2
  exit 1
fi
printf '%s\n' "$ARTIFACT"
"#,
        lib_name = lib_name,
        task_prefix = kind.task_prefix,
        output_subdir = kind.output_subdir,
        extension = kind.extension,
        label = kind.label,
    )
}

pub(super) fn render_android_run_script(project: &FissionProject) -> String {
    include_str!("../assets/android/run-emulator.sh.in")
        .replace("@ANDROID_SDK@", ANDROID_SDK)
        .replace("@ANDROID_ABI@", ANDROID_ABI)
        .replace("@APP_ID@", &project.app.app_id)
}

pub(super) fn render_android_test_script() -> String {
    r#"#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR=$(cd -- "$(dirname "${BASH_SOURCE[0]}")" && pwd)
export FISSION_TEST_CONTROL_PORT="${FISSION_TEST_CONTROL_PORT:-48761}"

"$SCRIPT_DIR/run-emulator.sh"

python3 - <<'PY' "$FISSION_TEST_CONTROL_PORT"
import sys
import time
import urllib.request

port = sys.argv[1]
url = f"http://127.0.0.1:{port}/health"
deadline = time.time() + 90
last_error = None
while time.time() < deadline:
    try:
        with urllib.request.urlopen(url, timeout=1) as response:
            body = response.read().decode("utf-8", "replace")
        if response.status == 200 and '"status":"ok"' in body:
            print(f"Android emulator test control is healthy on {url}")
            raise SystemExit(0)
    except Exception as error:
        last_error = error
    time.sleep(1)
raise SystemExit(f"Android emulator test control did not become healthy on {url}: {last_error}")
PY
"#
    .to_string()
}
