use super::*;
use std::{fs, path::PathBuf, process::Command};

#[cfg(unix)]
mod android_emulator;

fn unique_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("cargo-fission-{}-{}", name, std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    // TMPDIR may be inside the Fission checkout. Give each fixture a mock
    // repository boundary so init cannot update the real checkout's AGENTS.md.
    // No Git repository, history, or worktree is created here.
    fs::create_dir_all(dir.join(".git")).unwrap();
    dir
}

#[cfg(unix)]
fn write_executable(path: impl AsRef<std::path::Path>, contents: &str) {
    use std::os::unix::fs::PermissionsExt;

    let path = path.as_ref();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, contents).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

#[cfg(unix)]
fn path_with_fake_bin(fake_bin: &std::path::Path) -> String {
    let existing = std::env::var("PATH").unwrap_or_default();
    format!("{}:{existing}", fake_bin.display())
}

#[cfg(unix)]
fn write_fake_cargo(fake_bin: &std::path::Path) {
    write_executable(
        fake_bin.join("cargo"),
        r#"#!/usr/bin/env bash
set -euo pipefail
if [[ "${1:-}" == "metadata" ]]; then
  printf '%s\n' "$FAKE_TARGET_DIR"
  exit 0
fi
if [[ "${1:-}" == "build" ]]; then
  target=""
  package=""
  profile="debug"
  args=("$@")
  for ((i = 0; i < ${#args[@]}; i++)); do
case "${args[$i]}" in
  --target) target="${args[$((i + 1))]}" ;;
  --package) package="${args[$((i + 1))]}" ;;
  --release) profile="release" ;;
esac
  done
  if [[ -z "$target" || -z "$package" ]]; then
printf 'fake cargo expected --target and --package\n' >&2
exit 2
  fi
  artifact_dir="$FAKE_TARGET_DIR/$target/$profile"
  mkdir -p "$artifact_dir"
  lib_name="${package//-/_}"
  printf 'fake native library\n' > "$artifact_dir/lib${lib_name}.so"
  printf '#!/usr/bin/env sh\nexit 0\n' > "$artifact_dir/$package"
  chmod +x "$artifact_dir/$package"
  exit 0
fi
printf 'unsupported fake cargo invocation: %s\n' "$*" >&2
exit 2
"#,
    );
}

#[cfg(unix)]
fn write_fake_python3(fake_bin: &std::path::Path) {
    write_executable(
        fake_bin.join("python3"),
        r#"#!/usr/bin/env bash
set -euo pipefail
script=$(cat)
if [[ "$script" == *"import plistlib"* ]]; then
  printf 'plistlib must not be used by generated mobile package scripts\n' >&2
  exit 44
fi
if [[ "$script" == *"cargo\", \"metadata\""* || "$script" == *"metadata = json.loads"* ]]; then
  printf '%s\n' "$FAKE_TARGET_DIR"
  exit 0
fi
printf 'unsupported fake python3 script\n%s\n' "$script" >&2
exit 2
"#,
    );
}

#[cfg(unix)]
fn write_fake_ios_tools(fake_bin: &std::path::Path) {
    write_executable(
        fake_bin.join("xcrun"),
        r#"#!/usr/bin/env bash
set -euo pipefail
if [[ "${1:-}" == "--find" && "${2:-}" == "plutil" ]]; then
  printf '%s/plutil\n' "$FISSION_FAKE_BIN"
  exit 0
fi
if [[ "${1:-}" == "--find" && "${2:-}" == "ibtool" ]]; then
  printf '%s/ibtool\n' "$FISSION_FAKE_BIN"
  exit 0
fi
printf 'unsupported fake xcrun invocation: %s\n' "$*" >&2
exit 2
"#,
    );
    write_executable(
        fake_bin.join("plutil"),
        r#"#!/usr/bin/env bash
set -euo pipefail
if [[ "${1:-}" != "-replace" || "${3:-}" != "-string" ]]; then
  printf 'unsupported fake plutil invocation: %s\n' "$*" >&2
  exit 2
fi
key="$2"
value="$4"
file="$5"
tmp="$(mktemp)"
awk -v key="$key" -v value="$value" '
  replace_next {
print "  <string>" value "</string>"
replace_next = 0
next
  }
  {
print
if ($0 ~ "<key>" key "</key>") {
  replace_next = 1
}
  }
' "$file" > "$tmp"
mv "$tmp" "$file"
"#,
    );
    write_executable(
        fake_bin.join("ibtool"),
        r#"#!/usr/bin/env bash
set -euo pipefail
args=("$@")
for ((i = 0; i < ${#args[@]}; i++)); do
  if [[ "${args[$i]}" == "--compile" ]]; then
mkdir -p "${args[$((i + 1))]}"
exit 0
  fi
done
printf 'fake ibtool missing --compile\n' >&2
exit 2
"#,
    );
}

#[cfg(unix)]
fn write_fake_android_tools(android_home: &std::path::Path, fake_bin: &std::path::Path) {
    let ndk_bin = android_home.join("ndk/27.0.0/toolchains/llvm/prebuilt/linux-x86_64/bin");
    fs::create_dir_all(android_home.join("platforms/android-35")).unwrap();
    fs::create_dir_all(&ndk_bin).unwrap();
    for tool in [
        "aarch64-linux-android24-clang",
        "aarch64-linux-android24-clang++",
        "x86_64-linux-android24-clang",
        "x86_64-linux-android24-clang++",
        "llvm-ar",
    ] {
        write_executable(ndk_bin.join(tool), "#!/bin/sh\nexit 2\n");
    }

    write_executable(
        fake_bin.join("cargo"),
        r#"#!/usr/bin/env bash
set -euo pipefail
if [[ "${2:-}" != --manifest-path || ! "${3:-}" -ef "$FAKE_ANDROID_MANIFEST" ]]; then
  printf 'fake Android Cargo expected the generated native-entry manifest\n' >&2
  exit 2
fi
case "$1" in
  build)
    case "$FAKE_ABI" in
      arm64-v8a) target=aarch64-linux-android; cargo_arch=AARCH64 ;;
      x86_64) target=x86_64-linux-android; cargo_arch=X86_64 ;;
      *) exit 2 ;;
    esac
    if [[ "${4:-}" != --lib || "${5:-}" != --target || "${6:-}" != "$target" ]]; then
      printf 'fake Android Cargo expected --lib --target %s, got %s\n' "$target" "$*" >&2
      exit 2
    fi
    tools="$ANDROID_HOME/ndk/27.0.0/toolchains/llvm/prebuilt/linux-x86_64/bin"
    cc="CC_${target//-/_}"
    cxx="CXX_${target//-/_}"
    ar="AR_${target//-/_}"
    linker="CARGO_TARGET_${cargo_arch}_LINUX_ANDROID_LINKER"
    cargo_ar="CARGO_TARGET_${cargo_arch}_LINUX_ANDROID_AR"
    if [[ "${!cc}" != "$tools/${target}24-clang" || "${!cxx}" != "$tools/${target}24-clang++" ||
          "${!ar}" != "$tools/llvm-ar" || "${!linker}" != "${!cc}" || "${!cargo_ar}" != "${!ar}" ]]; then
      printf 'incorrect Android NDK tools for %s\n' "$target" >&2
      exit 2
    fi
    profile=debug
    if [[ "$#" == 7 && "$7" == --release ]]; then
      profile=release
    elif [[ "$#" != 6 ]]; then
      printf 'unexpected fake Android Cargo build flags\n' >&2
      exit 2
    fi
    lib_name=$(awk '
      /^\[lib\]$/ { lib = 1; next }
      /^\[/ { lib = 0 }
      lib && /^name = / { gsub(/"/, "", $3); print $3 }
    ' "$3")
    if [[ -z "$lib_name" ]] || ! grep -Fxq 'crate-type = ["cdylib"]' "$3"; then
      printf 'expected a named Android cdylib\n' >&2
      exit 2
    fi
    artifact_dir="$FAKE_TARGET_DIR/$6/$profile"
    mkdir -p "$artifact_dir"
    printf 'fake %s cdylib %s\n' "$profile" "$target" > "$artifact_dir/lib${lib_name}.so"
    ;;
  metadata)
    if [[ "$#" != 6 || "$4" != --format-version || "$5" != 1 || "$6" != --no-deps ]]; then
      printf 'unexpected fake Android Cargo metadata flags\n' >&2
      exit 2
    fi
    printf '%s\n' "$FAKE_CARGO_METADATA"
    ;;
  *)
    printf 'unsupported fake Android Cargo command\n' >&2
    exit 2
    ;;
esac
"#,
    );
    write_executable(
        fake_bin.join("gradle"),
        r#"#!/usr/bin/env bash
set -euo pipefail
if [[ "$#" != 3 || "$1" != -p ]]; then
  printf 'fake Gradle expected -p project and one app task\n' >&2
  exit 2
fi
project="$2"
case "$3" in
  :app:assembleDebug)
    artifact="$project/app/build/outputs/apk/debug/app-debug.apk"
    prefix=APK
    ;;
  :app:bundleRelease)
    if [[ ! "${ANDROID_KEYSTORE:-}" -ef "$FAKE_ANDROID_KEYSTORE" ||
          "${ANDROID_KEYSTORE_ALIAS:-}" != upload ||
          -z "${ANDROID_KEYSTORE_PASSWORD:-}" ||
          "${ANDROID_KEY_PASSWORD:-}" != "$ANDROID_KEYSTORE_PASSWORD" ]]; then
      printf 'fake Gradle did not receive the expected signing configuration\n' >&2
      exit 2
    fi
    artifact="$project/app/build/outputs/bundle/release/app-release.aab"
    prefix=AAB
    ;;
  *)
    printf 'unsupported fake Gradle app task: %s\n' "$3" >&2
    exit 2
    ;;
