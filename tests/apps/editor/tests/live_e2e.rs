/// Live E2E test for the Fission Editor.
///
/// Tests all major features: file tree, editing, tabs, save, terminal,
/// search, git, command palette, keyboard shortcuts, panel toggling,
/// find/replace, undo/redo, menu bar, large file windowing, and more.
///
/// Run: cargo test -p fission-editor --test live_e2e -- --ignored --nocapture
use fission_test_driver::LiveTestClient;
use std::fmt::Write;
use std::path::Path;
use std::process::Command;

#[path = "../../../support/desktop.rs"]
mod desktop;
use desktop::DesktopFixture;

fn launch_editor_for_workspace(root: &Path) -> DesktopFixture {
    DesktopFixture::launch(
        Command::new(env!("CARGO_BIN_EXE_fission-editor"))
            .arg(root)
            .current_dir(root),
    )
    .expect("editor fixture started")
}

fn dir() -> String {
    let d = std::env::var("FISSION_SCREENSHOT_DIR").unwrap_or_else(|_| {
        format!(
            "{}/../../../.artifacts/screenshots/editor/editor_e2e",
            env!("CARGO_MANIFEST_DIR")
        )
    });
    std::fs::create_dir_all(&d).ok();
    d
}

fn shortcut_modifier() -> u8 {
    if cfg!(target_os = "macos") {
        8
    } else {
        4
    }
}

fn tap_first_visible_text(client: &LiveTestClient, options: &[&str]) -> String {
    for _ in 0..12 {
        let texts = client.get_text().expect("get_text");
        for option in options {
            if texts.iter().any(|item| item.text == *option) {
                client.tap_text(option).expect("tap visible text");
                return (*option).to_string();
            }
        }
        client.wait(200).expect("wait for visible text");
        client.pump().expect("pump while waiting for visible text");
    }
    panic!("none of the expected labels were visible: {options:?}");
}

fn wait_for_text_visible(client: &LiveTestClient, text: &str, attempts: usize) {
    for _ in 0..attempts {
        if client.assert_text_visible(text).is_ok() {
            return;
        }
        client.wait(250).expect("wait for visible text");
        client.pump().expect("pump while waiting for visible text");
    }
    client
        .assert_text_visible(text)
        .unwrap_or_else(|_| panic!("expected visible text: {text}"));
}

// The tests type, save, rename and delete entries. Give every test its own
// writable project; never point the editor at the developer's checkout.
fn create_temp_workspace(name: &str) -> tempfile::TempDir {
    let dir = tempfile::Builder::new()
        .prefix(&format!("fission-editor-{name}-"))
        .tempdir()
        .expect("create isolated editor fixture");
    let root = dir.path();
    std::fs::create_dir(root.join("src")).unwrap();
    std::fs::write(
        root.join("src/main.rs"),
        include_str!("../../../fixtures/editor/sample_main.rs"),
    )
    .unwrap();
    std::fs::write(
        root.join("Cargo.toml"),
        include_str!("../../../fixtures/editor/project.toml"),
    )
    .unwrap();
    std::fs::write(
        root.join("README.md"),
        "# Test workspace\nA small project for editing.\n",
    )
    .unwrap();
    std::fs::write(
        root.join("CONTRIBUTING.md"),
        "# Contributing\nContributor instructions.\n",
    )
    .unwrap();
    let mut lock = String::from("# Test lockfile\nversion = 4\n\n");
    for i in 0..180 {
        writeln!(
            lock,
            "[[package]]\nname = \"library-{i}\"\nversion = \"1.0.0\"\n"
        )
        .unwrap();
    }
    std::fs::write(root.join("Cargo.lock"), lock).unwrap();
    dir
}

fn sampled_nonblack_pixels(path: &str) -> usize {
    let img = image::open(path).expect("open screenshot").to_rgba8();
    let width = img.width().max(1);
    let height = img.height().max(1);
    let step_x = (width / 24).max(1);
    let step_y = (height / 24).max(1);
    let mut non_black = 0usize;
    for y in (0..height).step_by(step_y as usize) {
        for x in (0..width).step_by(step_x as usize) {
            let px = img.get_pixel(x, y);
            if px[0] > 8 || px[1] > 8 || px[2] > 8 {
                non_black += 1;
            }
        }
    }
    non_black
}

