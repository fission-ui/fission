use fission_test::{TestDriver, TestHarness};
use todo_design_system::{configure_env, translation_bundles, TodoApp, TodoState};

#[test]
fn a_new_task_survives_theme_and_viewport_changes() -> anyhow::Result<()> {
    let initial = TodoState::default();
    let mut harness = TestHarness::new(initial.clone()).with_root_widget(TodoApp);
    for bundle in translation_bundles() {
        harness.env.i18n.add_bundle(bundle);
    }
    configure_env(&initial, &mut harness.env);
    let mut app = TestDriver::new(harness);
    app.set_viewport(390., 844.);
    app.pump()?;
    let tap = |app: &mut TestDriver<TodoState>, selector: &str| {
        let b = app.find_semantics_identifier(selector).unwrap().bounds;
        app.tap_point(b.x() + b.width() / 2.0, b.y() + b.height() / 2.0)
    };
    tap(&mut app, "todo.composer.input")?;
    app.type_text("Choose the cover")?;
    tap(&mut app, "todo.theme")?;
    let theme = app.harness.env.theme.design_system.mode;
    let state = app.harness.runtime.get_global_state::<TodoState>().unwrap();
    configure_env(state, &mut app.harness.env);
    assert_ne!(app.harness.env.theme.design_system.mode, theme);
    app.set_viewport(980., 800.);
    app.pump()?;
    tap(&mut app, "todo.composer.add")?;
    app.assert_text_visible("Choose the cover");
    app.assert_text_visible("1 of 5 complete");
    tap(&mut app, "todo.clear_completed")?;
    app.assert_text_visible("Choose the cover");
    app.assert_text_visible("0 of 4 complete");
    Ok(())
}

#[test]
fn narrow_composer_and_long_task_labels_fit_without_losing_the_hit_target() -> anyhow::Result<()> {
    let initial = TodoState::default();
    let mut harness = TestHarness::new(initial.clone()).with_root_widget(TodoApp);
    for bundle in translation_bundles() {
        harness.env.i18n.add_bundle(bundle);
    }
    configure_env(&initial, &mut harness.env);
    let mut app = TestDriver::new(harness);
    app.set_viewport(320., 844.);
    app.pump()?;
    let field = app
        .find_semantics_identifier("todo.composer.input")
        .unwrap()
        .bounds;
    app.tap_point(field.x() + 8.0, field.y() + field.height() / 2.0)?;
    app.type_text("Confirm the train booking with the workshop organisers before Friday")?;
    let add = app
        .find_semantics_identifier("todo.composer.add")
        .unwrap()
        .bounds;
    assert!(
        add.y() >= field.y() + field.height(),
        "{add:?} above {field:?}"
    );
    assert!(
        add.width() >= 280.0 && add.x() + add.width() <= 320.0,
        "{add:?}"
    );
    app.tap_point(add.x() + add.width() - 12.0, add.y() + add.height() / 2.0)?;
    app.pump()?;
    let task = app.find_semantics_identifier("todo.item.5").unwrap().bounds;
    assert!(
        task.x() >= 0.0 && task.x() + task.width() <= 320.0,
        "{task:?}"
    );
    assert!(task.height() >= 38.0, "title did not wrap: {task:?}");
    app.tap_point(task.x() + 46., task.y() + task.height() - 8.)?;
    app.pump()?;
    app.assert_text_visible("2 of 5 complete");
    Ok(())
}
