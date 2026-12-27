#![cfg(feature = "demo-hosts")]
#[path = "../../../tests/support/desktop.rs"]
mod desktop;
use fission_test_driver::{SelectorQuery, TestPointerKind};
use std::process::Command;

fn screenshot_dir() -> String {
    let dir = std::env::var("FISSION_SCREENSHOT_DIR").unwrap_or_else(|_| {
        format!(
            "{}/../../.artifacts/screenshots/examples/field-inspector/live_e2e",
            env!("CARGO_MANIFEST_DIR")
        )
    });
    std::fs::create_dir_all(&dir).expect("create screenshot dir");
    dir
}

#[test]
#[ignore = "requires a desktop display"]
fn compact_inspection_scrolls_with_wheel_then_touch() -> anyhow::Result<()> {
    let mut command = Command::new(env!("CARGO_BIN_EXE_field-inspector"));
    command
        .env("FISSION_FIELD_INSPECTOR_DEMO_HOSTS", "1")
        .env("FISSION_ENABLE_TEXTURE_COMPOSITOR", "1");
    let fixture = desktop::DesktopFixture::launch(&mut command)?;
    let client = &fixture.client;
    client.simulate_resize(390, 640)?;
    client.pump()?;
    let evidence = SelectorQuery::semantic_identifier("field-inspector.panel.evidence");
    let start = client.resolve_selector(evidence.clone())?;
    let check_offset = |expected: f32| -> anyhow::Result<()> {
        let panel = client.resolve_selector(evidence.clone())?;
        assert_eq!(panel.logical_bounds, start.logical_bounds);
        let y = panel
            .visible_bounds
            .expect("evidence should remain visible")
            .y;
        let actual = start.logical_bounds.y - y;
        assert!(
            (actual - expected).abs() < 1.0,
            "expected {expected}, got {actual}"
        );
        Ok(())
    };
    client.scroll(12.0, 340.0, 0.0, 80.0)?;
    client.pump()?;
    check_offset(80.0)?;

    // Drag in the pane's margin so a button does not claim the contact.
    let finger = TestPointerKind::Touch;
    client.pointer_down(1, finger, 12.0, 510.0, 0)?;
    client.pointer_move(1, finger, 12.0, 450.0, 0)?;
    client.pointer_move(1, finger, 12.0, 390.0, 0)?;
    client.pump()?;
    check_offset(200.0)?;
    client.pointer_up(1, finger, 12.0, 390.0, 0)?;
    fixture.finish()
}

#[test]
#[ignore]
fn field_inspector_runs_capability_workflow_smoke() {
    let mut command = Command::new(env!("CARGO_BIN_EXE_field-inspector"));
    command.env("FISSION_FIELD_INSPECTOR_DEMO_HOSTS", "1");
    let fixture = desktop::DesktopFixture::launch(&mut command).unwrap();
    let client = &fixture.client;
    client
        .simulate_resize(1360, 900)
        .expect("resize field-inspector");
    client
        .wait_for_text("Scan barcode", 5_000)
        .expect("verification is the first task");
    client
        .tap_semantic_identifier("field-inspector.verify.barcode")
        .expect("scan equipment");
    client
        .wait_for_text("1 of 5 complete", 5_000)
        .expect("matched identity");
    let tap = |id: &str| {
        let query = SelectorQuery::semantic_identifier(id);
        client.wait_for_selector(query.clone(), 5_000).unwrap();
        client.scroll_into_view(query).unwrap();
        client.tap_semantic_identifier(id).unwrap();
    };
    tap("field-inspector.panel.sensors");
    tap("field-inspector.sensors.scan");
    tap("field-inspector.sensors.connect.cold-room-7a");
    tap("field-inspector.sensors.read");
    client
        .wait_for_text("3.8 °C", 5_000)
        .expect("a temperature from the selected bridge");
    client
        .wait_for_text("2 of 5 complete", 5_000)
        .expect("identity and sensor confirmed");
    client
        .scroll_into_view(SelectorQuery::semantic_identifier(
            "field-inspector.panel.overview",
        ))
        .unwrap();
    client
        .tap_semantic_identifier("field-inspector.panel.overview")
        .unwrap();
    client
        .scroll_into_view(SelectorQuery::semantic_identifier(
            "field-inspector.action.start",
        ))
        .unwrap();
    client
        .tap_text("Start inspection")
        .expect("start inspection");
    client.wait(1_000).expect("wait for capability effects");
    client.pump().expect("pump after capability effects");
    client
        .scroll_into_view(SelectorQuery::semantic_identifier(
            "field-inspector.capability-readiness",
        ))
        .expect("scroll capability readiness into view");
    client
        .assert_text_visible("Capability readiness")
        .expect("readiness panel should stay visible");
    client
        .scroll_into_view(SelectorQuery::semantic_identifier(
            "field-inspector.capability.geolocation",
        ))
        .expect("scroll geolocation result into view");
    client
        .wait_for_text("51.50740", 5_000)
        .expect("geolocation capability result should be rendered");
    client
        .scroll_into_view(SelectorQuery::semantic_identifier(
            "field-inspector.capability.bluetooth",
        ))
        .expect("scroll bluetooth result into view");
    client
        .wait_for_text("connected to CMP-7A-2219", 5_000)
        .expect("bluetooth capability result should be rendered");

    let path = format!("{}/field_inspector_overview.png", screenshot_dir());
    client
        .screenshot(&path)
        .expect("capture field inspector screenshot");

    client
        .simulate_resize(390, 844)
        .expect("resize field-inspector to phone viewport");
    client.wait(500).expect("wait for compact relayout");
    client.pump().expect("pump after compact relayout");
    client
        .assert_text_visible("Demo memory mode")
        .expect("provider mode should stay visible in compact layout");
    let path = format!("{}/field_inspector_phone.png", screenshot_dir());
    client
        .screenshot(&path)
        .expect("capture compact field inspector screenshot");

    fixture.finish().expect("exit");
}
