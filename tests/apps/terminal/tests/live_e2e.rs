use arboard::Clipboard;
use fission_test_driver::LiveTestClient;
use std::process::Command;

#[path = "../../../support/desktop.rs"]
mod desktop;
use desktop::DesktopFixture;

fn launch_terminal() -> DesktopFixture {
    DesktopFixture::launch(&mut Command::new(env!("CARGO_BIN_EXE_terminal")))
        .expect("terminal fixture started")
}

fn screenshot_dir() -> String {
    let dir = std::env::var("FISSION_SCREENSHOT_DIR").unwrap_or_else(|_| {
        format!(
            "{}/../../../.artifacts/screenshots/examples/terminal/terminal_live",
            env!("CARGO_MANIFEST_DIR")
        )
    });
    std::fs::create_dir_all(&dir).ok();
    dir
}

fn focus_terminal(client: &LiveTestClient) {
    client.tap(120.0, 88.0).expect("focus terminal");
    client.wait(250).expect("wait after focus");
}

fn wait_for_text(client: &LiveTestClient, needle: &str) {
    for _ in 0..20 {
        if client.assert_text_visible(needle).is_ok() {
            return;
        }
        client.wait(200).expect("wait for text");
        client.pump().expect("pump while waiting for text");
    }
    client
        .assert_text_visible(needle)
        .expect("expected text to become visible");
}

#[test]
#[ignore = "requires a desktop and a PTY; run the suite serially on an isolated display"]
fn terminal_executes_commands_pastes_and_copies_selection() {
    let fixture = launch_terminal();
    let client = &fixture.client;
    client.wait(1_500).expect("initial wait");
    focus_terminal(client);

    // Send individual key presses through the shell's key handler. TypeText
    // can use the IME path, and command output alone cannot prove that the
    // user saw the PTY echo while typing, before Enter.
    client
        .assert_text_not_visible("printf")
        .expect("the command must not already be in the terminal");
    for key in "printf".chars() {
        client
            .press_key(&key.to_string(), 0)
            .expect("press printable key");
    }
    wait_for_text(client, "printf");
    client
        .screenshot(&format!("{}/00_before_enter.png", screenshot_dir()))
        .expect("capture PTY echo before Enter");
    client
        .type_text(" '\\124\\105\\122\\115\\137\\117\\113\\n'")
        .expect("type printf argument");
    client.press_key("Enter", 0).expect("run printf");
    wait_for_text(client, "TERM_OK");
    client
        .simulate_resize(1280, 800)
        .expect("enlarge active terminal");
    client.pump().expect("reflow");
    wait_for_text(client, "TERM_OK");

    let mut clipboard = Clipboard::new().expect("clipboard available");
    clipboard
        .set_text("printf '\\120\\101\\123\\124\\105\\137\\117\\113\\n'")
        .expect("seed clipboard");
    client.press_key("V", 4).expect("paste clipboard command");
    client.press_key("Enter", 0).expect("run pasted command");
    wait_for_text(client, "PASTE_OK");

    client
        .type_text("printf '\\103\\117\\120\\131\\137\\115\\105\\n'")
        .expect("type copy target command");
    client.press_key("Enter", 0).expect("run copy target");
    wait_for_text(client, "COPY_ME");

    let target = client
        .get_text()
        .expect("read visible text")
        .into_iter()
        .find(|item| item.text.contains("COPY_ME"))
        .expect("copy target text item");
    let y = target.y + target.height * 0.5;
    client
        .drag(target.x + 2.0, y, target.x + target.width - 2.0, y, 10)
        .expect("drag terminal selection");
    client.press_key("C", 4).expect("copy terminal selection");
    client.wait(250).expect("wait after copy");

    let copied = clipboard.get_text().expect("read clipboard text");
    assert!(
        copied.contains("COPY_ME"),
        "terminal selection copy should place the selected text on the clipboard, got: {copied:?}"
    );

    let screenshot_dir = screenshot_dir();
    client
        .screenshot(&format!("{}/01_terminal_commands_copy.png", screenshot_dir))
        .expect("terminal screenshot");

    fixture.finish().expect("clean shutdown");
}

#[test]
#[ignore = "requires a desktop and a PTY; run the suite serially on an isolated display"]
fn terminal_alt_screen_switches_the_visible_surface() {
    let fixture = launch_terminal();
    let client = &fixture.client;
    client.wait(1_500).expect("initial wait");
    focus_terminal(client);

    client
        .type_text("printf '\\033[?1049hALT SCREEN ACTIVE\\r\\n'; sleep 1; printf '\\033[?1049l'")
        .expect("type alt-screen command");
    client
        .press_key("Enter", 0)
        .expect("run alt-screen command");
    client.wait(350).expect("wait for alt-screen enter");
    client.pump().expect("pump alt-screen visible frame");
    client
        .assert_text_visible("ALT SCREEN ACTIVE")
        .expect("alternate screen content should be visible while active");

    let screenshot_dir = screenshot_dir();
    client
        .screenshot(&format!("{}/02_alt_screen_active.png", screenshot_dir))
        .expect("active alt-screen screenshot");

    client.wait(1_200).expect("wait for alt-screen exit");
    client.pump().expect("pump after alt-screen exit");
    client
        .type_text("printf 'AFTER_ALT_SCREEN\\n'")
        .expect("type post alt-screen command");
    client
        .press_key("Enter", 0)
        .expect("run post alt-screen command");
    client
        .wait(400)
        .expect("wait after post alt-screen command");
    client
        .assert_text_visible("AFTER_ALT_SCREEN")
        .expect("terminal should remain interactive after leaving the alternate screen");

    client
        .screenshot(&format!("{}/03_alt_screen_restored.png", screenshot_dir))
        .expect("restored terminal screenshot");

    fixture.finish().expect("clean shutdown");
}