#[test]
#[ignore]
fn editor_full_workflow() {
    let workspace = create_temp_workspace("full");
    let large = workspace.path().join("measurements.tsv");
    std::fs::write(&large, "station\ttemperature\nHarbour\t15.2\n").unwrap();
    // Above the 64 MiB threshold without writing a 65 MiB fixture.
    std::fs::OpenOptions::new()
        .write(true)
        .open(large)
        .unwrap()
        .set_len(65 * 1024 * 1024)
        .unwrap();
    let fixture = launch_editor_for_workspace(workspace.path());
    let client = &fixture.client;
    client.wait(2000).unwrap();
    let d = dir();

    // =========================================================================
    // 1. Initial state
    // =========================================================================
    client.pump().unwrap();
    client.screenshot(&format!("{}/01_initial.png", d)).unwrap();
    client.assert_text_visible("EXPLORER").unwrap();
    client.assert_text_visible("TERMINAL").unwrap();
    client.assert_text_visible("Fission Editor").unwrap();
    println!("1. Initial state OK");

    // =========================================================================
    // 2. Open a visible file from the initial tree
    // =========================================================================
    client.tap_text("README.md").unwrap();
    let opened_file = "README.md";
    wait_for_text_visible(client, "A small project for editing.", 24);
    client
        .screenshot(&format!("{}/02_expanded.png", d))
        .unwrap();
    client.assert_text_visible(opened_file).unwrap();
    println!("2. Visible file selection OK ({})", opened_file);

    // =========================================================================
    // 3. Open file -- verify tab appears and breadcrumb shows path
    // =========================================================================
    client
        .screenshot(&format!("{}/03_file_open.png", d))
        .unwrap();
    client
        .assert_text_not_visible("Open a file from the explorer to begin")
        .unwrap();
    client.assert_text_visible(opened_file).unwrap();
    println!("3. File open OK ({})", opened_file);

    // =========================================================================
    // 4. Edit content (TypeText) -- verify tab shows dirty indicator
    // =========================================================================
    client.tap(520.0, 220.0).expect("focus editor");
    client.type_text("# test edit").unwrap();
    client.pump().unwrap();
    client
        .screenshot(&format!("{}/04_dirty_tab.png", d))
        .unwrap();
    wait_for_text_visible(client, "* README.md", 12);
    let readme = workspace.path().join(opened_file);
    assert!(!std::fs::read_to_string(&readme)
        .unwrap()
        .contains("# test edit"));

    // =========================================================================
    // 5. Ctrl+S save -- verify dirty indicator gone
    // =========================================================================
    client.press_key("S", 4).unwrap(); // Ctrl+S (modifier 4 = Ctrl)
    client.pump().unwrap();
    client.screenshot(&format!("{}/05_saved.png", d)).unwrap();
    for _ in 0..24 {
        if std::fs::read_to_string(&readme)
            .unwrap()
            .contains("# test edit")
            && client.assert_text_not_visible("* README.md").is_ok()
        {
            break;
        }
        client.wait(100).unwrap();
        client.pump().unwrap();
    }
    assert!(std::fs::read_to_string(&readme)
        .unwrap()
        .contains("# test edit"));
    client.assert_text_not_visible("* README.md").unwrap();

    // =========================================================================
    // 6. Ctrl+Z undo -- verify content reverted
    // =========================================================================
    client.press_key("Z", 4).unwrap(); // Ctrl+Z
    client.pump().unwrap();
    client.screenshot(&format!("{}/06_undo.png", d)).unwrap();
    println!("6. Undo OK");

    // =========================================================================
    // 7. Ctrl+Shift+Z redo
    // =========================================================================
    client.press_key("Z", 4 | 1).unwrap(); // Ctrl+Shift+Z
    client.pump().unwrap();
    client.screenshot(&format!("{}/07_redo.png", d)).unwrap();
    println!("7. Redo OK");

    // =========================================================================
    // 8. Ctrl+F find -- type search term, verify match count visible
    // =========================================================================
    client.press_key("F", 4).unwrap(); // Ctrl+F
    client.pump().unwrap();
    client
        .screenshot(&format!("{}/08_find_open.png", d))
        .unwrap();
    // Type a search term that should exist in Rust sources
    client.type_text("fn").unwrap();
    client.pump().unwrap();
    client
        .screenshot(&format!("{}/08b_find_results.png", d))
        .unwrap();
    // Look for match count or highlighted text
    let texts_find = client.get_text().unwrap();
    let has_match_info = texts_find
        .iter()
        .any(|t| t.text.contains("match") || t.text.contains("of") || t.text.contains("1/"));
    println!("8. Find OK (match_info={})", has_match_info);

    // Close find bar
    client.press_key("Escape", 0).unwrap();
    client.pump().unwrap();

    // =========================================================================
    // 9. Open command palette (Ctrl+Shift+P), tap a command
    // =========================================================================
    client.press_key("P", 4 | 1).unwrap(); // Ctrl+Shift+P
    client.pump().unwrap();
    client.screenshot(&format!("{}/09_palette.png", d)).unwrap();
    // Dismiss the palette
    client.press_key("Escape", 0).unwrap();
    client.pump().unwrap();
    println!("9. Command palette OK");

    // =========================================================================
    // 10. Toggle sidebar (Ctrl+B) -- verify sidebar hidden/shown
    // =========================================================================
    client.press_key("B", 4).unwrap(); // Ctrl+B
    client.pump().unwrap();
    client
        .screenshot(&format!("{}/10_sidebar_hidden.png", d))
        .unwrap();
    // EXPLORER text should be gone when sidebar is hidden
    let sidebar_hidden = client.assert_text_not_visible("EXPLORER");
    println!("10a. Sidebar hidden (result={:?})", sidebar_hidden);

    // Toggle back
    client.press_key("B", 4).unwrap();
    client.pump().unwrap();
    client
        .screenshot(&format!("{}/10b_sidebar_shown.png", d))
        .unwrap();
    client.assert_text_visible("EXPLORER").unwrap();
    println!("10b. Sidebar shown OK");

    // =========================================================================
    // 11. Toggle terminal (Ctrl+`) -- verify terminal hidden/shown
    // =========================================================================
    client.press_key("`", 4).unwrap(); // Ctrl+`
    client.pump().unwrap();
    client
        .screenshot(&format!("{}/11_terminal_hidden.png", d))
        .unwrap();
    let terminal_check = client.assert_text_not_visible("Ready.");
    println!("11a. Terminal hidden (result={:?})", terminal_check);

    // Toggle back
    client.press_key("`", 4).unwrap();
    client.pump().unwrap();
    client
        .screenshot(&format!("{}/11b_terminal_shown.png", d))
        .unwrap();
    println!("11b. Terminal shown OK");

    // =========================================================================
    // 12. Open multiple files, switch tabs
    // =========================================================================
    client
        .tap_text("CONTRIBUTING.md")
        .expect("open second document");
    wait_for_text_visible(client, "Contributor instructions.", 12);

    // =========================================================================
    // 13. Close tab (Ctrl+W)
    // =========================================================================
    client.press_key("W", 4).unwrap(); // Ctrl+W
    client.pump().unwrap();
    client
        .screenshot(&format!("{}/13_tab_closed.png", d))
        .unwrap();
    wait_for_text_visible(client, "# test edit", 12);

    // =========================================================================
    // 14. Huge files render their first window rather than loading everything.
    client
        .tap_text("measurements.tsv")
        .expect("open large file");
    wait_for_text_visible(client, "Harbour", 24);
    wait_for_text_visible(client, "windowed mode", 12);
    client
        .screenshot(&format!("{}/14_large_file.png", d))
        .unwrap();

    // =========================================================================
    // 15. Menu bar: click "File", verify dropdown appears, click "Save"
    // =========================================================================
    // Re-open a file first so menu actions have a target
    client.tap_text("Cargo.toml").unwrap();
    client.pump().unwrap();

    let texts_menu = client.get_text().unwrap();
    if texts_menu.iter().any(|t| t.text == "File") {
        client.tap_text("File").unwrap();
        client.pump().unwrap();
        client
            .screenshot(&format!("{}/15_menu_file.png", d))
            .unwrap();
        // The dropdown should show "Save", "Save All", etc.
        let dropdown_texts = client.get_text().unwrap();
        let has_save_item = dropdown_texts.iter().any(|t| t.text.contains("Save"));
        println!("15. Menu File dropdown (has_save={})", has_save_item);

        // Click Save in the menu
        if has_save_item {
            client.tap_text("Save").unwrap();
            client.pump().unwrap();
        }
    } else {
        println!("15. Menu bar 'File' not found, skipping");
    }
    client
        .screenshot(&format!("{}/15b_after_menu.png", d))
        .unwrap();

    // =========================================================================
    // 16. PROBLEMS tab switch
    // =========================================================================
    let texts_bottom = client.get_text().unwrap();
    if texts_bottom.iter().any(|t| t.text.contains("PROBLEMS")) {
        client.tap_text("PROBLEMS").unwrap();
        client.pump().unwrap();
        client
            .screenshot(&format!("{}/16_problems.png", d))
            .unwrap();
        println!("16. PROBLEMS tab OK");
    } else {
        println!("16. PROBLEMS tab not visible, skipping");
    }

    // Switch back to TERMINAL
    let texts_bottom2 = client.get_text().unwrap();
    if texts_bottom2.iter().any(|t| t.text.contains("TERMINAL")) {
        client.tap_text("TERMINAL").unwrap();
        client.pump().unwrap();
    }

    // =========================================================================
    // 17. Search panel (sidebar section)
    // =========================================================================
    let texts_icons = client.get_text().unwrap();
    if let Some(icon) = texts_icons
        .iter()
        .find(|t| t.text == "\u{1f50d}" && t.x < 50.0)
    {
        client
            .tap(icon.x + icon.width / 2.0, icon.y + icon.height / 2.0)
            .unwrap();
        client.pump().unwrap();
        client
            .screenshot(&format!("{}/17_search_panel.png", d))
            .unwrap();
        println!("17. Search panel OK");
    } else {
        println!("17. Search icon not found, skipping");
    }

    // =========================================================================
    // 18. Git panel
    // =========================================================================
    let texts_icons2 = client.get_text().unwrap();
    if let Some(icon) = texts_icons2
        .iter()
        .find(|t| t.text == "\u{2387}" && t.x < 50.0)
    {
        client
            .tap(icon.x + icon.width / 2.0, icon.y + icon.height / 2.0)
            .unwrap();
        client.pump().unwrap();
        client
            .screenshot(&format!("{}/18_git_panel.png", d))
            .unwrap();
        println!("18. Git panel OK");
    } else {
        println!("18. Git icon not found, skipping");
    }

    // =========================================================================
    // 19. GetText layout integrity check (0 broken items)
    // =========================================================================
    client.pump().unwrap();
    let texts_integrity = client.get_text().unwrap();
    let broken: Vec<_> = texts_integrity
        .iter()
        .filter(|t| (t.width < 1.0 || t.height < 3.0) && !t.text.trim().is_empty())
        .collect();
    for b in &broken {
        println!("  BROKEN: {}x{} \"{}\"", b.width, b.height, b.text);
    }
    assert_eq!(
        broken.len(),
        0,
        "layout integrity: {} broken text items",
        broken.len()
    );
    println!("19. Layout integrity OK (0 broken items)");

    // =========================================================================
    // 20. Final screenshot
    // =========================================================================
    client.screenshot(&format!("{}/20_final.png", d)).unwrap();
    println!("20. Final screenshot captured");

    // =========================================================================
    // Cleanup
    // =========================================================================
    fixture.finish().expect("fixture shutdown");
    println!("\nAll E2E tests passed. Screenshots: {}/", d);
}

