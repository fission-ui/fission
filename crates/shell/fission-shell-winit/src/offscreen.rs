//! Static Fission snapshots for native hosts that do not own a window.
//!
//! The snapshot uses the ordinary component build scope, layout and software
//! renderer. It does not start an application, dispatch actions, run effects
//! or advance animations.

use anyhow::{anyhow, ensure, Result};
use fission_core::authoring::{BuildCtx, LoweringContext};
use fission_core::ui::Column;
use fission_core::{
    Env, GlobalState, RuntimeState, ScrollStateMap, View, ViewportStateMap, Widget,
};
use fission_ir::{CoreIR, LayoutOp, Op, WidgetId};
use fission_layout::{LayoutEngine, LayoutPoint, LayoutRect, LayoutSize, LayoutSnapshot};
use fission_render_vello::{cpu::CpuRenderer, VelloTextMeasurer};
use fission_theme::{fonts, PackagedFont};
use std::sync::{Arc, Mutex};

use crate::Pipeline;

const MAX_EDGE: u32 = 8_192;
const MAX_PIXELS: u64 = 16 * 1024 * 1024;
const TRANSPARENT: fission_render::Color = fission_render::Color {
    r: 0,
    g: 0,
    b: 0,
    a: 0,
};

/// One transparent, premultiplied RGBA8 snapshot and its picking geometry.
pub struct Picture {
    /// Width in device pixels.
    pub width: u32,
    /// Height in device pixels.
    pub height: u32,
    /// Pixels in row-major order, with four bytes per pixel.
    pub rgba: Vec<u8>,
    /// Descriptive layout rectangles for named semantic nodes, in device pixels.
    ///
    /// These are clipped to the picture bounds, not to nested clips or
    /// occluders, and do not account for transforms. They may overlap or
    /// include non-actionable elements. Use [`Self::hit_test`] for picking.
    pub hits: Vec<(String, LayoutRect)>,
    picking: SnapshotPicking,
}

struct SnapshotPicking {
    ir: CoreIR,
    layout: LayoutSnapshot,
    scroll: ScrollStateMap,
    viewport: ViewportStateMap,
    bounds: LayoutRect,
    scale: f64,
}

impl Picture {
    /// Picks a point in device pixels using Fission's normal hit testing.
    ///
    /// Returns the nearest identified semantic node on the picked node's
    /// ancestor path. A result is an identifier, not an action dispatch or
    /// a guarantee that the node is actionable.
    pub fn hit_test(&self, x: f64, y: f64) -> Option<&str> {
        let picking = &self.picking;
        if !(0.0..f64::from(picking.bounds.width()) * picking.scale).contains(&x)
            || !(0.0..f64::from(picking.bounds.height()) * picking.scale).contains(&y)
        {
            return None;
        }
        let point = LayoutPoint::new((x / picking.scale) as f32, (y / picking.scale) as f32);
        if !picking.bounds.contains(point) {
            return None;
        }
        let hit = fission_core::hit_test::hit_test_with_viewports(
            &picking.ir,
            &picking.layout,
            &picking.scroll,
            &picking.viewport,
            point,
        )?;
        let mut current = Some(hit);
        while let Some(id) = current {
            let node = picking.ir.nodes.get(&id)?;
            if let Op::Semantics(semantics) = &node.op {
                if let Some(identifier) = semantics.identifier.as_deref() {
                    return Some(identifier);
                }
            }
            current = node.parent;
        }
        None
    }
}

/// Reusable native software renderer for single-frame snapshots.
pub struct OffscreenRenderer {
    measurer: Arc<VelloTextMeasurer>,
    renderer: CpuRenderer,
}

impl OffscreenRenderer {
    /// Creates a renderer with Fission's default packaged fonts.
    pub fn new() -> Self {
        Self::with_fonts(&[])
    }

    /// Adds the app's packaged fonts to the shared layout and paint font set.
    pub fn with_fonts(extra: &'static [PackagedFont]) -> Self {
        let font_context = Arc::new(Mutex::new(crate::build_font_context()));
        let measurer = Arc::new(VelloTextMeasurer::new_with_default_family(
            font_context,
            fonts::DEFAULT_FONT_FAMILY,
        ));
        crate::register_packaged_fonts(&measurer, fonts::default_font_faces());
        crate::register_packaged_fonts(&measurer, extra);
        Self {
            measurer,
            renderer: CpuRenderer::new(),
        }
    }

