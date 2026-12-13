use fission::layout::LayoutSize;
use fission::op::Color;
use fission::render::Fill;
use fission::widgets::ProgressBar;
use fission_test::prelude::*;

fn painted_width(list: &DisplayList, color: Color) -> f32 {
    list.ops
        .iter()
        .map(|op| match op {
            DisplayOp::DrawRect {
                rect,
                fill: Some(Fill::Solid(c)),
                ..
            } if [c.r, c.g, c.b, c.a] == [color.r, color.g, color.b, color.a] => {
                assert!(rect.height() > 0.0);
                assert_eq!(
                    rect.x(),
                    0.0,
                    "progress should start at the leading edge, not the centre"
                );
                rect.width()
            }
            DisplayOp::CachedScene { list, .. } => painted_width(list, color),
            _ => 0.0,
        })
        .sum()
}

#[test]
fn progress_paints_its_track_and_fraction_after_a_resize() -> anyhow::Result<()> {
    for (value, fraction) in [(-0.2, 0.0), (0.25, 0.25), (1.0, 1.0), (1.5, 1.0)] {
        let mut harness = TestHarness::new_with_mock_measurer(()).with_root_widget(ProgressBar {
            value,
            label: Some("Steps complete".into()),
        });
        let track = Color {
            r: 221,
            g: 225,
            b: 227,
            a: 255,
        };
        let bar = Color {
            r: 19,
            g: 141,
            b: 122,
            a: 255,
        };
        let theme = &mut harness.env.theme.components_mut().progress;
        theme.track_style.background = Some(fission::op::Fill::Solid(track));
        theme.fill_style.background = Some(fission::op::Fill::Solid(bar));
        for width in [800.0, 320.0] {
            harness.env.viewport_size = LayoutSize::new(width, 120.0);
            harness.pump()?;
            let frame = harness.get_last_display_list().unwrap();
            assert_eq!(painted_width(&frame, track), width, "track at {value}");
            assert_eq!(
                painted_width(&frame, bar),
                width * fraction,
                "fill at {value}"
            );
        }
    }
    Ok(())
}