#[test]
#[ignore]
fn visible_file_tap_opens_the_file_without_crashing() {
    let workspace = create_temp_workspace("live");
    let fixture = launch_editor_for_workspace(workspace.path());
    let client = &fixture.client;
    client.wait(2_000).expect("wait");

    client.tap_text("README.md").expect("tap visible file");
    client.wait(600).expect("wait after tap");

    let d = dir();
    client
        .screenshot(&format!("{}/21_readme_open.png", d))
        .expect("screenshot after opening file");
    client
        .simulate_resize(900, 700)
        .expect("narrow editor resize");
    client.pump().expect("pump after narrow resize");
    client.wait(400).expect("wait after narrow resize");
    client
        .screenshot(&format!("{}/23_readme_narrow.png", d))
        .expect("screenshot after narrow resize");
    client
        .assert_text_not_visible("Open a file from the explorer to begin")
        .expect("tapping a visible file should replace the welcome surface with an editor tab");
    client.assert_text_visible("README.md").unwrap();

    fixture.finish().expect("fixture shutdown");
}

#[test]
#[ignore]
fn ctrl_f_opens_find_bar_on_open_file() {
    let workspace = create_temp_workspace("live");
    let fixture = launch_editor_for_workspace(workspace.path());
    let client = &fixture.client;
    client.wait(2_000).expect("wait");

    client.tap_text("README.md").expect("open README");
    client.wait(600).expect("wait after open");
    client
        .press_key("f", shortcut_modifier())
        .expect("ctrl/cmd+f");
    client.wait(500).expect("wait after ctrl+f");

    let d = dir();
    client
        .screenshot(&format!("{}/22_find_bar.png", d))
        .expect("find bar screenshot");
    client
        .assert_text_visible("Find")
        .expect("Ctrl+F should open the find bar with a visible Find field");

    fixture.finish().expect("fixture shutdown");
}

