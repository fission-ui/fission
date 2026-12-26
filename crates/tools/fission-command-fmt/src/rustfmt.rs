use crate::{layout::Style, source, REAL_RUSTFMT};
use anyhow::{bail, ensure, Context, Result};
use std::collections::{BTreeMap, HashMap};
use std::ffi::OsString;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub(crate) struct Rustfmt {
    executable: OsString,
    edition: String,
    styles: HashMap<Option<PathBuf>, Style>,
}

impl Rustfmt {
    pub fn new(executable: OsString, edition: String) -> Self {
        Self {
            executable,
            edition,
            styles: HashMap::new(),
        }
    }

    fn command(&self) -> Command {
        let mut cmd = Command::new(&self.executable);
        cmd.env_remove(REAL_RUSTFMT).env_remove("RUSTFMT");
        cmd
    }

    /// Ask rustfmt to discover the module graph without modifying it.
    /// Only files with a Rust diff need a second pass. Identical discovery in
    /// both modes ensures the diff in CI matches what a local run will write.
    pub fn modules(
        &self,
        args: &[OsString],
        check: bool,
        verbose: bool,
    ) -> Result<BTreeMap<PathBuf, bool>> {
        let mut command = self.command();
        command
            .args(args)
            .arg("--files-with-diff")
            .stderr(Stdio::inherit());
        if !verbose {
            command.arg("--verbose");
        }
        if !check {
            command.arg("--check");
        }
        let output = command
            .output()
            .context("running rustfmt; install it with rustup component add rustfmt")?;
        let mut paths = BTreeMap::new();
        // Verbose progress enumerates modules (including #[path]); --files-with-diff
        // prints each changed filename on its own line. No source text is parsed
        // as a file name.
        for line in std::str::from_utf8(&output.stdout)?.lines() {
            let progress =
                line.starts_with("Spent ") || line.starts_with("Using rustfmt config file ");
            if let Some(path) = line.strip_prefix("Formatting ") {
                paths.entry(PathBuf::from(path)).or_insert(false);
            } else if !progress && !line.is_empty() {
                let dirty = paths
                    .get_mut(Path::new(line))
                    .with_context(|| format!("unexpected rustfmt output: {line}"))?;
                *dirty = true;
                continue;
            }
            if verbose {
                println!("{line}");
            }
        }
        let changed = paths.values().any(|v| *v);
        if !output.status.success() && (output.status.code() != Some(1) || !changed) {
            bail!("rustfmt failed ({})", output.status);
        }
        ensure!(
            !paths.is_empty(),
            "rustfmt did not report any formatted files; cannot check Compose syntax"
        );
        Ok(paths)
    }

    /// Pass a whole file or a batch of wrapped Rust fragments on stdin. Unlike
    /// a filename input, stdin does not recursively reformat child modules.
    pub fn format_buffer(&mut self, path: &Path, source: &str) -> Result<String> {
        let mut cmd = self.command();
        cmd.args(["--edition", &self.edition, "--emit", "stdout"]);
        if let Some(config) = config_path(path) {
            cmd.arg("--config-path").arg(config);
        }
        // rustfmt reads the original file for newline_style=Auto. For stdin
        // it falls back to native newlines even if the buffer uses CRLF.
        if source
            .split_once('\n')
            .is_some_and(|(s, _)| s.ends_with('\r'))
            && self.style(path)?.auto_newlines
        {
            cmd.args(["--config", "newline_style=Windows"]);
        }
        let mut child = cmd
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .context("starting rustfmt; install it with rustup component add rustfmt")?;
        let mut stdin = child.stdin.take().context("opening rustfmt stdin")?;
        let (output, written) = std::thread::scope(|scope| {
            let writer = scope.spawn(move || stdin.write_all(source.as_bytes()));
            (child.wait_with_output(), writer.join())
        });
        let output = output?;
        ensure!(
            output.status.success(),
            "rustfmt failed for {}: {}",
            path.display(),
            String::from_utf8_lossy(&output.stderr).trim()
        );
        written.map_err(|_| anyhow::anyhow!("rustfmt input writer panicked"))??;
        ensure!(
            !output.stdout.is_empty() || source.trim().is_empty(),
            "rustfmt returned no output for {}",
            path.display()
        );
        String::from_utf8(output.stdout).context("rustfmt output was not UTF-8")
    }

    pub fn compose(&mut self, path: &Path, input: &str) -> Result<String> {
        if !input.contains("fission_component") {
            return Ok(input.to_owned());
        }
        let style = self.style(path)?;
        source::format(input, &style, |snippets| self.format_buffer(path, snippets))
    }

    fn style(&mut self, path: &Path) -> Result<Style> {
        let key = config_path(path);
        if !self.styles.contains_key(&key) {
            let output = self
                .command()
                .args(["--edition", &self.edition, "--print-config", "current"])
                .arg(path)
                .output()?;
            ensure!(
                output.status.success(),
                "reading rustfmt settings: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            );
            self.styles.insert(
                key.clone(),
                Style::parse(std::str::from_utf8(&output.stdout)?)?,
            );
        }
        Ok(self.styles[&key])
    }
}

fn config_path(path: &Path) -> Option<PathBuf> {
    path.ancestors()
        .skip(1)
        .flat_map(|dir| [dir.join(".rustfmt.toml"), dir.join("rustfmt.toml")])
        .find(|path| path.is_file())
}

pub(crate) fn edition_arg(args: &[OsString]) -> Result<String> {
    for (index, arg) in args.iter().enumerate() {
        if arg == "--edition" {
            return args
                .get(index + 1)
                .and_then(|arg| arg.to_str())
                .map(str::to_owned)
                .context("missing --edition value");
        }
        if let Some(edition) = arg.to_str().and_then(|arg| arg.strip_prefix("--edition=")) {
            return Ok(edition.to_owned());
        }
    }
    Ok("2015".to_string())
}

/// A single-file editor invocation should work without running Cargo, including
/// before dependencies have been fetched.
pub(crate) fn edition_for_path(path: &Path) -> String {
    let mut inherited = false;
    for dir in path.ancestors().skip(1) {
        let Ok(text) = std::fs::read_to_string(dir.join("Cargo.toml")) else {
            continue;
        };
        let Ok(manifest) = text.parse::<toml::Table>() else {
            continue;
        };
        if !inherited {
            if let Some(package) = manifest.get("package") {
                let Some(edition) = package.get("edition") else {
                    return "2015".into();
                };
                if let Some(value) = edition.as_str() {
                    return value.to_owned();
                }
                inherited = edition.get("workspace").and_then(toml::Value::as_bool) == Some(true);
            }
        }
        if let Some(edition) = manifest
            .get("workspace")
            .and_then(|w| w.get("package"))
            .and_then(|p| p.get("edition"))
            .and_then(toml::Value::as_str)
        {
            return edition.to_owned();
        }
    }
    "2021".into()
}
