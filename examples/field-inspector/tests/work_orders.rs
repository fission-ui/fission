use field_inspector::{environment, FieldInspectorApp, FieldInspectorState};
use fission_test::{TestDriver, TestHarness};

#[test]
fn phone_opens_one_section_at_a_time_and_keeps_the_order_after_resize() -> anyhow::Result<()> {
    let mut harness =
        TestHarness::new(FieldInspectorState::default()).with_root_widget(FieldInspectorApp);
    harness.env = environment();
    let mut app = TestDriver::new(harness);
    app.set_viewport(390.0, 844.0);
    app.pump()?;
    app.assert_text_visible("CMP-7A-2219");
    app.assert_text_not_visible("WO-1052");
    app.tap_text("Verify asset")?;
    app.assert_text_not_visible("Scan barcode");
    app.tap_text("Sensors")?;
    app.assert_text_visible("Scan nearby devices");
    app.tap_text("Verify asset")?;
    app.assert_text_not_visible("Scan nearby devices");
    app.tap_text("Work orders")?;
    app.assert_text_not_visible("Scan barcode");
    app.tap_text("WO-1052")?;
    app.assert_text_visible("GEN-MC-041");
    app.assert_text_not_visible("WO-1048");
    app.set_viewport(1120.0, 800.0);
    app.pump()?;
    app.assert_text_visible("WO-1048");
    app.assert_text_visible("GEN-MC-041");
    app.set_viewport(390.0, 844.0);
    app.pump()?;
    app.assert_text_visible("GEN-MC-041");
    app.assert_text_not_visible("WO-1048");
    Ok(())
}

#[test]
fn verification_controls_center_the_icon_and_label_on_phone_and_desktop() -> anyhow::Result<()> {
    let mut harness =
        TestHarness::new(FieldInspectorState::default()).with_root_widget(FieldInspectorApp);
    harness.env = environment();
    let mut app = TestDriver::new(harness);
    for width in [390.0, 1120.0, 320.0] {
        app.set_viewport(width, 844.0);
        app.pump()?;
        for (id, label) in [("barcode", "Scan barcode"), ("nfc", "Read NFC")] {
            let button = app
                .find_semantics_identifier(&format!("field-inspector.verify.{id}"))
                .expect("verification action")
                .bounds;
            let name = app.find_text(label).expect("visible label").bounds;
            let dx = name.x() + name.width() * 0.5 - (button.x() + button.width() * 0.5);
            let dy = name.y() + name.height() * 0.5 - (button.y() + button.height() * 0.5);
            // The leading icon and its gap shift the text half their combined width.
            assert!(
                button.height() >= 44.0
                    && button.x() >= 0.0
                    && button.x() + button.width() <= width
            );
            assert!(
                (0.0..=20.0).contains(&dx) && dy.abs() <= 2.0,
                "{width}: {label} {name:?} not centered in {button:?}, offset=({dx}, {dy})"
            );
        }
    }
    Ok(())
}

#[test]
fn the_priority_label_uses_the_same_language_in_the_list_and_the_detail() -> anyhow::Result<()> {
    let mut harness =
        TestHarness::new(FieldInspectorState::default()).with_root_widget(FieldInspectorApp);
    harness.env = environment();
    harness.env.locale = fission::i18n::Locale::from("es-ES");
    let mut app = TestDriver::new(harness);
    app.set_viewport(390.0, 844.0);
    app.pump()?;
    app.assert_text_visible("Alta");
    app.tap_text("Órdenes de trabajo")?;
    app.assert_text_visible("Crítica");
    app.assert_text_visible("Media");
    app.tap_text("WO-1052")?;
    app.assert_text_visible("Crítica");
    Ok(())
}

#[test]
fn sensors_present_the_next_action_in_spanish() -> anyhow::Result<()> {
    let mut harness =
        TestHarness::new(FieldInspectorState::default()).with_root_widget(FieldInspectorApp);
    harness.env = environment();
    harness.env.locale = fission::i18n::Locale::from("es-ES");
    let mut app = TestDriver::new(harness);
    app.set_viewport(390.0, 844.0);
    app.pump()?;
    app.tap_text("Sensores")?;
    app.assert_text_visible("Buscar dispositivos");
    app.assert_text_visible("Comprobar Wi-Fi");
    app.assert_text_not_visible("Obtener lectura");
    app.assert_text_not_visible("Scan nearby devices");
    Ok(())
}
