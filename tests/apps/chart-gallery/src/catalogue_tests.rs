//! Exercise the selected chart by itself. A sidebar chip or a title must
//! never be enough to make an otherwise blank chart pass this test.
use crate::charts::{SelectedChart, CATEGORIES, DEEP_CATEGORIES, DEEP_CATEGORY_OFFSET};
use crate::state::GalleryState;
use fission::charts::{Chart, ChartInteraction};
use fission::layout::LayoutSize;
use fission::prelude::{fission_component, Column, WidgetId};
use fission::render::{Color, Fill};
use fission_test::prelude::*;
use std::collections::HashSet;

fission_component! {
    DashboardCharts<()>
    view(_charts, _state, _cx) => Column(
        children: [
            Chart(interaction: ChartInteraction::new().enabled(true), height: Some(200.0)),
            Chart(interaction: ChartInteraction::new().enabled(true), height: Some(200.0))
                .id(WidgetId::explicit("daily-generation")),
        ],
    )
}

#[test]
fn compose_charts_keep_interaction_sources_separate_from_layout_wrappers() {
    let mut app = TestHarness::new_with_mock_measurer(()).with_root_widget(DashboardCharts::new());
    app.pump().expect("dashboard");
    let ir = app.last_ir.as_ref().unwrap();
    assert_eq!(ir.custom_render_objects.len(), 2);
    assert!(ir
        .custom_render_objects
        .contains_key(&WidgetId::explicit("daily-generation")));
}

#[test]
fn browsing_another_group_only_materializes_its_rows_and_keeps_the_plot() {
    let mut driver = fission_test::TestDriver::new(
        TestHarness::new(GalleryState::default()).with_root_widget(crate::GalleryApp),
    );
    driver.set_viewport(1280., 900.);
    driver.pump().expect("gallery");
    for group in [0, 1, 0] {
        let control = driver
            .find_semantics_identifier(&format!("chart-gallery.category.{group}"))
            .expect("group button");
        let r = control.bounds;
        driver
            .tap_point(r.x() + r.width() / 2., r.y() + r.height() / 2.)
            .expect("browse category");
        let ir = driver.harness.last_ir.as_ref().unwrap();
        let mut buttons = ir
            .nodes
            .values()
            .filter_map(|node| {
                let Op::Semantics(sem) = &node.op else {
                    return None;
                };
                sem.identifier
                    .as_deref()?
                    .strip_prefix("chart-gallery.select.expanded.")
            })
            .collect::<Vec<_>>();
        // The overview link is the only persistent entry. Also count any
        // off-screen rows: hiding a fully built catalogue isn't enough.
        buttons.sort_unstable();
        let mut expected = (0..CATEGORIES[group].charts.len())
            .map(|index| format!("{group}.{index}"))
            .collect::<Vec<_>>();
        expected.push(format!("{}.0", crate::state::SHOWCASE_CATEGORY));
        expected.sort_unstable();
        assert_eq!(buttons, expected);
        assert!(driver.find_text("Foundational: Line & Bar").is_some());
    }
}

fn chromatic(color: &Color) -> bool {
    let Color { r, g, b, a } = *color;
    a > 32 && r.max(g).max(b) - r.min(g).min(b) > 46
}

fn colored(fill: &Fill) -> bool {
    matches!(fill, Fill::Solid(color) if chromatic(color))
}

// Our fixtures deliberately use saturated series colors against neutral
// frames. Exclude gridlines, axis labels, legend swatches and background.
fn data_marks(list: &DisplayList, words: bool) -> usize {
    list.ops
        .iter()
        .map(|op| match op {
            DisplayOp::DrawRect {
                rect,
                fill: Some(fill),
                ..
            } if colored(fill) && rect.y() >= 48.0 && rect.width() * rect.height() > 12.0 => 1,
            DisplayOp::DrawText { color, size, .. }
                if words && *size > 14.0 && chromatic(color) =>
            {
                1
            }
            DisplayOp::DrawPath {
                path, fill, stroke, ..
            } => {
                assert!(
                    !path.contains("NaN") && !path.contains("inf"),
                    "non-finite coordinates: {path}"
                );
                usize::from(
                    !path.is_empty()
                        && (fill.as_ref().is_some_and(colored)
                            || stroke
                                .as_ref()
                                .is_some_and(|s| s.width > 0.0 && colored(&s.fill))),
                )
            }
            DisplayOp::CachedScene { list, .. } => data_marks(list, words),
            _ => 0,
        })
        .sum()
}

fn check_frame(category: usize, index: usize, title: &str, scene: bool) -> bool {
    let mut app = TestHarness::new_with_mock_measurer(GalleryState {
        selected_category: category,
        selected_chart: index,
        ..GalleryState::default()
    })
    .with_root_widget(SelectedChart::new(1.0));
    app.env.viewport_size = LayoutSize::new(1100.0, 720.0);
    app.pump().unwrap_or_else(|e| panic!("{title}: {e}"));
    let list = app.get_last_display_list().unwrap();
    if scene {
        let ir = app.last_ir.as_ref().unwrap();
        let snapshot = app.last_snapshot.as_ref().unwrap();
        let surface = ir.nodes.iter().find_map(|(id, node)| match &node.op {
            Op::Layout(LayoutOp::Embed {
                kind: EmbedKind::Custom(bytes),
                ..
            }) => Some((id, bytes)),
            _ => None,
        });
        let (id, bytes) = surface.unwrap_or_else(|| panic!("{title}: missing 3D embed"));
        let rect = snapshot.get_node_rect(*id).unwrap();
        assert!(
            rect.width() > 0.0 && rect.height() > 0.0,
            "{title}: {rect:?}"
        );
        let packet =
            fission::three_d::decode_legacy_render_packet(bytes, rect.width(), rect.height())
                .unwrap();
        assert!(
            packet.prepared.is_renderable() && !packet.prepared.draws.is_empty(),
            "{title}: no scene objects"
        );
        list.ops
            .iter()
            .any(|op| matches!(op, DisplayOp::DrawSurface { .. }))
    } else {
        data_marks(&list, title == "Wordcloud") > 0
    }
}

