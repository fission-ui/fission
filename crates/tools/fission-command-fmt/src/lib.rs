//! Format normal Rust with the selected toolchain and Compose syntax with the
//! very same component grammar the procedural macro uses.
use anyhow::{bail, Context, Result};
use clap::Args;
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

mod component;
mod files;
mod fragments;
mod layout;
mod rustfmt;
mod source;

pub use files::format_files;

#[cfg(test)]
mod tests;

/// The Cargo wrapper and its rustfmt adapter are two modes of the same
/// executable. No second install, PATH lookup for fission, or shell script.
const REAL_RUSTFMT: &str = "FISSION_FMT_INNER_RUSTFMT";

#[derive(Args, Debug)]
pub struct Options {
    /// Report differences and exit unsuccessfully without editing files.
    #[arg(long)]
    check: bool,
    /// Format every workspace member and its local dependencies.
    #[arg(long, conflicts_with_all = ["package", "file", "stdin"])]
    all: bool,
    /// Format only the specified Cargo package (repeatable).
    #[arg(short, long, num_args = 1.., conflicts_with_all = ["file", "stdin"])]
    package: Vec<String>,
    /// Use this Cargo manifest for package selection.
    #[arg(long, conflicts_with_all = ["file", "stdin"])]
    manifest_path: Option<PathBuf>,
    /// Start Cargo in this directory.
    #[arg(long, conflicts_with_all = ["file", "stdin"])]
    project_dir: Option<PathBuf>,
    /// Format one file, without following mod declarations.
    #[arg(long, conflicts_with = "stdin")]
    file: Option<PathBuf>,
    /// Format a single buffer from stdin, writing the result to stdout.
    #[arg(long)]
    stdin: bool,
    /// Use this file's project settings when reading stdin.
    #[arg(long, requires = "stdin")]
    stdin_filepath: Option<PathBuf>,
    /// Override the edition inferred for --file or --stdin.
    #[arg(long, value_parser = ["2015", "2018", "2021", "2024"])]
    edition: Option<String>,
    /// Show which files are processed.
    #[arg(short, long)]
    verbose: bool,
}

pub fn is_rustfmt_adapter() -> bool {
    std::env::var_os(REAL_RUSTFMT).is_some()
}

pub fn run(options: Options) -> Result<()> {
    let executable = std::env::var_os("RUSTFMT").unwrap_or_else(|| OsString::from("rustfmt"));
    if options.stdin || options.file.is_some() {
        return single_file(options, executable);
    }
    if options.edition.is_some() {
        bail!("--edition requires --file or --stdin; Cargo selects editions per package");
    }
    let mut cargo = Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
    cargo
        .arg("fmt")
        .env(REAL_RUSTFMT, executable)
        .env("RUSTFMT", std::env::current_exe()?);
    if let Some(dir) = options.project_dir {
        cargo.current_dir(dir);
    }
    if let Some(path) = options.manifest_path {
        cargo.arg("--manifest-path").arg(path);
    }
    if options.all {
        cargo.arg("--all");
    }
    for package in options.package {
        cargo.arg("-p").arg(package);
    }
    if options.check {
        cargo.arg("--check");
    }
    if options.verbose {
        cargo.arg("--").arg("--verbose");
    }
    fission_command_process::run_status(&mut cargo, "cargo fmt")
}

/// Invoked by cargo-fmt with its selected roots and edition. Ask rustfmt for
/// the modules it visits rather than guessing by walking the package directory.
pub fn run_adapter(args: &[OsString]) -> Result<()> {
    let executable = std::env::var_os(REAL_RUSTFMT).context("missing rustfmt executable")?;
    let mut tool = rustfmt::Rustfmt::new(executable, rustfmt::edition_arg(args)?);
    let check = args.iter().any(|arg| arg == "--check");
    let verbose = args.iter().any(|arg| arg == "--verbose");
    let paths = tool.modules(args, check, verbose)?;
    finish_edits(collect_edits(&mut tool, paths)?, check)
}

struct Edit {
    path: PathBuf,
    input: String,
    output: String,
}

fn collect_edits(tool: &mut rustfmt::Rustfmt, paths: BTreeMap<PathBuf, bool>) -> Result<Vec<Edit>> {
    let mut edits = Vec::new();
    for (path, rust_changed) in paths {
        let input = std::fs::read_to_string(&path)
            .with_context(|| format!("reading {}", path.display()))?;
        if !rust_changed && !input.contains("fission_component") {
            continue;
        }
        let rust;
        let source = if rust_changed {
            rust = tool.format_buffer(&path, &input)?;
            rust.as_str()
        } else {
            &input
        };
        let output = tool
            .compose(&path, source)
            .with_context(|| format!("formatting {}", path.display()))?;
        if output != input {
            edits.push(Edit {
                path,
                input,
                output,
            });
        }
    }
    Ok(edits)
}

fn finish_edits(edits: Vec<Edit>, check: bool) -> Result<()> {
    let mut dirty = false;
    for edit in edits {
        dirty |= finish(&edit.path, &edit.input, &edit.output, check)?;
    }
    if dirty {
        bail!("formatting differences found");
    }
    Ok(())
}

fn single_file(options: Options, executable: OsString) -> Result<()> {
    let path = options
        .file
        .or(options.stdin_filepath)
        .unwrap_or_else(|| PathBuf::from("stdin.rs"));
    let path = std::path::absolute(path)?;
    let input = if options.stdin {
        let mut text = String::new();
        io::stdin().read_to_string(&mut text)?;
        text
    } else {
        std::fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?
    };
    let edition = options
        .edition
        .unwrap_or_else(|| rustfmt::edition_for_path(&path));
    let mut tool = rustfmt::Rustfmt::new(executable, edition);
    let rust = tool.format_buffer(&path, &input)?;
    let output = tool
        .compose(&path, &rust)
        .with_context(|| format!("formatting {}", path.display()))?;
    if options.stdin && !options.check {
        io::stdout().write_all(output.as_bytes())?;
    } else if finish(&path, &input, &output, options.check)? {
        bail!("formatting differences found");
    }
    Ok(())
}

fn finish(path: &Path, before: &str, after: &str, check: bool) -> Result<bool> {
    if before == after {
        return Ok(false);
    }
    if check {
        let diff = similar::TextDiff::from_lines(before, after);
        writeln!(
            io::stdout().lock(),
            "Diff in {}:\n{}",
            path.display(),
            diff.unified_diff()
        )?;
        return Ok(true);
    }
    // Preserve symlinks, never truncate on a failed write, and don't clobber
    // concurrent editor changes while formatting a batch.
    let path = path.canonicalize()?;
    let permissions = path.metadata()?.permissions();
    if permissions.readonly() {
        bail!("{} is read-only", path.display());
    }
    let mut tmp = tempfile::NamedTempFile::new_in(path.parent().context("missing parent")?)?;
    tmp.write_all(after.as_bytes())?;
    tmp.as_file().set_permissions(permissions)?;
    if std::fs::read_to_string(&path)? != before {
        bail!("{} changed during formatting; retry", path.display());
    }
    tmp.persist(&path)
        .with_context(|| format!("writing {}", path.display()))?;
    Ok(false)
}
