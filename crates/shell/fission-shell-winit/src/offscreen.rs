//! Draw a Fission view into a picture, with no window, so a helper process
//! can show Fission UI in a floating window of its own (for example a card
//! that floats over another app). Fission's
//! desktop shell owns exactly one native window; this reuses its own
//! pipeline (lowering, layout, the retained scene) and its CPU renderer,
//! so the view is written once, with Fission widgets, for every platform.
//! Each platform then only shows the picture and reports where a click
//! landed: `hits` gives every element with a semantics identifier and its
//! rectangle, so a click maps back to a button.

use std::sync::{Arc, Mutex};

use anyhow::{anyhow, Result};
use fission_core::authoring::LoweringContext;
use fission_core::ui::Column;
use fission_core::{Env, RuntimeState, Widget};
use fission_ir::Op;
use fission_layout::{LayoutEngine, LayoutSize};
use fission_render::LayoutRect;
use fission_render_vello::VelloTextMeasurer;
use fission_theme::fonts;

use crate::Pipeline;

/// A drawn view: premultiplied RGBA8, `width` × `height` pixels, plus the
/// rectangle (in the same pixels) of every element with an identifier.
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    pub hits: Vec<(String, LayoutRect)>,
}

/// Draws Fission views off screen. Keep one per thread: it holds the font
/// collection, which is slow to build.
pub struct OffscreenRenderer {
    measurer: Arc<VelloTextMeasurer>,
    env: Env,
    state: RuntimeState,
}

impl OffscreenRenderer {
    /// Fission's own packaged fonts, the same set its desktop shell loads.
    pub fn new() -> Self {
        Self::with_fonts(&[])
    }

    /// Fission's own fonts plus the app's (`extra`), so a view can name
    /// the app's font family the way the app's own window does.
    pub fn with_fonts(extra: &'static [fission_theme::PackagedFont]) -> Self {
        let font_cx = Arc::new(Mutex::new(crate::build_font_context()));
        crate::register_packaged_fonts(&font_cx, fonts::default_font_faces());
        crate::register_packaged_fonts(&font_cx, extra);
        let measurer = Arc::new(VelloTextMeasurer::new_with_default_family(
            font_cx,
            fonts::DEFAULT_FONT_FAMILY,
        ));
        let env = Env::new(measurer.clone() as Arc<dyn fission_layout::TextMeasurer>);
        OffscreenRenderer {
            measurer,
            env,
            state: RuntimeState::default(),
        }
    }

    /// Lays `view` out in a `width` × `max_height` (logical px) area and
    /// draws it at `scale` (device pixels per logical px) over a
    /// transparent background. The picture is cropped to the view's own
    /// height, so a card that needs less than `max_height` gets no blank
    /// space under it.
    pub fn render(&self, view: Widget, width: f32, max_height: f32, scale: f64) -> Result<Picture> {
        let dyn_measurer: Arc<dyn fission_layout::TextMeasurer> = self.measurer.clone();
        // The layout root fills the whole area, so the view goes in a
        // column: there it takes its own height, padding included, and
        // that height is what the picture is cropped to.
        let view: Widget = Column::default().children(vec![view]).into();
        let ir = {
            let mut cx = LoweringContext::new(&self.env, &self.state, Some(&dyn_measurer), None);
            let root = fission_core::internal::lower_widget_with_root(
                &view,
                &mut cx,
                fission_core::internal::shell_root_id(fission_ir::WidgetId::explicit(
                    "fission.offscreen",
                )),
            );
            cx.set_root(root);
            cx.into_ir()
        };
        let mut pipeline = Pipeline::new();
        let _ = pipeline.replace_ir(ir, &self.env);
        let mut layout_engine = LayoutEngine::new().with_measurer(self.measurer.clone());
        pipeline.ensure_layout(
            LayoutRect::new(0.0, 0.0, width, max_height),
            &mut layout_engine,
            &self.state.scroll,
        )?;

        // The view's own height: the lowest bottom edge of anything laid out.
        let snapshot = pipeline
            .last_snapshot
            .as_ref()
            .ok_or_else(|| anyhow!("no layout"))?;
        let ir = pipeline.prev_ir.as_ref().ok_or_else(|| anyhow!("no IR"))?;
        let mut used_h: f32 = 0.0;
        for (id, geo) in &snapshot.nodes {
            if ir.nodes.contains_key(id) && geo.rect.height() < max_height {
                used_h = used_h.max(geo.rect.y() + geo.rect.height());
            }
        }
        let used_h = used_h.clamp(1.0, max_height);
        let mut hits = Vec::new();
        for (id, node) in &ir.nodes {
            if let Op::Semantics(sem) = &node.op {
                if let (Some(identifier), Some(geo)) =
                    (sem.identifier.as_ref(), snapshot.nodes.get(id))
                {
                    let r = geo.rect;
                    hits.push((
                        identifier.clone(),
                        LayoutRect::new(
                            r.x() * scale as f32,
                            r.y() * scale as f32,
                            r.width() * scale as f32,
                            r.height() * scale as f32,
                        ),
                    ));
                }
            }
        }

        let size = LayoutSize::new(width, used_h);
        pipeline.prepare_current(
            size,
            size,
            false,
            &self.state.scroll,
            &self.state.motion,
            &self.state.video,
            &self.state.web,
        )?;
        let scene = pipeline
            .retained_scene()
            .ok_or_else(|| anyhow!("nothing to draw"))?;
        let (pw, ph) = (
            (width as f64 * scale).ceil() as u32,
            (used_h as f64 * scale).ceil() as u32,
        );
        let rgba = fission_render_vello::cpu::render_to_rgba8(
            scene,
            pw,
            ph,
            fission_render::Color {
                r: 0,
                g: 0,
                b: 0,
                a: 0,
            },
            scale,
            self.measurer.clone(),
        )?;
        Ok(Picture {
            width: pw,
            height: ph,
            rgba,
            hits,
        })
    }
}

impl Default for OffscreenRenderer {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::OffscreenRenderer;
    use fission_core::ui::{Container, SemanticsRegion, Widget};
    use fission_ir::op::Color;

    #[test]
    fn draws_a_view_and_reports_where_its_identified_parts_are() {
        let button: Widget = SemanticsRegion::new(
            Container {
                width: Some(40.0),
                height: Some(20.0),
                ..Default::default()
            }
            .bg(Color {
                r: 255,
                g: 0,
                b: 0,
                a: 255,
            }),
        )
        .identifier("demo.button")
        .into();
        let view: Widget = Container {
            child: Some(button),
            padding: [10.0, 10.0, 10.0, 10.0],
            ..Default::default()
        }
        .into();
        let picture = OffscreenRenderer::new()
            .render(view, 100.0, 500.0, 2.0)
            .expect("renders");

        // Cropped to the view's own height (10 + 20 + 10), at 2x.
        assert_eq!((picture.width, picture.height), (200, 80));
        let alpha = |x: u32, y: u32| picture.rgba[((y * picture.width + x) * 4 + 3) as usize];
        assert_eq!(alpha(1, 1), 0, "the background stays transparent");
        assert_eq!(alpha(40, 40), 255, "the button is drawn");

        let (_, rect) = picture
            .hits
            .iter()
            .find(|(id, _)| id == "demo.button")
            .expect("the button is reported");
        assert_eq!(
            (rect.x(), rect.y(), rect.width(), rect.height()),
            (20.0, 20.0, 80.0, 40.0)
        );
    }
}
