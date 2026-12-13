#[path = "../../../tests/support/desktop.rs"]
mod desktop;
#[path = "../../../tests/support/market.rs"]
mod market;
use desktop::DesktopFixture;
use fission_test_driver::SelectorQuery;
use std::process::Command;

fn launch(width: u32, height: u32) -> anyhow::Result<DesktopFixture> {
    let fixture = DesktopFixture::launch(&mut Command::new(env!("CARGO_BIN_EXE_product-browser")))?;
    fixture.client.simulate_resize(width, height)?;
    fixture
        .client
        .wait_for_text("Essence Mascara Lash Princess", 15_000)?;
    Ok(fixture)
}

#[test]
#[ignore = "requires a desktop and the live DummyJSON catalogue and CDN"]
fn product_browser_displays_remote_product_images() -> anyhow::Result<()> {
    let fixture = launch(1200, 800)?;
    let client = &fixture.client;
    market::wait_for_photos(client, 1200., &[1, 2])?;
    fixture.finish()
}

#[test]
#[ignore = "requires a desktop and the live DummyJSON catalogue"]
fn compact_product_browser_keeps_filters_and_details_reachable() -> anyhow::Result<()> {
    let fixture = launch(390, 844)?;
    let client = &fixture.client;
    client.wait_for_visible(
        SelectorQuery::semantic_identifier("product-browser.category.open"),
        10_000,
    )?;
    client.tap_semantic_identifier("product-browser.category.open")?;
    client.tap_semantic_identifier("product-browser.category.beauty")?;
    client.wait_for_text("Essence Mascara Lash Princess", 15_000)?;
    client.tap_semantic_identifier("product-browser.product.1")?;
    client.wait_for_text("Back to products", 3_000)?;
    client.assert_text_visible("The Essence Mascara Lash Princess")?;
    client.tap_semantic_identifier("product-browser.back")?;
    client.wait_for_text("Beauty", 3_000)?;
    client.assert_text_not_visible("Back to products")?;
    fixture.finish()
}