esac
activity=rs/fission/runtime/FissionActivity.java
jni="$project/app/src/main/jniLibs"
if [[ ! -s "$project/java/$activity" || "$FISSION_ANDROID_ABI" != "$FAKE_ABI" || ! -d "$jni/$FAKE_ABI" ]] ||
   ! grep -Fq 'java.srcDirs("../java")' "$project/app/build.gradle.kts" ||
   ! grep -Fq 'abiFilters += listOf(System.getenv("FISSION_ANDROID_ABI") ?: "arm64-v8a")' "$project/app/build.gradle.kts" ||
   ! grep -Fq 'jniLibs.srcDirs("src/main/jniLibs")' "$project/app/build.gradle.kts"; then
  printf 'fake Gradle expected Java activity sources and staged JNI libraries\n' >&2
  exit 2
fi
mkdir -p "$(dirname "$artifact")"
{
  printf 'GRADLE_TASK=%s\n' "$3"
  printf 'GRADLE_SDK=%s-%s\n' "$ANDROID_MIN_API_LEVEL" "$ANDROID_TARGET_API_LEVEL"
  printf 'GRADLE_ACTIVITY_SOURCE=%s\n' "$activity"
  printf 'GRADLE_MANIFEST_BEGIN\n'
  cat "$project/AndroidManifest.xml"
  printf '\nGRADLE_MANIFEST_END\n'
  while IFS= read -r file; do
    printf '%s_ENTRY=lib/%s\n' "$prefix" "${file#./}"
    printf '%s_NATIVE_PAYLOAD=%s\n' "$prefix" "$(cat "$jni/$file")"
  done < <(cd "$jni" && find "./$FISSION_ANDROID_ABI" -type f | sort)
} > "$artifact"
# Real Gradle writes build progress to stdout. It must not become part of the APK path.
printf 'BUILD SUCCESSFUL\n'
"#,
    );
}

#[test]
fn init_website_template_selects_static_source_scaffold() {
    let dir = unique_dir("website-default");
    run([
        "fission",
        "init",
        dir.to_str().unwrap(),
        "--template",
        "website",
    ])
    .unwrap();
    assert_eq!(
        read_project_config(&dir).unwrap().targets,
        std::collections::BTreeSet::from([Target::Site])
    );
    assert!(dir.join("src/page.rs").exists());
    assert!(dir.join("WEBSITE.md").exists());
    assert!(!dir.join("src/app.rs").exists());
}

#[test]
fn init_website_template_extends_through_normal_add_target() {
    let dir = unique_dir("website-web");
    run([
        "fission",
        "init",
        dir.to_str().unwrap(),
        "--template",
        "website",
    ])
    .unwrap();
    let source = fs::read_to_string(dir.join("src/lib.rs")).unwrap();
    run([
        "fission",
        "add-target",
        "web",
        "--project-dir",
        dir.to_str().unwrap(),
    ])
    .unwrap();
    assert_eq!(
        read_project_config(&dir).unwrap().targets,
        std::collections::BTreeSet::from([Target::Site, Target::Web])
    );
    assert!(dir.join("platforms/web/bootstrap.mjs").exists());
    assert_eq!(fs::read_to_string(dir.join("src/lib.rs")).unwrap(), source);
}

#[test]
fn init_template_requires_a_known_template_value() {
    let dir = unique_dir("website-value");
    assert!(Cli::try_parse_from([
        "fission",
        "init",
        dir.to_str().unwrap(),
        "--template",
        "web",
    ])
    .is_err());
    assert!(
        Cli::try_parse_from(["fission", "init", dir.to_str().unwrap(), "--template",]).is_err()
    );
    assert!(!dir.join("fission.toml").exists());
}

#[test]
fn init_creates_project_files() {
    let dir = unique_dir("init");
    run([
        "fission",
        "init",
        dir.to_str().unwrap(),
        "--name",
        "hello-fission",
    ])
    .unwrap();

    assert!(dir.join("Cargo.toml").exists());
    assert!(dir.join("src/main.rs").exists());
    assert!(dir.join("src/lib.rs").exists());
    assert!(dir.join("src/app.rs").exists());
    assert!(dir.join("assets/app-icon.png").exists());
    assert!(dir.join("fission.toml").exists());
    assert!(dir.join("platforms/windows/README.md").exists());
    assert!(dir.join("platforms/windows/Package.appxmanifest").exists());
    assert!(dir.join("platforms/windows/package-msix.ps1").exists());
    assert!(dir.join("platforms/windows/package-msi.ps1").exists());
    assert!(dir.join("platforms/macos/README.md").exists());
    assert!(dir.join("platforms/linux/README.md").exists());
    let windows_manifest =
        std::fs::read_to_string(dir.join("platforms/windows/Package.appxmanifest")).unwrap();
    assert!(windows_manifest.contains("Windows.FullTrustApplication"));
    assert!(windows_manifest.contains("runFullTrust"));
    let windows_msix =
        std::fs::read_to_string(dir.join("platforms/windows/package-msix.ps1")).unwrap();
    assert!(windows_msix.contains("makeappx"));
    assert!(windows_msix.contains("WINDOWS_CERTIFICATE_BASE64"));
    assert!(windows_msix.contains("finally"));
    assert!(windows_msix.contains("Remove-Item -Force $TempCertificate"));
    let windows_msi =
        std::fs::read_to_string(dir.join("platforms/windows/package-msi.ps1")).unwrap();
    assert!(windows_msi.contains("WiX"));
    assert!(windows_msi.contains("WINDOWS_MSI_UPGRADE_CODE"));
    assert!(windows_msi.contains("finally"));
    assert!(windows_msi.contains("Remove-Item -Force $TempCertificate"));
    let readme = std::fs::read_to_string(dir.join("README.md")).unwrap();
    let agents = std::fs::read_to_string(dir.join("AGENTS.md")).unwrap();
    assert!(agents.contains("# Fission App Guidelines"));
    assert!(agents.contains("fission-cli-generated-agents:v1"));
    assert!(agents.contains("#[with_local_state]"));
    assert!(agents.contains("Use Fission's native Router and RouterParams"));
    assert!(agents.contains("Never block the UI thread"));
    assert!(readme.contains("fission devices --project-dir ."));
    assert!(readme.contains("fission run --project-dir ."));
    assert!(readme.contains("fission logs --target <target>"));
    assert!(readme.contains("fission build --target <target>"));
    assert!(readme.contains("fission test --target <target>"));
    let manifest = std::fs::read_to_string(dir.join("Cargo.toml")).unwrap();
    assert!(manifest.contains("default-features = false"));
    assert!(manifest.contains("features = [\"desktop\"]"));
}

