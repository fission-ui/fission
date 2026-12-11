use super::{InvalidationSet, Pipeline};
use fission_core::ui::widgets::Button;
use fission_core::{MotionPropertyId, MotionStateMap, MotionValue};
use fission_ir::op::{Color, Fill, PaintOp};
use fission_ir::{CoreIR, Op, WidgetId};
use std::hash::{Hash, Hasher};

impl Pipeline {
    pub fn classify_animation_updates(
        &mut self,
        changed: &[(WidgetId, MotionPropertyId)],
        motion: &MotionStateMap,
    ) -> InvalidationSet {
        let mut invalidation = InvalidationSet::default();
        let mut patched_paint = false;

        for (target, property) in changed {
            let key = (*target, property.clone());
            if self.compositor_animation_keys.contains(&key) {
                invalidation.mark_composite();
                continue;
            }

            let color = match (property, motion.values.get(&key)) {
                (MotionPropertyId::BackgroundColor, Some(MotionValue::Color(color))) => *color,
                _ => {
                    invalidation.mark_build();
                    continue;
                }
            };

            let patched = self
                .prev_ir
                .as_mut()
                .is_some_and(|ir| patch_button_background_color(ir, *target, color));
            if patched {
                patched_paint = true;
                invalidation.mark_paint();
            } else {
                // Only the background paint node emitted by Button can use this
                // path. Other widgets retain the normal lowering behavior.
                invalidation.mark_build();
            }
        }

        if patched_paint {
            // The IR leaf and its ancestor hashes have been updated. Rebuild
            // retained paint layers, but leave the layout snapshot intact.
            self.boundary_cache.clear();
            self.invalidate_retained_scene();
        }

        invalidation
    }
}

fn patch_button_background_color(ir: &mut CoreIR, target: WidgetId, color: Color) -> bool {
    let Some(paint_id) = button_background_paint_node(ir, target) else {
        return false;
    };
    let Some(hash_path) = ancestor_path_to_root(ir, paint_id) else {
        return false;
    };

    let Some(node) = ir.nodes.get_mut(&paint_id) else {
        return false;
    };
    match &mut node.op {
        Op::Paint(PaintOp::DrawRect {
            fill: Some(Fill::Solid(background)),
            shadow: None,
            ..
        }) => *background = color,
        _ => return false,
    }

    for node_id in hash_path {
        recompute_node_hash(ir, node_id);
    }
    true
}

fn button_background_paint_node(ir: &CoreIR, target: WidgetId) -> Option<WidgetId> {
    let paint = Button::background_paint_node_id(target);
    let layout_id = ir.nodes.get(&paint)?.parent?;
    let layout = ir.nodes.get(&layout_id)?;
    (matches!(layout.op, Op::Layout(_))
        && (layout_id == target
            || (layout.parent == Some(target)
                && matches!(ir.nodes.get(&target)?.op, Op::Semantics(_)))))
    .then_some(paint)
}

fn ancestor_path_to_root(ir: &CoreIR, start: WidgetId) -> Option<Vec<WidgetId>> {
    let mut path = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut current = Some(start);
    while let Some(node_id) = current {
        if !seen.insert(node_id) {
            return None;
        }
        let node = ir.nodes.get(&node_id)?;
        path.push(node_id);
        current = node.parent;
    }
    Some(path)
}

fn recompute_node_hash(ir: &mut CoreIR, node_id: WidgetId) {
    let Some(node) = ir.nodes.get(&node_id) else {
        return;
    };
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    node.op.hash(&mut hasher);
    node.composite.hash(&mut hasher);
    for child_id in &node.children {
        if let Some(child) = ir.nodes.get(child_id) {
            child.hash.hash(&mut hasher);
        }
        child_id.hash(&mut hasher);
    }
    let hash = hasher.finish();
    if let Some(node) = ir.nodes.get_mut(&node_id) {
        node.hash = hash;
    }
}

#[cfg(test)]
#[path = "animation_tests.rs"]
mod tests;
