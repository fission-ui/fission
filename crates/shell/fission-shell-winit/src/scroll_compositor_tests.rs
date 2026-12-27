use super::{headless_device, read_rgba, texture};
use crate::compositor::TextureLayerCompositor;
use crate::pipeline::Pipeline;
use fission_core::{Env, ScrollStateMap};
use fission_ir::op::{Color, Fill};
use fission_ir::{CoreIR, FlexDirection, LayoutOp, Op, PaintOp, WidgetId};
use fission_layout::{LayoutNodeGeometry, LayoutRect, LayoutSize, LayoutSnapshot};
use fission_render_vello::{gpu::GpuSceneRenderer, parley::FontContext, VelloTextMeasurer};
use std::sync::{Arc, Mutex};
use wgpu::TextureFormat;

const OUTER: WidgetId = WidgetId::from_u128(10);
const INNER: WidgetId = WidgetId::from_u128(11);

fn pane(direction: FlexDirection, bars: bool) -> Op {
    Op::Layout(LayoutOp::Scroll {
        direction,
        show_scrollbar: bars,
        width: None,
        height: None,
        min_width: None,
        max_width: None,
        min_height: None,
        max_height: None,
        padding: [0.0; 4],
        flex_grow: 0.0,
        flex_shrink: 0.0,
    })
}

// Use fixed geometry so the pixel oracle exercises the real retained plan
// without relying on the layout engine's choice of flex sizing.
fn nested_scroll_pipeline(size: LayoutSize, bars: bool) -> Pipeline {
    let mut ir = CoreIR::new();
    let mut snapshot = LayoutSnapshot::new(size);
    let mut block = |id, rect: LayoutRect, r, g, b, a| {
        let id = WidgetId::from_u128(id);
        ir.add_node(
            id,
            Op::Paint(PaintOp::DrawRect {
                fill: Some(Fill::Solid(Color { r, g, b, a })),
                stroke: None,
                corner_radius: 0.0,
                shadow: None,
                corner_radii: None,
                border_sides: None,
            }),
            vec![],
        );
        snapshot.nodes.insert(
            id,
            LayoutNodeGeometry {
                rect,
                content_size: rect.size,
            },
        );
        id
    };
    let first = block(1, LayoutRect::new(8.25, 8.5, 63.5, 27.25), 255, 0, 0, 255);
    let last = block(2, LayoutRect::new(8.0, 72.0, 64.0, 24.0), 0, 0, 255, 255);
    let left = block(3, LayoutRect::new(16.0, 40.0, 32.0, 24.0), 0, 255, 0, 255);
    let right = block(4, LayoutRect::new(48.0, 40.0, 32.0, 24.0), 180, 0, 220, 128);
    ir.add_node(INNER, pane(FlexDirection::Row, bars), vec![left, right]);
    ir.add_node(
        OUTER,
        pane(FlexDirection::Column, bars),
        vec![first, INNER, last],
    );
    ir.set_root(OUTER);
    snapshot.nodes.insert(
        INNER,
        LayoutNodeGeometry {
            rect: LayoutRect::new(16.0, 40.0, 32.0, 24.0),
            content_size: LayoutSize::new(64.0, 24.0),
        },
    );
    snapshot.nodes.insert(
        OUTER,
        LayoutNodeGeometry {
            rect: LayoutRect::new(8.0, 8.0, 64.0, 48.0),
            content_size: LayoutSize::new(64.0, 88.0),
        },
    );
    let mut pipeline = Pipeline::new();
    pipeline.replace_ir(ir, &Env::default());
    pipeline.last_snapshot = Some(snapshot);
    pipeline
}

#[test]
fn fractional_offsets_snap_only_the_cached_translation_at_the_current_scale() {
    let size = LayoutSize::new(96.0, 80.0);
    let mut pipeline = nested_scroll_pipeline(size, false);
    let mut scroll = ScrollStateMap::default();
    for (offset, scale, expected) in [(12.6, 1.0, -13.0), (12.6, 2.0, -12.5), (21.2, 2.0, -21.0)] {
        scroll.set_offset(OUTER, offset);
        pipeline
            .prepare_current(
                size,
                size,
                false,
                &scroll,
                &Default::default(),
                &Default::default(),
                &Default::default(),
            )
            .unwrap();
        let viewport = &pipeline.texture_compositor_plans_at_scale(scale)[0];
        let content = &viewport.children[0];
        assert_eq!(content.transform.unwrap()[13], expected);
        assert_eq!(scroll.get_offset(OUTER), offset);
    }
}