#[test]
fn every_gallery_entry_draws_a_series_or_sized_scene() {
    let mut missing = vec![];
    for (group, category) in CATEGORIES.iter().enumerate() {
        for (index, title) in category.charts.iter().enumerate() {
            if !check_frame(group, index, title, group == 5 && index > 0) {
                missing.push(*title);
            }
        }
    }
    let mut slugs = HashSet::new();
    for (group, category) in DEEP_CATEGORIES.iter().enumerate() {
        for (index, meta) in category.charts.iter().enumerate() {
            assert!(slugs.insert(meta.slug), "duplicate slug {}", meta.slug);
            if !check_frame(
                group + DEEP_CATEGORY_OFFSET,
                index,
                meta.title,
                meta.scene(),
            ) {
                missing.push(meta.slug);
            }
        }
    }
    assert!(missing.is_empty(), "missing data marks: {missing:?}");
}

#[test]
fn empty_axes_title_and_background_are_not_data() {
    use fission::charts::Axis;
    let mut harness = TestHarness::new_with_mock_measurer(GalleryState::default())
        .with_root_widget(
            Chart::new()
                .title("No data")
                .x_axis(Axis::category(vec!["A", "B"]))
                .y_axis(Axis::value()),
        );
    harness.pump().unwrap();
    assert_eq!(
        data_marks(&harness.get_last_display_list().unwrap(), false),
        0
    );
}

#[path = "../tests/support/plots.rs"]
mod plots;

#[test]
fn the_plot_check_rejects_empty_scenes_and_colour_in_the_header_only() {
    let mut scene = [14, 20, 32, 255].repeat(480 * 320);
    assert!(!plots::visible_marks(480, 320, &scene));
    let series = [28, 166, 207, 255].repeat(480 * 320);
    assert!(!plots::visible_marks(480, 320, &series));
    let header = 4 * 480 * 44;
    scene[..header].copy_from_slice(&series[..header]);
    assert!(!plots::visible_marks(480, 320, &scene));
    // Sparse tree nodes are separated by neutral strokes. A lone swatch
    // still isn't enough, even if it is painted in the plot.
    for x in [44, 240] {
        for y in 148..158 {
            let start = 4 * (480 * y + x);
            scene[start..start + 32].copy_from_slice(&series[start..start + 32]);
        }
        assert_eq!(plots::visible_marks(480, 320, &scene), x == 240);
    }
    scene[header..]
        .chunks_exact_mut(4)
        .for_each(|p| p.copy_from_slice(&[14, 20, 32, 255]));
    let data = (4 * 480 * 180 + 500)..(4 * 480 * 180 + 1200);
    scene[data.clone()].copy_from_slice(&series[data]);
    assert!(plots::visible_marks(480, 320, &scene));
}

#[test]
fn every_documented_plot_renders_visible_data() -> anyhow::Result<()> {
    use crate::charts::DocChart;
    use fission::shell::offscreen::OffscreenRenderer;
    let mut renderer = OffscreenRenderer::new();
    let mut missing = vec![];
    let mut painted = 0;
    let mut scenes = 0;
    let env = fission::prelude::Env::default();
    let state = GalleryState::default();
    for (slug, scene) in plots::reference_pages() {
        let view = DocChart::new(slug.clone(), 540.0, 360.0, 1.0);
        if scene {
            // Software snapshots don't support host surfaces. Check the actual
            // packet here. live_e2e checks the rendered texture on a GPU.
            let mut app = TestHarness::new_with_mock_measurer(state.clone()).with_root_widget(view);
            app.env.viewport_size = LayoutSize::new(540.0, 360.0);
            app.pump()?;
            let payload = app
                .last_ir
                .as_ref()
                .unwrap()
                .nodes
                .values()
                .find_map(|node| match &node.op {
                    Op::Layout(LayoutOp::Embed {
                        kind: EmbedKind::Custom(bytes),
                        ..
                    }) => Some(bytes),
                    _ => None,
                })
                .unwrap_or_else(|| panic!("{slug}: missing surface"));
            let packet =
                fission::three_d::decode_legacy_render_packet(payload, 540.0, 360.0).unwrap();
            assert!(
                packet.prepared.is_renderable() && !packet.prepared.draws.is_empty(),
                "{slug}"
            );
            if let Some(output) = std::env::var_os("FISSION_CHART_PACKETS") {
                std::fs::write(
                    std::path::PathBuf::from(output).join(format!("{slug}.scene")),
                    payload,
                )?;
            }
            scenes += 1;
        } else {
            let frame = renderer.render(view, &state, &env, LayoutSize::new(540.0, 360.0), 1.0)?;
            if !plots::visible_marks(frame.width, frame.height, &frame.rgba) {
                missing.push(slug);
            }
            painted += 1;
        }
    }
    assert!(painted > 0 && scenes > 0);
    eprintln!("checked {painted} painted plots and {scenes} scene packets");
    assert!(
        missing.is_empty(),
        "blank or missing reference plots: {missing:?}"
    );
    Ok(())
}
