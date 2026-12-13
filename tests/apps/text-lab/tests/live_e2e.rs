use std::process::Command;

#[path = "../../../support/desktop.rs"]
mod desktop;
use desktop::DesktopFixture;

fn launch() -> DesktopFixture {
    DesktopFixture::launch(&mut Command::new(env!("CARGO_BIN_EXE_text-lab")))
        .expect("text-lab fixture started")
}

#[test]
#[ignore]
fn combobox_popup_appears_and_dismisses_after_selection() {
    let fixture = launch();
    let client = &fixture.client;
    client.wait(1_500).expect("initial wait");

    let screenshot_dir = std::env::var("FISSION_SCREENSHOT_DIR").unwrap_or_else(|_| {
        format!(
            "{}/../../../.artifacts/screenshots/examples/text-lab/text_lab_live",
            env!("CARGO_MANIFEST_DIR")
        )
    });
    std::fs::create_dir_all(&screenshot_dir).ok();

    client
        .screenshot(&format!("{}/01_initial.png", screenshot_dir))
        .expect("initial screenshot");
    client.assert_text_visible("Combobox wrapper").unwrap();

    // The inline combobox is the third field on the page in the default 800x600 viewport.
    client.tap(200.0, 420.0).expect("focus combobox");
    client.type_text("alice").expect("type combobox query");
    client.pump().expect("pump query");
    client.wait(300).expect("wait for popup");
    let open_path = format!("{}/02_popup_open.png", screenshot_dir);
    client.screenshot(&open_path).expect("popup screenshot");
    client
        .assert_text_visible("alice@example.com")
        .expect("combobox suggestions should appear after typing");

    client
        .tap_text("alice@example.com")
        .expect("select suggestion");
    client.wait(300).expect("wait after selection");
    let after_path = format!("{}/03_after_selection.png", screenshot_dir);
    client
        .screenshot(&after_path)
        .expect("post-selection screenshot");
    client
        .tap_text("Open modal text flow")
        .expect("underlying controls should remain clickable after popup selection");
    client
        .wait(400)
        .expect("wait for modal after popup dismissal");
    client
        .assert_text_visible("Text Lab Modal")
        .expect("popup should dismiss cleanly so the next interaction can succeed");

    fixture.finish().expect("fixture shutdown");
}

#[test]
#[ignore]
fn modal_remains_visible_while_typing_and_apply_stays_reachable() {
    let fixture = launch();
    let client = &fixture.client;
    client.wait(1_500).expect("initial wait");

    let screenshot_dir = std::env::var("FISSION_SCREENSHOT_DIR").unwrap_or_else(|_| {
        format!(
            "{}/../../../.artifacts/screenshots/examples/text-lab/text_lab_live",
            env!("CARGO_MANIFEST_DIR")
        )
    });
    std::fs::create_dir_all(&screenshot_dir).ok();

    client.tap_text("Open modal text flow").expect("open modal");
    client.wait(400).expect("wait for modal");
    client
        .screenshot(&format!("{}/04_modal_open.png", screenshot_dir))
        .expect("modal-open screenshot");
    client.assert_text_visible("Apply").expect("apply visible");

    // Focus the modal's "To *" field and type.
    client.tap(180.0, 155.0).expect("focus modal To field");
    client.type_text("alice").expect("type in modal");
    client.pump().expect("pump after typing");
    client.wait(300).expect("wait after typing");
    client
        .screenshot(&format!("{}/05_modal_typed.png", screenshot_dir))
        .expect("modal-typed screenshot");

    client.assert_text_visible("Apply").expect(
        "modal should remain visible and keep Apply reachable while typing into a nested text field",
    );

    fixture.finish().expect("fixture shutdown");
}

#[test]
#[ignore]
fn modal_apply_clears_recipient_suggestion_overlay() {
    let fixture = launch();
    let client = &fixture.client;
    client.wait(1_500).expect("initial wait");

    client.tap_text("Open modal text flow").expect("open modal");
    client.wait(400).expect("wait for modal");
    client.tap(180.0, 155.0).expect("focus modal To field");
    client.type_text("alice").expect("type in modal");
    client.pump().expect("pump after typing");
    client.wait(300).expect("wait after typing");
    client.tap_text("Apply").expect("apply modal");
    client.wait(400).expect("wait after apply");

    client
        .assert_text_not_visible("alice@example.com")
        .expect("recipient suggestion overlay text should be torn down when the modal closes");

    fixture.finish().expect("fixture shutdown");
}