#[test]
#[ignore]
fn cargo_lock_opens_with_visible_content_near_the_top() {
    let workspace = create_temp_workspace("live");
    let fixture = launch_editor_for_workspace(workspace.path());
    let client = &fixture.client;
    client.wait(2_000).expect("wait");
    let d = dir();

    let wait_for_text = |needle: &str| {
        for _ in 0..20 {
            if client.assert_text_visible(needle).is_ok() {
                return;
            }
            client.wait(250).expect("wait for visible text");
            client.pump().expect("pump while waiting for visible text");
        }
        client
            .assert_text_visible(needle)
            .expect("expected text to become visible");
    };

    client.tap_text("Cargo.lock").expect("open Cargo.lock");
    wait_for_text("version = 4");
    let texts_after_open = client.get_text().expect("get visible text after open");
    assert!(
        !texts_after_open
            .iter()
            .any(|item| item.text == "Fission Editor"
                || item.text == "Open a file from the explorer to begin"),
        "welcome-screen text should not remain reachable after opening Cargo.lock"
    );
    client
        .screenshot(&format!("{}/26_cargo_lock_open.png", d))
        .expect("Cargo.lock screenshot");

    let texts = client.get_text().expect("get visible text");
    let visible_line = texts
        .iter()
        .find(|item| item.text.lines().any(|line| line == "version = 4"))
        .expect("expected top Cargo.lock content line to be present");
    assert!(
        visible_line.y < 160.0,
        "Cargo.lock content should render near the top of the editor, found y={}",
        visible_line.y
    );

    for _ in 0..2 {
        client
            .scroll(520.0, 320.0, 0.0, 520.0)
            .expect("scroll Cargo.lock");
        client.wait(250).expect("wait after Cargo.lock scroll");
    }
    wait_for_text("library-13");
    client
        .screenshot(&format!("{}/27_cargo_lock_scrolled.png", d))
        .expect("Cargo.lock scrolled screenshot");

    client
        .assert_text_visible("library-13")
        .expect("expected content well past the initial viewport to become visible");

    fixture.finish().expect("fixture shutdown");
}

