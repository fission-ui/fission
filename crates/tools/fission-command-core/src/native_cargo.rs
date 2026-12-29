use anyhow::{bail, Context, Result};
use serde::Deserialize;
use std::path::{Path, PathBuf};
use std::process::Command;

pub(crate) const CARGO_TARGET_DIRECTORY_TOKEN: &str = "{cargo_target_dir}";

/// Resolve an absolute project path without turning a mapped Windows drive
/// into a verbatim UNC path that external tools may not accept.
pub fn resolve_native_project_dir(project_dir: &Path) -> Result<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        return if project_dir.is_absolute() {
            Ok(project_dir.to_path_buf())
        } else {
            Ok(std::env::current_dir()
                .context("failed to resolve the current directory")?
                .join(project_dir))
        };
    }

    #[cfg(not(target_os = "windows"))]
    std::fs::canonicalize(project_dir).with_context(|| {
        format!(
            "failed to resolve project directory {}",
            project_dir.display()
        )
    })
}

/// Cargo metadata and build must agree on both the manifest and the working
/// directory. Windows inherits the caller's directory to preserve drive mappings.
pub fn native_cargo_command(subcommand: &str, project_dir: &Path, manifest: &Path) -> Command {
    let mut command = Command::new("cargo");
    command.arg(subcommand).arg("--manifest-path").arg(manifest);
    set_cargo_working_directory(&mut command, project_dir);
    command
}

#[derive(Deserialize)]
struct CargoMetadata {
    target_directory: PathBuf,
}

pub(crate) fn cargo_target_directory(
    project_dir: &Path,
    manifest: &Path,
    module_name: &str,
    platform: &str,
) -> Result<PathBuf> {
    let mut command = native_cargo_command("metadata", project_dir, manifest);
    command.args(["--format-version", "1", "--no-deps"]);
    let output = command
        .output()
        .with_context(|| {
            format!(
                "failed to resolve the Cargo target directory for {platform} native module `{module_name}`"
            )
        })?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        bail!(
            "Cargo metadata failed for {platform} native module `{module_name}` with {}{}",
            output.status,
            if stderr.is_empty() {
                String::new()
            } else {
                format!(": {stderr}")
            }
        );
    }
    let metadata: CargoMetadata = serde_json::from_slice(&output.stdout).with_context(|| {
        format!("Cargo returned invalid metadata for {platform} native module `{module_name}`")
    })?;
    if !metadata.target_directory.is_absolute() {
        bail!(
            "Cargo returned a non-absolute target directory for {platform} native module `{module_name}`: {}",
            metadata.target_directory.display()
        );
    }
    Ok(metadata.target_directory)
}

#[cfg(target_os = "windows")]
pub(crate) fn set_cargo_working_directory(_command: &mut Command, _project_dir: &Path) {}

#[cfg(not(target_os = "windows"))]
pub(crate) fn set_cargo_working_directory(command: &mut Command, project_dir: &Path) {
    command.current_dir(project_dir);
}

pub(crate) fn expand_cargo_target_directory(
    value: &str,
    target_directory: Option<&Path>,
    module_name: &str,
    platform: &str,
) -> Result<String> {
    if !value.contains(CARGO_TARGET_DIRECTORY_TOKEN) {
        return Ok(value.to_owned());
    }
    let target_directory = target_directory.with_context(|| {
        format!(
            "{platform} native module `{module_name}` uses {CARGO_TARGET_DIRECTORY_TOKEN} for a product that is not built by Cargo"
        )
    })?;
    Ok(value.replace(
        CARGO_TARGET_DIRECTORY_TOKEN,
        &target_directory.to_string_lossy(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn metadata_and_build_use_the_supplied_manifest_in_the_same_directory() {
        let project = if cfg!(windows) {
            Path::new(r"Z:\workspace\desktop app")
        } else {
            Path::new("/workspace/desktop app")
        };
        let manifest = project.join("Cargo.toml");
        for subcommand in ["metadata", "build"] {
            let cmd = native_cargo_command(subcommand, project, &manifest);
            let mut args = cmd.get_args();
            assert_eq!(args.next().unwrap(), subcommand);
            assert_eq!(args.next().unwrap(), "--manifest-path");
            assert_eq!(args.next().unwrap(), manifest.as_os_str());
            assert_eq!(cmd.get_current_dir(), (!cfg!(windows)).then_some(project));
        }
    }

    #[test]
    fn expands_the_configured_cargo_target_directory() {
        let expanded = expand_cargo_target_directory(
            "{cargo_target_dir}/release/demo-helper",
            Some(Path::new("/shared/cargo")),
            "demo",
            "Linux",
        )
        .unwrap();

        assert_eq!(expanded, "/shared/cargo/release/demo-helper");
    }

    #[test]
    fn rejects_the_token_for_non_cargo_products() {
        let error = expand_cargo_target_directory(
            "{cargo_target_dir}/release/demo-helper",
            None,
            "demo",
            "Windows",
        )
        .unwrap_err();

        assert!(error.to_string().contains("not built by Cargo"));
    }
}
