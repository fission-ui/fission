//! Exercise the OS message, not a direct reducer call or LiveTest Quit.
#![cfg(target_os = "linux")]

#[path = "../../../tests/support/desktop.rs"]
mod desktop;

use anyhow::{Context, Result};
use desktop::DesktopFixture;
use std::process::Command;
use x11rb::connection::Connection;
use x11rb::protocol::xproto::{AtomEnum, ClientMessageEvent, ConnectionExt, EventMask, Window};

/// Xvfb has no window manager. Deliver the same ICCCM protocol message a
/// title-bar close or Alt+F4 would send, to our child window exclusively.
fn request_close(pid: u32) -> Result<()> {
    let (connection, screen) = x11rb::connect(None)?;
    let root = connection.setup().roots[screen].root;
    let owner = connection.intern_atom(false, b"_NET_WM_PID")?.reply()?.atom;
    let mut owned: Option<Window> = None;
    for window in connection.query_tree(root)?.reply()?.children {
        let reply = connection
            .get_property(false, window, owner, AtomEnum::CARDINAL, 0, 1)?
            .reply()?;
        if reply.value32().and_then(|mut data| data.next()) == Some(pid) {
            anyhow::ensure!(owned.is_none(), "multiple windows for the same Scratchpad");
            owned = Some(window);
        }
    }
    let window = owned.context("no X11 window for the launched Scratchpad")?;
    let protocols = connection
        .intern_atom(false, b"WM_PROTOCOLS")?
        .reply()?
        .atom;
    let close = connection
        .intern_atom(false, b"WM_DELETE_WINDOW")?
        .reply()?
        .atom;
    let message =
        ClientMessageEvent::new(32, window, protocols, [close, x11rb::CURRENT_TIME, 0, 0, 0]);
    connection
        .send_event(false, window, EventMask::NO_EVENT, message)?
        .check()?;
    connection.flush()?;
    Ok(())
}

fn launch() -> Result<DesktopFixture> {
    let mut command = Command::new(env!("CARGO_BIN_EXE_custom-title-bar"));
    command
        .env_remove("WAYLAND_DISPLAY")
        .env("WINIT_UNIX_BACKEND", "x11");
    let app = DesktopFixture::launch(&mut command)?;
    app.client.wait_for_text("Morning ideas", 5_000)?;
    Ok(app)
}

#[test]
#[ignore = "requires a private Xvfb display"]
fn dirty_note_survives_native_and_custom_close_until_discarded() -> Result<()> {
    let mut app = launch()?;
    let client = &app.client;
    let note = "Ask the team to check the revised drawing.";
    client.fill_text_semantic_identifier("window.note", note)?;
    client.wait_for_text(note, 5_000)?;
    let pid = app.child.id();
    request_close(pid)?;
    client.wait_for_text("Keep editing", 5_000)?;
    request_close(pid)?;
    client.pump()?;
    client.tap_semantic_identifier("window.keep_editing")?;
    client.wait_for_text(note, 5_000)?;
    client.assert_text_not_visible("Discard changes")?;
    assert!(app.child.try_wait()?.is_none());

    client.tap_semantic_identifier("window.close")?;
    client.wait_for_text("Keep editing", 5_000)?;
    client.tap_semantic_identifier("window.keep_editing")?;
    client.wait_for_text(note, 5_000)?;
    client.assert_text_not_visible("Discard changes")?;
    request_close(pid)?;
    client.wait_for_text("Discard changes", 5_000)?;
    client.tap_semantic_identifier_without_pump("window.discard")?;
    app.wait_for_exit()
}

#[test]
#[ignore = "requires a private Xvfb display"]
fn resizing_a_pending_prompt_keeps_the_cancel_target_and_note() -> Result<()> {
    let app = launch()?;
    let client = &app.client;
    let note = "Ask the team to check the revised drawing.";
    client.fill_text_semantic_identifier("window.note", note)?;
    client.wait_for_text(note, 5_000)?;
    request_close(app.child.id())?;
    client.wait_for_text("Keep editing", 5_000)?;
    client.simulate_resize(320, 568)?;
    client.pump()?;
    client.tap_semantic_identifier("window.keep_editing")?;
    client.wait_for_text(note, 5_000)?;
    client.assert_text_not_visible("Discard changes")?;
    app.finish()
}

#[test]
#[ignore = "requires a private Xvfb display"]
fn unedited_note_accepts_the_native_close_without_a_prompt() -> Result<()> {
    let app = launch()?;
    request_close(app.child.id())?;
    app.wait_for_exit()
}
