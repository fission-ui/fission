#![cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]

use anyhow::{ensure, Context, Result};
use fission_test_driver::{Bounds, LiveTestClient, SelectorQuery};
use image::{ImageFormat, Rgba, RgbaImage};
use std::net::TcpListener;
use std::process::{Child, Command};

struct Gallery(Child);

impl Drop for Gallery {
    fn drop(&mut self) {
        if self.0.try_wait().ok().flatten().is_none() {
            let _ = self.0.kill();
        }
        let _ = self.0.wait();
    }
}

fn launch_gallery() -> Result<(Gallery, LiveTestClient)> {
    let port = TcpListener::bind(("127.0.0.1", 0))?.local_addr()?.port();
    let child = Command::new(env!("CARGO_BIN_EXE_widget-gallery"))
        .env("FISSION_TEST_CONTROL_PORT", port.to_string())
        // Use the visible native presenter, not the hidden-window capture path.
        .env_remove("FISSION_BACKGROUND_TEST")
        .env("FISSION_TEXTINPUT_BLINK", "0")
        .spawn()
        .context("launch the native gallery fixture")?;
    let gallery = Gallery(child);
    let client = LiveTestClient::connect(port);
    client.wait_for_ready(15_000)?;
    Ok((gallery, client))
}

fn decode_png(bytes: &[u8]) -> Result<RgbaImage> {
    Ok(image::load_from_memory_with_format(bytes, ImageFormat::Png)?.to_rgba8())
}

fn differs(a: &Rgba<u8>, b: &Rgba<u8>, tolerance: u8) -> bool {
    a.0.iter().zip(b.0).any(|(a, b)| a.abs_diff(b) > tolerance)
}

// Sample only the input interior, not the focus ring, field borders or the
// rest of the window. Use the same logical coordinates as LiveTest's PNG.
fn glyph_region(bounds: Bounds, png: &RgbaImage) -> (u32, u32, u32, u32) {
    let left = (bounds.x + bounds.width * 0.07).clamp(0.0, png.width() as f32);
    let right = (bounds.x + bounds.width * 0.75).clamp(0.0, png.width() as f32);
    let top = (bounds.y + bounds.height * 0.20).clamp(0.0, png.height() as f32);
    let bottom = (bounds.y + bounds.height * 0.80).clamp(0.0, png.height() as f32);
    (
        left.floor() as u32,
        top.floor() as u32,
        right.ceil() as u32,
        bottom.ceil() as u32,
    )
}

#[test]
#[ignore = "requires a native display and an owned widget-gallery process"]
fn first_native_capture_after_typing_contains_committed_glyphs() -> Result<()> {
    let (_gallery, client) = launch_gallery()?;
    client.activate_selector(
        SelectorQuery::semantic_identifier("gallery.nav.text_input").include_hidden(),
    )?;
    let input = SelectorQuery::semantic_identifier("gallery.text_input");
    client.focus_selector(input.clone())?;
    client.clear_text_selector(input.clone())?;
    client.pause_animations()?;
    client.pump()?;
    let bounds = client
        .resolve_selector(input.clone())?
        .visible_bounds
        .context("the native test must have a visible text input")?;
    let baseline = decode_png(&client.capture_screenshot_png()?)?;

    const VALUE: &str = "MWMWMWMWMW";
    client.type_text(VALUE)?;
    // No extra Pump, GetText, selector read or sleep between the edit and PNG.
    // Retain this first capture even if a later frame contains the right text.
    let first = decode_png(&client.capture_screenshot_png()?)?;

    client.wait_for_value(input, VALUE, 3_000)?;
    let settled = decode_png(&client.capture_screenshot_png()?)?;
    ensure!(
        first.dimensions() == baseline.dimensions()
            && settled.dimensions() == baseline.dimensions(),
        "native fixture changed screenshot dimensions"
    );

    let (left, top, right, bottom) = glyph_region(bounds, &baseline);
    let mut changed_glyph_pixels = 0;
    let mut missing_in_first = 0;
    for y in top..bottom {
        for x in left..right {
            let empty = baseline.get_pixel(x, y);
            let final_pixel = settled.get_pixel(x, y);
            if differs(empty, final_pixel, 20) {
                changed_glyph_pixels += 1;
                missing_in_first += usize::from(differs(first.get_pixel(x, y), final_pixel, 8));
            }
        }
    }
    ensure!(
        changed_glyph_pixels >= 80,
        "fixture's settled text did not substantially change the input pixels ({changed_glyph_pixels})"
    );
    ensure!(
        missing_in_first <= changed_glyph_pixels / 20,
        "first PNG after typing is stale: {missing_in_first} of {changed_glyph_pixels} edited pixels disagree with the settled frame"
    );
    client.quit()?;
    Ok(())
}
