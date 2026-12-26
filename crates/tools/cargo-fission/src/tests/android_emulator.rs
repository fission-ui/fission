//! Generated emulator + smoke-test scripts against a private SDK fixture.
//! No emulator, network request, SDK installation or global ADB server is needed.
use super::{android_script, android_script_fixture, run_android_script, write_executable};
use std::{fs, path::Path, process::Command};

fn emulator_test(dir: &Path, abi: &str) -> Command {
    let sdk = dir.join("fake-android-sdk");
    let bin = dir.join("fake-bin");
    for (api, arch) in [(33, "x86_64"), (35, "x86_64"), (36, "arm64-v8a")] {
        fs::create_dir_all(sdk.join(format!("system-images/android-{api}/google_apis/{arch}")))
            .unwrap();
    }

    write_executable(
        bin.join("uname"),
        r#"#!/usr/bin/env bash
case "$*" in
  -m) echo "${FAKE_HOST_ARCH:-x86_64}" ;;
  -s|"") echo Linux ;;
  *) exit 2 ;;
esac
"#,
    );
    write_executable(
        sdk.join("cmdline-tools/latest/bin/avdmanager"),
        r#"#!/usr/bin/env bash
set -eu
case "$1 $2" in
  "list avd")
    if [[ -s "$ANDROID_HOME/avd" ]]; then
      printf '  Name: %s\n' "$(cat "$ANDROID_HOME/avd")"
    fi ;;
  "create avd") printf '%s\n' "$*" > "$ANDROID_HOME/created" ;;
  *) exit 2 ;;
esac
"#,
    );
    write_executable(
        sdk.join("emulator/emulator"),
        r#"#!/usr/bin/env bash
set -eu
[[ "$1" == -avd ]]
printf '%s\n' "$*" > "$ANDROID_HOME/launched"
printf '%s\n' "$2" > "$ANDROID_HOME/avd"
"#,
    );
    write_executable(
        sdk.join("platform-tools/adb"),
        r#"#!/usr/bin/env bash
set -eu
if [[ "$1" == devices ]]; then
  printf 'List of devices attached\nusb-phone\tdevice\nemulator-5554\tdevice\n'
  if [[ -s "$ANDROID_HOME/avd" ]]; then
    printf 'emulator-5556\tdevice\n'
  fi
  exit 0
fi
if [[ "$*" == "-s emulator-5554 emu avd name" ]]; then
  printf 'AnUnrelatedEmulator\nOK\n'
  exit 0
fi
[[ "$1" == -s && "$2" == emulator-5556 ]]
shift 2
case "$*" in
  "emu avd name") cat "$ANDROID_HOME/avd"; echo OK ;;
  "shell getprop sys.boot_completed") printf '1\r\n' ;;
  "shell getprop ro.product.cpu.abi") printf '%s\r\n' "$FAKE_ABI" ;;
  "shell cmd package list packages") echo package:android ;;
  "install --no-streaming -r "*)
    [[ "$#" == 4 && -f "$4" ]]
    grep -Fxq "APK_ENTRY=lib/$FAKE_ABI/libandroid_package_e2e.so" "$4"
    touch "$ANDROID_HOME/installed" ;;
  "forward tcp:48991 tcp:48761") touch "$ANDROID_HOME/forwarded" ;;
  "shell am start -n com.example.androidpackagee2e/rs.fission.runtime.FissionActivity")
    touch "$ANDROID_HOME/started" ;;
  *) printf 'unexpected adb invocation: %s\n' "$*" >&2; exit 2 ;;
esac
"#,
    );
    // Keep an unexpected boot loop from hanging the suite if adb targeting regresses.
    write_executable(
        bin.join("sleep"),
        r#"#!/usr/bin/env bash
set -eu
echo wait >> "$ANDROID_HOME/waits"
[[ $(wc -l < "$ANDROID_HOME/waits") -le 50 ]]
/bin/sleep 0.05
"#,
    );
    write_executable(
        bin.join("python3"),
        r#"#!/usr/bin/env bash
set -eu
script=$(cat)
case "$script" in
  *"cargo"*"metadata"*) printf '%s\n' "$FAKE_TARGET_DIR" ;;
  *"/health"*)
    [[ "$2" == 48991 && -f "$ANDROID_HOME/started" && -f "$ANDROID_HOME/forwarded" ]]
    touch "$ANDROID_HOME/health-checked" ;;
  *) exit 2 ;;
esac
"#,
    );
    let mut command = android_script(dir, "test-emulator.sh", abi);
    command
        .env("ANDROID_EMULATOR_HEADLESS", "1")
        .env("FISSION_TEST_CONTROL_PORT", "48991");
    command
}

