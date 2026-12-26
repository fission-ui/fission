//! The repository's hook and CI entry point. Cargo's module graph doesn't
//! include the starter templates, standalone lessons and include! sources.
use anyhow::{bail, ensure, Context, Result};
use clap::Parser;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[derive(Parser)]
struct Args {
    /// Report differences without modifying any files.
    #[arg(long)]
    check: bool,
    /// Format before committing, preserving unstaged edits and the Git index.
    #[arg(long, conflicts_with = "check")]
    staged: bool,
}

const INPUTS: &[&str] = &[
    "*.rs",
    ":(glob)**/Cargo.toml",
    ":(glob)**/rustfmt.toml",
    ":(glob)**/.rustfmt.toml",
];

fn main() -> Result<()> {
    let args = Args::parse();
    let root = Command::new("git")
        .args(["rev-parse", "--show-toplevel"])
        .output()?;
    ensure!(root.status.success(), "not inside a Git working tree");
    run(
        Path::new(std::str::from_utf8(&root.stdout)?.trim_end()),
        args,
    )
}

fn run(repo: &Path, args: Args) -> Result<()> {
    let listing = Command::new("git")
        .current_dir(repo)
        .args(["ls-files", "--cached", "-z", "--"])
        .args(INPUTS)
        .output()?;
    ensure!(listing.status.success(), "git ls-files failed");

    // With partial staging the working copy is neither safe to overwrite nor
    // sufficient to check. Only materialize the formatter inputs in the index.
    let snapshot = if args.staged && unstaged_changes(repo)? {
        let dir = tempfile::Builder::new().prefix("fission-fmt-").tempdir()?;
        export_index(repo, dir.path(), &listing.stdout)?;
        Some(dir)
    } else {
        None
    };
    let root = snapshot.as_ref().map_or(repo, |dir| dir.path());
    let files: Vec<PathBuf> = std::str::from_utf8(&listing.stdout)?
        .split_terminator('\0')
        .filter(|file| file.ends_with(".rs"))
        .map(|file| root.join(file))
        .collect();
    ensure!(!files.is_empty(), "no tracked Rust files found");
    for path in &files {
        ensure!(
            !path.is_symlink() && path.is_file(),
            "expected a regular Rust source file: {}",
            path.display()
        );
    }

    eprintln!("Fission fmt: {} tracked Rust files", files.len());
    if snapshot.is_some() {
        return fission_command_fmt::format_files(&files, true)
            .context("staged sources need attention; run cargo fmt-repo and re-stage your edits");
    }
    fission_command_fmt::format_files(&files, args.check)?;
    if args.staged && unstaged_changes(repo)? {
        bail!("Fission fmt changed files. Review git diff, stage the formatting and retry the commit.");
    }
    Ok(())
}

fn unstaged_changes(repo: &Path) -> Result<bool> {
    let status = Command::new("git")
        .current_dir(repo)
        .args(["diff", "--quiet", "--"])
        .args(INPUTS)
        .status()?;
    match status.code() {
        Some(0) => Ok(false),
        Some(1) => Ok(true),
        _ => bail!("git diff failed: {status}"),
    }
}

fn export_index(repo: &Path, dir: &Path, listing: &[u8]) -> Result<()> {
    let mut child = Command::new("git")
        .current_dir(repo)
        .args(["checkout-index", "-z", "--stdin"])
        .arg(format!("--prefix={}/", dir.display()))
        .stdin(Stdio::piped())
        .spawn()?;
    let written = child
        .stdin
        .take()
        .context("missing Git stdin")?
        .write_all(listing);
    ensure!(child.wait()?.success(), "git checkout-index failed");
    written?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn hook_checks_the_whole_index_and_never_stages_editor_changes() -> Result<()> {
        let project = tempfile::tempdir()?;
        let root = project.path();
        let git = |args: &[&str]| -> Result<Vec<u8>> {
            let output = Command::new("git").current_dir(root).args(args).output()?;
            ensure!(output.status.success(), "git {args:?}: {output:?}");
            Ok(output.stdout)
        };
        let hook = || {
            run(
                root,
                Args {
                    staged: true,
                    check: false,
                },
            )
        };
        git(&["init", "-q"])?;
        fs::create_dir(root.join("lessons"))?;
        let source = root.join("lessons/my calculator.rs");
        let original = "mod scratch;\nfission_component!{View<()> view(_,_,_)=>Text(\"hello\")}\n";
        fs::write(&source, original)?;
        // Never pull untracked files into a commit or walk their modules.
        fs::write(root.join("lessons/scratch.rs"), "unfinished(")?;
        git(&["add", "--", "lessons/my calculator.rs"])?;
        let index = git(&["write-tree"])?;
        assert!(run(
            root,
            Args {
                staged: false,
                check: true
            }
        )
        .is_err());
        assert_eq!(fs::read_to_string(&source)?, original);

        assert!(hook().unwrap_err().to_string().contains("Review git diff"));
        let formatted = fs::read_to_string(&source)?;
        assert!(formatted.contains("view(_, _, _) => Text(\"hello\")"));
        assert_eq!(git(&["write-tree"])?, index);

        // The working file is formatted now, but the staged one is not.
        assert!(hook().unwrap_err().to_string().contains("staged sources"));
        assert_eq!(fs::read_to_string(&source)?, formatted);
        assert_eq!(git(&["write-tree"])?, index);
        git(&["add", "--", "lessons/my calculator.rs"])?;
        hook()?;

        // Conversely, a syntax error in a private edit must not block a
        // correctly formatted snapshot, or leak into that snapshot.
        let index = git(&["write-tree"])?;
        fs::write(&source, "unfinished(")?;
        hook()?;
        assert_eq!(fs::read_to_string(&source)?, "unfinished(");
        assert_eq!(git(&["write-tree"])?, index);
        Ok(())
    }
}
