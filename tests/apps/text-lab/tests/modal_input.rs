//! Exercise the real pointer path, not just ApplyModal's state transition.
use fission_test::{TestDriver, TestHarness};
use text_lab::{TextLabApp, TextLabState};

fn tap(app: &mut TestDriver<TextLabState>, id: &str) -> anyhow::Result<()> {
    let button = app
        .find_semantics_identifier(id)
        .unwrap_or_else(|| panic!("missing {id}"));
    let b = button.bounds;
    app.tap_point(b.x() + b.width() / 2., b.y() + b.height() / 2.)
}

#[test]
fn picking_a_recipient_releases_the_suggestion_overlay_for_the_next_field() -> anyhow::Result<()> {
    let mut app =
        TestDriver::new(TestHarness::new(TextLabState::default()).with_root_widget(TextLabApp));
    app.set_viewport(1120., 860.);
    app.pump()?;
    tap(&mut app, "text-lab.open-modal")?;
    tap(&mut app, "text-lab.modal.to")?;
    app.type_text("ali")?;
    app.tap_text("alice@example.com")?;
    tap(&mut app, "text-lab.modal.subject")?;
    app.type_text("Réunion à 東京")?;
    app.set_viewport(820., 800.);
    app.pump()?;
    tap(&mut app, "text-lab.modal.body")?;
    app.type_text("10:30")?;
    tap(&mut app, "text-lab.modal.apply")?;

    let state = app
        .harness
        .runtime
        .get_global_state::<TextLabState>()
        .unwrap();
    assert_eq!(state.modal_to, "alice@example.com");
    assert_eq!(state.modal_subject, "Réunion à 東京");
    assert_eq!(state.modal_body, "10:30");
    assert!(!state.show_modal);
    assert!(app.find_semantics_identifier("text-lab.modal").is_none());
    assert!(app
        .find_all_text("alice@example.com")
        .iter()
        .all(|entry| entry.text != "alice@example.com"));
    Ok(())
}
