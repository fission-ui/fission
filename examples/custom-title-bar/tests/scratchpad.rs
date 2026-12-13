use custom_title_bar::{environment, initial_note, App};
use fission_test::{TestDriver, TestHarness};

#[test]
fn the_word_count_tracks_the_body_not_the_heading() {
    let mut note = initial_note(&environment());
    note.note = "  Winter\n light\t and rain.  ".into();
    assert_eq!(note.word_count(), 4);
    note.note.clear();
    assert_eq!(note.word_count(), 0);
}

#[test]
fn only_a_native_window_exposes_chrome_and_drag_controls() -> anyhow::Result<()> {
    for embedded in [false, true] {
        let env = environment();
        let mut note = initial_note(&env);
        note.embedded = embedded;
        let mut harness = TestHarness::new(note).with_root_widget(App);
        harness.env = env;
        let mut app = TestDriver::new(harness);
        app.set_viewport(390.0, 700.0);
        app.pump()?;
        for key in [
            "window.drag",
            "window.minimize",
            "window.maximize",
            "window.close",
        ] {
            assert_eq!(
                app.find_semantics_identifier(key).is_some(),
                !embedded,
                "{key}"
            );
        }
        let field = app.find_semantics_identifier("window.note").unwrap().bounds;
        assert!(field.height() > 0.0 && field.right() <= 390.5, "{field:?}");
        app.tap_point(field.x() + 6.0, field.y() + 8.0)?;
        app.type_text("New ")?;
        assert!(app.find_text("9 words").is_some());
    }
    Ok(())
}
