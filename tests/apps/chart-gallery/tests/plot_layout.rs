//! A plot can emit valid paths while its positioned children have a zero-width
//! layout. Check the actual gallery, including the sidebar, controls and scroll.
use chart_gallery::{GalleryApp, GalleryState};
use fission::layout::{LayoutRect, LayoutSize};
use fission_test::{op_text, prelude::*};

fn bounds(app: &TestHarness<GalleryState>, select: impl Fn(&Op) -> bool) -> LayoutRect {
    let ir = app.last_ir.as_ref().unwrap();
    let snapshot = app.last_snapshot.as_ref().unwrap();
    let matching = ir
        .nodes
        .iter()
        .find(|(_, node)| select(&node.op))
        .expect("plot node");
    snapshot.get_node_rect(*matching.0).expect("plot layout")
}

#[test]
fn the_plot_and_its_last_category_fit_on_the_first_frame_after_each_resize() {
    let mut gallery = TestHarness::new(GalleryState::default()).with_root_widget(GalleryApp);
    for width in [1280., 1024., 940., 900., 899., 390., 320., 900., 1280.] {
        gallery.env.viewport_size = LayoutSize::new(width, 900.);
        gallery.pump().expect("gallery layout");
        let chart = bounds(&gallery, |op| {
            matches!(op, Op::Semantics(s)
            if s.label.as_deref() == Some("Foundational: Line & Bar"))
        });
        let title = bounds(&gallery, |op| {
            op_text(op).as_deref() == Some("Foundational: Line & Bar")
        });
        let sunday = bounds(&gallery, |op| op_text(op).as_deref() == Some("Sun"));
        assert!(
            chart.width() >= width * 0.55 && chart.right() <= width && chart.height() > 200.,
            "missing chart at {width}: {chart:?}"
        );
        assert!(
            title.width() > 100. && title.x() >= chart.x() && title.right() <= chart.right() + 1.,
            "title at {width}: {title:?} in {chart:?}"
        );
        assert!(
            sunday.width() > 0.
                && sunday.x() > chart.x() + chart.width() * 0.5
                && sunday.x() < chart.right(),
            "last category at {width}: {sunday:?} in {chart:?}"
        );
    }
}

#[test]
fn an_unsized_standalone_chart_uses_the_current_viewport_not_a_gallery_gutter() {
    use fission::charts::{Axis, BarSeries, Chart};
    let chart = Chart::new()
        .title("Unreserved width")
        .x_axis(Axis::category(vec!["First", "Second", "Third", "Last"]))
        .y_axis(Axis::value())
        .series(vec![BarSeries::new("Time")
            .data(vec![14., 28., 9., 7.])
            .into()]);
    let mut scene = TestHarness::new(GalleryState::default()).with_root_widget(chart);
    for width in [820., 390., 1060., 320.] {
        scene.env.viewport_size = LayoutSize::new(width, 420.);
        scene.pump().expect("responsive chart");
        let last = bounds(&scene, |op| op_text(op).as_deref() == Some("Last"));
        assert!(
            last.width() > 0. && last.x() >= width * 0.65 && last.right() <= width + 1.,
            "last category was not in the last third at {width}: {last:?}"
        );
    }
}

#[test]
fn donut_labels_stay_inside_the_chart_but_outside_the_slices() {
    use fission::charts::{Chart, Grid, PieSeries};
    let data = [
        ("Search Engine", 1048.),
        ("Direct", 735.),
        ("Email", 580.),
        ("Union Ads", 484.),
        ("Video Ads", 300.),
    ];
    let chart = Chart::new()
        .grid(Grid {
            left: Some(50.),
            right: Some(20.),
            top: Some(60.),
            bottom: Some(60.),
            ..Grid::default()
        })
        .series(vec![PieSeries::new("Access Source")
            .inner_radius(52.)
            .data(data.to_vec())
            .into()]);
    let mut scene = TestHarness::new(GalleryState::default()).with_root_widget(chart);
    for width in [358., 288., 820.] {
        scene.env.viewport_size = LayoutSize::new(width, 520.);
        scene.pump().expect("donut labels");
        let cx = 50. + (width - 70.) * 0.45;
        let cy = 60. + 400. * 0.52;
        let radius = (width - 70.).min(400.) * 0.38;
        for (name, _) in data {
            let rect = bounds(&scene, |op| op_text(op).as_deref() == Some(name));
            let x = cx.clamp(rect.x(), rect.right());
            let y = f32::clamp(cy, rect.y(), rect.bottom());
            assert!(
                rect.x() >= 0.
                    && rect.right() <= width + 0.5
                    && (x - cx).hypot(y - cy) >= radius + 3.,
                "{name} at {width}: {rect:?} touches the edge or the pie"
            );
        }
    }
}

#[test]
fn narrow_funnel_stages_have_readable_labels_outside_the_outline() {
    use fission::charts::{Chart, FunnelSeries, Grid};
    let chart = Chart::new()
        .grid(Grid {
            left: Some(20.),
            right: Some(20.),
            ..Grid::default()
        })
        .series(vec![FunnelSeries::new("Applicants")
            .data(vec![("Applied", 150.), ("Offered", 9.), ("Accepted", 7.)])
            .into()]);
    let mut scene = TestHarness::new(GalleryState::default()).with_root_widget(chart);
    for width in [820., 320.] {
        scene.env.viewport_size = LayoutSize::new(width, 420.);
        scene.pump().expect("funnel labels");
        let applied = bounds(&scene, |op| op_text(op).as_deref() == Some("Applied"));
        let accepted = bounds(&scene, |op| op_text(op).as_deref() == Some("Accepted"));
        let center = width * 0.5;
        assert!(
            (applied.x() + applied.width() * 0.5 - center).abs() <= 2.,
            "{applied:?}"
        );
        assert!(
            accepted.x() > center + (width - 40.) * (8. / 150.) * 0.5 && accepted.right() < width,
            "{accepted:?}"
        );
    }
}
