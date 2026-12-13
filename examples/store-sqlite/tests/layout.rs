use fission_test::{TestDriver, TestHarness};
use store_sqlite::{environment, AppState, Projects};

#[test]
fn the_form_reflows_while_waiting_for_the_first_query() -> anyhow::Result<()> {
    let mut harness = TestHarness::new(AppState::default()).with_root_widget(Projects);
    harness.env = environment();
    let mut app = TestDriver::new(harness);
    for width in [1100., 390., 320., 760.] {
        app.set_viewport(width, 720.);
        app.pump()?;
        app.assert_text_visible("Loading projects");
        app.assert_text_not_visible("Saved locally");
        let field = app
            .find_semantics_identifier("projects.name")
            .unwrap()
            .bounds;
        let button = app
            .find_semantics_identifier("projects.create")
            .unwrap()
            .bounds;
        assert!(
            field.x() >= 0. && button.right() <= width && field.right() <= width,
            "{width}: {field:?} {button:?}"
        );
        if width < 520. {
            assert!(
                field.bottom() <= button.y() && (button.width() - field.width()).abs() < 2.0,
                "{width}: {field:?} {button:?}"
            );
        } else {
            assert!(
                field.right() <= button.x() && button.y() < field.bottom(),
                "{width}: {field:?} {button:?}"
            );
        }
    }
    Ok(())
}