#[test]
fn publish_app_rejects_noninteractive_flags() {
    let err = run([
        "fission",
        "publish",
        "--provider",
        "play-store",
        "--app",
        "--dry-run",
    ])
    .unwrap_err()
    .to_string();

    assert!(err.contains("publish --app opens the interactive windowed publish app"));

    let err = run([
        "fission",
        "publish",
        "--provider",
        "play-store",
        "--app",
        "--overwrite-remote",
    ])
    .unwrap_err()
    .to_string();

    assert!(err.contains("--overwrite-remote"));
}

#[test]
fn init_writes_agents_to_git_root() {
    let repo = unique_dir("init-agents-root");
    fs::create_dir_all(repo.join(".git")).unwrap();
    let app = repo.join("apps/todo");

    run(["fission", "init", app.to_str().unwrap(), "--name", "todo"]).unwrap();

    assert!(repo.join("AGENTS.md").exists());
    assert!(!app.join("AGENTS.md").exists());
}

#[test]
fn init_uses_fission_agents_name_when_repo_agents_exists() {
    let repo = unique_dir("init-agents-existing");
    fs::create_dir_all(repo.join(".git")).unwrap();
    fs::write(repo.join("AGENTS.md"), "existing repo instructions").unwrap();
    let app = repo.join("apps/todo");

    run(["fission", "init", app.to_str().unwrap(), "--name", "todo"]).unwrap();

    assert_eq!(
        fs::read_to_string(repo.join("AGENTS.md")).unwrap(),
        "existing repo instructions"
    );
    let fission_agents = fs::read_to_string(repo.join("AGENTS.fission.md")).unwrap();
    assert!(fission_agents.contains("# Fission App Guidelines"));
    assert!(fission_agents.contains("fission-cli-generated-agents:v1"));
    assert!(!app.join("AGENTS.md").exists());
}

#[test]
fn init_preserves_user_agents_with_familiar_headings_at_git_root() {
    let repo = unique_dir("init-agents-update-existing");
    let policy = concat!(
        "# Fission App Guidelines\n\n",
        "These instructions apply when building or reviewing a Fission-based app in this tree.\n\n",
        "## Source-Grounded Work\n\nMy own instructions\n\n## Validation\n",
    );
    fs::write(repo.join("AGENTS.md"), policy).unwrap();
    let app = repo.join("apps/todo");

    run(["fission", "init", app.to_str().unwrap(), "--name", "todo"]).unwrap();

    assert_eq!(fs::read_to_string(repo.join("AGENTS.md")).unwrap(), policy);
    let agents = fs::read_to_string(repo.join("AGENTS.fission.md")).unwrap();
    assert!(agents.contains("fission-cli-generated-agents:v1"));
    assert!(agents.contains("Never block the UI thread"));
    assert!(!app.join("AGENTS.md").exists());
}

#[test]
fn init_preserves_edited_generated_agents_and_fallback() {
    let repo = unique_dir("init-agents-edited");
    let app = repo.join("apps/todo");
    let init = || run(["fission", "init", app.to_str().unwrap(), "--name", "todo"]).unwrap();
    init();
    let root = repo.join("AGENTS.md");
    let fallback = repo.join("AGENTS.fission.md");
    let generated = fs::read_to_string(&root).unwrap();
    let custom = format!("{generated}\nProject-specific instructions\n");
    fs::write(&root, &custom).unwrap();
    init();
    assert_eq!(fs::read_to_string(&root).unwrap(), custom);
    assert_eq!(fs::read_to_string(&fallback).unwrap(), generated);
    let custom_fallback = format!("Team policy\r\n{generated}");
    fs::write(&fallback, &custom_fallback).unwrap();
    init();
    assert_eq!(fs::read_to_string(root).unwrap(), custom);
    assert_eq!(fs::read_to_string(fallback).unwrap(), custom_fallback);
}

#[test]
fn init_updates_only_unmodified_legacy_agents_at_git_root() {
    let repo = unique_dir("init-agents-legacy");
    let app = repo.join("apps/todo");
    let init = || run(["fission", "init", app.to_str().unwrap(), "--name", "todo"]).unwrap();
    init();
    let root = repo.join("AGENTS.md");
    let generated = fs::read_to_string(&root).unwrap();
    // The development CLI already included fission fmt before the 0.17 bump.
    let before_version_bump = generated
        .replace("\r\n", "\n")
        .replace(env!("CARGO_PKG_VERSION"), "0.16.0");
    assert_ne!(before_version_bump, generated);
    fs::write(&root, &before_version_bump).unwrap();
    init();
    assert_eq!(fs::read_to_string(&root).unwrap(), generated);
    assert!(!repo.join("AGENTS.fission.md").exists());

    // Reconstruct the template just before fission fmt (blob 9575a0da8).
    let previous = before_version_bump.replace(
        concat!(
            "- Run `fission fmt` before handing off code changes. It formats Rust and the\n",
            "  widget trees in `fission_component!`. Use `fission fmt --check` in CI.",
        ),
        "- Run formatting before handing off code changes.",
    );
    assert_ne!(previous, generated);
    fs::write(&root, &previous).unwrap();
    init();
    assert_eq!(fs::read_to_string(&root).unwrap(), generated);
    assert!(!repo.join("AGENTS.fission.md").exists());
    assert!(!app.join("AGENTS.md").exists());

    fs::write(&root, "My policy").unwrap();
    let fallback = repo.join("AGENTS.fission.md");
    fs::write(&fallback, previous).unwrap();
    init();
    assert_eq!(fs::read_to_string(root).unwrap(), "My policy");
    assert_eq!(fs::read_to_string(fallback).unwrap(), generated);
}

#[cfg(unix)]
#[test]
fn init_skips_linked_agents_even_when_the_target_is_missing() {
    let repo = unique_dir("init-agents-linked");
    let app = repo.join("apps/todo");
    let target = repo.join("policy.md");
    std::os::unix::fs::symlink(&target, repo.join("AGENTS.md")).unwrap();
    run(["fission", "init", app.to_str().unwrap(), "--name", "todo"]).unwrap();
    assert!(!target.exists());
    assert!(repo.join("AGENTS.fission.md").is_file());
}

