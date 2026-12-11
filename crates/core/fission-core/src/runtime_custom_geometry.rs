use super::*;
use glam::{Mat4, Vec4};

fn intersect_layout_rect(first: LayoutRect, second: LayoutRect) -> Option<LayoutRect> {
    let left = first.x().max(second.x());
    let top = first.y().max(second.y());
    let right = first.right().min(second.right());
    let bottom = first.bottom().min(second.bottom());
    (right > left && bottom > top).then(|| LayoutRect::new(left, top, right - left, bottom - top))
}

impl Runtime {
    pub(super) fn visual_node_rect(
        ir: &CoreIR,
        layout: &LayoutSnapshot,
        scroll: &crate::env::ScrollStateMap,
        viewport: &crate::input::viewport::ViewportStateMap,
        node_id: WidgetId,
    ) -> Option<LayoutRect> {
        Self::map_layout_rect_through_ancestors(
            ir,
            layout,
            scroll,
            viewport,
            node_id,
            layout.get_node_rect(node_id)?,
        )
    }

    fn map_layout_rect_through_ancestors(
        ir: &CoreIR,
        layout: &LayoutSnapshot,
        scroll: &crate::env::ScrollStateMap,
        viewport: &crate::input::viewport::ViewportStateMap,
        node_id: WidgetId,
        rect: LayoutRect,
    ) -> Option<LayoutRect> {
        let mut corners = [
            rect.origin,
            LayoutPoint::new(rect.right(), rect.y()),
            LayoutPoint::new(rect.right(), rect.bottom()),
            LayoutPoint::new(rect.x(), rect.bottom()),
        ];
        let mut walk = ir.nodes.get(&node_id).and_then(|node| node.parent);
        while let Some(parent_id) = walk {
            let Some(parent) = ir.nodes.get(&parent_id) else {
                break;
            };
            walk = parent.parent;
            let Some(geometry) = layout.get_node_geometry(parent_id) else {
                continue;
            };
            match &parent.op {
                Op::Layout(LayoutOp::Scroll { direction, .. }) => {
                    let offset = scroll.get_offset(parent_id);
                    for point in &mut corners {
                        match direction {
                            FlexDirection::Row => point.x -= offset,
                            FlexDirection::Column => point.y -= offset,
                        }
                    }
                }
                Op::Layout(LayoutOp::Transform { transform }) => {
                    let matrix = Mat4::from_cols_array(transform);
                    for point in &mut corners {
                        let local = Vec4::new(
                            point.x - geometry.rect.origin.x,
                            point.y - geometry.rect.origin.y,
                            0.0,
                            1.0,
                        );
                        let transformed = matrix * local;
                        *point = LayoutPoint::new(
                            transformed.x + geometry.rect.origin.x,
                            transformed.y + geometry.rect.origin.y,
                        );
                    }
                }
                Op::Layout(LayoutOp::InteractiveViewport { .. }) => {
                    if let Some(transform) = viewport.transform(parent_id) {
                        for point in &mut corners {
                            let local = [
                                point.x - geometry.rect.origin.x,
                                point.y - geometry.rect.origin.y,
                            ];
                            let screen = transform.world_to_screen(local);
                            *point = LayoutPoint::new(
                                screen[0] + geometry.rect.origin.x,
                                screen[1] + geometry.rect.origin.y,
                            );
                        }
                    }
                }
                _ => {}
            }
        }

        let left = corners
            .iter()
            .map(|point| point.x)
            .fold(f32::INFINITY, f32::min);
        let top = corners
            .iter()
            .map(|point| point.y)
            .fold(f32::INFINITY, f32::min);
        let right = corners
            .iter()
            .map(|point| point.x)
            .fold(f32::NEG_INFINITY, f32::max);
        let bottom = corners
            .iter()
            .map(|point| point.y)
            .fold(f32::NEG_INFINITY, f32::max);
        Some(LayoutRect::new(left, top, right - left, bottom - top))
    }

    /// Maps a custom render object's owner-local geometry to runtime window
    /// layout coordinates. The local rectangle origin is relative to the
    /// owner's top-left before ancestor scroll, transform, or viewport mapping.
    #[doc(hidden)]
    pub fn map_custom_render_local_rect(
        &self,
        ir: &CoreIR,
        layout: &LayoutSnapshot,
        node_id: WidgetId,
        local_rect: LayoutRect,
    ) -> Option<LayoutRect> {
        let owner_rect = layout.get_node_rect(node_id)?;
        let rect = LayoutRect::new(
            owner_rect.x() + local_rect.x(),
            owner_rect.y() + local_rect.y(),
            local_rect.width(),
            local_rect.height(),
        );
        Self::map_layout_rect_through_ancestors(
            ir,
            layout,
            &self.runtime_state.scroll,
            &self.runtime_state.viewport,
            node_id,
            rect,
        )
    }

    /// Clips window-layout geometry to the window and every clipping ancestor
    /// of a custom render object. IME caret geometry uses the mapping helper
    /// directly so a caret at a clipped edge remains available to the platform.
    #[doc(hidden)]
    pub fn clip_custom_render_geometry_rect(
        &self,
        ir: &CoreIR,
        layout: &LayoutSnapshot,
        node_id: WidgetId,
        rect: LayoutRect,
    ) -> Option<LayoutRect> {
        intersect_layout_rect(
            rect,
            self.custom_render_geometry_clip_bounds(ir, layout, node_id)?,
        )
    }

    /// Clips custom text character geometry and collapses a fully clipped
    /// character to the nearest point on its effective clip boundary.
    #[doc(hidden)]
    pub fn clip_custom_render_geometry_rect_or_caret(
        &self,
        ir: &CoreIR,
        layout: &LayoutSnapshot,
        node_id: WidgetId,
        rect: LayoutRect,
    ) -> Option<LayoutRect> {
        let clip = self.custom_render_geometry_clip_bounds(ir, layout, node_id)?;
        if let Some(visible) = intersect_layout_rect(rect, clip) {
            return Some(visible);
        }
        let x = rect.x().clamp(clip.x(), clip.right());
        let y = rect.y().clamp(clip.y(), clip.bottom());
        Some(LayoutRect::new(x, y, 0.0, 0.0))
    }

    fn custom_render_geometry_clip_bounds(
        &self,
        ir: &CoreIR,
        layout: &LayoutSnapshot,
        node_id: WidgetId,
    ) -> Option<LayoutRect> {
        let window = LayoutRect::new(
            0.0,
            0.0,
            layout.viewport_size.width,
            layout.viewport_size.height,
        );
        let mut clip_bounds = window;
        let mut current = ir.nodes.get(&node_id).and_then(|node| node.parent);
        while let Some(parent_id) = current {
            let parent = ir.nodes.get(&parent_id)?;
            let clips = match &parent.op {
                Op::Layout(LayoutOp::Scroll { .. } | LayoutOp::Clip { .. }) => true,
                Op::Layout(LayoutOp::InteractiveViewport { clip, .. }) => {
                    !matches!(clip, fission_ir::ViewportClip::None)
                }
                _ => false,
            };
            if clips {
                let clip_rect = Self::visual_node_rect(
                    ir,
                    layout,
                    &self.runtime_state.scroll,
                    &self.runtime_state.viewport,
                    parent_id,
                )?;
                clip_bounds = intersect_layout_rect(clip_bounds, clip_rect)?;
            }
            current = parent.parent;
        }
        Some(clip_bounds)
    }
}
