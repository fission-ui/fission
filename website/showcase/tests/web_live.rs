//! Exercise the actual WebApp for each route. The website tests cover the
//! catalogue around the frame; neither suite uses a second preview runtime.
use example_showcase::catalog::Example;
use fission_test_driver::{BrowserTestOptions, LiveTestClient, SelectorQuery};

#[path = "../../../tests/support/market.rs"]
mod market;

fn target(id: &str) -> SelectorQuery {
    SelectorQuery::semantic_identifier(id)
}

#[test]
#[ignore = "requires a Web test-control showcase build, a COOP/COEP server and Chromium"]
fn showcase_browser_interactions_remain_live_across_every_preview() -> anyhow::Result<()> {
    let base = std::env::var("FISSION_SHOWCASE_WEB_URL")?;
    for example in Example::ALL {
        eprintln!("Testing {}", example.slug());
        let url = format!(
            "{base}?example={}&fission_renderer=canvas2d-software",
            example.slug()
        );
        let mut options = BrowserTestOptions::new(url).fission_canvas();
        options.timeout_ms = 30_000;
        options.viewport_width = 390;
        options.viewport_height = 820;
        let client = LiveTestClient::launch_browser(options)?;
        match example {
            Example::Counter => {
                for x in [0.2, 0.5, 0.8] {
                    client.touch_selector_at(target("counter.increment"), x, 0.5)?;
                    client.pump()?;
                }
                client.wait_for_text("3", 5_000)?;
            }
            Example::Tasks => {
                client.touch_selector(target("todo.composer.input"))?;
                client.type_text("Read the manual")?;
                client.touch_selector(target("todo.composer.add"))?;
                client.wait_for_text("Read the manual", 5_000)?;
                client.wait_for_text("1 of 5 complete", 5_000)?;
            }
            Example::Market => {
                client.wait_for_text("Essence Mascara Lash Princess", 15_000)?;
                client.touch_selector(target("product-browser.search"))?;
                client.type_text("Chair")?;
                client.wait_for_value(target("product-browser.search"), "Chair", 5_000)?;
                client.wait_for_gone(target("product-browser.product.1"), 15_000)?;
                client.wait_for_text("Knoll Saarinen", 15_000)?;
                market::wait_for_photos(&client, 390., &[14])?;
                client.touch_selector(target("product-browser.product.14"))?;
                client.wait_for_text("Back to products", 5_000)?;
                client.wait_for_text("Conference Chair", 5_000)?;
            }
            Example::Pipeline => {
                client.tap_text("Preview")?;
                client.wait_for_text("Pan or zoom", 5_000)?;
                client.tap_text("Edit")?;
                client.wait_for_text("Reset", 5_000)?;
            }
            Example::Projects => {
                client.wait_for_enabled(target("projects.name"), 15_000)?;
                client.touch_selector(target("projects.name"))?;
                client.type_text("Bridge survey")?;
                client.touch_selector(target("projects.create"))?;
                client.wait_for_text("#001", 10_000)?;
                client.wait_for_value(target("projects.name"), "", 5_000)?;
                client.wait_for_text("Bridge survey", 5_000)?;

                // A row, unlike the text in the input, must survive a fresh
                // runtime. Leave an unsaved draft so the old frame can't pass.
                client.touch_selector(target("projects.name"))?;
                client.type_text("Temporary")?;
                client.wait_for_value(target("projects.name"), "Temporary", 5_000)?;
                let before = client.browser_evaluate_json("performance.timeOrigin")?;
                client.browser_evaluate_json("window.location.reload(); true")?;
                client.wait_for_value(target("projects.name"), "", 15_000)?;
                client.wait_for_text("Bridge survey", 15_000)?;
                client.wait_for_text("#001", 5_000)?;
                assert_ne!(
                    before,
                    client.browser_evaluate_json("performance.timeOrigin")?
                );
            }
            Example::Scratchpad => {
                client.touch_selector(target("window.heading"))?;
                client.press_key("a", 4)?;
                client.type_text("River walk")?;
                client.wait_for_value(target("window.heading"), "River walk", 5_000)?;
            }
            Example::FieldInspector => {
                client.touch_selector(target("field-inspector.back"))?;
                client.touch_selector(target("field-inspector.work-order.WO-1052"))?;
                client.wait_for_text("GEN-MC-041", 5_000)?;
            }
        }
        if let Some(directory) = std::env::var_os("FISSION_WEBSITE_QA_OUTPUT") {
            let path =
                std::path::PathBuf::from(directory).join(format!("web-{}.png", example.slug()));
            std::fs::write(path, client.capture_screenshot_png()?)?;
        }
        client.quit()?;
    }
    Ok(())
}