#[test]
fn add_target_updates_manifest_and_scaffold() {
    let dir = unique_dir("targets");
    run(["fission", "init", dir.to_str().unwrap()]).unwrap();
    run([
        "fission",
        "add-target",
        "web",
        "ios",
        "android",
        "--project-dir",
        dir.to_str().unwrap(),
    ])
    .unwrap();

    let project = read_project_config(&dir).unwrap();
    assert!(project.targets.contains(&Target::Web));
    assert!(project.targets.contains(&Target::Ios));
    assert!(project.targets.contains(&Target::Android));
    let manifest = std::fs::read_to_string(dir.join("Cargo.toml")).unwrap();
    assert!(manifest.contains("default-features = false"));
    assert!(manifest.contains("features = [\"desktop\", \"web\", \"android\", \"ios\"]"));
    assert!(dir.join("platforms/web/README.md").exists());
    assert!(dir.join("platforms/web/index.html").exists());
    assert!(dir.join("platforms/web/bootstrap.mjs").exists());
    assert!(!dir.join("platforms/web/sqlite").exists());
    let bootstrap = std::fs::read_to_string(dir.join("platforms/web/bootstrap.mjs")).unwrap();
    assert!(!bootstrap.contains("installFissionSqlite"));
    assert!(dir.join("platforms/web/build-wasm.sh").exists());
    assert!(dir.join("platforms/web/run-browser.sh").exists());
    assert!(dir.join("platforms/web/test-browser.sh").exists());
    assert!(dir.join("platforms/ios/README.md").exists());
    assert!(dir.join("platforms/ios/Info.plist").exists());
    assert!(dir.join("platforms/ios/LaunchScreen.storyboard").exists());
    assert!(dir.join("platforms/ios/package-sim.sh").exists());
    assert!(dir.join("platforms/ios/package-ipa.sh").exists());
    assert!(dir.join("platforms/ios/run-sim.sh").exists());
    assert!(dir.join("platforms/ios/test-sim.sh").exists());
    assert!(dir.join("platforms/ios/Package.swift").exists());
    assert!(dir
        .join("platforms/ios/Sources/FissionHost/FissionNativeCapabilities.swift")
        .exists());
    assert!(dir
        .join(
            "platforms/ios/NativeModules/Sources/FissionNativeModules/FissionNativeCapabilities.swift"
        )
        .exists());
    assert!(dir.join("platforms/android/README.md").exists());
    assert!(dir.join("platforms/android/AndroidManifest.xml").exists());
    assert!(dir.join("platforms/android/settings.gradle.kts").exists());
    assert!(dir.join("platforms/android/build.gradle.kts").exists());
    assert!(dir.join("platforms/android/gradle.properties").exists());
    assert!(dir.join("platforms/android/app/build.gradle.kts").exists());
    assert!(dir.join("platforms/android/native-modules.gradle").exists());
    assert!(dir
        .join("platforms/android/java/rs/fission/runtime/FissionActivity.java")
        .exists());
    assert!(dir
        .join("platforms/android/native-modules/README.md")
        .exists());
    assert!(dir.join("platforms/android/res/values/colors.xml").exists());
    assert!(dir.join("platforms/android/res/values/styles.xml").exists());
    assert!(dir
        .join("platforms/android/res/drawable/fission_splash_background.xml")
        .exists());
    assert!(dir.join("platforms/android/package-apk.sh").exists());
    assert!(dir.join("platforms/android/package-aab.sh").exists());
    assert!(dir.join("platforms/android/run-emulator.sh").exists());
    assert!(dir.join("platforms/android/test-emulator.sh").exists());
    let android_manifest =
        std::fs::read_to_string(dir.join("platforms/android/AndroidManifest.xml")).unwrap();
    assert!(android_manifest.contains("android:icon=\"@drawable/app_icon\""));
    assert!(android_manifest.contains("android:hasCode=\"true\""));
    assert!(android_manifest.contains("android:targetSdkVersion=\"35\""));
    assert!(android_manifest.contains("android:theme=\"@style/FissionLaunchTheme\""));
    assert!(android_manifest.contains("rs.fission.runtime.FissionActivity"));
    let android_styles =
        std::fs::read_to_string(dir.join("platforms/android/res/values/styles.xml")).unwrap();
    assert!(android_styles
        .contains(r#"<style name="FissionLaunchTheme" parent="Theme.AppCompat.NoActionBar">"#));
    assert!(android_styles.contains("android:windowBackground"));
    assert!(android_styles.contains("android:windowSplashScreenAnimatedIcon"));
    let android_package_script =
        std::fs::read_to_string(dir.join("platforms/android/package-apk.sh")).unwrap();
    assert!(android_package_script.contains("detect_android_toolchain"));
    assert!(
        android_package_script.contains("darwin-aarch64 darwin-x86_64 linux-x86_64 windows-x86_64")
    );
    assert!(android_package_script
        .contains("ANDROID_MIN_API_LEVEL=\"${ANDROID_MIN_API_LEVEL:-${ANDROID_API_LEVEL:-24}}\""));
    assert!(android_package_script.contains("ANDROID_TARGET_API_LEVEL="));
    assert!(android_package_script.contains("x86_64-linux-android"));
    assert!(android_package_script.contains("aarch64-linux-android"));
    assert!(android_package_script.contains("GRADLE_CMD"));
    assert!(android_package_script.contains(":app:assemble"));
    assert!(android_package_script.contains("app/src/main/jniLibs/$FISSION_ANDROID_ABI"));
    assert!(android_package_script.contains("FISSION_GRADLE"));
    let android_aab_script =
        std::fs::read_to_string(dir.join("platforms/android/package-aab.sh")).unwrap();
    assert!(android_aab_script.contains(":app:bundle"));
    assert!(android_aab_script.contains("app/build/outputs/bundle"));
    assert!(android_aab_script.contains(".aab"));
    assert!(android_package_script.contains("Gradle is required"));
    let android_run_script =
        std::fs::read_to_string(dir.join("platforms/android/run-emulator.sh")).unwrap();
    assert!(android_run_script.contains("ANDROID_EMULATOR_API_LEVEL"));
    assert!(android_run_script.contains("fission doctor android"));
    assert!(android_run_script.contains("wait_for_android_boot()"));
    assert!(android_run_script.contains("cmd package list packages"));
    assert!(android_run_script.contains("ADB_INSTALL_FLAGS:---no-streaming -r"));
    assert!(android_run_script.contains("rs.fission.runtime.FissionActivity"));
    assert!(!android_run_script.contains("wait_for_android_boot() {\n  wait_for_android_boot"));
    assert!(!android_run_script.contains("  wait_for_android_boot\n  wait_for_android_boot"));
    assert!(
        std::fs::read_to_string(dir.join("platforms/android/README.md"))
            .unwrap()
            .contains("fission run --target android")
    );
    let android_test_script =
        std::fs::read_to_string(dir.join("platforms/android/test-emulator.sh")).unwrap();
    assert!(android_test_script.contains("/health"));
    let ios_package_script =
        std::fs::read_to_string(dir.join("platforms/ios/package-sim.sh")).unwrap();
    assert!(ios_package_script.contains("TARGET=\"${IOS_SIM_TARGET:-aarch64-apple-ios-sim}\""));
    assert!(ios_package_script.contains("PROFILE=\"${IOS_SIM_PROFILE:-debug}\""));
    assert!(ios_package_script.contains("BUNDLE_ID=\"${IOS_BUNDLE_ID:-com.example."));
    assert!(ios_package_script.contains("DISPLAY_NAME=\"${IOS_DISPLAY_NAME:-"));
    assert!(ios_package_script.contains("EXECUTABLE_NAME=\"${IOS_EXECUTABLE_NAME:-"));
    assert!(ios_package_script.contains("xcrun --find plutil"));
    assert!(ios_package_script.contains("-replace CFBundleIdentifier -string"));
    assert!(!ios_package_script.contains("import plistlib"));
    assert!(ios_package_script.contains("PkgInfo"));
    assert!(ios_package_script.contains("PLATFORM_APP_ICONS"));
    assert!(ios_package_script.contains("AppIcon.png"));
    assert!(ios_package_script.contains("LaunchScreen.storyboard"));
    assert!(ios_package_script.contains("ibtool"));
    assert!(ios_package_script.contains("LaunchScreen.storyboardc"));
    assert!(ios_package_script.contains("SplashImage.png"));
    let ios_ipa_script = std::fs::read_to_string(dir.join("platforms/ios/package-ipa.sh")).unwrap();
    assert!(ios_ipa_script.contains(r#"IOS_TARGET="${IOS_TARGET:-aarch64-apple-ios}""#));
    assert!(ios_ipa_script.contains("IOS_SIGNING_IDENTITY"));
    assert!(ios_ipa_script.contains("embedded.mobileprovision"));
    assert!(ios_ipa_script.contains("zip -qry"));
    let ios_plist = std::fs::read_to_string(dir.join("platforms/ios/Info.plist")).unwrap();
    assert!(ios_plist.contains("UILaunchStoryboardName"));
    let ios_run_script = std::fs::read_to_string(dir.join("platforms/ios/run-sim.sh")).unwrap();
    assert!(ios_run_script.contains("BUNDLE_ID=\"${IOS_BUNDLE_ID:-com.example."));
    assert!(ios_run_script.contains("IOS_SIM_UNINSTALL_BEFORE_INSTALL"));
    assert!(ios_run_script
        .contains("xcrun simctl launch --terminate-running-process \"$DEVICE_ID\" \"$BUNDLE_ID\""));
    assert!(std::fs::read_to_string(dir.join("platforms/ios/README.md"))
        .unwrap()
        .contains("fission run --target ios"));
    assert!(
        std::fs::read_to_string(dir.join("platforms/ios/test-sim.sh"))
            .unwrap()
            .contains("/health")
    );
    assert!(
        std::fs::read_to_string(dir.join("platforms/web/index.html"))
            .unwrap()
            .contains("href=\"assets/app-icon.png\"")
    );
    assert!(dir.join("platforms/web/assets/app-icon.png").is_file());
    let web_index = std::fs::read_to_string(dir.join("platforms/web/index.html")).unwrap();
    assert!(web_index.contains("id=\"fission-web-mount\""));
    assert!(web_index.contains("height: 100vh"));
    assert!(web_index.contains("outline: none"));
    assert!(web_index.contains("touch-action: none"));
    assert!(!web_index.contains("Generated by"));
    let web_test_script =
        std::fs::read_to_string(dir.join("platforms/web/test-browser.sh")).unwrap();
    assert!(web_test_script.contains("--remote-debugging-port=\"$CDP_PORT\""));
    assert!(web_test_script.contains("/json/list"));
    assert!(std::fs::read_to_string(dir.join("platforms/web/README.md"))
        .unwrap()
        .contains("fission run --target web"));
}

#[test]
fn storage_capability_adds_only_opted_in_features_and_web_assets() {
    let dir = unique_dir("storage-capability");
    run(["fission", "init", dir.to_str().unwrap()]).unwrap();
    run([
        "fission",
        "add-target",
        "web",
        "--project-dir",
        dir.to_str().unwrap(),
    ])
    .unwrap();

    let manifest = std::fs::read_to_string(dir.join("Cargo.toml")).unwrap();
    assert!(!manifest.contains("store-sqlite"));
    assert!(!dir.join("platforms/web/sqlite").exists());

    run([
        "fission",
        "add-capability",
        "storage",
        "--project-dir",
        dir.to_str().unwrap(),
    ])
    .unwrap();

    let project = read_project_config(&dir).unwrap();
    assert!(project
        .capabilities
        .contains(&fission_command_core::PlatformCapability::Storage));
    let manifest = std::fs::read_to_string(dir.join("Cargo.toml")).unwrap();
    assert!(manifest.contains("store-sqlite-native"));
    assert!(manifest.contains("store-sqlite-web"));
    assert!(dir.join("platforms/web/sqlite/sqlite3.wasm").exists());
    assert!(dir.join("platforms/web/sqlite/sqlite3.mjs").exists());
    assert!(dir
        .join("platforms/web/sqlite/sqlite3-opfs-async-proxy.js")
        .exists());
    assert!(dir
        .join("platforms/web/sqlite/fission-sqlite-worker.mjs")
        .exists());
    let bootstrap = std::fs::read_to_string(dir.join("platforms/web/bootstrap.mjs")).unwrap();
    assert!(
        bootstrap.find("installFissionSqlite").unwrap() < bootstrap.find("await init").unwrap()
    );
    assert!(bootstrap.contains(&format!("appId: {:?}", project.app.app_id)));
}

#[test]
fn filesystem_capability_adds_the_opt_in_shell_feature() {
    let dir = unique_dir("filesystem-capability");
    run(["fission", "init", dir.to_str().unwrap()]).unwrap();
    run([
        "fission",
        "add-target",
        "web",
        "--project-dir",
        dir.to_str().unwrap(),
    ])
    .unwrap();

    let manifest = std::fs::read_to_string(dir.join("Cargo.toml")).unwrap();
    assert!(!manifest.contains("\"filesystem\""));

    run([
        "fission",
        "add-capability",
        "filesystem",
        "--project-dir",
        dir.to_str().unwrap(),
    ])
    .unwrap();

    let project = read_project_config(&dir).unwrap();
    assert!(project
        .capabilities
        .contains(&fission_command_core::PlatformCapability::FileSystem));
    let manifest = std::fs::read_to_string(dir.join("Cargo.toml")).unwrap();
    assert!(manifest.contains("\"filesystem\""));
    assert!(!dir.join("platforms/web/sqlite").exists());
}

#[test]
fn init_hardens_existing_android_native_only_scaffold() {
    let dir = unique_dir("android-hardening");
    run(["fission", "init", dir.to_str().unwrap()]).unwrap();
    run([
        "fission",
        "add-target",
        "android",
        "--project-dir",
        dir.to_str().unwrap(),
    ])
    .unwrap();

    let manifest_path = dir.join("platforms/android/AndroidManifest.xml");
    let package_path = dir.join("platforms/android/package-apk.sh");
    fs::write(
        &manifest_path,
        fs::read_to_string(&manifest_path).unwrap().replace(
            "rs.fission.runtime.FissionActivity",
            "android.app.NativeActivity",
        ),
    )
    .unwrap();
    fs::write(
        &package_path,
        fs::read_to_string(&package_path)
            .unwrap()
            .replace("import pathlib\n", "")
            .replace(
                r#"has_code = "true" if pathlib.Path(dest).with_name("apk-root").joinpath("classes.dex").exists() else "false"
manifest = re.sub(r'android:hasCode="(?:true|false)"', f'android:hasCode="{has_code}"', manifest)
"#,
                "",
            ),
    )
    .unwrap();

    run(["fission", "init", dir.to_str().unwrap()]).unwrap();

    let manifest = fs::read_to_string(manifest_path).unwrap();
    assert!(manifest.contains("android:hasCode=\"false\""));
    assert!(manifest.contains("android.app.NativeActivity"));
    let styles = fs::read_to_string(dir.join("platforms/android/res/values/styles.xml")).unwrap();
    assert!(styles.contains(r#"parent="@android:style/Theme.Material.NoActionBar""#));
    assert!(!styles.contains("Theme.AppCompat"));
    let package_script = fs::read_to_string(package_path).unwrap();
    assert!(package_script.contains(":app:assemble"));
    assert!(package_script.contains("app/src/main/jniLibs/$FISSION_ANDROID_ABI"));
    assert!(!package_script.contains("import pathlib"));
}

#[test]
fn init_hardens_existing_android_raw_package_script_resources() {
    let dir = unique_dir("android-raw-resources");
    run(["fission", "init", dir.to_str().unwrap()]).unwrap();
    run([
        "fission",
        "add-target",
        "android",
        "--project-dir",
        dir.to_str().unwrap(),
    ])
    .unwrap();

    let package_path = dir.join("platforms/android/package-apk.sh");
    fs::write(
        &package_path,
        r#"#!/usr/bin/env bash
set -euo pipefail
SCRIPT_DIR=$(cd -- "$(dirname "${BASH_SOURCE[0]}")" && pwd)
ICON_SOURCE="${FISSION_APP_ICON:-$SCRIPT_DIR/icon.png}"
APK_ROOT="$SCRIPT_DIR/build/debug/apk-root"
SO_PATH="$SCRIPT_DIR/libexample.so"
LIB_NAME="example"
mkdir -p "$APK_ROOT/lib/arm64-v8a" "$APK_ROOT/res/drawable-nodpi"
cp "$SO_PATH" "$APK_ROOT/lib/arm64-v8a/lib$LIB_NAME.so"
cp "$ICON_SOURCE" "$APK_ROOT/res/drawable-nodpi/app_icon.png"
"#,
    )
    .unwrap();

    run(["fission", "init", dir.to_str().unwrap()]).unwrap();

    let package_script = fs::read_to_string(package_path).unwrap();
    assert!(package_script.contains("SPLASH_IMAGES"));
    assert!(package_script
        .contains("cp \"$ICON_SOURCE\" \"$APK_ROOT/res/drawable-nodpi/fission_splash_image.png\""));
    assert!(package_script.contains("cp -R \"$SCRIPT_DIR/res/.\" \"$APK_ROOT/res/\""));
}

#[test]
fn init_hardens_existing_ios_package_script_without_replacing_user_files() {
    let dir = unique_dir("ios-package-hardening");
    run(["fission", "init", dir.to_str().unwrap()]).unwrap();
    run([
        "fission",
        "add-target",
        "ios",
        "--project-dir",
        dir.to_str().unwrap(),
    ])
    .unwrap();
    let script_path = dir.join("platforms/ios/package-sim.sh");
    let mut script = fs::read_to_string(&script_path).unwrap();
    script = script.replace(
        r#"cp "$SCRIPT_DIR/Info.plist" "$BUNDLE_DIR/Info.plist"
PLUTIL=$(xcrun --find plutil 2>/dev/null || command -v plutil || true)
if [[ -z "$PLUTIL" ]]; then
  printf 'plutil not found. Install Xcode command line tools to package the iOS simulator app.\n' >&2
  exit 1
fi
"$PLUTIL" -replace CFBundleIdentifier -string "$BUNDLE_ID" "$BUNDLE_DIR/Info.plist"
"$PLUTIL" -replace CFBundleDisplayName -string "$DISPLAY_NAME" "$BUNDLE_DIR/Info.plist"
"$PLUTIL" -replace CFBundleName -string "$DISPLAY_NAME" "$BUNDLE_DIR/Info.plist"
"$PLUTIL" -replace CFBundleExecutable -string "$EXECUTABLE_NAME" "$BUNDLE_DIR/Info.plist"
"#,
        r#"python3 - <<'PY' "$SCRIPT_DIR/Info.plist" "$BUNDLE_DIR/Info.plist" "$BUNDLE_ID" "$DISPLAY_NAME" "$EXECUTABLE_NAME"
import plistlib
import sys

source, dest, bundle_id, display_name, executable_name = sys.argv[1:]
with open(source, "rb") as handle:
plist = plistlib.load(handle)
plist["CFBundleIdentifier"] = bundle_id
plist["CFBundleDisplayName"] = display_name
plist["CFBundleName"] = display_name
plist["CFBundleExecutable"] = executable_name
with open(dest, "wb") as handle:
plistlib.dump(plist, handle, sort_keys=False)
PY
"#,
    );
    fs::write(&script_path, script).unwrap();

    run(["fission", "init", dir.to_str().unwrap()]).unwrap();

    let hardened = fs::read_to_string(script_path).unwrap();
    assert!(hardened.contains("xcrun --find plutil"));
    assert!(hardened.contains("-replace CFBundleExecutable -string"));
    assert!(!hardened.contains("import plistlib"));
}

#[cfg(unix)]
#[test]
fn ios_package_script_executes_without_python_plistlib() {
    let dir = unique_dir("ios-package-e2e");
    run([
        "fission",
        "init",
        dir.to_str().unwrap(),
        "--name",
        "ios-package-e2e",
        "--app-id",
        "com.example.iospackagee2e",
    ])
    .unwrap();
    run([
        "fission",
        "add-target",
        "ios",
        "--project-dir",
        dir.to_str().unwrap(),
    ])
    .unwrap();

    let fake_bin = dir.join("fake-bin");
    let fake_target = dir.join("fake-target");
    fs::create_dir_all(&fake_bin).unwrap();
    fs::create_dir_all(&fake_target).unwrap();
    write_fake_cargo(&fake_bin);
    write_fake_python3(&fake_bin);
    write_fake_ios_tools(&fake_bin);

    let output = Command::new("bash")
        .arg("platforms/ios/package-sim.sh")
        .current_dir(&dir)
        .env("PATH", path_with_fake_bin(&fake_bin))
        .env("FAKE_TARGET_DIR", &fake_target)
        .env("FISSION_FAKE_BIN", &fake_bin)
        .env("IOS_BUNDLE_ID", "com.example.overridden")
        .env("IOS_DISPLAY_NAME", "Overridden iOS")
        .env("IOS_EXECUTABLE_NAME", "OverriddenExecutable")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "package-sim.sh failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );

    let bundle_dir = String::from_utf8(output.stdout).unwrap();
    let bundle_dir = PathBuf::from(bundle_dir.trim());
    assert!(bundle_dir.join("OverriddenExecutable").exists());
    assert!(bundle_dir.join("LaunchScreen.storyboardc").exists());
    let plist = fs::read_to_string(bundle_dir.join("Info.plist")).unwrap();
    assert!(plist.contains("<string>com.example.overridden</string>"));
    assert!(plist.contains("<string>Overridden iOS</string>"));
    assert!(plist.contains("<string>OverriddenExecutable</string>"));
}

#[cfg(unix)]
fn android_script_fixture(name: &str) -> PathBuf {
    let dir = unique_dir(name);
    run([
        "fission",
        "init",
        dir.to_str().unwrap(),
        "--name",
        "android-package-e2e",
        "--app-id",
        "com.example.androidpackagee2e",
    ])
    .unwrap();
    run([
        "fission",
        "add-target",
        "android",
        "--project-dir",
        dir.to_str().unwrap(),
    ])
    .unwrap();

    let fake_bin = dir.join("fake-bin");
    let fake_target = dir.join("fake-target");
    let android_home = dir.join("fake-android-sdk");
    fs::create_dir_all(&fake_bin).unwrap();
    fs::create_dir_all(&fake_target).unwrap();
    write_fake_android_tools(&android_home, &fake_bin);
    fs::write(dir.join("upload.keystore"), "fake release keystore").unwrap();
    dir
}

#[cfg(unix)]
fn android_script(dir: &std::path::Path, script: &str, expected_abi: &str) -> Command {
    let mut command = Command::new("bash");
    let android_home = dir.join("fake-android-sdk");
    let fake_target = dir.join("fake-target");
    command
        .arg(dir.join("platforms/android").join(script))
        .current_dir(dir)
        // Never inherit a developer's real SDK, toolchain overrides or release signing settings.
        .env_clear()
        .env("PATH", path_with_fake_bin(&dir.join("fake-bin")))
        .env("TMPDIR", dir)
        .env("FAKE_ABI", expected_abi)
        .env("FAKE_TARGET_DIR", &fake_target)
        .env(
            "FAKE_ANDROID_MANIFEST",
            dir.join("platforms/android/native-entry/Cargo.toml"),
        )
        .env("FAKE_ANDROID_KEYSTORE", dir.join("upload.keystore"))
        .env(
            "FAKE_CARGO_METADATA",
            serde_json::json!({"target_directory": fake_target}).to_string(),
        )
        .env("FISSION_GRADLE", "gradle")
        .env("ANDROID_HOME", &android_home)
        .env("ANDROID_NDK", android_home.join("ndk/27.0.0"));
    command
}

#[cfg(unix)]
fn run_android_script(command: &mut Command) -> String {
    let output = command.output().unwrap();
    assert!(
        output.status.success(),
        "Android script failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

#[cfg(unix)]
#[test]
fn android_package_scripts_stage_gradle_activity_and_native_library() {
    let dir = android_script_fixture("android-package-e2e");
    let apk = run_android_script(&mut android_script(&dir, "package-apk.sh", "arm64-v8a"));
    let apk = PathBuf::from(apk.trim());
    assert_eq!(apk.extension().and_then(|ext| ext.to_str()), Some("apk"));
    let apk_payload = fs::read_to_string(apk).unwrap();
    assert!(apk_payload.contains("android:hasCode=\"true\""));
    assert!(apk_payload.contains("android:minSdkVersion=\"24\""));
    assert!(apk_payload.contains("android:targetSdkVersion=\"35\""));
    assert!(apk_payload.contains("GRADLE_SDK=24-35"));
    assert!(apk_payload.contains("GRADLE_TASK=:app:assembleDebug"));
    assert!(apk_payload.contains("GRADLE_ACTIVITY_SOURCE=rs/fission/runtime/FissionActivity.java"));
    assert!(apk_payload.contains("APK_ENTRY=lib/arm64-v8a/libandroid_package_e2e.so"));
    assert!(apk_payload.contains("APK_NATIVE_PAYLOAD=fake debug cdylib aarch64-linux-android"));

    // Alternate targets in one project. Gradle must package only the requested
    // ABI even with another target's library still staged in jniLibs.
    let release_bundle = |abi| {
        let mut command = android_script(&dir, "package-aab.sh", abi);
        command
            .env("ANDROID_PROFILE", "release")
            .env("ANDROID_KEYSTORE", dir.join("upload.keystore"))
            .env("ANDROID_KEYSTORE_PASSWORD", "fixture-password")
            .env("ANDROID_KEYSTORE_ALIAS", "upload");
        command
    };
    for (mut command, kind, profile) in [
        (
            android_script(&dir, "package-apk.sh", "x86_64"),
            "APK",
            "debug",
        ),
        (release_bundle("x86_64"), "AAB", "release"),
    ] {
        let path = run_android_script(command.env("ANDROID_TARGET_TRIPLE", "x86_64-linux-android"));
        let payload = fs::read_to_string(path.trim()).unwrap();
        assert!(payload.contains(&format!(
            "{kind}_ENTRY=lib/x86_64/libandroid_package_e2e.so"
        )));
        assert!(payload.contains(&format!(
            "{kind}_NATIVE_PAYLOAD=fake {profile} cdylib x86_64-linux-android"
        )));
        assert!(!payload.contains("lib/arm64-v8a/"));
    }

    let aab = run_android_script(&mut release_bundle("arm64-v8a"));
    let aab = PathBuf::from(aab.trim());
    assert_eq!(aab.extension().and_then(|ext| ext.to_str()), Some("aab"));
    let aab_payload = fs::read_to_string(aab).unwrap();
    assert!(aab_payload.contains("android:hasCode=\"true\""));
    assert!(aab_payload.contains("GRADLE_TASK=:app:bundleRelease"));
    assert!(aab_payload.contains("GRADLE_ACTIVITY_SOURCE=rs/fission/runtime/FissionActivity.java"));
    assert!(aab_payload.contains("AAB_ENTRY=lib/arm64-v8a/libandroid_package_e2e.so"));
    assert!(aab_payload.contains("AAB_NATIVE_PAYLOAD=fake release cdylib aarch64-linux-android"));
    assert!(!aab_payload.contains("lib/x86_64/"));
    assert!(!aab_payload.contains("fake debug cdylib"));
}

#[test]
fn init_existing_project_enables_features_for_detected_mobile_targets() {
    let dir = unique_dir("init-mobile-features");
    fs::create_dir_all(dir.join("src")).unwrap();
    fs::create_dir_all(dir.join("platforms/android")).unwrap();
    fs::create_dir_all(dir.join("platforms/ios")).unwrap();
    fs::write(dir.join("src/main.rs"), "fn main() {}\n").unwrap();
    fs::write(
        dir.join("Cargo.toml"),
        r#"[package]
name = "existing-mobile"
version = "0.1.0"
edition = "2021"

[dependencies]
fission = { version = "0.16.0", default-features = false, features = ["desktop"] }
"#,
    )
    .unwrap();

    run(["fission", "init", dir.to_str().unwrap()]).unwrap();

    let manifest = fs::read_to_string(dir.join("Cargo.toml")).unwrap();
    assert!(manifest.contains("default-features = false"));
    assert!(manifest.contains(r#"features = ["desktop", "android", "ios"]"#));
}

#[test]
fn add_target_updates_multiline_fission_dependency_features() {
    let dir = unique_dir("multiline-features");
    run(["fission", "init", dir.to_str().unwrap()]).unwrap();
    fs::write(
        dir.join("Cargo.toml"),
        r#"[package]
name = "multiline-features"
version = "0.1.0"
edition = "2021"

[dependencies]
anyhow = "1"

[dependencies.fission]
version = "0.16.0"
default-features = true
features = ["desktop"]
"#,
    )
    .unwrap();

    run([
        "fission",
        "add-target",
        "android",
        "ios",
        "--project-dir",
        dir.to_str().unwrap(),
    ])
    .unwrap();

    let manifest = fs::read_to_string(dir.join("Cargo.toml")).unwrap();
    assert!(manifest.contains("[dependencies.fission]"));
    assert!(manifest.contains("default-features = false"));
    assert!(manifest.contains(r#"features = ["desktop", "android", "ios"]"#));
}

#[test]
fn custom_icon_config_is_preserved_and_applied_to_mobile_scaffolds() {
    let dir = unique_dir("custom-icons");
    run(["fission", "init", dir.to_str().unwrap()]).unwrap();
    fs::copy(
        dir.join("assets/app-icon.png"),
        dir.join("assets/shared-icon.png"),
    )
    .unwrap();
    fs::copy(
        dir.join("assets/app-icon.png"),
        dir.join("assets/android-icon.png"),
    )
    .unwrap();
    fs::copy(
        dir.join("assets/app-icon.png"),
        dir.join("assets/ios-icon.png"),
    )
    .unwrap();
    let mut manifest = fs::read_to_string(dir.join("fission.toml")).unwrap();
    manifest.push_str(
        r##"

[package.icons]
mode = "mixed"
source = "assets/shared-icon.png"
safe_zone = 0.72
allow_upscale = false

[package.icons.android]
source = "assets/android-icon.png"

[package.icons.ios]
source = "assets/ios-icon.png"
"##,
    );
    fs::write(dir.join("fission.toml"), manifest).unwrap();

    run([
        "fission",
        "add-target",
        "ios",
        "android",
        "--project-dir",
        dir.to_str().unwrap(),
    ])
    .unwrap();

    let manifest = fs::read_to_string(dir.join("fission.toml")).unwrap();
    assert!(manifest.contains("[package.icons]"));
    assert!(manifest.contains("source = \"assets/shared-icon.png\""));
    assert!(manifest.contains("[package.icons.android]"));
    assert!(manifest.contains("[package.icons.ios]"));
    assert!(dir
        .join("platforms/android/res/drawable-nodpi/app_icon.png")
        .exists());
    assert!(dir.join("platforms/ios/AppIcon.png").exists());
    let android_manifest =
        fs::read_to_string(dir.join("platforms/android/AndroidManifest.xml")).unwrap();
    assert!(android_manifest.contains("android:icon=\"@drawable/app_icon\""));
    let android_package = fs::read_to_string(dir.join("platforms/android/package-apk.sh")).unwrap();
    assert!(android_package.contains("APP_ICONS"));
    let ios_package = fs::read_to_string(dir.join("platforms/ios/package-sim.sh")).unwrap();
    assert!(ios_package.contains("PLATFORM_APP_ICONS"));
}

#[test]
fn custom_splash_config_updates_mobile_platform_files() {
    let dir = unique_dir("custom-splash");
    run(["fission", "init", dir.to_str().unwrap()]).unwrap();
    fs::copy(
        dir.join("assets/app-icon.png"),
        dir.join("assets/custom-splash.png"),
    )
    .unwrap();
    let mut manifest = fs::read_to_string(dir.join("fission.toml")).unwrap();
    manifest.push_str(
        r##"

[app.splash]
background_color = "#123456"
image = "assets/custom-splash.png"
resize_mode = "cover"
android_animation_duration_ms = 650
"##,
    );
    fs::write(dir.join("fission.toml"), manifest).unwrap();

    run([
        "fission",
        "add-target",
        "ios",
        "android",
        "--project-dir",
        dir.to_str().unwrap(),
    ])
    .unwrap();

    let android_colors =
        fs::read_to_string(dir.join("platforms/android/res/values/colors.xml")).unwrap();
    assert!(android_colors.contains("#123456"));
    let android_styles =
        fs::read_to_string(dir.join("platforms/android/res/values/styles.xml")).unwrap();
    assert!(android_styles.contains("650"));
    assert!(dir
        .join("platforms/android/res/drawable-nodpi/fission_splash_image.png")
        .exists());
    let storyboard = fs::read_to_string(dir.join("platforms/ios/LaunchScreen.storyboard")).unwrap();
    assert!(storyboard.contains("scaleAspectFill"));
    assert!(storyboard.contains("red=\"0.070588\""));
    assert!(dir.join("platforms/ios/SplashImage.png").exists());
}

#[test]
fn add_capability_updates_project_and_platform_config() {
    let dir = unique_dir("capability");
    run(["fission", "init", dir.to_str().unwrap()]).unwrap();
    run([
        "fission",
        "add-target",
        "ios",
        "android",
        "--project-dir",
        dir.to_str().unwrap(),
    ])
    .unwrap();
    run([
        "fission",
        "add-capability",
        "nfc",
        "biometric",
        "bluetooth",
        "barcode-scanner",
        "camera",
        "geolocation",
        "haptics",
        "microphone",
        "volume-control",
        "wifi",
        "--project-dir",
        dir.to_str().unwrap(),
    ])
    .unwrap();

    let project = read_project_config(&dir).unwrap();
    assert!(project
        .capabilities
        .contains(&fission_command_core::PlatformCapability::Nfc));
    assert!(project
        .capabilities
        .contains(&fission_command_core::PlatformCapability::Biometric));
    assert!(project
        .capabilities
        .contains(&fission_command_core::PlatformCapability::Bluetooth));
    assert!(project
        .capabilities
        .contains(&fission_command_core::PlatformCapability::BarcodeScanner));
    assert!(project
        .capabilities
        .contains(&fission_command_core::PlatformCapability::Camera));
    assert!(project
        .capabilities
        .contains(&fission_command_core::PlatformCapability::Geolocation));
    assert!(project
        .capabilities
        .contains(&fission_command_core::PlatformCapability::Haptics));
    assert!(project
        .capabilities
        .contains(&fission_command_core::PlatformCapability::Microphone));
    assert!(project
        .capabilities
        .contains(&fission_command_core::PlatformCapability::VolumeControl));
    assert!(project
        .capabilities
        .contains(&fission_command_core::PlatformCapability::Wifi));

    let android_manifest =
        std::fs::read_to_string(dir.join("platforms/android/AndroidManifest.xml")).unwrap();
    assert!(android_manifest.contains("android.permission.NFC"));
    assert!(android_manifest.contains("android.hardware.nfc"));
    assert!(android_manifest.contains("android.permission.USE_BIOMETRIC"));
    assert!(android_manifest.contains("android.permission.BLUETOOTH_SCAN"));
    assert!(android_manifest.contains("android.permission.BLUETOOTH_CONNECT"));
    assert!(android_manifest.contains("android.hardware.bluetooth_le"));
    assert!(android_manifest.contains("android.permission.CAMERA"));
    assert!(android_manifest.contains("android.hardware.camera.flash"));
    assert!(android_manifest.contains("android.permission.ACCESS_FINE_LOCATION"));
    assert!(android_manifest.contains("android.permission.VIBRATE"));
    assert!(android_manifest.contains("android.permission.RECORD_AUDIO"));
    assert!(android_manifest.contains("android.permission.MODIFY_AUDIO_SETTINGS"));
    assert!(android_manifest.contains("android.permission.NEARBY_WIFI_DEVICES"));
    assert!(android_manifest.contains("android.permission.ACCESS_WIFI_STATE"));
    assert!(dir
        .join("platforms/android/java/rs/fission/runtime/FissionAndroidCapabilities.java")
        .exists());

    let ios_info = std::fs::read_to_string(dir.join("platforms/ios/Info.plist")).unwrap();
    assert!(ios_info.contains("NFCReaderUsageDescription"));
    assert!(ios_info.contains("NSFaceIDUsageDescription"));
    assert!(ios_info.contains("NSBluetoothAlwaysUsageDescription"));
    assert!(ios_info.contains("NSCameraUsageDescription"));
    assert!(ios_info.contains("NSLocationWhenInUseUsageDescription"));
    assert!(ios_info.contains("NSMicrophoneUsageDescription"));
    let ios_entitlements =
        std::fs::read_to_string(dir.join("platforms/ios/Entitlements.plist")).unwrap();
    assert!(ios_entitlements.contains("com.apple.developer.nfc.readersession.formats"));
    assert!(ios_entitlements.contains("com.apple.developer.networking.wifi-info"));
}

#[test]
fn init_existing_project_preserves_user_files_and_detects_targets() {
    let dir = unique_dir("existing");
    fs::create_dir_all(dir.join("src")).unwrap();
    fs::create_dir_all(dir.join("platforms/web")).unwrap();
    fs::write(
        dir.join("Cargo.toml"),
        "[package]\nname = \"existing-web\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    )
    .unwrap();
    fs::write(dir.join("src/main.rs"), "fn main() {}\n").unwrap();
    fs::write(dir.join("src/lib.rs"), "pub fn existing() {}\n").unwrap();
    fs::write(dir.join("README.md"), "# keep me\n").unwrap();
    fs::write(
        dir.join("platforms/web/index.html"),
        "<!doctype html><title>keep me</title>\n",
    )
    .unwrap();

    run(["fission", "init", dir.to_str().unwrap()]).unwrap();

    assert_eq!(
        fs::read_to_string(dir.join("README.md")).unwrap(),
        "# keep me\n"
    );
    assert_eq!(
        fs::read_to_string(dir.join("src/main.rs")).unwrap(),
        "fn main() {}\n"
    );
    assert_eq!(
        fs::read_to_string(dir.join("src/lib.rs")).unwrap(),
        "pub fn existing() {}\n"
    );
    assert_eq!(
        fs::read_to_string(dir.join("platforms/web/index.html")).unwrap(),
        "<!doctype html><title>keep me</title>\n"
    );

    let project = read_project_config(&dir).unwrap();
    assert_eq!(project.app.name, "existing-web");
    assert!(project.targets.contains(&Target::Web));
    assert!(project.targets.contains(&Target::Macos));
    assert!(project.targets.contains(&Target::Linux));
    assert!(project.targets.contains(&Target::Windows));
    assert!(dir.join("platforms/web/README.md").exists());
    assert!(dir.join("platforms/web/bootstrap.mjs").exists());
    assert!(dir.join("assets/app-icon.png").exists());
}

#[test]
fn init_existing_project_is_idempotent() {
    let dir = unique_dir("idempotent");
    run(["fission", "init", dir.to_str().unwrap(), "--name", "idem"]).unwrap();
    let manifest = fs::read_to_string(dir.join("fission.toml")).unwrap();
    let main = fs::read_to_string(dir.join("src/main.rs")).unwrap();
    let agents = fs::read_to_string(dir.join("AGENTS.md")).unwrap();

    run(["fission", "init", dir.to_str().unwrap()]).unwrap();

    assert_eq!(
        fs::read_to_string(dir.join("fission.toml")).unwrap(),
        manifest
    );
    assert_eq!(fs::read_to_string(dir.join("src/main.rs")).unwrap(), main);
    assert_eq!(fs::read_to_string(dir.join("AGENTS.md")).unwrap(), agents);
    assert!(!dir.join("AGENTS.fission.md").exists());
}

#[test]
fn add_target_preserves_existing_target_files() {
    let dir = unique_dir("preserve-target");
    run([
        "fission",
        "init",
        dir.to_str().unwrap(),
        "--name",
        "preserve-target",
    ])
    .unwrap();
    fs::create_dir_all(dir.join("platforms/web")).unwrap();
    fs::write(
        dir.join("platforms/web/index.html"),
        "<!doctype html><title>custom</title>\n",
    )
    .unwrap();
    fs::write(dir.join("README.md"), "# custom readme\n").unwrap();

    run([
        "fission",
        "add-target",
        "web",
        "--project-dir",
        dir.to_str().unwrap(),
    ])
    .unwrap();

    assert_eq!(
        fs::read_to_string(dir.join("platforms/web/index.html")).unwrap(),
        "<!doctype html><title>custom</title>\n"
    );
    assert_eq!(
        fs::read_to_string(dir.join("README.md")).unwrap(),
        "# custom readme\n"
    );
    assert!(dir.join("platforms/web/README.md").exists());
    assert!(dir.join("platforms/web/bootstrap.mjs").exists());
    let project = read_project_config(&dir).unwrap();
    assert!(project.targets.contains(&Target::Web));
}

#[test]
fn cargo_fission_alias_accepts_prefixed_subcommand() {
    let dir = unique_dir("cargo-fission");
    run([
        "cargo-fission",
        "fission",
        "init",
        dir.to_str().unwrap(),
        "--name",
        "cargo-fission-demo",
    ])
    .unwrap();

    assert!(dir.join("Cargo.toml").exists());
    assert!(dir.join("fission.toml").exists());
}

#[test]
fn doctor_command_runs_in_non_strict_mode() {
    let dir = unique_dir("doctor");
    run(["fission", "init", dir.to_str().unwrap()]).unwrap();
    run([
        "fission",
        "doctor",
        "web",
        "--project-dir",
        dir.to_str().unwrap(),
    ])
    .unwrap();
}
