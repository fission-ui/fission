#[path = "../../../tests/support/desktop.rs"]
mod desktop;
use std::process::Command;

#[test]
#[ignore = "native desktop LiveTest (Xvfb on Linux)"]
fn increment_updates_retained_local_state() {
    let mut command = Command::new(env!("CARGO_BIN_EXE_counter"));
    let fixture = desktop::DesktopFixture::launch(&mut command).unwrap();
    let client = &fixture.client;
    client.wait_for_text("Increment", 5_000).unwrap();

    let screenshot_dir = std::env::var("FISSION_SCREENSHOT_DIR").unwrap_or_else(|_| {
        format!(
            "{}/../../.artifacts/screenshots/examples/counter/counter_live",
            env!("CARGO_MANIFEST_DIR")
        )
    });
    std::fs::create_dir_all(&screenshot_dir).ok();

    client
        .tap_semantic_identifier("counter.increment")
        .expect("first increment");
    client
        .tap_semantic_identifier("counter.increment")
        .expect("second increment");
    client
        .simulate_resize(390, 720)
        .expect("switch to a narrow viewport");
    client.wait(200).expect("wait after counter actions");

    let visible_text = client.get_text().expect("read counter text");
    assert!(
        visible_text.iter().any(|item| item.text == "2"),
        "expected counter value 2, found {:?}",
        visible_text
            .iter()
            .map(|item| item.text.as_str())
            .collect::<Vec<_>>()
    );

    let path = format!("{}/01_counter_value.png", screenshot_dir);
    client.screenshot(&path).expect("counter screenshot");

    fixture.finish().expect("exit");
}