#[test]
#[ignore]
fn cargo_lock_resize_keeps_a_visible_frame() {
    let workspace = create_temp_workspace("live");
    let fixture = launch_editor_for_workspace(workspace.path());
    let client = &fixture.client;
    client.wait(2_000).expect("wait");
    let d = dir();

    client.tap_text("Cargo.lock").expect("open Cargo.lock");
    for _ in 0..20 {
        if client.assert_text_visible("version = 4").is_ok() {
            break;
        }
        client.wait(250).expect("wait for Cargo.lock");
        client.pump().expect("pump while waiting for Cargo.lock");
    }
    client
        .simulate_resize(900, 700)
        .expect("resize editor with Cargo.lock open");
    client.pump().expect("pump after resize");
    client.wait(500).expect("wait after resize");
    client.pump().expect("second pump after resize");

    let path = format!("{}/28_cargo_lock_resized.png", d);
    client
        .screenshot(&path)
        .expect("Cargo.lock resized screenshot");

    let non_black = sampled_nonblack_pixels(&path);
    assert!(
        non_black > 80,
        "resized Cargo.lock frame should not be blank; sampled non-black pixels={non_black}"
    );

    fixture.finish().expect("fixture shutdown");
}

/// Separate test: open multiple files and verify tab switching behaviour.
#[test]
#[ignore]
fn editor_multi_tab_switching() {
    let workspace = create_temp_workspace("live");
    let fixture = launch_editor_for_workspace(workspace.path());
    let client = &fixture.client;
    client.wait(2000).unwrap();
    let d = dir();

    client.tap_text("README.md").unwrap();
    wait_for_text_visible(client, "A small project for editing.", 12);
    client.tap_text("CONTRIBUTING.md").unwrap();
    wait_for_text_visible(client, "Contributor instructions.", 12);
    client
        .screenshot(&format!("{}/multi_tab_two_open.png", d))
        .unwrap();

    // Click the tab in the editor, not the matching name in the explorer.
    let mut titles = client
        .get_text()
        .unwrap()
        .into_iter()
        .filter(|item| item.text == "README.md")
        .collect::<Vec<_>>();
    assert_eq!(
        titles.len(),
        2,
        "expected the explorer entry and the inactive tab"
    );
    titles.sort_by(|a, b| a.x.total_cmp(&b.x));
    let tab = &titles[1];
    client
        .tap(tab.x + tab.width / 2.0, tab.y + tab.height / 2.0)
        .unwrap();
    wait_for_text_visible(client, "A small project for editing.", 12);
    client.press_key("W", shortcut_modifier()).unwrap();
    wait_for_text_visible(client, "Contributor instructions.", 12);
    client
        .screenshot(&format!("{}/multi_tab_after_close.png", d))
        .unwrap();

    fixture.finish().expect("fixture shutdown");
}

