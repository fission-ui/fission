//! Scroll viewports clip in place. Only their anonymous content layer moves;
//! the scrollbar paints afterwards in the viewport's coordinate system.

use super::*;

impl Pipeline {
    pub(super) fn build_scroll_texture_plans(
        &self,
        scene: &RenderScene,
    ) -> Vec<CompositorTexturePlan> {
        let Some(RenderNode::Layer(root)) = scene.roots.first() else {
            return Vec::new();
        };
        // Start at the presentation root. Splitting below the first styled
        // layer would throw away the clip when a Scroll is the app root.
        let bars: HashSet<_> = self
            .retained_dynamic_ops
            .scrollbar
            .iter()
            .map(|bar| bar.node_path.as_slice())
            .collect();
        let contents: HashSet<_> = self
            .retained_dynamic_ops
            .transform
            .iter()
            .filter(|binding| binding.scroll.is_some())
            .map(|binding| binding.layer_path.as_slice())
            .collect();
        root.children
            .iter()
            .enumerate()
            .filter_map(|(index, child)| {
                self.scroll_plan(child, &mut vec![0, index], &bars, &contents)
            })
            .collect()
    }

    fn scroll_plan(
        &self,
        node: &RenderNode,
        path: &mut Vec<usize>,
        bars: &HashSet<&[usize]>,
        contents: &HashSet<&[usize]>,
    ) -> Option<CompositorTexturePlan> {
        let wrapper = match node {
            RenderNode::Layer(layer)
                if !layer.style.transform_clip
                    || layer.node_id.is_some_and(|id| {
                        self.runtime_dynamic_subtrees.get(&id) == Some(&true)
                    }) =>
            {
                layer
            }
            _ => {
                let bounds = pixel_bounds(render_node_bounds(node), self.texture_plan_scale)?;
                // Keep static descendants together. Localizing to an integral
                // device pixel preserves the original subpixel glyph positions.
                let (children, style, paint_key) = match node {
                    RenderNode::Layer(layer) => (layer.children.clone(), Some(&layer.style), None),
                    RenderNode::Paint(list) => (
                        vec![node.clone()],
                        None,
                        Some(texture_plan_key_for_paint(list)),
                    ),
                };
                if children.is_empty() {
                    return None;
                }
                let scene = localized_scene_for_compositor_children(children, bounds);
                let scene_cache_key = Some(
                    paint_key
                        .or_else(|| style.and_then(|s| s.content_cache_key.or(s.cache_key)))
                        .unwrap_or_else(|| scene_cache_key(&scene)),
                );
                let plan = CompositorTexturePlan {
                    key: path_key(path, self.texture_plan_scale),
                    bounds,
                    scene: Some(scene),
                    scene_cache_key,
                    content_key: plan_content_key(scene_cache_key, &[]),
                    local_dynamic: false,
                    composite_dynamic: false,
                    opacity: style.map_or(1.0, |s| s.opacity),
                    transform: style.and_then(|s| s.transform),
                    transform_clip: true,
                    clip: style.and_then(|s| s.clip.clone()),
                    children: Vec::new(),
                    source: bars
                        .contains(path.as_slice())
                        .then(|| TextureSource::Scrollbar(path.clone())),
                };
                return Some(plan);
            }
        };

        let mut children = Vec::new();
        for (index, child) in wrapper.children.iter().enumerate() {
            path.push(index);
            if let Some(plan) = self.scroll_plan(child, path, bars, contents) {
                children.push(plan);
            }
            path.pop();
        }
        if children.is_empty() {
            return None;
        }
        let source = if contents.contains(path.as_slice()) {
            TextureSource::ScrollContent(path.clone(), self.texture_plan_scale as f32)
        } else {
            TextureSource::Layer(path.clone())
        };
        Some(CompositorTexturePlan {
            key: path_key(path, self.texture_plan_scale),
            bounds: wrapper.bounds,
            scene: None,
            scene_cache_key: None,
            content_key: plan_content_key(None, &children),
            local_dynamic: false,
            composite_dynamic: false,
            opacity: wrapper.style.opacity,
            transform: source.transform(wrapper),
            transform_clip: wrapper.style.transform_clip,
            clip: wrapper.style.clip.clone(),
            children,
            source: Some(source),
        })
    }
}

// Two anonymous content layers can have identical dimensions and no WidgetId.
// They must not share a transform or the compositor's per-layer uniform buffer.
fn path_key(path: &[usize], scale: f64) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    "scroll-layer".hash(&mut hasher);
    scale.to_bits().hash(&mut hasher);
    path.hash(&mut hasher);
    hasher.finish()
}

fn pixel_bounds(rect: LayoutRect, scale: f64) -> Option<LayoutRect> {
    if rect.width() <= 0.0 || rect.height() <= 0.0 {
        return None;
    }
    let scale = scale as f32;
    let x = (rect.origin.x * scale).floor();
    let y = (rect.origin.y * scale).floor();
    let right = ((rect.origin.x + rect.width()) * scale).ceil();
    let bottom = ((rect.origin.y + rect.height()) * scale).ceil();
    Some(LayoutRect::new(
        x / scale,
        y / scale,
        (right - x) / scale,
        (bottom - y) / scale,
    ))
}
