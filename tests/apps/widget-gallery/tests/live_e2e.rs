/// Live E2E test for the widget gallery.
///
/// This test launches the real widget-gallery binary with the test control
/// channel enabled, then uses the LiveTestClient to interact with it and
/// take screenshots.
///
/// Run with: cargo test -p widget-gallery --test live_e2e -- --ignored
/// (ignored by default because it requires a display and launches a window)
use fission_test_driver::SelectorQuery;
use std::process::Command;

#[path = "../../../support/desktop.rs"]
mod desktop;
use desktop::DesktopFixture;

fn launch() -> DesktopFixture {
    let fixture = DesktopFixture::launch(&mut Command::new(env!("CARGO_BIN_EXE_widget-gallery")))
        .expect("widget-gallery fixture started");
    fixture
        .client
        .wait_for_text("Foundations", 10_000)
        .expect("gallery rendered");
    fixture
}

fn open_page(fixture: &DesktopFixture, page: &str, control: &str) {
    fixture
        .client
        .activate_selector(
            SelectorQuery::semantic_identifier(format!("gallery.nav.{page}")).include_hidden(),
        )
        .expect("open widget page");
    fixture
        .client
        .wait_for_visible(SelectorQuery::semantic_identifier(control), 5_000)
        .expect("widget page should expose the requested control");
}

#[test]
#[ignore = "native desktop LiveTest (Xvfb on Linux)"]
fn rich_table_selection_by_label_and_identifier() -> anyhow::Result<()> {
    let fixture = launch();
    let client = &fixture.client;
    client.simulate_resize(1100, 900)?;
    open_page(&fixture, "data_table", "gallery.team.select.ada");

    let row = SelectorQuery::label("Select Ada Lovelace");
    let all = SelectorQuery::label("Select all team members");
    let checkbox = client.resolve_selector(row.clone())?;
    assert_eq!(checkbox.role, "Checkbox");
    assert_eq!(
        checkbox.identifier.as_deref(),
        Some("gallery.team.select.ada")
    );
    assert_eq!(checkbox.checked, Some(false));
    client.activate_selector(row.clone())?;
    client.wait_for_value(row.clone(), "true", 5_000)?;
    assert_eq!(client.resolve_selector(all.clone())?.checked, Some(false));

    for (width, height) in [(1100, 900), (390, 844)] {
        client.simulate_resize(width, height)?;
        client.wait_for_visible(row.clone(), 5_000)?;
        client.wait_for_idle(5_000, true)?;
        let current = client.resolve_selector(row.clone())?;
        assert_eq!(current.widget_id, checkbox.widget_id);
        assert_eq!(current.checked, Some(true));
        let name = client.resolve_selector(SelectorQuery::role_label("Button", "Ada Lovelace"))?;
        let center = |node: &fission_test_driver::SemanticNode| node.y + node.height * 0.5;
        assert!(
            (center(&name) - center(&current)).abs() <= 1.0,
            "checkbox and name button have different centers at width {width}"
        );
        if let Ok(dir) = std::env::var("FISSION_SCREENSHOT_DIR") {
            std::fs::create_dir_all(&dir)?;
            client.screenshot(&format!("{dir}/data-table-{width}.png"))?;
        }
    }

    client.activate_selector(all.clone())?;
    client.wait_for_value(all.clone(), "true", 5_000)?;
    client.activate_selector(SelectorQuery::semantic_identifier(
        "gallery.team.select.ada",
    ))?;
    client.wait_for_value(row, "false", 5_000)?;
    assert_eq!(client.resolve_selector(all)?.checked, Some(false));
    fixture.finish()
}

#[test]
#[ignore]
fn every_gallery_page_builds_without_panicking() {
    const PAGES: &[&str] = &[
        "accordion",
        "alert",
        "aspect_ratio",
        "avatar",
        "badge",
        "breadcrumb",
        "button",
        "calendar",
        "card",
        "checkbox",
        "code",
        "colour_picker",
        "combobox",
        "context_menu",
        "data_table",
        "date_picker",
        "date_range_picker",
        "divider",
        "drag_and_drop",
        "drawer",
        "dropdown",
        "dropzone",
        "editable",
        "empty_state",
        "field",
        "file_upload",
        "foundations",
        "image",
        "link",
        "markdown",
        "menu",
        "modal",
        "number_input",
        "pagination",
        "popover",
        "progress",
        "radio",
        "range_slider",
        "refresh_indicator",
        "segmented_control",
        "select",
        "skeleton",
        "slider",
        "split_view",
        "stat",
        "stepper",
        "switch",
        "tabs",
        "tag",
        "text_input",
        "time_picker",
        "timeline",
        "toast",
        "tooltip",
        "tree_view",
    ];

    let mut fixture = launch();
    let client = &fixture.client;

    for page in PAGES {
        client
            .activate_selector(
                SelectorQuery::semantic_identifier(format!("gallery.nav.{page}")).include_hidden(),
            )
            .unwrap_or_else(|error| panic!("failed to open the {page} gallery page: {error}"));
        client
            .wait(75)
            .unwrap_or_else(|error| panic!("the {page} gallery page stopped responding: {error}"));
        assert!(
            fixture
                .child
                .try_wait()
                .expect("query gallery process")
                .is_none(),
            "the {page} gallery page terminated the application"
        );
    }

    fixture.finish().expect("fixture shutdown");
}