#[test]
fn nested_scroll_textures_match_direct_gpu_rendering_and_reuse_content() {
    let (device, queue) = headless_device();
    let format = TextureFormat::Rgba8Unorm;
    let mut renderer = GpuSceneRenderer::new(&device, &queue, format);
    let measurer = Arc::new(VelloTextMeasurer::new(Arc::new(Mutex::new(
        FontContext::new(),
    ))));
    let size = LayoutSize::new(96.0, 80.0);
    for (scale, bars) in [(1.0, false), (2.0, true)] {
        let mut pipeline = nested_scroll_pipeline(size, bars);
        let mut compositor = TextureLayerCompositor::new(&device, format);
        let (width, height) = ((96.0 * scale) as u32, (80.0 * scale) as u32);
        let direct = texture(&device, width, height, format);
        let cached = texture(&device, width, height, format);
        for (frame, (x, y)) in [
            (0.0, 0.0),
            (0.0, 24.0),
            (32.0, 24.0),
            (16.0, 40.0),
            (0.0, 0.0),
        ]
        .into_iter()
        .enumerate()
        {
            let mut scroll = ScrollStateMap::default();
            scroll.set_offset(INNER, x);
            scroll.set_offset(OUTER, y);
            pipeline
                .prepare_current(
                    size,
                    size,
                    false,
                    &scroll,
                    &Default::default(),
                    &Default::default(),
                    &Default::default(),
                )
                .unwrap();
            renderer
                .render(
                    &device,
                    &queue,
                    pipeline.retained_scene().unwrap(),
                    measurer.clone(),
                    scale,
                    &direct.create_view(&Default::default()),
                    width,
                    height,
                    Some(fission_render::Color {
                        r: 255,
                        g: 255,
                        b: 255,
                        a: 255,
                    }),
                )
                .unwrap();
            let limit = device.limits().max_texture_dimension_2d;
            let budget = compositor.texture_budget_bytes();
            assert!(
                crate::compositor_plans_for_frame(&mut pipeline, false, scale, limit, budget)
                    .is_empty()
            );
            assert!(
                crate::compositor_plans_for_frame(&mut pipeline, true, scale, 8, budget).is_empty()
            );
            assert!(
                crate::compositor_plans_for_frame(&mut pipeline, true, scale, limit, 0).is_empty()
            );
            let root = pipeline.texture_compositor_root_transform();
            let plans =
                crate::compositor_plans_for_frame(&mut pipeline, true, scale, limit, budget);
            assert!(!plans.is_empty(), "offsets must not bypass the compositor");
            let stats = compositor
                .render_layers(
                    &device,
                    &queue,
                    &mut renderer,
                    measurer.clone(),
                    scale,
                    width,
                    height,
                    root,
                    plans,
                    frame == 0,
                    wgpu::Color::WHITE,
                    &cached.create_view(&Default::default()),
                )
                .unwrap();
            let expected = read_rgba(&device, &queue, &direct);
            let actual = read_rgba(&device, &queue, &cached);
            assert_ne!(expected, vec![255; expected.len()]);
            let mismatches = actual
                .iter()
                .zip(&expected)
                .filter(|(a, b)| a.abs_diff(**b) > 2)
                .count();
            assert_eq!(
                mismatches, 0,
                "frame {frame}, scroll ({x}, {y}), scale {scale}"
            );
            if frame > 0 {
                let changed_bars = if !bars {
                    0
                } else if frame <= 2 {
                    1
                } else {
                    2
                };
                assert_eq!(
                    stats.rendered_layers, changed_bars,
                    "only moving bars need fresh pixels"
                );
            }
        }
    }
}