    /// Renders an authored component with the given state and environment.
    ///
    /// Pass the component itself, without converting it to a widget first.
    /// The viewport's height is the maximum logical height. Output retains
    /// the specified width and clips to the laid-out content's height,
    /// including padding. An empty view yields one transparent pixel row.
    ///
    /// Dimensions and scale must be finite and positive. The maximum
    /// viewport must fit 8,192 logical points and device pixels per edge,
    /// and 16,777,216 device pixels total.
    /// Portals and embedded host surfaces are not supported.
    pub fn render<S, W>(
        &mut self,
        view: W,
        state: &S,
        env: &Env,
        viewport: LayoutSize,
        scale: f64,
    ) -> Result<Picture>
    where
        S: GlobalState,
        W: Into<Widget>,
    {
        let pixel_width = validate_viewport(viewport, scale)?;
        let mut env = env.clone();
        let measurer: Arc<dyn fission_layout::TextMeasurer> = self.measurer.clone();
        env.viewport_size = viewport;
        env.measurer = Some(measurer.clone());
        env.window_insets = Default::default();

        let mut runtime = RuntimeState::default();
        let root_id = WidgetId::explicit("fission.offscreen");
        let scope = View::new(state, &runtime, &env, None);
        let mut build = BuildCtx::new();
        let content =
            fission_core::build::enter_with_root(&mut build, &scope, root_id, || view.into());
        let content = fission_core::internal::resolve_widget_identities_owned(content, root_id);
        ensure!(
            build.take_portals().is_empty(),
            "offscreen snapshots do not mount portals"
        );

        // The layout engine sizes a root to the viewport. The child of this
        // sizing column retains the authored content's own bounded extent.
        let root: Widget = Column::default().children(vec![content]).into();
        let mut lowering = LoweringContext::new(&env, &runtime, Some(&measurer), None);
        let root = fission_core::internal::lower_widget_with_root_owned(
            root,
            &mut lowering,
            fission_core::internal::shell_root_id(root_id),
        );
        lowering.set_root(root);
        let ir = lowering.into_ir();
        ensure!(
            !ir.nodes
                .values()
                .any(|node| matches!(node.op, Op::Layout(LayoutOp::Embed { .. }))),
            "offscreen snapshots do not render embedded host surfaces"
        );
        let content_root = ir
            .nodes
            .get(&root)
            .and_then(|node| node.children.first())
            .copied()
            .ok_or_else(|| anyhow!("missing offscreen content root"))?;

        runtime.viewport.reconcile(&ir);
        let mut pipeline = Pipeline::new();
        pipeline.replace_ir(ir, &env);
        pipeline.set_viewport_state(&runtime.viewport);
        pipeline.ensure_layout(
            LayoutRect::new(0.0, 0.0, viewport.width, viewport.height),
            &mut LayoutEngine::new().with_measurer(measurer),
            &runtime.scroll,
        )?;
        let content_bottom = pipeline
            .last_snapshot
            .as_ref()
            .and_then(|layout| layout.get_node_rect(content_root))
            .ok_or_else(|| anyhow!("missing offscreen content layout"))?
            .bottom();
        ensure!(
            content_bottom.is_finite(),
            "offscreen content height is not finite"
        );
        let height = content_bottom.clamp(0.0, viewport.height);
        let pixel_height = scaled_extent(height, scale)?.max(1);
        let crop = LayoutSize::new(viewport.width, height);
        pipeline.prepare_current(
            crop,
            viewport,
            false,
            &runtime.scroll,
            &runtime.motion,
            &runtime.video,
            &runtime.web,
        )?;
        let scene = pipeline
            .retained_scene()
            .ok_or_else(|| anyhow!("missing offscreen scene"))?;
        let rgba = self.renderer.render_to_rgba8(
            scene,
            pixel_width,
            pixel_height,
            TRANSPARENT,
            scale,
            self.measurer.clone(),
        )?;

        let picking = SnapshotPicking {
            ir: pipeline
                .prev_ir
                .take()
                .ok_or_else(|| anyhow!("missing offscreen IR"))?,
            layout: pipeline
                .last_snapshot
                .take()
                .ok_or_else(|| anyhow!("missing offscreen layout"))?,
            scroll: runtime.scroll,
            viewport: runtime.viewport,
            bounds: LayoutRect::new(0.0, 0.0, crop.width, crop.height),
            scale,
        };
        Ok(Picture {
            width: pixel_width,
            height: pixel_height,
            rgba,
            hits: described_rectangles(&picking),
            picking,
        })
    }
}