#[test]
#[ignore] // requires display + real window
fn gallery_live_screenshot_all_sections() {
    let fixture = launch();
    let client = &fixture.client;

    // Wait for first frame to render
    client.wait(1000).expect("wait");

    let screenshot_dir = std::env::var("FISSION_SCREENSHOT_DIR").unwrap_or_else(|_| {
        format!(
            "{}/../../../.artifacts/screenshots/examples/widget-gallery/live",
            env!("CARGO_MANIFEST_DIR")
        )
    });
    std::fs::create_dir_all(&screenshot_dir).ok();

    // Take initial screenshot
    client
        .screenshot(&format!("{}/01_initial.png", screenshot_dir))
        .expect("screenshot");

    // Get the semantics tree
    let tree = client.get_tree().expect("get_tree");
    println!("Semantics tree has {} nodes", tree.len());
    assert!(tree.len() > 10, "expected many semantic nodes");

    // Scroll down and take more screenshots
    for i in 0..5 {
        client.scroll(400.0, 300.0, 0.0, 150.0).expect("scroll");
        client.wait(200).expect("wait");
        client
            .screenshot(&format!("{}/02_scroll_{}.png", screenshot_dir, i))
            .expect("screenshot");
    }

    // Quit the app
    fixture.finish().expect("fixture shutdown");

    println!("Screenshots saved to {}/", screenshot_dir);
}

#[test]
#[ignore]
fn scrolling_changes_the_visible_gallery_window() {
    let fixture = launch();
    let client = &fixture.client;
    client.wait(1_000).expect("wait");

    let screenshot_dir = std::env::var("FISSION_SCREENSHOT_DIR").unwrap_or_else(|_| {
        format!(
            "{}/../../../.artifacts/screenshots/examples/widget-gallery/live",
            env!("CARGO_MANIFEST_DIR")
        )
    });
    std::fs::create_dir_all(&screenshot_dir).ok();
    let before = format!("{}/03_before_scroll_assert.png", screenshot_dir);
    let after = format!("{}/04_after_scroll_assert.png", screenshot_dir);
    let control_selector = SelectorQuery::semantic_identifier("gallery.foundations.native_look");

    client.screenshot(&before).expect("before screenshot");
    let before_control = client
        .resolve_selector(control_selector.clone())
        .expect("resolve the initially visible control");
    let before_bounds = before_control
        .visible_bounds
        .expect("input should initially have visible bounds");
    for _ in 0..3 {
        client.scroll(400.0, 300.0, 0.0, 180.0).expect("scroll");
        client.pump().expect("pump after scroll");
        client.wait(200).expect("wait after scroll");
    }
    client.screenshot(&after).expect("after screenshot");
    let after_control = client
        .resolve_selector(control_selector.include_hidden())
        .expect("resolve control after scrolling");
    assert!(
        after_control.visible_bounds.is_none()
            || after_control
                .visible_bounds
                .is_some_and(|bounds| bounds.y < before_bounds.y - 100.0),
        "scrolling should move the control substantially upward or out of view: before={before_bounds:?}, after={:?}",
        after_control.visible_bounds
    );

    fixture.finish().expect("fixture shutdown");
}

#[test]
#[ignore]
fn initial_surface_uses_a_light_page_background() {
    let fixture = launch();
    let client = &fixture.client;
    client.wait(1_000).expect("wait");

    let screenshot_dir = std::env::var("FISSION_SCREENSHOT_DIR").unwrap_or_else(|_| {
        format!(
            "{}/../../../.artifacts/screenshots/examples/widget-gallery/live",
            env!("CARGO_MANIFEST_DIR")
        )
    });
    std::fs::create_dir_all(&screenshot_dir).ok();
    let path = format!("{}/05_light_background.png", screenshot_dir);
    client.screenshot(&path).expect("screenshot");

    let img = image::open(&path).expect("open screenshot").to_rgba8();
    let px = img.get_pixel(8, 8).0;
    assert!(
        px[0] > 230 && px[1] > 230 && px[2] > 230,
        "default light-theme examples should not clear to a dark page background; sampled pixel was {:?}",
        px
    );

    fixture.finish().expect("fixture shutdown");
}

#[test]
#[ignore]
fn typing_into_the_visible_text_input_updates_the_field() {
    let fixture = launch();
    open_page(&fixture, "text_input", "gallery.text_input");
    let client = &fixture.client;

    client
        .fill_text_semantic_identifier("gallery.text_input", "hello")
        .expect("fill visible text input");
    client.wait(300).expect("wait after typing");

    client
        .assert_text_visible("hello")
        .expect("typed text should be visible in the input field");

    fixture.finish().expect("fixture shutdown");
}

#[test]
#[ignore]
fn slider_track_click_uses_the_full_visible_width() {
    let fixture = launch();
    let client = &fixture.client;
    open_page(&fixture, "slider", "gallery.slider");
    let selector = SelectorQuery::semantic_identifier("gallery.slider");
    client
        .scroll_into_view(selector.clone().include_hidden())
        .expect("scroll slider into view");
    let slider = client
        .resolve_selector(selector.clone())
        .expect("resolve visible slider");
    let bounds = slider.visible_bounds.expect("visible slider bounds");
    assert!(
        bounds.width >= 200.0,
        "slider semantics must cover its track, got {bounds:?}"
    );

    client
        .tap(
            bounds.x + bounds.width * 0.75,
            bounds.y + bounds.height / 2.0,
        )
        .expect("click slider at 75 percent");
    client.wait(200).expect("wait after slider click");

    let updated = client
        .resolve_selector(selector)
        .expect("resolve updated slider");
    let value = updated
        .value
        .as_deref()
        .expect("slider value")
        .parse::<f32>()
        .expect("numeric slider value");
    assert!(
        (value - 75.0).abs() <= 1.0,
        "slider click should map to 75, got {value}"
    );

    fixture.finish().expect("fixture shutdown");
}
