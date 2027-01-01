use crate::write_file;
use anyhow::{Context, Result};
use sha1::{Digest, Sha1};
use std::fs;
use std::path::{Path, PathBuf};

const TEMPLATE: &str = include_str!("../assets/AGENTS.md");

pub(super) fn write_generated_app_agents(project_root: &Path) -> Result<()> {
    let root = find_git_root(project_root).unwrap_or_else(|| project_root.to_path_buf());
    for name in ["AGENTS.md", "AGENTS.fission.md"] {
        let path = root.join(name);
        match fs::symlink_metadata(&path) {
            // A linked policy belongs to its target, not to this scaffold.
            Ok(metadata) if !metadata.is_file() => continue,
            Ok(_) => {
                let contents = fs::read(&path)
                    .with_context(|| format!("failed to read {}", path.display()))?;
                if contents == TEMPLATE.as_bytes() {
                    return Ok(());
                }
                if !is_legacy_template(&contents) {
                    continue;
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => {
                return Err(error).with_context(|| format!("failed to inspect {}", path.display()));
            }
        }
        return write_file(&path, TEMPLATE);
    }
    // Both names already contain user guidance.
    Ok(())
}

fn find_git_root(start: &Path) -> Option<PathBuf> {
    let mut current = fs::canonicalize(start).ok()?;
    loop {
        if current.join(".git").exists() {
            return Some(current);
        }
        if !current.pop() {
            return None;
        }
    }
}

// A marker or familiar headings can survive extensive user edits. Only upgrade
// whole, unmodified templates. Use their Git blob IDs to avoid bundling every
// previous copy and to make each match traceable without running Git at init.
// When updating assets/AGENTS.md, record the old blob with:
// git rev-parse HEAD:crates/tools/fission-command-core/assets/AGENTS.md
fn is_legacy_template(contents: &[u8]) -> bool {
    let mut blob = Sha1::new();
    blob.update(format!("blob {}\0", contents.len()));
    blob.update(contents);
    let id = format!("{:x}", blob.finalize());
    LEGACY_TEMPLATES.contains(&id.as_str())
}

const LEGACY_TEMPLATES: &[&str] = &[
    "8107f3475efa437a9902b5a971a1fe1f5abd0a7e",
    "9575a0da8632b4cc9a4fc46419f6d03d76565564",
    "b23ea5b88ffae283aa5896335051583901a83ed8",
    "4f5538f7f57d3657543df6bacd920f1feec77898",
    "0af800fd945b0a0c4e892cfc57852a84f3f5ea23",
    "2d027f19ada22be5c5984812bfb113d27ac63d1a",
    "118d99b328b2ed7786737e18003e7d013f3bca8d",
    "1d93985d29bf6860152b86c590263416ff635c55",
    "824933fed45dd176ead0aaeaa9e8ddc3a44016cb",
    "0f0ec53905ad98017290354a5b08d5b911bbbce7",
    "dfee7c3255dadfe1ac8d1bf5bdb770db7d9193af",
    "3def92cbd605367533881b955d8b6e28859b7c1f",
    "c52af06b26150065409f7f4ce3c16b369d1415fa",
    "e676dc9cbcc67cddd439ee16798e3a8c2c1dcaf9",
    "34a1f7d3389976731f73bc39f66054dfb88f1cfb",
    "331cc2e678743c51c4c924bc8985f389eb0d34a0",
    "85e7c0b2b2c10cf92e64784c680b9df06c16cfa6",
    "a042b6af6c9442b9c2551887b81d6c0aa949e605",
    "584977900da5a334a40f53c03695bb99ebc15bbd",
    "d03a54ce2278c3eaf3a75f23a286ca17052c918e",
    "e9796765132e473673a826ceacf2743dbc39405c",
    "1d17e06121373c38a2f22b0dae311037859bad8f",
    "9f76cc5d28b23a358cff7e00f44f60d37b18ba50",
    "cca161004ab7fd9b28379536baf590015f561660",
    "e5508b037e960d61d73453c3a01d1906d86119dc",
    "3b1dc773d283929013fd3062122f6f7c590904b0",
    "3883574b6ebb113ec50b283446db313dccffba24",
    "899dccd5a9bf8991caf71b6104f53e094d93346b",
    "f7cbc055be093c8214e2cd42040f6e40cac94520",
    "83b260073cbfdaf0a17693912c06fa308b588d8c",
    "b77264ae4a65ffe481066851088542959b38a20b",
    "3dcd40cda5a7d0a6613cdec343205e863d5a5c46",
    "65d5c8c854fc50e38753c4ccba6bc5ca4c247173",
    "e09e2c056c3147b4fc45e101a5a94fe8e90f5e7a",
    "559c58f27c1064f1a627a0a836c9929229df1dbf",
    "4b098461594d72b6fbb078b92b5f5c6c155d3917",
    "0632f45159d635f66700d27a3c23dda760ce2fda",
    "c8917e722fc6a73da407f1c49a310d8edc2a758a",
    "f1c93386cc5bff1b6d9d5c55dde5aec0c58adb19",
    "e7fb7b8db295f6a33241a3bfb1cabe55751ba715",
];
