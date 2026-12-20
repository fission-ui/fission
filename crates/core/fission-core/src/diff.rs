use fission_ir::{CoreIR, CoreNode, Op, PaintOp, WidgetId};
use std::collections::HashSet;

#[derive(Debug, Default)]
pub struct FrameDiff {
    pub dirty_layout: HashSet<WidgetId>,
    pub dirty_paint: HashSet<WidgetId>,
    pub dirty_composite: HashSet<WidgetId>,
}

pub fn diff_ir(prev: &CoreIR, next: &CoreIR) -> FrameDiff {
    let mut diff = FrameDiff::default();

    if prev.root != next.root || prev.layout_direction != next.layout_direction {
        let all_nodes: HashSet<WidgetId> = next.nodes.keys().copied().collect();
        diff.dirty_layout = all_nodes.clone();
        if prev.root != next.root {
            diff.dirty_paint = all_nodes.clone();
            diff.dirty_composite = all_nodes;
        }
        return diff;
    }

    for (id, next_node) in &next.nodes {
        match prev.nodes.get(id) {
            None => {
                diff.dirty_layout.insert(*id);
                diff.dirty_paint.insert(*id);
                diff.dirty_composite.insert(*id);
            }
            Some(prev_node) => {
                if node_requires_layout(prev_node, next_node) {
                    diff.dirty_layout.insert(*id);
                    continue;
                }

                if prev_node.composite != next_node.composite {
                    diff.dirty_composite.insert(*id);
                }

                // Secondary carets are runtime metadata, not part of the text
                // operation. A retained scene still needs a paint patch when
                // the set changes, including when its last caret disappears.
                if node_requires_paint(prev_node, next_node)
                    || (matches!(next_node.op, Op::Paint(PaintOp::DrawRichText { .. }))
                        && prev.rich_text_caret_sets.get(id) != next.rich_text_caret_sets.get(id))
                {
                    diff.dirty_paint.insert(*id);
                }
            }
        }
    }

    diff
}

fn node_requires_layout(prev: &CoreNode, next: &CoreNode) -> bool {
    if prev.children != next.children || prev.parent != next.parent {
        return true;
    }

    match (&prev.op, &next.op) {
        (Op::Layout(prev_op), Op::Layout(next_op)) => prev_op != next_op,
        (Op::Structural(prev_op), Op::Structural(next_op)) => prev_op != next_op,
        (Op::Paint(prev_op), Op::Paint(next_op)) => paint_change_requires_layout(prev_op, next_op),
        (Op::Semantics(_), Op::Semantics(_)) => false,
        _ => true,
    }
}

fn node_requires_paint(prev: &CoreNode, next: &CoreNode) -> bool {
    match (&prev.op, &next.op) {
        (Op::Paint(prev_op), Op::Paint(next_op)) => prev_op != next_op,
        (Op::Semantics(_), Op::Semantics(_)) => false,
        _ => false,
    }
}

