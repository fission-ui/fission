use fission_test_driver::{LiveTestClient, SelectorQuery};

/// Check the image inside a real product tile, not its title, border or price.
pub fn wait_for_photos(
    client: &LiveTestClient,
    viewport: f32,
    product_ids: &[u32],
) -> anyhow::Result<()> {
    let dir = ["FISSION_WEBSITE_QA_OUTPUT", "FISSION_SCREENSHOT_DIR"]
        .into_iter()
        .find_map(std::env::var_os)
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")));
    std::fs::create_dir_all(&dir)?;
    let path = dir.join(format!("market-{viewport}.png"));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    // Compare the image area to its own corner. Non-white pixels by
    // themselves only prove that the tile has a background.
    loop {
        client.pump()?;
        client.screenshot(path.to_str().unwrap())?;
        let image = image::open(&path)?.into_rgb8();
        let scale = image.width() as f32 / viewport;
        let mut loaded = 0;
        for id in product_ids {
            let item = client.resolve_selector(SelectorQuery::semantic_identifier(&format!(
                "product-browser.product.{id}"
            )))?;
            let rect = item.logical_bounds;
            let size = rect.width.min(260.);
            let left = ((rect.x + (rect.width - size) / 2.0) * scale).round() as u32;
            let top = (rect.y * scale).round() as u32;
            let side = (size * scale).floor() as u32;
            assert!(side > 16 && left + side <= image.width() && top + side <= image.height());
            let tile = image::imageops::crop_imm(&image, left, top, side, side).to_image();
            let bg = tile.get_pixel(3, 3);
            let ink = tile
                .pixels()
                .filter(|p| (0..3).any(|i| p[i].abs_diff(bg[i]) > 50))
                .count();
            if ink > (side * side / 100) as usize {
                loaded += 1;
            }
        }
        if loaded == product_ids.len() {
            break;
        }
        anyhow::ensure!(
            std::time::Instant::now() < deadline,
            "missing product images: {}",
            path.display()
        );
        client.wait(300)?;
    }
    Ok(())
}