#[test]
fn android_emulator_uses_latest_matching_image_and_honours_explicit_target() {
    for (abi, avd, api, explicit_target) in [
        ("x86_64", "FissionApi35X86_64", 35, None),
        (
            "arm64-v8a",
            "FissionApi36Arm64",
            36,
            Some("aarch64-linux-android"),
        ),
    ] {
        let dir = android_script_fixture(&format!("android-emulator-{abi}"));
        let mut command = emulator_test(&dir, abi);
        if let Some(target) = explicit_target {
            command.env("ANDROID_TARGET_TRIPLE", target);
        }
        run_android_script(&mut command);

        let sdk = dir.join("fake-android-sdk");
        let created = fs::read_to_string(sdk.join("created")).unwrap();
        assert!(created.contains(&format!("-n {avd} ")), "{created}");
        assert!(
            created.contains(&format!(
                "-k system-images;android-{api};google_apis;{abi} "
            )),
            "{created}"
        );
        assert!(
            created.contains(&format!("--abi google_apis/{abi}")),
            "{created}"
        );
        let launched = fs::read_to_string(sdk.join("launched")).unwrap();
        assert!(launched.contains(&format!("-avd {avd} ")), "{launched}");
        assert!(launched.contains("-gpu swiftshader "), "{launched}");
        assert!(launched.contains("-no-window"), "{launched}");
        assert!(sdk.join("installed").is_file());
        assert!(sdk.join("health-checked").is_file());
    }
}

#[test]
fn android_arm_host_keeps_arm64_without_an_override() {
    let dir = android_script_fixture("android-emulator-arm-host");
    let sdk = dir.join("fake-android-sdk");
    run_android_script(emulator_test(&dir, "arm64-v8a").env("FAKE_HOST_ARCH", "arm64"));
    let created = fs::read_to_string(sdk.join("created")).unwrap();
    assert!(created.contains("-n FissionApi36Arm64 "));
    assert!(created.contains("--abi google_apis/arm64-v8a"));
    assert!(sdk.join("health-checked").is_file());
}

#[test]
fn android_emulator_rejects_mismatched_target_and_image_before_launch() {
    let dir = android_script_fixture("android-emulator-mismatch");
    let output = emulator_test(&dir, "x86_64")
        .env("ANDROID_TARGET_TRIPLE", "x86_64-linux-android")
        .env(
            "ANDROID_SYSTEM_IMAGE",
            "system-images;android-36;google_apis;arm64-v8a",
        )
        .output()
        .unwrap();
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("ANDROID_SYSTEM_IMAGE"), "{stderr}");
    assert!(!dir.join("fake-android-sdk/created").exists());
    assert!(!dir.join("fake-android-sdk/launched").exists());
}

#[test]
fn android_explicit_image_selects_its_api_tag_and_abi() {
    let dir = android_script_fixture("android-emulator-explicit-image");
    let sdk = dir.join("fake-android-sdk");
    fs::create_dir_all(sdk.join("system-images/android-34/google_apis_playstore/arm64-v8a"))
        .unwrap();
    let mut command = emulator_test(&dir, "arm64-v8a");
    // The requested image must not depend on having google_apis installed.
    fs::remove_dir_all(sdk.join("system-images/android-36/google_apis")).unwrap();
    run_android_script(command.env("ANDROID_EMULATOR_GPU", "host").env(
        "ANDROID_SYSTEM_IMAGE",
        "system-images;android-34;google_apis_playstore;arm64-v8a",
    ));
    assert!(fs::read_to_string(sdk.join("launched"))
        .unwrap()
        .contains("-gpu host "));
    let created = fs::read_to_string(sdk.join("created")).unwrap();
    assert!(created.contains("-k system-images;android-34;google_apis_playstore;arm64-v8a "));
    assert!(created.contains("--abi google_apis_playstore/arm64-v8a"));
    assert!(sdk.join("health-checked").is_file());
}

#[test]
fn android_existing_avd_must_match_the_selected_abi_before_packaging() {
    let dir = android_script_fixture("android-emulator-wrong-avd");
    let sdk = dir.join("fake-android-sdk");
    fs::write(sdk.join("avd"), "ExistingAvd\n").unwrap();
    let output = emulator_test(&dir, "arm64-v8a")
        .env("ANDROID_AVD_NAME", "ExistingAvd")
        .env("ANDROID_TARGET_TRIPLE", "x86_64-linux-android")
        .output()
        .unwrap();
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("arm64-v8a") && stderr.contains("x86_64"),
        "{stderr}"
    );
    assert!(!sdk.join("created").exists());
    assert!(!sdk.join("launched").exists());
    assert!(!sdk.join("installed").exists());
    assert_eq!(fs::read_dir(dir.join("fake-target")).unwrap().count(), 0);
}