fn paint_change_requires_layout(prev: &PaintOp, next: &PaintOp) -> bool {
    match (prev, next) {
        (
            PaintOp::DrawText {
                text: prev_text,
                size: prev_size,
                color: prev_color,
                underline: prev_underline,
                locale: prev_locale,
                wrap: prev_wrap,
                paragraph_style: prev_paragraph,
                caret_index: _,
                caret_color: _,
                caret_width: _,
                caret_height: _,
                caret_radius: _,
            },
            PaintOp::DrawText {
                text,
                size,
                color,
                underline,
                locale,
                wrap,
                paragraph_style,
                caret_index: _,
                caret_color: _,
                caret_width: _,
                caret_height: _,
                caret_radius: _,
            },
        ) => {
            // The caret is painted over the retained paragraph; none of its
            // fields participate in build_layout_tree's text measurement.
            (
                prev_text,
                prev_size,
                prev_color,
                prev_underline,
                prev_locale,
                prev_wrap,
                prev_paragraph,
            ) != (text, size, color, underline, locale, wrap, paragraph_style)
        }
        (
            PaintOp::DrawRichText {
                runs: prev_runs,
                display_breaks: prev_display_breaks,
                paragraph_styles: prev_paragraph_styles,
                wrap: prev_wrap,
                paragraph_style: prev_paragraph,
                caret_index: _,
                caret_color: _,
                caret_width: _,
                caret_height: _,
                caret_radius: _,
            },
            PaintOp::DrawRichText {
                runs,
                display_breaks,
                paragraph_styles,
                wrap,
                paragraph_style,
                caret_index: _,
                caret_color: _,
                caret_width: _,
                caret_height: _,
                caret_radius: _,
            },
        ) => {
            (
                prev_runs,
                prev_display_breaks,
                prev_paragraph_styles,
                prev_wrap,
                prev_paragraph,
            ) != (
                runs,
                display_breaks,
                paragraph_styles,
                wrap,
                paragraph_style,
            )
        }
        (PaintOp::DrawText { .. }, _) | (_, PaintOp::DrawText { .. }) => true,
        (PaintOp::DrawRichText { .. }, _) | (_, PaintOp::DrawRichText { .. }) => true,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::diff_ir;
    use fission_ir::op::{Color, Fill, RichTextCaretSet};
    use fission_ir::{
        CompositeScalar, CompositeStyle, CoreIR, LayoutDirection, LayoutOp, Op, PaintOp,
        TextDisplayBreak, WidgetId,
    };

    fn rect_ir(id_seed: u128, color: (u8, u8, u8, u8)) -> CoreIR {
        let root = WidgetId::derived(id_seed, &[0]);
        let paint = WidgetId::derived(id_seed, &[1]);
        let mut ir = CoreIR::new();
        ir.add_node(
            paint,
            Op::Paint(PaintOp::DrawRect {
                fill: Some(Fill::Solid(fission_ir::op::Color {
                    r: color.0,
                    g: color.1,
                    b: color.2,
                    a: color.3,
                })),
                stroke: None,
                corner_radius: 0.0,
                shadow: None,
                corner_radii: None,
                border_sides: None,
            }),
            vec![],
        );
        ir.add_node(
            root,
            Op::Layout(LayoutOp::Box {
                width: Some(10.0),
                height: Some(10.0),
                min_width: None,
                max_width: None,
                min_height: None,
                max_height: None,
                padding: [0.0; 4],
                flex_grow: 0.0,
                flex_shrink: 0.0,
                aspect_ratio: None,
            }),
            vec![paint],
        );
        ir.set_root(root);
        for node in ir.nodes.values_mut() {
            use std::hash::{Hash, Hasher};
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            node.op.hash(&mut hasher);
            node.composite.hash(&mut hasher);
            node.children.hash(&mut hasher);
            node.parent.hash(&mut hasher);
            node.hash = hasher.finish();
        }
        ir
    }

    fn rich_text_ir(id_seed: u128, display_breaks: Vec<TextDisplayBreak>) -> CoreIR {
        let mut ir = rect_ir(id_seed, (0, 0, 0, 255));
        let paint = WidgetId::derived(id_seed, &[1]);
        let node = ir.nodes.get_mut(&paint).expect("paint node");
        node.op = Op::Paint(PaintOp::DrawRichText {
            runs: vec![],
            display_breaks,
            paragraph_styles: Vec::new(),
            wrap: true,
            caret_index: None,
            caret_color: None,
            caret_width: None,
            caret_height: None,
            caret_radius: None,
            paragraph_style: None,
        });
        ir
    }

    #[test]
    fn secondary_carets_invalidate_only_their_own_paint() {
        let id = WidgetId::derived(1, &[1]);
        let plain = rich_text_ir(1, Vec::new());
        let mut with_carets = plain.clone();
        with_carets.rich_text_caret_sets.insert(
            id,
            RichTextCaretSet {
                indices: vec![0],
                color: Color::BLACK,
                width: 1.0,
                height: None,
                radius: None,
            },
        );
        let mut recolored = with_carets.clone();
        recolored.rich_text_caret_sets.get_mut(&id).unwrap().color = Color::RED;

        for (prev, next) in [
            (&plain, &with_carets),
            (&with_carets, &recolored),
            (&recolored, &plain),
        ] {
            let diff = diff_ir(prev, next);
            assert!(diff.dirty_layout.is_empty());
            assert!(diff.dirty_composite.is_empty());
            assert_eq!(diff.dirty_paint, std::collections::HashSet::from([id]));
        }
        assert!(diff_ir(&with_carets, &with_carets).dirty_paint.is_empty());
    }

    #[test]
    fn paint_only_changes_do_not_force_layout() {
        let prev = rect_ir(1, (255, 0, 0, 255));
        let next = rect_ir(1, (255, 0, 0, 128));
        let diff = diff_ir(&prev, &next);
        assert!(
            diff.dirty_layout.is_empty(),
            "paint-only changes should not invalidate layout"
        );
        assert_eq!(diff.dirty_paint.len(), 1);
    }

    #[test]
    fn layout_changes_still_force_layout() {
        let prev = rect_ir(2, (255, 0, 0, 255));
        let mut next = rect_ir(2, (255, 0, 0, 255));
        let root = next.root.expect("root");
        if let Some(node) = next.nodes.get_mut(&root) {
            node.op = Op::Layout(LayoutOp::Box {
                width: Some(20.0),
                height: Some(10.0),
                min_width: None,
                max_width: None,
                min_height: None,
                max_height: None,
                padding: [0.0; 4],
                flex_grow: 0.0,
                flex_shrink: 0.0,
                aspect_ratio: None,
            });
            use std::hash::{Hash, Hasher};
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            node.op.hash(&mut hasher);
            node.composite.hash(&mut hasher);
            node.children.hash(&mut hasher);
            node.parent.hash(&mut hasher);
            node.hash = hasher.finish();
        }
        let diff = diff_ir(&prev, &next);
        assert!(diff.dirty_layout.contains(&root));
    }

    #[test]
    fn layout_direction_changes_force_layout_without_repainting() {
        let prev = rect_ir(20, (255, 0, 0, 255));
        let mut next = prev.clone();
        next.layout_direction = LayoutDirection::RightToLeft;

        let diff = diff_ir(&prev, &next);

        assert_eq!(diff.dirty_layout.len(), next.nodes.len());
        assert!(diff.dirty_paint.is_empty());
        assert!(diff.dirty_composite.is_empty());
    }

    #[test]
    fn text_paint_changes_force_layout() {
        let root = WidgetId::derived(3, &[0]);
        let text = WidgetId::derived(3, &[1]);
        let mut prev = CoreIR::new();
        prev.add_node(
            text,
            Op::Paint(PaintOp::DrawText {
                text: "a".into(),
                size: 12.0,
                color: fission_ir::op::Color::BLACK,
                underline: false,
                locale: None,
                wrap: true,
                caret_index: None,
                caret_color: None,
                caret_width: None,
                caret_height: None,
                caret_radius: None,
                paragraph_style: None,
            }),
            vec![],
        );
        prev.add_node(
            root,
            Op::Layout(LayoutOp::Box {
                width: None,
                height: None,
                min_width: None,
                max_width: None,
                min_height: None,
                max_height: None,
                padding: [0.0; 4],
                flex_grow: 0.0,
                flex_shrink: 0.0,
                aspect_ratio: None,
            }),
            vec![text],
        );
        prev.set_root(root);
        let mut next = prev.clone();
        if let Some(node) = next.nodes.get_mut(&text) {
            node.op = Op::Paint(PaintOp::DrawText {
                text: "much wider".into(),
                size: 12.0,
                color: fission_ir::op::Color::BLACK,
                underline: false,
                locale: None,
                wrap: true,
                caret_index: None,
                caret_color: None,
                caret_width: None,
                caret_height: None,
                caret_radius: None,
                paragraph_style: None,
            });
        }
        let diff = diff_ir(&prev, &next);
        assert!(diff.dirty_layout.contains(&text));
    }

    #[test]
    fn rich_text_display_break_changes_force_layout() {
        let prev = rich_text_ir(30, vec![]);
        let next = rich_text_ir(
            30,
            vec![TextDisplayBreak {
                text_offset: 0,
                gap_after: 16.0,
            }],
        );

        let diff = diff_ir(&prev, &next);

        assert!(diff.dirty_layout.contains(&WidgetId::derived(30, &[1])));
    }

    #[test]
    fn composite_changes_do_not_force_layout() {
        let prev = rect_ir(4, (255, 0, 0, 255));
        let mut next = rect_ir(4, (255, 0, 0, 255));
        let root = next.root.expect("root");
        if let Some(node) = next.nodes.get_mut(&root) {
            node.composite = CompositeStyle {
                opacity: Some(CompositeScalar::new(0.5)),
                ..Default::default()
            };
            use std::hash::{Hash, Hasher};
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            node.op.hash(&mut hasher);
            node.composite.hash(&mut hasher);
            node.children.hash(&mut hasher);
            node.parent.hash(&mut hasher);
            node.hash = hasher.finish();
        }
        let diff = diff_ir(&prev, &next);
        assert!(!diff.dirty_layout.contains(&root));
        assert!(diff.dirty_composite.contains(&root));
    }
}
