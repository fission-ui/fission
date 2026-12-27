use super::{CoreIR, HtmlRenderOptions, Op, StyleRegistry, WidgetId};
use crate::html::render_ir_fragment;
use anyhow::Result;
use fission_ir::op::PaintOp;
use serde_json::{json, Value};
use std::collections::HashSet;

/// Only patch text when the previous HTML renderer actually emitted that
/// node as a plain span, single unannotated run or button label. Some controls
/// consume their descendants (for example a native input).
#[derive(Default)]
pub(super) struct IslandFrame {
    options: Option<HtmlRenderOptions>,
    text_targets: HashSet<WidgetId>,
}

impl IslandFrame {
    pub(super) fn is_valid(&self) -> bool {
        self.options.is_some()
    }

    pub(super) fn invalidate(&mut self) {
        self.options = None;
    }

    pub(super) fn update(
        &mut self,
        previous: Option<&CoreIR>,
        ir: &CoreIR,
        options: HtmlRenderOptions,
        mount: &str,
    ) -> Result<Vec<Value>> {
        if let (Some(prior), Some(old)) = (&self.options, previous) {
            if same_presentation(prior, &options) {
                if let Some(ops) = text_delta(old, ir, &self.text_targets, mount) {
                    return Ok(ops);
                }
            }
        }
        let mut targets = HashSet::new();
        let mut styles = StyleRegistry::default();
        let (body, _) = render_ir_fragment(ir, &options, &mut styles, Some(&mut targets))?;
        let ops = vec![
            json!({"op":"set_stylesheet","id":format!("fission-island-{}", options.document_title),"css":styles.to_css()}),
            json!({"op":"replace_children_html_by_semantics","semantics":mount,"html":body}),
            json!({"op":"set_attr_by_semantics","semantics":mount,"name":"data-fission-island-loaded","value":"true"}),
        ];
        self.options = Some(options);
        self.text_targets = targets;
        Ok(ops)
    }
}

fn same_presentation(a: &HtmlRenderOptions, b: &HtmlRenderOptions) -> bool {
    a.current_route_path == b.current_route_path
        && a.css_variables == b.css_variables
        && a.motion_declarations == b.motion_declarations
        && a.video_registrations == b.video_registrations
        && a.web_registrations == b.web_registrations
}

fn text_delta(
    old: &CoreIR,
    new: &CoreIR,
    targets: &HashSet<WidgetId>,
    mount: &str,
) -> Option<Vec<Value>> {
    if old.root != new.root
        || old.nodes.len() != new.nodes.len()
        || old.layout_direction != new.layout_direction
        || old.site_styles != new.site_styles
        || !old.custom_render_objects.is_empty()
        || !new.custom_render_objects.is_empty()
    {
        return None;
    }
    let mut ops = Vec::new();
    for (id, node) in &new.nodes {
        let previous = old.nodes.get(id)?;
        if previous.parent != node.parent
            || previous.children != node.children
            || previous.composite != node.composite
        {
            return None;
        }
        if previous.op == node.op {
            continue;
        }
        if !targets.contains(id) {
            return None;
        }
        let mut candidate = previous.op.clone();
        if let (Op::Semantics(old), Op::Semantics(current)) = (&mut candidate, &node.op) {
            // Button labels can be inferred from their child text. Keep the
            // accessible name synchronized without replacing the button.
            old.label.clone_from(&current.label);
            if old != current {
                return None;
            }
            ops.push(json!({"op":"set_island_label","semantics":mount,"node":id.to_string(),"text":current.label}));
            continue;
        }
        let text = match (&mut candidate, &node.op) {
            (
                Op::Paint(PaintOp::DrawText { text: old, .. }),
                Op::Paint(PaintOp::DrawText { text, .. }),
            ) => {
                old.clone_from(text);
                text
            }
            (
                Op::Paint(PaintOp::DrawRichText { runs: old, .. }),
                Op::Paint(PaintOp::DrawRichText { runs, .. }),
            ) if runs.len() == 1 && !runs[0].text.is_empty() => {
                old[0].text.clone_from(&runs[0].text);
                &runs[0].text
            }
            _ => return None,
        };
        if candidate != node.op {
            return None;
        }
        ops.push(
            json!({"op":"set_island_text","semantics":mount,"node":id.to_string(),"text":text}),
        );
    }
    Some(ops)
}