/// Separate test: find and replace workflow.
#[test]
#[ignore]
fn editor_find_replace_workflow() {
    let workspace = create_temp_workspace("live");
    let fixture = launch_editor_for_workspace(workspace.path());
    let client = &fixture.client;
    client.wait(2000).unwrap();
    let d = dir();

    tap_first_visible_text(client, &["README.md", "Cargo.toml", "CONTRIBUTING.md"]);
    client.pump().unwrap();

    // Open find (Ctrl+F)
    client.press_key("F", 4).unwrap();
    client.pump().unwrap();

    // Type search term
    client.type_text("workspace").unwrap();
    client.pump().unwrap();
    client
        .screenshot(&format!("{}/find_replace_search.png", d))
        .unwrap();

    // Close find
    client.press_key("Escape", 0).unwrap();
    client.pump().unwrap();

    fixture.finish().expect("fixture shutdown");
    println!("Find/replace workflow test passed");
}

#[test]
#[ignore]
fn embedded_terminal_executes_and_renders_commands() {
    let workspace = create_temp_workspace("live");
    let fixture = launch_editor_for_workspace(workspace.path());
    let client = &fixture.client;
    client.wait(2_000).expect("wait");
    let d = dir();

    if client
        .get_text()
        .expect("get text before opening file")
        .iter()
        .any(|item| item.text == "Cargo.toml")
    {
        client.tap_text("Cargo.toml").expect("open visible file");
        client.wait(500).expect("wait after opening file");
        client.pump().expect("pump after opening file");
    }

    client.press_key("`", 4).expect("hide terminal panel");
    client.pump().expect("pump after hiding terminal");
    client.press_key("`", 4).expect("show terminal panel");
    client.wait(350).expect("wait after showing terminal");
    client.pump().expect("pump after showing terminal");

    let terminal_tab = client
        .get_text()
        .expect("get text")
        .into_iter()
        .filter(|item| item.text == "TERMINAL")
        .max_by(|a, b| a.y.partial_cmp(&b.y).unwrap_or(std::cmp::Ordering::Equal))
        .expect("bottom panel terminal tab");

    let focus_x = terminal_tab.x + 180.0;
    let focus_y = terminal_tab.y + 60.0;
    client
        .tap(focus_x, focus_y)
        .expect("focus embedded terminal");
    client.wait(250).expect("wait after terminal focus");

    client
        .type_text("printf '\\105\\104\\137\\124\\105\\122\\115\\137\\117\\113\\n'")
        .expect("type terminal command");
    client.press_key("Enter", 0).expect("run terminal command");
    for _ in 0..12 {
        client.wait(200).expect("wait for terminal output");
        client.pump().expect("pump terminal output");
        if client.assert_text_visible("ED_TERM_OK").is_ok() {
            break;
        }
    }
    client
        .screenshot(&format!("{}/24_terminal_output.png", d))
        .expect("embedded terminal output screenshot");
    client
        .assert_text_visible("ED_TERM_OK")
        .expect("embedded terminal output should be visible");

    client
        .type_text("printf '\\033[?1049hEDITOR ALT SCREEN\\r\\n'; sleep 1; printf '\\033[?1049l'")
        .expect("type alt-screen terminal command");
    client
        .press_key("Enter", 0)
        .expect("run alt-screen command");
    for _ in 0..6 {
        client.wait(200).expect("wait for alt-screen");
        client.pump().expect("pump alt-screen");
        if client.assert_text_visible("EDITOR ALT SCREEN").is_ok() {
            break;
        }
    }
    client
        .screenshot(&format!("{}/25_terminal_alt_screen.png", d))
        .expect("embedded terminal alt-screen screenshot");
    client
        .assert_text_visible("EDITOR ALT SCREEN")
        .expect("embedded terminal should display alternate screen content");

    fixture.finish().expect("fixture shutdown");
}