impl Default for OffscreenRenderer {
    fn default() -> Self {
        Self::new()
    }
}

fn validate_viewport(viewport: LayoutSize, scale: f64) -> Result<u32> {
    let positive_extent = |value: f32| value.is_finite() && value > 0.0 && value <= MAX_EDGE as f32;
    ensure!(
        positive_extent(viewport.width) && positive_extent(viewport.height),
        "offscreen viewport dimensions must be in (0, {MAX_EDGE}] logical points"
    );
    ensure!(
        scale.is_finite() && scale > 0.0 && (scale as f32).is_finite() && scale as f32 > 0.0,
        "offscreen scale must be finite, positive, and representable as f32"
    );
    let width = scaled_extent(viewport.width, scale)?;
    let height = scaled_extent(viewport.height, scale)?;
    ensure!(
        u64::from(width) * u64::from(height) <= MAX_PIXELS,
        "offscreen viewport exceeds the {MAX_PIXELS}-pixel limit"
    );
    Ok(width)
}

fn scaled_extent(logical: f32, scale: f64) -> Result<u32> {
    let pixels = (f64::from(logical) * scale).ceil();
    ensure!(
        pixels <= f64::from(MAX_EDGE),
        "offscreen viewport exceeds {MAX_EDGE} pixels on an edge"
    );
    Ok(pixels as u32)
}

fn described_rectangles(picking: &SnapshotPicking) -> Vec<(String, LayoutRect)> {
    let mut hits = picking
        .ir
        .nodes
        .values()
        .filter_map(|node| {
            let Op::Semantics(semantics) = &node.op else {
                return None;
            };
            let identifier = semantics.identifier.as_ref()?;
            let target = crate::semantic_records::layout_target_for_semantic(
                &picking.ir,
                &picking.layout,
                node.id,
            )?;
            let rect = picking.layout.get_node_rect(target)?;
            let left = rect.x().max(0.0);
            let top = rect.y().max(0.0);
            let width = rect.right().min(picking.bounds.width()) - left;
            let height = rect.bottom().min(picking.bounds.height()) - top;
            let scale = picking.scale as f32;
            (width > 0.0 && height > 0.0).then(|| {
                (
                    identifier.clone(),
                    LayoutRect::new(left * scale, top * scale, width * scale, height * scale),
                )
            })
        })
        .collect::<Vec<_>>();
    hits.sort_by(|a, b| {
        a.0.cmp(&b.0)
            .then(a.1.y().total_cmp(&b.1.y()))
            .then(a.1.x().total_cmp(&b.1.x()))
            .then(a.1.height().total_cmp(&b.1.height()))
            .then(a.1.width().total_cmp(&b.1.width()))
    });
    hits
}

#[cfg(test)]
mod tests {
    use super::*;
    use fission_core::ui::widgets::Clip;
    use fission_core::ui::{Container, Positioned, SemanticsRegion, Spacer, ZStack};
    use fission_ir::op::Color;

    #[derive(Debug)]
    struct CardState {
        height: f32,
    }
    impl GlobalState for CardState {}

    struct Card;

    impl From<Card> for Widget {
        fn from(_: Card) -> Self {
            let (_, view) = fission_core::build::current::<CardState>();
            assert_eq!(view.env().viewport_size.width, 100.0);
            Container {
                child: Some(named_box("card", 40.0, view.state().height, Color::RED)),
                padding: [10.0; 4],
                ..Default::default()
            }
            .into()
        }
    }

    fn named_box(name: &str, width: f32, height: f32, color: Color) -> Widget {
        SemanticsRegion::new(
            Container {
                width: Some(width),
                height: Some(height),
                ..Default::default()
            }
            .bg(color),
        )
        .identifier(name)
        .into()
    }

    fn pixel(picture: &Picture, x: u32, y: u32) -> &[u8] {
        let index = ((y * picture.width + x) * 4) as usize;
        &picture.rgba[index..index + 4]
    }

