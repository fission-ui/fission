use crate::{collect_edits, finish_edits, rustfmt, Edit};
use anyhow::{anyhow, ensure, Context, Result};
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::PathBuf;
use std::thread;

/// Format exactly these files, including standalone snippets outside Cargo's
/// module graph. No writes occur until every batch has parsed successfully.
pub fn format_files(files: &[PathBuf], check: bool) -> Result<()> {
    // Interleave paths to balance crates with and without Compose widgets.
    // Avoid starting a formatter process per core on large development hosts.
    let count = thread::available_parallelism()
        .map_or(1, |n| n.get())
        .min(3);
    let count = count.min(files.len().div_ceil(64)).max(1);
    let mut edits = Vec::new();
    thread::scope(|scope| -> Result<()> {
        let mut workers = Vec::new();
        for start in 0..count {
            let paths = files.iter().skip(start).step_by(count);
            workers.push(
                thread::Builder::new()
                    .stack_size(16 * 1024 * 1024)
                    .spawn_scoped(scope, move || plan(paths))?,
            );
        }
        for worker in workers {
            edits.extend(
                worker
                    .join()
                    .map_err(|_| anyhow!("formatter worker panicked"))??,
            );
        }
        Ok(())
    })?;
    edits.sort_by(|a, b| a.path.cmp(&b.path));
    finish_edits(edits, check)
}

fn plan<'a>(files: impl Iterator<Item = &'a PathBuf>) -> Result<Vec<Edit>> {
    let executable = std::env::var_os("RUSTFMT").unwrap_or_else(|| OsString::from("rustfmt"));
    let mut directories = BTreeMap::new();
    let mut editions = BTreeMap::<String, Vec<PathBuf>>::new();
    for file in files {
        let path = std::path::absolute(file)?;
        let edition = directories
            .entry(path.parent().context("missing file name")?.to_owned())
            .or_insert_with(|| rustfmt::edition_for_path(&path));
        editions.entry(edition.clone()).or_default().push(path);
    }

    let mut edits = Vec::new();
    for (edition, paths) in editions {
        let mut tool = rustfmt::Rustfmt::new(executable.clone(), edition.clone());
        // Bound command-line lengths and never follow a module to an untracked file.
        for batch in paths.chunks(64) {
            let mut args = vec![
                "--edition".into(),
                edition.clone().into(),
                "--config".into(),
                "skip_children=true".into(),
            ];
            args.extend(batch.iter().map(|p| p.as_os_str().to_owned()));
            let seen = tool.modules(&args, false, false)?;
            ensure!(
                seen.len() == batch.len() && batch.iter().all(|p| seen.contains_key(p)),
                "rustfmt did not process exactly the requested files"
            );
            edits.extend(collect_edits(&mut tool, seen)?);
        }
    }
    Ok(edits)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn a_broken_component_in_another_batch_leaves_earlier_files_alone() -> Result<()> {
        let project = tempfile::tempdir()?;
        let files = (0..66)
            .map(|index| project.path().join(format!("part{index}.rs")))
            .collect::<Vec<_>>();
        let original = "fn first( ){}\n";
        fs::write(&files[0], original)?;
        for path in &files[1..65] {
            fs::write(path, "mod untracked_child;\n")?;
        }
        fs::write(
            &files[65],
            "fission_component! { Broken<()> view(_,_,_) => Text(child:) }\n",
        )?;
        let err = format_files(&files, false).unwrap_err();
        assert!(format!("{err:#}").contains("part65.rs"));
        assert_eq!(fs::read_to_string(&files[0])?, original);
        Ok(())
    }
}
