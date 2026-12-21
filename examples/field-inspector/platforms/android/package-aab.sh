#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR=$(cd -- "$(dirname "${BASH_SOURCE[0]}")" && pwd)
PROJECT_DIR=$(cd -- "$SCRIPT_DIR/../.." && pwd)
TARGET="${ANDROID_TARGET_TRIPLE:-aarch64-linux-android}"
case "$TARGET" in
  aarch64-linux-android) FISSION_ANDROID_ABI=arm64-v8a ;;
  x86_64-linux-android) FISSION_ANDROID_ABI=x86_64 ;;
  *)
    printf 'Unsupported ANDROID_TARGET_TRIPLE: %s. Use aarch64-linux-android or x86_64-linux-android.\n' "$TARGET" >&2
    exit 1
    ;;
esac
export FISSION_ANDROID_ABI
PACKAGE_NAME="field-inspector"
LIB_NAME="field_inspector"
PROFILE="${ANDROID_PROFILE:-debug}"
ANDROID_HOME="${ANDROID_HOME:-${ANDROID_SDK_ROOT:-}}"
if [[ -z "$ANDROID_HOME" ]]; then
  case "$(uname -s)" in
    Darwin) ANDROID_HOME="$HOME/Library/Android/sdk" ;;
    *) ANDROID_HOME="$HOME/Android/Sdk" ;;
  esac
fi
export ANDROID_HOME
ANDROID_MIN_API_LEVEL="${ANDROID_MIN_API_LEVEL:-${ANDROID_API_LEVEL:-24}}"

find_android_ndk() {
  if [[ -n "${ANDROID_NDK:-}" ]]; then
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
}

detect_android_toolchain() {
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
}

detect_latest_android_api() {
  find "$ANDROID_HOME/platforms" -maxdepth 1 -type d -name 'android-*' 2>/dev/null \
    | sed 's#.*android-##' \
    | sort -n \
    | tail -1
}

ANDROID_TARGET_API_LEVEL="${ANDROID_TARGET_API_LEVEL:-$(detect_latest_android_api)}"
if [[ -z "$ANDROID_TARGET_API_LEVEL" ]]; then
  printf 'No Android platform found under %s/platforms. Install one with sdkmanager "platforms;android-35" or newer.\n' "$ANDROID_HOME" >&2
  exit 1
fi

ANDROID_NDK=$(find_android_ndk)
ANDROID_TOOLCHAIN="${ANDROID_TOOLCHAIN:-$(detect_android_toolchain)}"
export ANDROID_NDK ANDROID_MIN_API_LEVEL ANDROID_TARGET_API_LEVEL ANDROID_TOOLCHAIN

# Configure cc-rs and Cargo for the same target, preserving per-target overrides.
CC_VAR="CC_${TARGET//-/_}"
CXX_VAR="CXX_${TARGET//-/_}"
AR_VAR="AR_${TARGET//-/_}"
CARGO_PREFIX="CARGO_TARGET_$(printf '%s' "${TARGET//-/_}" | tr '[:lower:]' '[:upper:]')"
LINKER_VAR="${CARGO_PREFIX}_LINKER"
CARGO_AR_VAR="${CARGO_PREFIX}_AR"
CLANG="$ANDROID_TOOLCHAIN/${TARGET}${ANDROID_MIN_API_LEVEL}-clang"
export "$CC_VAR=${!CC_VAR:-$CLANG}" "$CXX_VAR=${!CXX_VAR:-$CLANG++}" "$AR_VAR=${!AR_VAR:-$ANDROID_TOOLCHAIN/llvm-ar}"
export "$LINKER_VAR=${!LINKER_VAR:-${!CC_VAR}}" "$CARGO_AR_VAR=${!CARGO_AR_VAR:-${!AR_VAR}}"

if [[ -n "${FISSION_GRADLE:-}" ]]; then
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

BUILD_ARGS=(build --manifest-path "$PROJECT_DIR/Cargo.toml" --lib --target "$TARGET" --package "$PACKAGE_NAME")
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
cleanup_android_signing_temp() {
  if [[ -n "$SIGNING_TEMP_DIR" ]]; then
    rm -rf "$SIGNING_TEMP_DIR"
  fi
}
trap cleanup_android_signing_temp EXIT

if [[ "$PROFILE" == "release" ]]; then
  if [[ -z "${ANDROID_KEYSTORE:-}" && -n "${ANDROID_KEYSTORE_BASE64:-}" ]]; then
    SIGNING_TEMP_DIR=$(mktemp -d)
    ANDROID_KEYSTORE="$SIGNING_TEMP_DIR/upload.jks"
    export ANDROID_KEYSTORE
    python3 - "$ANDROID_KEYSTORE" <<'PYBASE64'
import base64
import os
import sys

out_path = sys.argv[1]
raw = os.environ["ANDROID_KEYSTORE_BASE64"]
with open(out_path, "wb") as handle:
    handle.write(base64.b64decode(raw))
PYBASE64
  fi
  if [[ -z "${ANDROID_KEYSTORE:-}" ]]; then
    printf 'Release Android builds require ANDROID_KEYSTORE or ANDROID_KEYSTORE_BASE64 from a secret source.\n' >&2
    exit 1
  fi
  if [[ -z "${ANDROID_KEYSTORE_PASSWORD:-}" ]]; then
    printf 'Release Android builds require ANDROID_KEYSTORE_PASSWORD from a secret source.\n' >&2
    exit 1
  fi
  if [[ -z "${ANDROID_KEYSTORE_ALIAS:-}" ]]; then
    ANDROID_KEYSTORE_ALIAS=upload
    export ANDROID_KEYSTORE_ALIAS
  fi
  if [[ -z "${ANDROID_KEY_PASSWORD:-}" ]]; then
    ANDROID_KEY_PASSWORD="$ANDROID_KEYSTORE_PASSWORD"
    export ANDROID_KEY_PASSWORD
  fi
fi

cargo "${BUILD_ARGS[@]}" >&2
TARGET_DIR=$(python3 - <<'PY' "$PROJECT_DIR/Cargo.toml"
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
if (( ${#APP_ICONS[@]} == 0 )); then
  cp "$PROJECT_DIR/assets/app-icon.png" "$GENERATED_RES_DIR/app_icon.png"
fi
shopt -u nullglob
shopt -s nullglob
SPLASH_IMAGES=("$SCRIPT_DIR"/res/drawable-nodpi/fission_splash_image.*)
if (( ${#SPLASH_IMAGES[@]} == 0 )); then
  cp "$PROJECT_DIR/assets/app-icon.png" "$GENERATED_RES_DIR/fission_splash_image.png"
fi
shopt -u nullglob

"${GRADLE_CMD[@]}" -p "$SCRIPT_DIR" ":app:bundle$GRADLE_VARIANT" >&2

ARTIFACT="$SCRIPT_DIR/app/build/outputs/bundle/$GRADLE_OUTPUT_DIR/app-$GRADLE_OUTPUT_DIR.aab"
if [[ ! -f "$ARTIFACT" ]]; then
  printf 'Gradle did not produce the expected AAB: %s\n' "$ARTIFACT" >&2
  exit 1
fi
printf '%s\n' "$ARTIFACT"