    #[test]
    fn builds_typed_view_with_state_and_keeps_padding_when_cropped() {
        let picture = OffscreenRenderer::new()
            .render(
                Card,
                &CardState { height: 20.0 },
                &Env::default(),
                LayoutSize::new(100.0, 500.0),
                2.0,
            )
            .unwrap();
        assert_eq!((picture.width, picture.height), (200, 80));
        assert_eq!(pixel(&picture, 1, 1), [0, 0, 0, 0]);
        assert_eq!(pixel(&picture, 40, 40), [255, 0, 0, 255]);
        assert_eq!(
            picture.hits,
            vec![("card".into(), LayoutRect::new(20.0, 20.0, 80.0, 40.0))]
        );
        assert_eq!(picture.hit_test(40.0, 40.0), Some("card"));
        assert_eq!(picture.hit_test(1.0, 1.0), None);
    }

    #[test]
    fn maximum_height_is_not_discarded_and_picking_follows_paint_order() {
        let view = ZStack::default().children(vec![
            named_box("back", 40.0, 40.0, Color::RED),
            named_box("front", 20.0, 40.0, Color::BLUE),
        ]);
        let picture = OffscreenRenderer::new()
            .render(view, &(), &Env::default(), LayoutSize::new(40.0, 40.0), 1.0)
            .unwrap();
        assert_eq!((picture.width, picture.height), (40, 40));
        assert_eq!(pixel(&picture, 5, 39), [0, 0, 255, 255]);
        assert_eq!(picture.hit_test(5.0, 39.0), Some("front"));
        assert_eq!(picture.hit_test(5.0, 40.0), None);
        assert_eq!(picture.hit_test(f64::NAN, 5.0), None);
        assert_eq!(picture.hit_test(-f64::MIN_POSITIVE, 5.0), None);
    }

    #[test]
    fn picking_respects_the_same_nested_clip_as_paint() {
        let front = Clip::new(Container {
            width: Some(20.0),
            height: Some(20.0),
            child: Some(
                Positioned {
                    left: Some(0.0),
                    top: Some(10.0),
                    width: Some(20.0),
                    height: Some(20.0),
                    child: Some(named_box("front", 20.0, 20.0, Color::BLUE)),
                    ..Default::default()
                }
                .into(),
            ),
            ..Default::default()
        });
        let view = ZStack::default().children(vec![
            named_box("back", 40.0, 40.0, Color::RED),
            front.into(),
        ]);
        let picture = OffscreenRenderer::new()
            .render(view, &(), &Env::default(), LayoutSize::new(40.0, 40.0), 1.0)
            .unwrap();
        assert_eq!(pixel(&picture, 5, 15), [0, 0, 255, 255]);
        assert_eq!(picture.hit_test(5.0, 15.0), Some("front"));
        assert_eq!(pixel(&picture, 5, 25), [255, 0, 0, 255]);
        assert_eq!(picture.hit_test(5.0, 25.0), Some("back"));
    }

    #[test]
    fn blank_snapshot_has_one_transparent_row() {
        let picture = OffscreenRenderer::new()
            .render(
                Spacer::default(),
                &(),
                &Env::default(),
                LayoutSize::new(16.0, 30.0),
                1.0,
            )
            .unwrap();
        assert_eq!((picture.width, picture.height), (16, 1));
        assert!(picture.rgba.iter().all(|&channel| channel == 0));
        assert!(picture.hits.is_empty());
        assert_eq!(picture.hit_test(0.0, 0.0), None);
    }

    #[test]
    fn rejects_invalid_and_oversized_viewports_before_rendering() {
        for invalid in [0.0, -1.0, f32::NAN, f32::INFINITY, 100_000.0] {
            assert!(validate_viewport(LayoutSize::new(10.0, invalid), 1.0).is_err());
        }
        for invalid in [0.0, -1.0, f64::NAN, f64::INFINITY, f64::MAX] {
            assert!(validate_viewport(LayoutSize::new(10.0, 10.0), invalid).is_err());
        }
        assert!(validate_viewport(LayoutSize::new(4097.0, 4096.0), 1.0).is_err());
        assert!(validate_viewport(LayoutSize::new(100.0, 10.0), 700.0).is_err());
        assert!(validate_viewport(LayoutSize::new(100.0, 0.5), 1.0).is_ok());
    }
}