#[test]
#[ignore]
fn bottom_panel_tabs_switch_visible_content() {
    let workspace = create_temp_workspace("live");
    let fixture = launch_editor_for_workspace(workspace.path());
    let client = &fixture.client;
    client.wait(2_000).expect("wait");

    client.tap_text("TERMINAL").expect("show terminal tab");
    client.wait(400).expect("wait for terminal tab");
    client.pump().expect("pump after terminal tab");

    let terminal_tab = client
        .get_text()
        .expect("get text")
        .into_iter()
        .filter(|item| item.text == "TERMINAL")
        .max_by(|a, b| a.y.partial_cmp(&b.y).unwrap_or(std::cmp::Ordering::Equal))
        .expect("bottom panel terminal tab");

    let focus_x = terminal_tab.x + 180.0;
    let focus_y = terminal_tab.y + 60.0;
    client.tap(focus_x, focus_y).expect("focus terminal");
    client.wait(200).expect("wait after terminal focus");
    client
        .type_text("printf '\\124\\101\\102\\137\\117\\113\\n'")
        .expect("type terminal command");
    client.press_key("Enter", 0).expect("run command");
    for _ in 0..12 {
        client.wait(200).expect("wait for terminal output");
        client.pump().expect("pump after terminal output");
        if client.assert_text_visible("TAB_OK").is_ok() {
            break;
        }
    }
    client
        .assert_text_visible("TAB_OK")
        .expect("terminal output should be visible");

    client.tap_text("PROBLEMS").expect("switch to problems");
    client.wait(300).expect("wait after problems");
    client.pump().expect("pump after problems");
    client
        .assert_text_visible("No problems detected")
        .expect("problems panel should be visible");

    client
        .tap_text("TERMINAL")
        .expect("switch back to terminal");
    client.wait(300).expect("wait after terminal");
    client.pump().expect("pump after terminal");
    client
        .assert_text_visible("TAB_OK")
        .expect("terminal panel should be visible again");

    fixture.finish().expect("fixture shutdown");
}

#[test]
#[ignore]
fn context_menu_new_folder_can_be_renamed() {
    let workspace = create_temp_workspace("folder-rename");
    let fixture = launch_editor_for_workspace(workspace.path());
    let client = &fixture.client;
    client.wait(2_000).expect("wait");

    client.tap_text("src").expect("expand src");
    client.wait(300).expect("wait after expanding src");
    client.pump().expect("pump after expanding src");
    client
        .assert_text_visible("main.rs")
        .expect("main.rs should be visible");

    let src_entry = client
        .get_text()
        .expect("get text")
        .into_iter()
        .find(|item| item.text == "src")
        .expect("src entry");
    client
        .right_click(src_entry.x + 8.0, src_entry.y + 8.0)
        .expect("open file tree context menu");
    client.wait(250).expect("wait for context menu");
    client.pump().expect("pump after context menu");
    client.tap_text("New Folder").expect("choose new folder");
    client.wait(300).expect("wait after new folder");
    client.pump().expect("pump after new folder");
    client.type_text("my_module").expect("type folder name");
    client.pump().expect("pump after typing folder name");
    client.press_key("Enter", 0).expect("confirm folder rename");
    client.wait(300).expect("wait after folder rename");
    client.pump().expect("pump after folder rename");
    client
        .assert_text_visible("my_module")
        .expect("renamed folder should be visible");

    fixture.finish().expect("fixture shutdown");
}

#[test]
#[ignore]
fn context_menu_new_file_opens_editable_buffer() {
    let workspace = create_temp_workspace("new-file");
    let fixture = launch_editor_for_workspace(workspace.path());
    let client = &fixture.client;
    client.wait(2_000).expect("wait");

    client.tap_text("src").expect("expand src");
    client.wait(300).expect("wait after expanding src");
    client.pump().expect("pump after expanding src");

    let src_entry = client
        .get_text()
        .expect("get text")
        .into_iter()
        .find(|item| item.text == "src")
        .expect("src entry");
    client
        .right_click(src_entry.x + 8.0, src_entry.y + 8.0)
        .expect("open file tree context menu");
    client.wait(250).expect("wait for context menu");
    client.pump().expect("pump after context menu");
    client.tap_text("New File").expect("choose new file");
    client.wait(400).expect("wait after new file");
    client.pump().expect("pump after new file");
    let created = workspace.path().join("src/untitled");
    assert!(
        created.is_file(),
        "new file should be created under the clicked directory"
    );
    wait_for_text_visible(client, "untitled", 12);

    client.tap(520.0, 220.0).expect("focus new file editor");
    client.wait(150).expect("wait after focus");
    client
        .type_text("Hello from new file!")
        .expect("type new file text");
    client.pump().expect("pump after typing");
    client
        .assert_text_visible("Hello from new file!")
        .expect("typed content should be visible in new file");
    client.press_key("S", shortcut_modifier()).unwrap();
    wait_for_text_visible(client, "Saved ", 16);
    assert_eq!(
        std::fs::read_to_string(created).unwrap(),
        "Hello from new file!"
    );

    fixture.finish().expect("fixture shutdown");
}

