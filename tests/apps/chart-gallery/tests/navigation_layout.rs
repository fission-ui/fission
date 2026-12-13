//! Layout regressions for the gallery's navigation and headings at the width
//! of an embedded preview.

use chart_gallery::{GalleryApp, GalleryState};
use fission::layout::LayoutRect;
use fission_test::{op_text, TestDriver, TestHarness};

const WIDTH: f32 = 880.0;
const HEIGHT: f32 = 660.0;

fn pump(state: GalleryState) -> TestHarness<GalleryState> {
    let mut harness = TestHarness::new(state).with_root_widget(GalleryApp);
    harness.env.viewport_size = fission::layout::LayoutSize::new(WIDTH, HEIGHT);
    harness.pump().expect("pump chart gallery");
    harness
}

fn text_rects(harness: &TestHarness<GalleryState>, needle: &str) -> Vec<LayoutRect> {
    let ir = harness.last_ir.as_ref().expect("ir");
    let snapshot = harness.last_snapshot.as_ref().expect("snapshot");
    ir.nodes
        .iter()
        .filter(|(_, node)| op_text(&node.op).is_some_and(|text| text == needle))
        .filter_map(|(id, _)| snapshot.get_node_rect(*id))
        .filter(|rect| rect.size.width > 0.0 && rect.size.height > 0.0)
        .collect()
}

/// The narrow chart picker used to be one horizontal scroll row that cut off
/// its last tab. Every chart in the chosen category must now be fully visible.
#[test]
fn compact_chart_picker_shows_its_last_chart_within_bounds() {
    // Coordinates is the last built-in category, so its charts sat far past the
    // right edge of the old single scrolling row.
    let harness = pump(GalleryState {
        selected_category: 7,
        selected_chart: 0,
        ..GalleryState::default()
    });

    for label in ["Polar Bar", "Single Axis"] {
        let rects = text_rects(&harness, label);
        let rect = rects
            .first()
            .unwrap_or_else(|| panic!("{label:?} is not laid out"));
        assert!(
            rect.x() >= 0.0 && rect.right() <= WIDTH + 0.5 && rect.bottom() <= HEIGHT + 0.5,
            "{label:?} ({rect:?}) is outside the {WIDTH}x{HEIGHT} viewport"
        );
    }
}

/// Standalone, the gallery names itself once and titles the overview page
/// after the tab that opens it, not with a second app name.
#[test]
fn standalone_gallery_has_a_single_app_title() {
    let harness = pump(GalleryState::default());

    assert_eq!(text_rects(&harness, "Chart Gallery").len(), 1);
    assert!(text_rects(&harness, "Chart Showcase").is_empty());
}

#[test]
fn opening_the_overview_cannot_squeeze_the_sidebar() -> anyhow::Result<()> {
    for width in [1280., 1024., 900.] {
        let mut gallery =
            TestDriver::new(TestHarness::new(GalleryState::default()).with_root_widget(GalleryApp));
        gallery.set_viewport(width, 800.);
        gallery.pump()?;
        let expected = text_rects(&gallery.harness, "Chart controls")[0].x();
        let heading = text_rects(&gallery.harness, "Chart Gallery")[0];
        gallery.tap_text("Showcase overview")?;
        assert!(gallery.find_text("Revenue composition").is_some());
        let actual = text_rects(&gallery.harness, "Chart controls")[0].x();
        assert!(
            (expected - actual).abs() <= 1.,
            "at {width} the overview moved the content edge from {expected} to {actual}"
        );
        assert_eq!(text_rects(&gallery.harness, "Chart Gallery")[0], heading);
        gallery.tap_text("Foundational")?;
        gallery.tap_text("Line & Bar")?;
        assert!(gallery.find_text("Foundational: Line & Bar").is_some());
        assert!((text_rects(&gallery.harness, "Chart controls")[0].x() - expected).abs() <= 1.);
    }
    Ok(())
}

/// When a host header already names the embedded app, the
/// gallery drops its own app title in both layouts.
#[test]
fn embedded_gallery_drops_its_app_title() {
    for width in [WIDTH, 1280.0] {
        let mut harness =
            TestHarness::new(chart_gallery::embedded_state()).with_root_widget(GalleryApp);
        harness.env.viewport_size = fission::layout::LayoutSize::new(width, HEIGHT);
        harness.pump().expect("pump chart gallery");
        assert!(
            text_rects(&harness, "Chart Gallery").is_empty(),
            "app title shown at width {width}"
        );
    }
}

/// Keep the expanded navigation useful as the catalog grows: category names
/// stay available, but inactive categories do not eagerly build every chart
/// button into the retained tree.
#[test]
fn expanded_sidebar_builds_chart_entries_only_for_the_selected_category() {
    let mut harness = TestHarness::new(GalleryState {
        selected_category: 0,
        selected_chart: 0,
        ..GalleryState::default()
    })
    .with_root_widget(GalleryApp);
    harness.env.viewport_size = fission::layout::LayoutSize::new(1_280.0, 800.0);
    harness.pump().expect("pump chart gallery");

    assert!(!text_rects(&harness, "Foundational").is_empty());
    assert!(!text_rects(&harness, "Cartesian Variants").is_empty());
    assert!(!text_rects(&harness, "Line & Bar").is_empty());
    assert!(text_rects(&harness, "Horizontal Bar").is_empty());

    let mut dynamic = TestHarness::new(GalleryState {
        selected_category: 4,
        selected_chart: 3,
        ..GalleryState::default()
    })
    .with_root_widget(GalleryApp);
    dynamic.env.viewport_size = fission::layout::LayoutSize::new(1_280.0, 800.0);
    dynamic.pump().expect("pump dynamic charts");
    assert!(!text_rects(&dynamic, "Gauge").is_empty());
    assert!(!text_rects(&dynamic, "Liquidfill").is_empty());
    assert!(text_rects(&dynamic, "Horizontal Bar").is_empty());
}
