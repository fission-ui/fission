use super::*;
use fission_render::{RenderScene, Renderer};

impl<'a> Renderer for VelloRenderer<'a> {
    fn render_scene(&mut self, scene: &RenderScene) -> Result<()> {
        #[cfg(target_arch = "wasm32")]
        let trace_web = web_test_trace_enabled();
        #[cfg(target_arch = "wasm32")]
        let trace_renderer_ops = trace_web && web_test_trace_renderer_ops_enabled();
        #[cfg(target_arch = "wasm32")]
        let render_started = trace_renderer_ops.then(web_time::Instant::now);
        #[cfg(target_arch = "wasm32")]
        {
            self.web_render_op_trace_index = trace_renderer_ops.then_some(0);
        }
        #[cfg(target_arch = "wasm32")]
        if trace_renderer_ops {
            self.web_render_timing = Some(WebRenderTiming::default());
        } else {
            self.web_render_timing = None;
        }
        for (index, root) in scene.roots.iter().enumerate() {
            let elide_root_clip = self.exact_root_clip_elision
                && index == 0
                && matches!(
                    root,
                    RenderNode::Layer(layer)
                        if layer.bounds == scene.bounds
                            && layer.style.clip == Some(LayerClip::Rect(scene.bounds))
                            && layer.style.opacity == 1.0
                            && layer.style.blend_mode.is_normal()
                            && layer.style.transform.is_none()
                            && layer_subtree_uses_normal_blending(layer)
                );
            if elide_root_clip {
                if let RenderNode::Layer(layer) = root {
                    self.render_layer(layer, true)?;
                }
            } else {
                self.render_node(root)?;
            }
        }
        #[cfg(target_arch = "wasm32")]
        if let Some(started) = render_started {
            let elapsed = started.elapsed();
            if elapsed.as_secs() >= 1 {
                let mut nodes = 0;
                let mut layers = 0;
                let mut paint_lists = 0;
                let mut display_ops = 0;
                for root in &scene.roots {
                    count_render_node(
                        root,
                        &mut nodes,
                        &mut layers,
                        &mut paint_lists,
                        &mut display_ops,
                    );
                }
                let mut summary = format!(
                    "FISSION_WEB_RENDER_TIMING elapsed_ms={} nodes={} layers={} paint_lists={} display_ops={}",
                    elapsed.as_millis(), nodes, layers, paint_lists, display_ops
                );
                if let Some(timing) = self.web_render_timing.take() {
                    for (slot, op) in timing.ops.iter().enumerate() {
                        if op.count > 0 {
                            summary.push_str(&format!(
                                " {}={{count:{},total_ms:{},max_ms:{}}}",
                                display_op_timing_name(slot),
                                op.count,
                                op.total_ns / 1_000_000,
                                op.max_ns / 1_000_000,
                            ));
                        }
                    }
                }
                trace_web_test_render_timing(&summary);
            } else {
                self.web_render_timing = None;
            }
        }
        Ok(())
    }
}

fn layer_subtree_uses_normal_blending(layer: &RenderLayer) -> bool {
    layer.style.blend_mode.is_normal()
        && layer.children.iter().all(|child| match child {
            RenderNode::Layer(child) => layer_subtree_uses_normal_blending(child),
            RenderNode::Paint(_) => true,
        })
}

#[cfg(test)]
mod root_clip_elision_tests {
    use super::{layer_subtree_uses_normal_blending, RenderLayer, RenderNode};
    use fission_layout::LayoutRect;

    #[test]
    fn root_clip_elision_keeps_non_normal_blend_groups() {
        let bounds = LayoutRect::new(0.0, 0.0, 24.0, 16.0);
        let mut root = RenderLayer::new(bounds);
        let mut blended = RenderLayer::new(bounds);
        blended.style.blend_mode = fission_ir::BlendMode::Multiply;
        root.children.push(RenderNode::Layer(blended));

        assert!(!layer_subtree_uses_normal_blending(&root));
    }
}
