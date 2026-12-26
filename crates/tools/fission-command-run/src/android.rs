//! Android emulator selection for CLI paths that don't start a new AVD.
use anyhow::{bail, ensure, Context, Result};
use std::{env, path::Path, process::Command};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Abi {
    Arm64,
    X86_64,
}

impl Abi {
    pub(super) fn from_device(name: &str) -> Result<Self> {
        match name {
            "arm64-v8a" => Ok(Self::Arm64),
            "x86_64" => Ok(Self::X86_64),
            _ => bail!("Unsupported Android emulator ABI {name:?}; expected arm64-v8a or x86_64"),
        }
    }

    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Arm64 => "arm64-v8a",
            Self::X86_64 => "x86_64",
        }
    }

    pub(super) fn triple(self) -> &'static str {
        match self {
            Self::Arm64 => "aarch64-linux-android",
            Self::X86_64 => "x86_64-linux-android",
        }
    }

    pub(super) fn configured() -> Result<Option<Self>> {
        match env::var("ANDROID_TARGET_TRIPLE").unwrap_or_default().as_str() {
            "" => Ok(None),
            "aarch64-linux-android" => Ok(Some(Self::Arm64)),
            "x86_64-linux-android" => Ok(Some(Self::X86_64)),
            other => bail!("Unsupported ANDROID_TARGET_TRIPLE={other}; use aarch64-linux-android or x86_64-linux-android"),
        }
    }

    pub(super) fn host() -> Self {
        if cfg!(target_arch = "x86_64") {
            Self::X86_64
        } else {
            Self::Arm64
        }
    }
}

fn adb_text(adb: &Path, args: &[&str]) -> Result<String> {
    let output = Command::new(adb).args(args).output().context("run adb")?;
    ensure!(
        output.status.success(),
        "adb {} failed: {}",
        args.join(" "),
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(String::from_utf8(output.stdout)?.trim().to_owned())
}

pub(super) fn emulator_target(adb: &Path, serial: &str) -> Result<&'static str> {
    let reported = adb_text(
        adb,
        &["-s", serial, "shell", "getprop", "ro.product.cpu.abi"],
    )?;
    target_for_device(serial, &reported, Abi::configured()?)
}

fn target_for_device(
    serial: &str,
    reported: &str,
    configured: Option<Abi>,
) -> Result<&'static str> {
    let abi = Abi::from_device(reported)?;
    if let Some(target) = configured {
        ensure!(
            target == abi,
            "Emulator {serial} reports {reported}, incompatible with ANDROID_TARGET_TRIPLE={}",
            target.triple()
        );
    }
    Ok(abi.triple())
}

pub(super) fn emulator_serial(adb: &Path, avd: &str) -> Result<String> {
    let devices = adb_text(adb, &["devices"])?;
    for line in devices.lines() {
        let mut fields = line.split_whitespace();
        let Some(serial) = fields.next() else {
            continue;
        };
        if !serial.starts_with("emulator-") || fields.next() != Some("device") {
            continue;
        }
        if let Ok(name) = adb_text(adb, &["-s", serial, "emu", "avd", "name"]) {
            if name.lines().next() == Some(avd) {
                return Ok(serial.to_owned());
            }
        }
    }
    bail!("Could not find running Android emulator {avd} for log attachment")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn running_emulator_target_follows_adb_and_rejects_conflicting_overrides() {
        let serial = "emulator-5556";
        assert_eq!(
            target_for_device(serial, "x86_64", None).unwrap(),
            "x86_64-linux-android"
        );
        assert_eq!(
            target_for_device(serial, "arm64-v8a", Some(Abi::Arm64)).unwrap(),
            "aarch64-linux-android"
        );
        assert!(target_for_device(serial, "x86_64", Some(Abi::Arm64)).is_err());
        assert!(target_for_device(serial, "x86", None).is_err());
        assert!(target_for_device(serial, "", None).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn attachment_selects_the_named_avd_not_the_first_connected_device() {
        use std::{fs, os::unix::fs::PermissionsExt};
        let dir = env::temp_dir().join(format!("fission-android-adb-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let adb = dir.join("adb");
        fs::write(
            &adb,
            r#"#!/bin/sh
case "$*" in
    devices) printf 'usb device\nemulator-5554 device\nemulator-5556 device\n' ;;
    '-s emulator-5554 emu avd name') printf 'Other\r\nOK\r\n' ;;
    '-s emulator-5556 emu avd name') printf 'Requested\r\nOK\r\n' ;;
    *) exit 1 ;;
esac
"#,
        )
        .unwrap();
        fs::set_permissions(&adb, fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(emulator_serial(&adb, "Requested").unwrap(), "emulator-5556");
        assert!(emulator_serial(&adb, "Missing").is_err());
        fs::remove_dir_all(dir).unwrap();
    }
}
