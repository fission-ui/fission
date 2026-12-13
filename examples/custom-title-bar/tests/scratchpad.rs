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

#[test]
fn reverting_heading_and_body_no_longer_needs_confirmation() {
    let mut state = initial_note(&environment());
    let original = state.note.clone();
    assert!(!state.edited());
    state.heading.push('!');
    assert!(state.edited());
    state.note.clear();
    state.heading.pop();
    assert!(state.edited());
    state.note = original;
    assert!(!state.edited());
}

#[test]
fn cancelling_close_keeps_the_edit_at_phone_and_desktop_widths() -> anyhow::Result<()> {
    for width in [320.0, 1000.0] {
        let env = environment();
        let mut note = initial_note(&env);
        note.note = "Do not forget the plans".into();
        let mut harness = TestHarness::new(note).with_root_widget(App);
        harness.env = env;
        let mut app = TestDriver::new(harness);
        app.set_viewport(width, 620.0);
        app.pump()?;
        let footer = app.find_text("5 words").unwrap().bounds;
        assert!(footer.y() > 550.0, "footer not at the bottom: {footer:?}");
        for key in ["window.close", "window.keep_editing"] {
            let b = app.find_semantics_identifier(key).expect(key).bounds;
            assert!(b.width() > 0.0 && b.right() <= width + 0.5, "{b:?}");
            app.tap_point(b.x() + b.width() / 2.0, b.y() + b.height() / 2.0)?;
            app.pump()?;
            let current = app.find_text("5 words").unwrap().bounds;
            assert!(
                (current.y() - footer.y()).abs() < 1.0,
                "footer moved from {footer:?} to {current:?}"
            );
            if key == "window.close" {
                for id in ["window.keep_editing", "window.discard"] {
                    let target = app.find_semantics_identifier(id).expect(id).bounds;
                    assert!(
                        target.height() >= 44.0 && target.right() <= width + 0.5,
                        "{id}: {target:?}"
                    );
                }
            }
        }
        assert!(app.find_semantics_identifier("window.discard").is_none());
        assert!(app.find_text("5 words").is_some());
    }
    Ok(())
}
