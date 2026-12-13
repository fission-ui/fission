//! Exercise the real component tree without a server or a developer's working files.
//! The separate LiveTest suite covers native shell and PTY behaviour.
use fission::prelude::Role;
use fission_editor::{run_fs_job, run_tree_scan, EditorApp, EditorState, TreeScanRequest};
use fission_test::{TestDriver, TestHarness};
use std::path::Path;

type Editor = TestDriver<EditorState>;

fn workspace() -> EditorState {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/editor");
    let tree = run_tree_scan(TreeScanRequest {
        root_path: root.clone(),
        generation: 0,
    })
    .unwrap();
    EditorState {
        root_path: root,
        cached_tree_entries: tree.entries,
        ..Default::default()
    }
}

fn open_note() -> EditorState {
    let mut state = workspace();
    let path = state.root_path.join("src/note.rs");
    state.open_file(path.to_string_lossy().to_string());
    let request = state.pending_fs.first().expect("queued open").clone();
    state.apply_fs_outcome(run_fs_job(request).expect("read test document"));
    state
}

fn render(state: EditorState) -> anyhow::Result<Editor> {
    let mut app = TestDriver::new(TestHarness::new(state).with_root_widget(EditorApp));
    app.set_viewport(1280.0, 800.0);
    app.pump()?;
    Ok(app)
}

fn click_button(app: &mut Editor, name: &str) -> anyhow::Result<()> {
    let controls = app.find_role(Role::Button);
    let bounds = controls
        .iter()
        .find(|c| c.label.as_deref() == Some(name))
        .unwrap_or_else(|| panic!("no button labelled {name}"))
        .bounds;
    assert!(bounds.width() > 0.0 && bounds.height() > 0.0);
    app.tap_point(
        bounds.x() + bounds.width() * 0.5,
        bounds.y() + bounds.height() * 0.5,
    )
}

#[test]
fn explorer_expansion_exposes_the_child_and_sidebar_buttons_switch_panels() -> anyhow::Result<()> {
    let mut app = render(workspace())?;
    app.assert_text_visible("EXPLORER");
    app.assert_text_not_visible("note.rs");
    app.tap_text("src")?;
    app.assert_text_visible("note.rs");
    click_button(&mut app, "Explorer")?;
    app.assert_text_not_visible("EXPLORER");
    click_button(&mut app, "Search")?;
    app.assert_text_visible("SEARCH");
    click_button(&mut app, "Source Control")?;
    app.assert_text_visible("SOURCE CONTROL");
    click_button(&mut app, "Explorer")?;
    app.assert_text_visible("note.rs");
    Ok(())
}

#[test]
fn typing_in_the_open_tab_changes_document_and_marks_it_dirty() -> anyhow::Result<()> {
    let mut app = render(open_note())?;
    for text in ["note.rs", "Rust", "UTF-8"] {
        app.assert_text_visible(text);
    }
    app.tap_text("rainfall")?;
    app.type_text("UNIQUE_MARKER")?;
    app.pump()?;
    let state = app.harness.runtime.get_app_state::<EditorState>().unwrap();
    let (tab, buffer) = state.active_buffer().expect("note remained open");
    assert!(tab.is_dirty);
    assert!(buffer.content().contains("UNIQUE_MARKER"));
    app.assert_text_visible("UNIQUE_MARKER");
    Ok(())
}

#[test]
fn switching_panel_tabs_replaces_the_terminal_message_with_diagnostics() -> anyhow::Result<()> {
    let mut app = render(workspace())?;
    app.assert_text_visible("TERMINAL");
    app.tap_text("PROBLEMS")?;
    app.assert_text_visible("No problems detected");
    app.tap_text("TERMINAL")?;
    app.assert_text_not_visible("No problems detected");
    Ok(())
}

#[test]
fn file_menu_and_palette_offer_the_document_commands() -> anyhow::Result<()> {
    let mut app = render(workspace())?;
    app.tap_text("File")?;
    app.assert_text_visible("New File");
    let mut palette = workspace();
    palette.show_command_palette = true;
    palette.command_query = "Save All".into();
    let palette = render(palette)?;
    palette.assert_text_visible("Save All");
    palette.assert_text_not_visible("New Folder");
    Ok(())
}

#[test]
fn find_bar_reports_results_and_stays_within_the_editor_on_resize() -> anyhow::Result<()> {
    let mut state = open_note();
    state.show_find_replace = true;
    state.find_query = "rainfall".into();
    state.find_next();
    let mut app = render(state)?;
    for width in [1280.0, 960.0, 1280.0] {
        app.set_viewport(width, 800.);
        app.pump()?;
        let results = app.find_text("1 of 1").expect("match count").bounds;
        assert!(
            results.x() >= 0.0 && results.right() <= width,
            "{results:?}"
        );
        app.assert_text_visible("Replace All");
    }
    Ok(())
}

#[test]
fn closing_the_named_tab_removes_its_content_and_control() -> anyhow::Result<()> {
    let mut app = render(open_note())?;
    app.assert_text_visible("rainfall");
    click_button(&mut app, "Close note.rs")?;
    app.assert_text_not_visible("rainfall");
    assert!(app
        .harness
        .runtime
        .get_app_state::<EditorState>()
        .unwrap()
        .open_tabs
        .is_empty());
    assert!(!app
        .find_role(Role::Button)
        .iter()
        .any(|b| b.label.as_deref() == Some("Close note.rs")));
    Ok(())
}
