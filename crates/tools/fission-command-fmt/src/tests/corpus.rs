//! Opt-in regression check using the workspace and its tutorial code, without
//! rewriting any of the files or requiring those apps to build.
use super::*;
use std::process::Command;

#[test]
#[ignore = "requires a Fission source checkout and the rustfmt component"]
fn workspace_examples_and_tutorials() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    let files = Command::new("git")
        .current_dir(&root)
        .args([
            "grep",
            "-lzF",
            "fission_component!",
            "--",
            "*.rs",
            "website/content/goals/*.mdx",
        ])
        .output()
        .unwrap();
    assert!(files.status.success());
    let mut tool = Rustfmt::new("rustfmt".into(), "2021".into());
    let mut errors = Vec::new();
    let mut checked = 0;
    for name in std::str::from_utf8(&files.stdout)
        .unwrap()
        .split_terminator('\0')
    {
        let path = root.join(name);
        let text = std::fs::read_to_string(&path).unwrap();
        let sources = if name.ends_with(".rs") {
            vec![text.as_str()]
        } else {
            text.split("```rust")
                .skip(1)
                .filter_map(|s| {
                    s.split_once('\n')?
                        .1
                        .split_once("```")
                        .map(|(code, _)| code)
                })
                .collect()
        };
        for (i, source) in sources.into_iter().enumerate() {
            if !source.contains("fission_component!") {
                continue;
            }
            let run = |tool: &mut Rustfmt, source: &str| {
                let rust = tool.format_buffer(&path, source)?;
                tool.compose(&path, &rust)
            };
            let result = run(&mut tool, source).and_then(|first| {
                let second = run(&mut tool, &first)?;
                if first != second {
                    let diff = first.lines().zip(second.lines()).find(|(a, b)| a != b);
                    anyhow::bail!("second pass changed the result: {diff:?}");
                }
                Ok(())
            });
            match result {
                Ok(()) => checked += 1,
                Err(err) => errors.push(format!("{name} (block {}): {err:#}", i + 1)),
            }
        }
    }
    eprintln!("Verified {checked} Rust files and tutorial snippets.");
    assert!(checked > 0);
    assert!(errors.is_empty(), "{}", errors.join("\n"));
}
