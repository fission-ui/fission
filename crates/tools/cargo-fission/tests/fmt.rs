//! Exercise the real Cargo subcommand, formatter adapter, and editor entrypoint.
use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Output, Stdio};

const COMPONENT: &str = r#"fission_component! {
pub Counter<State> view(_,state,_)=>Button(key:"up",child:Text("Add"),on_press:reduce{state.count+=1;})
}
"#;

fn new_workspace() -> tempfile::TempDir {
    let dir = tempfile::Builder::new()
        .prefix("fmt workspace ")
        .tempdir_in(env!("CARGO_TARGET_TMPDIR"))
        .unwrap();
    fs::write(
        dir.path().join("Cargo.toml"),
        "[workspace]\nmembers = ['one','two']\nresolver = '2'\n[workspace.package]\nedition = '2021'\n",
    )
    .unwrap();
    for package in ["one", "two"] {
        let root = dir.path().join(package);
        fs::create_dir_all(root.join("src")).unwrap();
        fs::write(
            root.join("Cargo.toml"),
            format!("[package]\nname='{package}'\nversion='0.1.0'\nedition.workspace=true\n"),
        )
        .unwrap();
        fs::write(
            root.join("src/lib.rs"),
            "mod counter;\npub fn add(a:i32,b:i32)->i32{a+b}\n",
        )
        .unwrap();
        fs::write(root.join("src/counter.rs"), COMPONENT).unwrap();
        fs::write(root.join("src/disconnected.rs"), COMPONENT).unwrap();
    }
    dir
}

fn cli(dir: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_fission"));
    command
        .current_dir(dir)
        .arg("fmt")
        .env_remove("RUSTFMT")
        .env("CARGO_NET_OFFLINE", "true");
    command
}

fn success(output: Output) -> String {
    assert!(
        output.status.success(),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn cargo_packages_modules_and_checks() {
    let dir = new_workspace();
    let root = dir.path();
    let entry = root.join("one/src/lib.rs");
    let child = root.join("one/src/counter.rs");
    let other = root.join("two/src/counter.rs");
    let before = fs::read(&entry).unwrap();
    let dirty = cli(root).args(["--check", "-p", "one"]).output().unwrap();
    assert!(!dirty.status.success());
    assert_eq!(fs::read(&entry).unwrap(), before);
    assert_eq!(fs::read_to_string(&child).unwrap(), COMPONENT);
    success(cli(root).args(["-p", "one"]).output().unwrap());
    assert!(fs::read_to_string(&entry).unwrap().contains("a + b"));
    let formatted = fs::read_to_string(&child).unwrap();
    assert!(formatted.contains("state.count += 1;"));
    assert_eq!(fs::read_to_string(&other).unwrap(), COMPONENT);
    success(cli(root).args(["--check", "-p", "one"]).output().unwrap());

    // A Compose-only difference must also make CI fail.
    fs::write(&child, COMPONENT).unwrap();
    let dirty = cli(root)
        .args(["--check", "--manifest-path", "one/Cargo.toml"])
        .output()
        .unwrap();
    assert!(!dirty.status.success());
    assert!(String::from_utf8_lossy(&dirty.stdout).contains("counter.rs"));
    assert_eq!(fs::read_to_string(&child).unwrap(), COMPONENT);
    success(
        Command::new(env!("CARGO_BIN_EXE_cargo-fission"))
            .current_dir(root)
            .args(["fission", "fmt", "--all"])
            .env_remove("RUSTFMT")
            .env("CARGO_NET_OFFLINE", "true")
            .output()
            .unwrap(),
    );
    assert_eq!(fs::read_to_string(&other).unwrap(), formatted);
    assert_eq!(fs::read_to_string(&child).unwrap(), formatted);
    assert_eq!(
        fs::read_to_string(root.join("two/src/disconnected.rs")).unwrap(),
        COMPONENT
    );
    success(cli(root).args(["--all", "--check"]).output().unwrap());
    success(
        Command::new("cargo")
            .current_dir(root)
            .args(["fmt", "--all", "--check"])
            .env_remove("RUSTFMT")
            .env("CARGO_NET_OFFLINE", "true")
            .output()
            .unwrap(),
    );
}

#[test]
fn workspace_config_and_mixed_editions() {
    let dir = new_workspace();
    let root = dir.path();
    fs::write(
        root.join("rustfmt.toml"),
        "hard_tabs = true\nmax_width = 60\n",
    )
    .unwrap();
    let manifest = root.join("two/Cargo.toml");
    let config = fs::read_to_string(&manifest).unwrap();
    fs::write(
        &manifest,
        config.replace("edition.workspace=true", "edition='2024'"),
    )
    .unwrap();
    fs::write(
        root.join("one/src/lib.rs"),
        "mod counter; pub fn gen() {}\n",
    )
    .unwrap();
    fs::write(
        root.join("two/src/lib.rs"),
        "mod counter; pub fn r#gen() {}\n",
    )
    .unwrap();
    success(
        cli(root)
            .args(["-p", "one", "two", "--verbose"])
            .output()
            .unwrap(),
    );
    for package in ["one", "two"] {
        let text = fs::read_to_string(root.join(package).join("src/counter.rs")).unwrap();
        assert!(text.contains("\n\tpub Counter<State>"));
        assert!(text.contains("\n\t\tkey: \"up\","));
    }
    success(cli(root).args(["--all", "--check"]).output().unwrap());
}

#[test]
fn malformed_component_does_not_leave_rust_edits_behind() {
    let dir = new_workspace();
    let root = dir.path();
    let entry = root.join("one/src/lib.rs");
    let child = root.join("one/src/counter.rs");
    let before = fs::read(&entry).unwrap();
    let broken = "fn f( ){}\nfission_component! { Broken<State> view(_,_,_) => Text(,) }\n";
    fs::write(&child, broken).unwrap();
    let result = cli(root).args(["--project-dir", "one"]).output().unwrap();
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("fission_component!"));
    assert_eq!(fs::read(&entry).unwrap(), before);
    assert_eq!(fs::read_to_string(&child).unwrap(), broken);
}

#[test]
fn file_and_editor_modes_do_not_write_other_modules() {
    let dir = new_workspace();
    let root = dir.path();
    let child = root.join("one/src/counter.rs");
    success(
        cli(root)
            .args(["--file", "one/src/lib.rs"])
            .output()
            .unwrap(),
    );
    assert_eq!(fs::read_to_string(&child).unwrap(), COMPONENT);
    fs::write(
        root.join("rustfmt.toml"),
        "tab_spaces = 2\nmax_width = 60\n",
    )
    .unwrap();
    let mut buffer = cli(root)
        .args(["--stdin", "--stdin-filepath", "one/src/counter.rs"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    buffer
        .stdin
        .take()
        .unwrap()
        .write_all(COMPONENT.as_bytes())
        .unwrap();
    let formatted = success(buffer.wait_with_output().unwrap());
    assert!(formatted.starts_with("fission_component! {\n  pub Counter"));
    assert!(formatted.contains("state.count += 1;"));
    assert_eq!(fs::read_to_string(&child).unwrap(), COMPONENT);
    success(cli(root).arg("--file").arg(&child).output().unwrap());
    assert_eq!(fs::read_to_string(&child).unwrap(), formatted);
    let broken = "fission_component! { Broken<State> view(_,_,_) => Text(,) }\n";
    fs::write(&child, broken).unwrap();
    assert!(!cli(root)
        .arg("--file")
        .arg(&child)
        .output()
        .unwrap()
        .status
        .success());
    assert_eq!(fs::read_to_string(&child).unwrap(), broken);
}
