#[path = "../../../support/desktop.rs"]
mod desktop;
#[path = "support/plots.rs"]
mod plots;

use desktop::DesktopFixture;
use fission_test_driver::{LiveTestClient, SelectorQuery};
use image::RgbaImage;
use std::path::PathBuf;
use std::process::Command;

fn gallery() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_chart-gallery"));
    command.env_remove("FISSION_CHART_DOC_SLUG");
    command
}

fn screenshot_dir() -> PathBuf {
    let dir = std::env::var_os("FISSION_SCREENSHOT_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("charts"));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn screenshot(client: &LiveTestClient, name: &str) -> anyhow::Result<(PathBuf, RgbaImage)> {
    let path = screenshot_dir().join(format!("{name}.png"));
    client.pump()?;
    client.screenshot(path.to_str().expect("UTF-8 screenshot path"))?;
    let image = image::open(&path)?.into_rgba8();
    Ok((path, image))
}

fn select_and_wait(client: &LiveTestClient, id: &str, title: &str) -> anyhow::Result<()> {
    // The first window is compact; resizing it schedules a fresh layout.
    // Wait for the new controls rather than resolving against the old tree.
    client.wait_for_selector(SelectorQuery::semantic_identifier(id), 3_000)?;
    client.scroll_into_view(SelectorQuery::semantic_identifier(id))?;
    // Exclude selector readiness, scrolling and artificial pre/post pumps.
    // This is a LiveTest round trip, not a graphics frame-time measurement.
    let start = std::time::Instant::now();
    client.tap_semantic_identifier_without_pump(id)?;
    let dispatch = start.elapsed();
    client.wait_for_text(title, 3_000)?;
    eprintln!(
        "{title}: input round trip {dispatch:?}, input to visible title {:?}",
        start.elapsed()
    );
    Ok(())
}

/// Crop the actual chart, not a fixed rectangle that could contain unrelated
/// sidebar, controls or labels at another scale factor or breakpoint.
fn capture_plot(
    client: &LiveTestClient,
    label: &str,
    width: u32,
    name: &str,
) -> anyhow::Result<RgbaImage> {
    let plot = SelectorQuery::role_label("Image", label);
    client.scroll_into_view(plot.clone())?;
    client.pump()?;
    let node = client.resolve_selector(plot)?;
    let bounds = node.logical_bounds;
    assert!(
        bounds.width > width as f32 * 0.55
            && bounds.x >= -1.0
            && bounds.x + bounds.width <= width as f32 + 1.0,
        "{label}: invalid plot bounds at {width}: {bounds:?}"
    );
    let visible = node.visible_bounds.expect("chart is in viewport");
    let (path, frame) = screenshot(client, name)?;
    let scale = frame.width() as f32 / width as f32;
    let chart = image::imageops::crop_imm(
        &frame,
        (visible.x * scale) as u32,
        (visible.y * scale) as u32,
        (visible.width * scale) as u32,
        (visible.height * scale) as u32,
    )
    .to_image();
    assert!(
        plots::visible_marks(chart.width(), chart.height(), &chart),
        "{label}: no visible data at {width} in {}",
        path.display()
    );
    Ok(chart)
}

#[test]
#[ignore = "native desktop LiveTest (Xvfb on Linux)"]
fn sidebar_scroll_reaches_lower_entries() -> anyhow::Result<()> {
    let fixture = DesktopFixture::launch(&mut gallery())?;
    let client = &fixture.client;
    client.simulate_resize(1280, 660)?;
    client.wait_for_text("Foundational: Line & Bar", 10_000)?;
    let target = SelectorQuery::semantic_identifier("chart-gallery.category.4");
    let start = std::time::Instant::now();
    for _ in 0..10 {
        client.scroll(120., 420., 0., 145.)?;
        client.pump()?;
        if client
            .resolve_selector(target.clone())
            .is_ok_and(|node| node.visible_bounds.is_some())
        {
            break;
        }
    }
    client.wait_for_visible(target, 2_000)?;
    eprintln!("input to visible category: {:?}", start.elapsed());
    client.tap_semantic_identifier("chart-gallery.category.4")?;
    client.wait_for_text("Liquidfill", 2_000)?;
    client.assert_text_visible("Foundational: Line & Bar")?;
    select_and_wait(
        client,
        "chart-gallery.select.expanded.4.3",
        "Dynamic: Liquidfill",
    )?;
    screenshot(client, "sidebar-liquidfill")?;
    fixture.finish()
}

/// Compare the interior, not a title or a changing tooltip at the edge.
/// Return a ratio instead of printing megabytes of pixel data on failure.
fn plot_change(before: &RgbaImage, after: &RgbaImage) -> f64 {
    assert_eq!(before.dimensions(), after.dimensions());
    let (w, h) = after.dimensions();
    let mut total = 0;
    let mut changed = 0;
    for y in h / 5..h * 9 / 10 {
        for x in w / 8..w * 4 / 5 {
            total += 1;
            let a = before.get_pixel(x, y);
            let b = after.get_pixel(x, y);
            if (0..3).any(|i| a[i].abs_diff(b[i]) > 32) {
                changed += 1;
            }
        }
    }
    f64::from(changed) / f64::from(total)
}

#[test]
#[ignore = "native desktop LiveTest (Xvfb on Linux)"]
fn reselecting_after_a_resize_replaces_the_plot() -> anyhow::Result<()> {
    let fixture = DesktopFixture::launch(&mut gallery())?;
    let client = &fixture.client;
    client.simulate_resize(1280, 900)?;
    let mut previous = None;
    let mut line = None;
    for (step, (index, title)) in [
        (0, "Line & Bar"),
        (3, "Donut Pie"),
        (4, "Scatter Visual"),
        (0, "Line & Bar"),
    ]
    .into_iter()
    .enumerate()
    {
        select_and_wait(
            client,
            &format!("chart-gallery.select.expanded.0.{index}"),
            &format!("Foundational: {title}"),
        )?;
        let plot = capture_plot(
            client,
            &format!("Foundational: {title}"),
            1280,
            &format!("chart-{step}-{index}"),
        )?;
        if let Some(ref last) = previous {
            assert!(
                plot_change(last, &plot) > 0.01,
                "{title} reused previous surface"
            );
        }
        if index == 0 {
            if let Some(first) = &line {
                let difference = plot_change(first, &plot);
                assert!(
                    difference < 0.01,
                    "did not restore the initial chart: {difference:.3}"
                );
            } else {
                line = Some(plot.clone());
            }
        }
        previous = Some(plot);
        if index == 3 {
            for width in [899, 390, 900, 1024, 1280] {
                client.simulate_resize(width, 900)?;
                let label = "Foundational: Donut Pie";
                client.wait_for_text(label, 3_000)?;
                capture_plot(client, label, width, &format!("donut-{width}"))?;
            }
        }
    }
    fixture.finish()
}

fn capture_reference(slug: &str) -> anyhow::Result<PathBuf> {
    let fixture = DesktopFixture::launch(gallery().env("FISSION_CHART_DOC_SLUG", slug))?;
    let client = &fixture.client;
    client.wait(500)?;
    let (path, image) = screenshot(client, slug)?;
    fixture.finish()?;
    // Omit the fixed 24pt capture surround. A uniform compatibility texture
    // must not be interpreted as a successfully drawn scene.
    let plot = image::imageops::crop_imm(&image, 24, 24, image.width() - 48, image.height() - 48)
        .to_image();
    anyhow::ensure!(
        plots::visible_marks(plot.width(), plot.height(), &plot),
        "{slug}: no data visible in plot: {}",
        path.display()
    );
    Ok(path)
}

#[test]
#[ignore = "requires native desktop with a hardware GPU; software placeholders must fail"]
fn hardware_3d_reference_charts_contain_visible_geometry() -> anyhow::Result<()> {
    for (slug, scene) in plots::reference_pages() {
        if scene {
            capture_reference(&slug)?;
        }
    }
    Ok(())
}

#[test]
#[ignore = "opt-in native documentation refresh; run with FISSION_UPDATE_CHART_DOCS=1"]
fn generate_real_chart_doc_screenshots() -> anyhow::Result<()> {
    anyhow::ensure!(
        std::env::var("FISSION_UPDATE_CHART_DOCS").as_deref() == Ok("1"),
        "set FISSION_UPDATE_CHART_DOCS=1 to update the checked-in captures"
    );
    let docs =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../website/site/assets/img/charts");
    let selection = std::env::var("FISSION_CHART_DOC_SLUG").ok();
    let pages = plots::reference_pages();
    if let Some(list) = &selection {
        for slug in list.split(',').map(str::trim) {
            anyhow::ensure!(
                pages.iter().any(|(s, _)| s == slug),
                "unknown chart: {slug}"
            );
        }
    }
    for (slug, scene) in pages {
        if selection
            .as_ref()
            .is_some_and(|list| !list.split(',').any(|name| name.trim() == slug))
        {
            continue;
        }
        let source = if scene {
            // The desktop shell deliberately displays a compatibility
            // surface on CPU adapters. Publish the shader + compositor
            // readback, not that placeholder. Never alter hardware gating.
            let folder = PathBuf::from(std::env::var("FISSION_CHART_PACKETS")?);
            let path = folder.join(format!("{slug}.png"));
            anyhow::ensure!(
                path.with_extension("scene").is_file(),
                "{slug}: missing render packet"
            );
            let frame = image::open(&path)?.into_rgba8();
            anyhow::ensure!(
                frame.dimensions() == (800, 600)
                    && plots::visible_marks(frame.width(), frame.height(), &frame),
                "{slug}: no valid 3D readback in {}",
                path.display()
            );
            path
        } else {
            capture_reference(&slug)?
        };
        std::fs::copy(source, docs.join(format!("{slug}.png")))?;
    }
    Ok(())
}