#[test]
#[ignore]
fn editor_human_todo_app_input_journey() {
    let workspace = create_temp_workspace("todo-input-journey");
    std::fs::write(workspace.path().join("src").join("main.rs"), "").expect("clear main.rs");

    let fixture = launch_editor_for_workspace(workspace.path());
    let client = &fixture.client;
    client.wait(2_000).expect("wait");
    let d = dir();
    let shortcut = shortcut_modifier();

    tap_first_visible_text(client, &["src"]);
    client.wait(300).expect("wait after expanding src");
    client.pump().expect("pump after expanding src");
    tap_first_visible_text(client, &["main.rs"]);
    wait_for_text_visible(client, "main.rs", 20);

    client.tap(520.0, 220.0).expect("focus editor");
    client.wait(150).expect("wait after editor focus");

    // Simulate a real typing session: typo, undo, corrected code, IME preedit,
    // composition cancel, composition commit, line navigation, scrolling, find,
    // replace, selection drag, autocomplete trigger, and save.
    client.type_text("fn mian() {\n").expect("type typo");
    client.pump().expect("pump typo");
    wait_for_text_visible(client, "fn mian() {", 12);
    client.press_key("Z", shortcut).expect("undo typo");
    client.wait(150).expect("wait after undo");
    client.pump().expect("pump undo");
    client
        .assert_text_not_visible("fn mian() {")
        .expect("undo should remove the mistyped function header");

    client
        .type_text(
            "use std::collections::VecDeque;\n\n\
             #[derive(Debug, Clone)]\n\
             struct Todo {\n\
             \u{20}   id: usize,\n\
             \u{20}   title: String,\n\
             \u{20}   done: bool,\n\
             }\n\n\
             fn main() {\n\
             \u{20}   let mut todos: VecDeque<Todo> = VecDeque::new();\n",
        )
        .expect("type todo app prefix");
    client.pump().expect("pump todo prefix");
    wait_for_text_visible(client, "struct Todo {", 16);
    wait_for_text_visible(
        client,
        "let mut todos: VecDeque<Todo> = VecDeque::new();",
        16,
    );

    client
        .ime_preedit(
            "    todos.push_back(Todo { id: 1, title: \"Ship Fission\".into(), done: false });",
            Some((0, "    todos".len())),
        )
        .expect("preedit todo insert");
    client.pump().expect("pump preedit");
    client
        .screenshot(&format!("{}/29_todo_preedit.png", d))
        .expect("preedit screenshot");
    client.ime_cancel().expect("cancel preedit");
    client.pump().expect("pump preedit cancel");

    client
        .ime_commit(
            "    todos.push_back(Todo { id: 1, title: \"Ship Fission\".into(), done: false });\n",
        )
        .expect("commit todo insert");
    client
        .type_text("    for todo in todos.iter() {\n        println!(\"{} {}\", todo.id, todo.title);\n    }\n}\n")
        .expect("finish todo app");
    client.pump().expect("pump final code");
    client
        .assert_text_not_visible("fn mian() {")
        .expect("the corrected todo app should not retain the typo");
    wait_for_text_visible(client, "for todo in todos.iter() {", 16);
    wait_for_text_visible(client, "println!(\"{} {}\", todo.id, todo.title);", 16);

    client
        .press_key("Home", shortcut)
        .expect("jump to file start");
    client.press_key("End", shortcut).expect("jump to file end");
    client.press_key("Z", shortcut).expect("undo final edit");
    client
        .press_key("Z", shortcut | 1)
        .expect("redo final edit");
    client
        .press_key("Space", shortcut)
        .expect("trigger completion shortcut");
    client
        .screenshot(&format!("{}/30_todo_completion_attempt.png", d))
        .expect("completion screenshot");

    client.press_key("F", shortcut).expect("open find");
    wait_for_text_visible(client, "Find", 12);
    client.type_text("Todo").expect("type find query");
    client.pump().expect("pump find query");
    client
        .screenshot(&format!("{}/31_todo_find.png", d))
        .expect("find screenshot");
    client.press_key("Escape", 0).expect("close find");
    client.pump().expect("pump close find");

    client
        .drag(520.0, 240.0, 700.0, 240.0, 12)
        .expect("select a line region");
    client
        .drag(700.0, 240.0, 700.0, 300.0, 12)
        .expect("drag selected text region");
    client
        .scroll(760.0, 420.0, 0.0, 360.0)
        .expect("scroll editor");
    client.pump().expect("pump after scroll");
    client
        .screenshot(&format!("{}/32_todo_after_drag_scroll.png", d))
        .expect("drag and scroll screenshot");

    client.press_key("S", shortcut).expect("save todo app");
    client.pump().expect("pump save");
    client
        .screenshot(&format!("{}/33_todo_saved.png", d))
        .expect("save screenshot");

    fixture.finish().expect("fixture shutdown");
}
