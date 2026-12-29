//! Semantic node records and selector resolution for the live test control commands.

use super::*;
use std::collections::HashSet;
use std::ops::Range;

pub(crate) fn bounds_from_rect(rect: LayoutRect) -> fission_test_driver::Bounds {
    fission_test_driver::Bounds {
        x: rect.x(),
        y: rect.y(),
        width: rect.width(),
        height: rect.height(),
    }
}

pub(crate) fn visibility_state(
    visual: Option<LayoutRect>,
    visible: Option<LayoutRect>,
) -> fission_test_driver::VisibilityState {
    let Some(visual) = visual else {
        return fission_test_driver::VisibilityState::Hidden;
    };
    let Some(visible) = visible else {
        return fission_test_driver::VisibilityState::Hidden;
    };
    if visible.width() <= 0.0 || visible.height() <= 0.0 {
        return fission_test_driver::VisibilityState::Hidden;
    }
    let fully_visible = (visible.x() - visual.x()).abs() < 0.5
        && (visible.y() - visual.y()).abs() < 0.5
        && (visible.width() - visual.width()).abs() < 0.5
        && (visible.height() - visual.height()).abs() < 0.5;
    if fully_visible {
        fission_test_driver::VisibilityState::FullyVisible
    } else {
        fission_test_driver::VisibilityState::PartiallyVisible
    }
}

pub(crate) fn is_semantic_node(ir: &CoreIR, id: WidgetId) -> bool {
    ir.nodes
        .get(&id)
        .is_some_and(|node| matches!(node.op, fission_ir::Op::Semantics(_)))
}

pub(crate) fn nearest_semantic_parent(ir: &CoreIR, id: WidgetId) -> Option<WidgetId> {
    let mut current = ir.nodes.get(&id).and_then(|node| node.parent);
    while let Some(parent_id) = current {
        if is_semantic_node(ir, parent_id) {
            return Some(parent_id);
        }
        current = ir.nodes.get(&parent_id).and_then(|node| node.parent);
    }
    None
}

pub(crate) fn is_descendant_of(ir: &CoreIR, node_id: WidgetId, ancestor_id: WidgetId) -> bool {
    let mut current = Some(node_id);
    while let Some(current_id) = current {
        if current_id == ancestor_id {
            return true;
        }
        current = ir.nodes.get(&current_id).and_then(|node| node.parent);
    }
    false
}

#[derive(Clone)]
pub(crate) struct SemanticRecord {
    pub(crate) id: WidgetId,
    pub(crate) semantics: Semantics,
    pub(crate) node: fission_test_driver::SemanticNode,
    pub(crate) accessible_name: Option<String>,
    /// Per-line hit rectangles for links embedded in rich text.
    pub(crate) link_fragments: Vec<fission_test_driver::Bounds>,
}

/// A custom text span is a semantic range, not an IR node. Its link belongs
/// to the mounted text owner for routing, action scope and modal checks.
#[cfg(any(target_arch = "wasm32", test))]
pub(crate) fn web_text_link_action(
    records: &[SemanticRecord],
    id: WidgetId,
) -> Option<(WidgetId, &Semantics)> {
    let link = records.iter().find(|r| r.id == id)?;
    link.node.text_range?;
    link.semantics.hyperlink.as_ref()?;
    if link.node.disabled || link.node.visible_bounds.is_none() {
        return None;
    }
    let mut node = &link.node;
    // A provider can produce nested paragraphs, lists and links. Reject
    // detached or cyclic chains rather than activating a stale DOM target.
    for _ in 0..records.len() {
        let parent = node.parent.as_deref()?;
        let owner = records.iter().find(|r| r.node.widget_id == parent)?;
        if owner.node.text_range.is_none() {
            return (owner.node.text_editable
                && !owner.node.disabled
                && !owner.node.masked
                && owner.node.visible_bounds.is_some())
            .then_some((owner.id, &link.semantics));
        }
        node = &owner.node;
    }
    None
}

/// A leaf or structural child in the Web accessibility projection.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum WebTextSemanticChild {
    Text(String),
    Span(WebTextSemanticNode),
}

/// A range-backed node projected into the browser DOM without copied labels.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct WebTextSemanticNode {
    pub(crate) target: WidgetId,
    pub(crate) widget_id: String,
    pub(crate) role: String,
    pub(crate) accessible_name: Option<String>,
    pub(crate) heading_level: Option<u8>,
    pub(crate) range: Range<usize>,
    pub(crate) hyperlink: Option<fission_ir::Hyperlink>,
    pub(crate) bounds: fission_test_driver::Bounds,
    pub(crate) link_fragments: Vec<fission_test_driver::Bounds>,
    pub(crate) children: Vec<WebTextSemanticChild>,
}

/// A visible table node projected into the browser accessibility tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct WebGridSemanticNode {
    pub(crate) widget_id: WidgetId,
    pub(crate) dom_id: String,
    pub(crate) role: &'static str,
    pub(crate) label: Option<String>,
    pub(crate) value: Option<String>,
    pub(crate) selected: Option<bool>,
    pub(crate) disabled: bool,
    pub(crate) described_by: Vec<String>,
    pub(crate) default_action: bool,
    pub(crate) active_descendant: Option<String>,
    pub(crate) children: Vec<WebGridSemanticNode>,
}

/// The single grid that should be exposed as the canvas's active composite.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct WebGridCanvasSemantics {
    pub(crate) grid_dom_id: String,
    pub(crate) label: Option<String>,
    pub(crate) disabled: bool,
    pub(crate) owned_rows: Vec<String>,
    pub(crate) active_descendant: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct WebCanvasAccessibilityAttributes {
    pub(crate) role: Option<String>,
    pub(crate) label: Option<String>,
    pub(crate) labelled_by: Option<String>,
    pub(crate) disabled: Option<String>,
    pub(crate) owns: Option<String>,
    pub(crate) active_descendant: Option<String>,
}

impl WebCanvasAccessibilityAttributes {
    pub(crate) fn for_grid(&self, grid: Option<&WebGridCanvasSemantics>) -> Self {
        let Some(grid) = grid else {
            return self.clone();
        };
        let (label, labelled_by) = if let Some(label) = &grid.label {
            (Some(label.clone()), None)
        } else {
            (self.label.clone(), self.labelled_by.clone())
        };
        Self {
            role: Some("grid".into()),
            label,
            labelled_by,
            disabled: grid.disabled.then(|| "true".into()),
            owns: Some(grid.owned_rows.join(" ")),
            active_descendant: Some(grid.active_descendant.clone()),
        }
    }
}

pub(crate) fn web_grid_canvas_semantics(
    grids: &[WebGridSemanticNode],
) -> Option<WebGridCanvasSemantics> {
    grids.iter().find_map(|grid| {
        let active_descendant = grid.active_descendant.as_deref()?;
        if grid.role != "grid" {
            return None;
        }
        let owned_rows = grid
            .children
            .iter()
            .filter(|child| child.role == "row")
            .collect::<Vec<_>>();
        if !owned_rows
            .iter()
            .any(|row| web_grid_has_role(row, active_descendant, "gridcell"))
        {
            return None;
        }

        Some(WebGridCanvasSemantics {
            grid_dom_id: grid.dom_id.clone(),
            label: grid.label.clone(),
            disabled: grid.disabled,
            owned_rows: owned_rows
                .into_iter()
                .map(|row| row.dom_id.clone())
                .collect(),
            active_descendant: active_descendant.to_owned(),
        })
    })
}

/// Builds the visible table and grid-cell tree for the Web accessibility layer.
pub(crate) fn web_grid_semantics(records: &[SemanticRecord]) -> Vec<WebGridSemanticNode> {
    let records_by_id = records
        .iter()
        .filter(|record| record.node.text_range.is_none())
        .map(|record| (record.node.widget_id.as_str(), record))
        .collect::<HashMap<_, _>>();
    let records_by_dom_id = records_by_id
        .iter()
        .map(|(_, record)| (record.id.as_u128(), *record))
        .collect::<HashMap<_, _>>();

    let mut grids = records
        .iter()
        .filter(|record| record.semantics.role == Role::Table)
        .filter_map(|record| project_web_grid_node(record, &records_by_id, &records_by_dom_id))
        .collect::<Vec<_>>();
    for grid in &mut grids {
        let Some(record) = records_by_dom_id.get(&web_grid_dom_id_number(&grid.dom_id)) else {
            continue;
        };
        grid.active_descendant = record
            .node
            .active_descendant
            .as_deref()
            .and_then(|widget_id| records_by_id.get(widget_id))
            .map(|record| web_grid_dom_id(record.id))
            .filter(|active_id| {
                grid.children
                    .iter()
                    .any(|child| web_grid_contains_dom_id(child, active_id))
            });
    }
    grids.sort_by(|left, right| {
        let left_record = records_by_dom_id.get(&web_grid_dom_id_number(&left.dom_id));
        let right_record = records_by_dom_id.get(&web_grid_dom_id_number(&right.dom_id));
        let left_bounds = left_record.map(|record| {
            record
                .node
                .visible_bounds
                .unwrap_or(record.node.logical_bounds)
        });
        let right_bounds = right_record.map(|record| {
            record
                .node
                .visible_bounds
                .unwrap_or(record.node.logical_bounds)
        });
        compare_web_grid_bounds(left_bounds, right_bounds)
            .then_with(|| left.dom_id.cmp(&right.dom_id))
    });
    grids
}

fn web_grid_contains_dom_id(node: &WebGridSemanticNode, dom_id: &str) -> bool {
    node.dom_id == dom_id
        || node
            .children
            .iter()
            .any(|child| web_grid_contains_dom_id(child, dom_id))
}

fn web_grid_has_role(node: &WebGridSemanticNode, dom_id: &str, role: &str) -> bool {
    (node.dom_id == dom_id && node.role == role)
        || node
            .children
            .iter()
            .any(|child| web_grid_has_role(child, dom_id, role))
}

fn project_web_grid_node(
    record: &SemanticRecord,
    records_by_id: &HashMap<&str, &SemanticRecord>,
    records_by_dom_id: &HashMap<u128, &SemanticRecord>,
) -> Option<WebGridSemanticNode> {
    let role = match record.semantics.role {
        Role::Table => "grid",
        Role::TableRow => "row",
        Role::TableCell => "gridcell",
        Role::ColumnHeader => "columnheader",
        Role::RowHeader => "rowheader",
        _ => return None,
    };
    if record.node.visible_bounds.is_none() {
        return None;
    }

    let mut children = Vec::new();
    for child_id in &record.node.children {
        let Some(child) = records_by_id.get(child_id.as_str()) else {
            continue;
        };
        if matches!(
            child.semantics.role,
            Role::TableRow | Role::TableCell | Role::ColumnHeader | Role::RowHeader
        ) {
            if let Some(projected) = project_web_grid_node(child, records_by_id, records_by_dom_id)
            {
                children.push(projected);
            }
        } else {
            append_web_grid_descendants(child, records_by_id, records_by_dom_id, &mut children);
        }
    }
    children.sort_by(|left, right| {
        let left_record = records_by_dom_id.get(&web_grid_dom_id_number(&left.dom_id));
        let right_record = records_by_dom_id.get(&web_grid_dom_id_number(&right.dom_id));
        let left_bounds = left_record.map(|record| {
            record
                .node
                .visible_bounds
                .unwrap_or(record.node.logical_bounds)
        });
        let right_bounds = right_record.map(|record| {
            record
                .node
                .visible_bounds
                .unwrap_or(record.node.logical_bounds)
        });
        compare_web_grid_bounds(left_bounds, right_bounds)
            .then_with(|| left.dom_id.cmp(&right.dom_id))
    });

    Some(WebGridSemanticNode {
        widget_id: record.id,
        dom_id: web_grid_dom_id(record.id),
        role,
        label: record
            .accessible_name
            .clone()
            .or_else(|| record.node.label.clone()),
        value: record.node.value.clone(),
        selected: record.node.selected,
        disabled: record.node.disabled,
        described_by: record
            .semantics
            .described_by
            .iter()
            .filter(|id| {
                records_by_dom_id.get(&id.as_u128()).is_some_and(|record| {
                    record.node.visible_bounds.is_some()
                        && matches!(
                            record.semantics.role,
                            Role::Table
                                | Role::TableRow
                                | Role::TableCell
                                | Role::ColumnHeader
                                | Role::RowHeader
                        )
                })
            })
            .map(|id| web_grid_dom_id(*id))
            .collect(),
        default_action: record
            .semantics
            .actions
            .entries
            .iter()
            .any(|entry| matches!(entry.trigger, fission_ir::semantics::ActionTrigger::Default)),
        active_descendant: None,
        children,
    })
}

fn append_web_grid_descendants(
    record: &SemanticRecord,
    records_by_id: &HashMap<&str, &SemanticRecord>,
    records_by_dom_id: &HashMap<u128, &SemanticRecord>,
    output: &mut Vec<WebGridSemanticNode>,
) {
    for child_id in &record.node.children {
        let Some(child) = records_by_id.get(child_id.as_str()) else {
            continue;
        };
        if matches!(
            child.semantics.role,
            Role::TableRow | Role::TableCell | Role::ColumnHeader | Role::RowHeader
        ) {
            if let Some(projected) = project_web_grid_node(child, records_by_id, records_by_dom_id)
            {
                output.push(projected);
            }
        } else {
            append_web_grid_descendants(child, records_by_id, records_by_dom_id, output);
        }
    }
}

fn web_grid_dom_id(id: WidgetId) -> String {
    format!("fission-grid-{:032x}", id.as_u128())
}

fn web_grid_dom_id_number(id: &str) -> u128 {
    id.strip_prefix("fission-grid-")
        .and_then(|suffix| u128::from_str_radix(suffix, 16).ok())
        .unwrap_or_default()
}

fn compare_web_grid_bounds(
    left: Option<fission_test_driver::Bounds>,
    right: Option<fission_test_driver::Bounds>,
) -> std::cmp::Ordering {
    match (left, right) {
        (Some(left), Some(right)) => left
            .y
            .total_cmp(&right.y)
            .then_with(|| left.x.total_cmp(&right.x)),
        (Some(_), None) => std::cmp::Ordering::Less,
        (None, Some(_)) => std::cmp::Ordering::Greater,
        (None, None) => std::cmp::Ordering::Equal,
    }
}

pub(crate) fn web_text_semantic_role(role: &str) -> &'static str {
    match role {
        "Paragraph" => "paragraph",
        "Heading" => "heading",
        "List" => "list",
        "ListItem" => "listitem",
        "Math" => "math",
        _ => "group",
    }
}

/// Builds the browser's semantic DOM source tree from one authoritative input
/// value. Text appears only in leaf fragments, and every nested range replaces
/// the same bytes in its parent.
pub(crate) fn web_text_semantic_children(
    records: &[SemanticRecord],
    owner: WidgetId,
    text: &str,
) -> Vec<WebTextSemanticChild> {
    let owner_id = owner.to_string();
    let span_records = records
        .iter()
        .filter(|record| record.node.text_range.is_some())
        .collect::<Vec<_>>();
    let mut children_by_parent: HashMap<&str, Vec<&SemanticRecord>> = HashMap::new();
    for record in span_records {
        if let Some(parent) = record.node.parent.as_deref() {
            children_by_parent.entry(parent).or_default().push(record);
        }
    }
    for children in children_by_parent.values_mut() {
        children.sort_by_key(|record| record.node.text_range.map(|(start, end)| (start, end)));
    }
    project_web_text_children(text, 0..text.len(), &owner_id, &children_by_parent)
}

fn project_web_text_children(
    text: &str,
    range: Range<usize>,
    parent_id: &str,
    children_by_parent: &HashMap<&str, Vec<&SemanticRecord>>,
) -> Vec<WebTextSemanticChild> {
    let mut projected = Vec::new();
    let mut cursor = range.start;
    if let Some(children) = children_by_parent.get(parent_id) {
        for record in children {
            let Some((start, end)) = record.node.text_range else {
                continue;
            };
            if start < range.start || end > range.end || start < cursor {
                continue;
            }
            if cursor < start {
                projected.push(WebTextSemanticChild::Text(text[cursor..start].to_owned()));
            }
            if let Some(node) = project_web_text_span(text, record, children_by_parent) {
                projected.push(WebTextSemanticChild::Span(node));
                cursor = end;
            }
        }
    }
    if cursor < range.end {
        projected.push(WebTextSemanticChild::Text(
            text[cursor..range.end].to_owned(),
        ));
    }
    projected
}

fn project_web_text_span(
    text: &str,
    record: &SemanticRecord,
    children_by_parent: &HashMap<&str, Vec<&SemanticRecord>>,
) -> Option<WebTextSemanticNode> {
    let (start, end) = record.node.text_range?;
    if start >= end
        || end > text.len()
        || !text.is_char_boundary(start)
        || !text.is_char_boundary(end)
    {
        return None;
    }
    let children =
        project_web_text_children(text, start..end, &record.node.widget_id, children_by_parent);
    let bounds = record
        .node
        .visible_bounds
        .unwrap_or(record.node.logical_bounds);
    Some(WebTextSemanticNode {
        target: record.id,
        widget_id: record.node.widget_id.clone(),
        role: record.node.role.clone(),
        accessible_name: record.accessible_name.clone(),
        heading_level: record.node.heading_level,
        range: start..end,
        hyperlink: record.semantics.hyperlink.clone(),
        bounds,
        link_fragments: record.link_fragments.clone(),
        children,
    })
}

/// Finds the nearest measured layout node that represents a semantic node.
/// `SemanticsRegion` is an accessibility wrapper, so its own IR node often has
/// no layout geometry even though its child subtree does.
pub(crate) fn layout_target_for_semantic(
    ir: &CoreIR,
    snap: &fission_layout::LayoutSnapshot,
    semantic_id: WidgetId,
) -> Option<WidgetId> {
    if snap.get_node_geometry(semantic_id).is_some() {
        return Some(semantic_id);
    }

    let mut frontier = ir.nodes.get(&semantic_id)?.children.clone();
    let mut visited = HashSet::new();
    while !frontier.is_empty() {
        frontier.sort_unstable_by_key(|id| id.as_u128());
        let mut next = Vec::new();
        for descendant_id in frontier {
            if !visited.insert(descendant_id) {
                continue;
            }
            if snap.get_node_geometry(descendant_id).is_some() {
                return Some(descendant_id);
            }
            if let Some(descendant) = ir.nodes.get(&descendant_id) {
                next.extend(descendant.children.iter().copied());
            }
        }
        frontier = next;
    }

    None
}

pub(crate) fn collect_semantic_records(
    ir: &CoreIR,
    snap: &fission_layout::LayoutSnapshot,
    scroll: &fission_core::ScrollStateMap,
) -> Vec<SemanticRecord> {
    let mut runtime = fission_core::Runtime::default();
    runtime.runtime_state.scroll = scroll.clone();
    runtime.runtime_state.viewport.reconcile(ir);
    collect_semantic_records_with_runtime(ir, snap, &runtime)
}

pub(crate) fn collect_semantic_records_with_runtime(
    ir: &CoreIR,
    snap: &fission_layout::LayoutSnapshot,
    runtime: &fission_core::Runtime,
) -> Vec<SemanticRecord> {
    let scroll = &runtime.runtime_state.scroll;
    let semantic_ids = semantic_ids_in_reading_order(ir)
        .into_iter()
        .filter(|id| {
            !fission_core::hit_test::is_interaction_inert(ir, *id)
                && fission_core::hit_test::is_in_active_responsive_branch(ir, snap, *id)
        })
        .collect::<Vec<_>>();

    let mut semantic_children: HashMap<WidgetId, Vec<String>> = HashMap::new();
    for id in &semantic_ids {
        if let Some(parent_id) = nearest_semantic_parent(ir, *id) {
            semantic_children
                .entry(parent_id)
                .or_default()
                .push(id.to_string());
        }
    }

    let mut records = semantic_ids
        .into_iter()
        .filter_map(|id| {
            let children = semantic_children.remove(&id).unwrap_or_default();
            semantic_record_for_node(
                ir,
                snap,
                scroll,
                runtime.runtime_state.interaction.focused,
                id,
                children,
            )
        })
        .collect::<Vec<_>>();
    update_runtime_semantic_bounds(ir, snap, runtime, &mut records);
    append_custom_text_spans(ir, snap, runtime, &mut records);
    records
}

/// A pure scroll or paint frame keeps the same IR and layout. Retain the
/// expensive parent/child, label and action information, but refresh geometry
/// and focus. Custom renderers can change their visible spans without a build.
#[cfg(any(target_arch = "wasm32", test))]
pub(crate) fn refresh_web_semantic_records(
    ir: &CoreIR,
    snap: &fission_layout::LayoutSnapshot,
    runtime: &fission_core::Runtime,
    records: &mut Vec<SemanticRecord>,
) {
    if let Some(first) = records
        .iter()
        .position(|record| record.node.text_range.is_some())
    {
        let (ordinary, spans) = records.split_at_mut(first);
        let ids = spans
            .iter()
            .map(|r| r.node.stable_node_id.as_str())
            .collect::<std::collections::HashSet<_>>();
        for owner in ordinary.iter_mut().filter(|r| r.node.text_editable) {
            owner.node.children.retain(|id| !ids.contains(id.as_str()));
        }
        records.truncate(first);
    }
    for record in records.iter_mut() {
        record.node.focused = runtime.runtime_state.interaction.focused == Some(record.id);
    }
    update_runtime_semantic_bounds(ir, snap, runtime, records);
    append_custom_text_spans(ir, snap, runtime, records);
}

fn append_custom_text_spans(
    ir: &CoreIR,
    snap: &fission_layout::LayoutSnapshot,
    runtime: &fission_core::Runtime,
    records: &mut Vec<SemanticRecord>,
) {
    let mut custom_text_spans = Vec::new();
    for owner in records.iter_mut().filter(|r| r.node.text_editable) {
        let Some(spans) =
            custom_text_semantic_records(ir, snap, runtime, owner.id, &owner.semantics)
        else {
            continue;
        };
        let mut roots = spans
            .iter()
            .filter(|s| s.node.parent.as_deref() == Some(&owner.node.widget_id))
            .collect::<Vec<_>>();
        roots.sort_by_key(|s| s.node.text_range);
        owner
            .node
            .children
            .extend(roots.into_iter().map(|s| s.node.stable_node_id.clone()));
        custom_text_spans.extend(spans);
    }
    custom_text_spans.sort_by_key(|record| {
        let (start, end) = record.node.text_range.unwrap_or((usize::MAX, usize::MAX));
        let role_order = match record.node.role.as_str() {
            "Paragraph" => 0,
            "Heading" => 1,
            "List" => 2,
            "ListItem" => 3,
            "Link" => 4,
            _ => 5,
        };
        (
            start,
            std::cmp::Reverse(end),
            role_order,
            record.id.as_u128(),
        )
    });
    records.extend(custom_text_spans);
}

fn update_runtime_semantic_bounds(
    ir: &CoreIR,
    snap: &fission_layout::LayoutSnapshot,
    runtime: &fission_core::Runtime,
    records: &mut [SemanticRecord],
) {
    for record in records
        .iter_mut()
        .filter(|record| record.node.text_range.is_none())
    {
        if let Some((text_owner, rects)) =
            fission_core::ui::widgets::text::rich_text_link_rects(ir, snap, record.id)
        {
            let Some(owner_rect) = snap.get_node_rect(text_owner) else {
                continue;
            };
            let mapped_rects = rects
                .iter()
                .filter_map(|rect| {
                    let local = LayoutRect::new(
                        rect.x() - owner_rect.x(),
                        rect.y() - owner_rect.y(),
                        rect.width(),
                        rect.height(),
                    );
                    runtime.map_custom_render_local_rect(ir, snap, text_owner, local)
                })
                .collect::<Vec<_>>();
            let visible_rects = mapped_rects
                .iter()
                .filter_map(|rect| {
                    runtime.clip_custom_render_geometry_rect(ir, snap, text_owner, *rect)
                })
                .collect::<Vec<_>>();
            let visual = union_layout_rects(&mapped_rects);
            let visible = union_layout_rects(&visible_rects);
            record.node.visible_bounds = visible.map(bounds_from_rect);
            record.node.visibility = visibility_state(visual, visible);
            record.link_fragments = visible_rects
                .iter()
                .map(|rect| bounds_from_rect(*rect))
                .collect();
            let fallback = fission_test_driver::Bounds {
                x: 0.0,
                y: 0.0,
                width: 0.0,
                height: 0.0,
            };
            let bounds = record.node.visible_bounds.unwrap_or(fallback);
            record.node.x = bounds.x;
            record.node.y = bounds.y;
            record.node.width = bounds.width;
            record.node.height = bounds.height;
            continue;
        }
        let Some(target) = layout_target_for_semantic(ir, snap, record.id) else {
            continue;
        };
        let Some(raw) = snap.get_node_rect(target) else {
            continue;
        };
        let local = LayoutRect::new(0.0, 0.0, raw.width(), raw.height());
        let Some(visual) = runtime.map_custom_render_local_rect(ir, snap, target, local) else {
            continue;
        };
        let visible = runtime.clip_custom_render_geometry_rect(ir, snap, target, visual);
        record.node.visible_bounds = visible.map(bounds_from_rect);
        record.node.visibility = visibility_state(Some(visual), visible);
        let fallback = fission_test_driver::Bounds {
            x: 0.0,
            y: 0.0,
            width: 0.0,
            height: 0.0,
        };
        let bounds = record.node.visible_bounds.unwrap_or(fallback);
        record.node.x = bounds.x;
        record.node.y = bounds.y;
        record.node.width = bounds.width;
        record.node.height = bounds.height;
    }
}

fn custom_text_semantic_records(
    ir: &CoreIR,
    snap: &fission_layout::LayoutSnapshot,
    runtime: &fission_core::Runtime,
    owner: WidgetId,
    semantics: &Semantics,
) -> Option<Vec<SemanticRecord>> {
    if !semantics.supports_text_editing() || semantics.masked {
        return None;
    }
    let text = semantics.value.as_deref()?;
    let mut current = Some(owner);
    let (render_owner, render_object) = loop {
        let id = current?;
        if let Some(render_object) = ir
            .custom_render_objects
            .get(&id)
            .and_then(fission_core::internal::downcast_render_object)
        {
            break (id, render_object.clone());
        }
        current = ir.nodes.get(&id).and_then(|node| node.parent);
    };
    let spans = render_object.accessibility_text_semantic_spans(text)?;
    if !fission_core::public::validate_custom_text_semantic_spans(text, &spans) {
        return None;
    }
    let geometry_target = if snap.get_node_rect(render_owner).is_some() {
        render_owner
    } else {
        layout_target_for_semantic(ir, snap, owner)?
    };
    let node_rect = snap.get_node_rect(geometry_target)?;
    let mut geometry = render_object.accessibility_text_geometry(text, node_rect)?;
    let scalar_count = text.chars().count();
    if geometry.len() != scalar_count
        || geometry.iter().any(|character| {
            let bounds = character.bounds;
            !bounds.x().is_finite()
                || !bounds.y().is_finite()
                || !bounds.width().is_finite()
                || !bounds.height().is_finite()
                || bounds.width() < 0.0
                || bounds.height() < 0.0
        })
    {
        return None;
    }
    for character in &mut geometry {
        character.bounds =
            runtime.map_custom_render_local_rect(ir, snap, geometry_target, character.bounds)?;
    }

    let mut byte_boundaries = spans
        .iter()
        .flat_map(|span| [span.range.start, span.range.end])
        .collect::<Vec<_>>();
    byte_boundaries.sort_unstable();
    byte_boundaries.dedup();
    let mut scalar_indices = HashMap::with_capacity(byte_boundaries.len());
    let mut next_boundary = 0;
    let mut scalar_index = 0;
    for (byte_offset, _) in text.char_indices() {
        while byte_boundaries.get(next_boundary) == Some(&byte_offset) {
            scalar_indices.insert(byte_offset, scalar_index);
            next_boundary += 1;
        }
        scalar_index += 1;
    }
    while byte_boundaries.get(next_boundary) == Some(&text.len()) {
        scalar_indices.insert(text.len(), scalar_index);
        next_boundary += 1;
    }

    let mut child_indices_by_parent: HashMap<_, Vec<_>> = HashMap::new();
    for (index, span) in spans.iter().enumerate() {
        if let Some(parent) = span.parent {
            child_indices_by_parent
                .entry(parent)
                .or_default()
                .push(index);
        }
    }
    for child_indices in child_indices_by_parent.values_mut() {
        child_indices.sort_by_key(|index| (spans[*index].range.start, spans[*index].range.end));
    }

    let mut ids = HashMap::with_capacity(spans.len());
    for span in &spans {
        let raw = span.id.as_u128();
        ids.insert(
            span.id,
            WidgetId::derived(
                owner.as_u128(),
                &[
                    0x4354_5350,
                    raw as u32,
                    (raw >> 32) as u32,
                    (raw >> 64) as u32,
                    (raw >> 96) as u32,
                ],
            ),
        );
    }

    let mut records = Vec::with_capacity(spans.len());
    for span in &spans {
        let scalar_start = *scalar_indices.get(&span.range.start)?;
        let scalar_end = *scalar_indices.get(&span.range.end)?;
        let range_geometry = &geometry[scalar_start..scalar_end];
        let logical = union_layout_rects(
            &range_geometry
                .iter()
                .map(|character| character.bounds)
                .collect::<Vec<_>>(),
        )?;
        let visual_rects = custom_text_span_fragments(range_geometry);
        let visible_rects = visual_rects
            .iter()
            .filter_map(|rect| {
                runtime.clip_custom_render_geometry_rect(ir, snap, geometry_target, *rect)
            })
            .collect::<Vec<_>>();
        let visible = union_layout_rects(&visible_rects);
        let visibility = visibility_state(Some(logical), visible);
        let visible_bounds = visible.map(bounds_from_rect);
        let legacy_bounds = visible_bounds.unwrap_or(fission_test_driver::Bounds {
            x: 0.0,
            y: 0.0,
            width: 0.0,
            height: 0.0,
        });
        let hyperlink = span.hyperlink.clone();
        let role = match span.role {
            fission_core::public::CustomTextSemanticRole::Paragraph
            | fission_core::public::CustomTextSemanticRole::Heading { .. } => Role::Text,
            fission_core::public::CustomTextSemanticRole::List => Role::List,
            fission_core::public::CustomTextSemanticRole::ListItem => Role::ListItem,
            fission_core::public::CustomTextSemanticRole::Link => Role::Link,
            fission_core::public::CustomTextSemanticRole::Math => Role::Text,
        };
        let label = span
            .accessible_name
            .clone()
            .unwrap_or_else(|| text[span.range.clone()].to_owned());
        let mut span_semantics = Semantics {
            role,
            label: Some(label.clone()),
            identifier: span.identifier.clone(),
            hyperlink,
            ..Semantics::default()
        };
        if matches!(
            span.role,
            fission_core::public::CustomTextSemanticRole::Link
        ) {
            span_semantics.focusable = true;
        }
        let child_ids = child_indices_by_parent
            .get(&span.id)
            .into_iter()
            .flatten()
            .filter_map(|child_index| ids.get(&spans[*child_index].id).map(ToString::to_string))
            .collect::<Vec<_>>();
        let id = ids[&span.id];
        let parent = span
            .parent
            .and_then(|parent_id| ids.get(&parent_id).copied())
            .unwrap_or(owner);
        let heading_level = match span.role {
            fission_core::public::CustomTextSemanticRole::Heading { level } => Some(level),
            _ => None,
        };
        let link_target = span.hyperlink.as_ref().map(|link| link.href.clone());
        let semantic_node = fission_test_driver::SemanticNode {
            identifier: span.identifier.clone(),
            widget_id: id.to_string(),
            stable_node_id: id.to_string(),
            parent: Some(parent.to_string()),
            children: child_ids,
            role: match span.role {
                fission_core::public::CustomTextSemanticRole::Paragraph => "Paragraph".into(),
                fission_core::public::CustomTextSemanticRole::Heading { .. } => "Heading".into(),
                fission_core::public::CustomTextSemanticRole::List => "List".into(),
                fission_core::public::CustomTextSemanticRole::ListItem => "ListItem".into(),
                fission_core::public::CustomTextSemanticRole::Link => "Link".into(),
                fission_core::public::CustomTextSemanticRole::Math => "Math".into(),
            },
            label: Some(label),
            value: None,
            text_range: Some((span.range.start, span.range.end)),
            heading_level,
            link_target,
            value_present: false,
            focusable: span_semantics.focusable,
            focused: false,
            sequential_focusable: span_semantics.is_sequentially_focusable(),
            text_editable: false,
            disabled: false,
            read_only: true,
            checked: None,
            selected: None,
            current_item: None,
            expanded: None,
            has_popup: None,
            orientation: None,
            modal: false,
            required: false,
            invalid: false,
            controls: Vec::new(),
            labelled_by: Vec::new(),
            described_by: Vec::new(),
            active_descendant: None,
            actions: Vec::new(),
            text_selection: None,
            masked: false,
            scrollable_x: false,
            scrollable_y: false,
            logical_bounds: bounds_from_rect(logical),
            visible_bounds,
            visibility,
            x: legacy_bounds.x,
            y: legacy_bounds.y,
            width: legacy_bounds.width,
            height: legacy_bounds.height,
        };
        records.push(SemanticRecord {
            id,
            semantics: span_semantics,
            node: semantic_node,
            accessible_name: span.accessible_name.clone(),
            link_fragments: visible_rects
                .iter()
                .map(|rect| bounds_from_rect(*rect))
                .collect(),
        });
    }
    Some(records)
}

fn custom_text_span_fragments(
    geometry: &[fission_core::public::CustomTextCharacterGeometry],
) -> Vec<LayoutRect> {
    let mut fragments = Vec::new();
    let mut start = 0;
    for index in 1..=geometry.len() {
        let same_line = index < geometry.len()
            && custom_text_characters_share_line(geometry[index - 1], geometry[index]);
        if same_line {
            continue;
        }
        if let Some(fragment) = union_layout_rects(
            &geometry[start..index]
                .iter()
                .map(|character| character.bounds)
                .collect::<Vec<_>>(),
        ) {
            fragments.push(fragment);
        }
        start = index;
    }
    fragments
}

fn custom_text_characters_share_line(
    left: fission_core::public::CustomTextCharacterGeometry,
    right: fission_core::public::CustomTextCharacterGeometry,
) -> bool {
    use fission_core::public::CustomTextDirection;

    match (left.direction, right.direction) {
        (
            CustomTextDirection::LeftToRight | CustomTextDirection::RightToLeft,
            CustomTextDirection::LeftToRight | CustomTextDirection::RightToLeft,
        ) => {
            left.bounds.y().max(right.bounds.y()) < left.bounds.bottom().min(right.bounds.bottom())
        }
        (
            CustomTextDirection::TopToBottom | CustomTextDirection::BottomToTop,
            CustomTextDirection::TopToBottom | CustomTextDirection::BottomToTop,
        ) => left.bounds.x().max(right.bounds.x()) < left.bounds.right().min(right.bounds.right()),
        _ => false,
    }
}

/// Returns semantic widget IDs in authored IR child order. HashMap iteration
/// and WidgetId ordering are stable for neither visual nor screen-reader
/// reading order, so DOM projections must traverse the retained tree.
pub(crate) fn semantic_ids_in_reading_order(ir: &CoreIR) -> Vec<WidgetId> {
    let mut output = Vec::new();
    if let Some(root) = ir.root {
        // Use an explicit stack: deeply nested documents must also work on
        // the smaller WebAssembly stack. Push in reverse to preserve reading order.
        let mut pending = vec![root];
        let mut visited = HashSet::new();
        while let Some(id) = pending.pop() {
            if !visited.insert(id) {
                continue;
            }
            let Some(node) = ir.nodes.get(&id) else {
                continue;
            };
            match node.op {
                Op::Structural(fission_ir::StructuralOp::InteractionInert { .. }) => continue,
                Op::Semantics(_) => output.push(id),
                _ => {}
            }
            pending.extend(node.children.iter().rev().copied());
        }
    } else {
        // A detached IR is only valid in a few synthetic/test contexts. Keep
        // those inspectable, but make the fallback deterministic.
        output.extend(ir.nodes.iter().filter_map(|(id, node)| {
            matches!(node.op, fission_ir::Op::Semantics(_)).then_some(*id)
        }));
        output.sort_by_key(|id| id.as_u128());
    }
    output
}

#[cfg(test)]
mod reading_order_tests {
    use super::semantic_ids_in_reading_order;
    use fission_ir::{CoreIR, CoreNode, Op, Semantics, WidgetId};

    fn add_semantic_node(ir: &mut CoreIR, id: WidgetId, children: &[WidgetId]) {
        ir.nodes.insert(
            id,
            CoreNode {
                id,
                op: Op::Semantics(Semantics::default()),
                composite: Default::default(),
                children: children.to_vec(),
                parent: None,
                hash: 0,
            },
        );
        for child in children {
            ir.nodes
                .get_mut(child)
                .expect("child node is inserted before its parent")
                .parent = Some(id);
        }
    }

    #[test]
    fn semantic_reading_order_follows_ir_children_not_widget_ids() {
        let mut ir = CoreIR::default();
        let root = WidgetId::from_u128(10);
        let first = WidgetId::from_u128(30);
        let first_child = WidgetId::from_u128(40);
        let second = WidgetId::from_u128(20);

        add_semantic_node(&mut ir, first_child, &[]);
        add_semantic_node(&mut ir, first, &[first_child]);
        add_semantic_node(&mut ir, second, &[]);
        add_semantic_node(&mut ir, root, &[first, second]);
        ir.root = Some(root);

        assert_eq!(
            semantic_ids_in_reading_order(&ir),
            vec![root, first, first_child, second]
        );
    }

    #[test]
    fn detached_semantic_ir_uses_a_deterministic_fallback_order() {
        let mut ir = CoreIR::default();
        let higher = WidgetId::from_u128(30);
        let lower = WidgetId::from_u128(20);
        add_semantic_node(&mut ir, higher, &[]);
        add_semantic_node(&mut ir, lower, &[]);

        assert_eq!(semantic_ids_in_reading_order(&ir), vec![lower, higher]);
    }
}

fn semantic_record_for_node(
    ir: &CoreIR,
    snap: &fission_layout::LayoutSnapshot,
    scroll: &fission_core::ScrollStateMap,
    focused_widget: Option<WidgetId>,
    id: WidgetId,
    children: Vec<String>,
) -> Option<SemanticRecord> {
    let node = ir.nodes.get(&id)?;
    let fission_ir::Op::Semantics(semantics) = &node.op else {
        return None;
    };
    let layout_target = layout_target_for_semantic(ir, snap, id).unwrap_or(id);
    let inline_link_rects =
        fission_core::ui::widgets::text::rich_text_link_rects(ir, snap, id).map(|(_, rects)| rects);
    let (logical, visual, visible, link_fragments) = if let Some(rects) = inline_link_rects {
        let visual_rects = rects
            .iter()
            .filter_map(|rect| visual_rect_for_layout_rect(ir, scroll, id, *rect))
            .collect::<Vec<_>>();
        let visible_rects = visual_rects
            .iter()
            .filter_map(|rect| clipped_visible_rect_for_layout_rect(ir, snap, scroll, id, *rect))
            .collect::<Vec<_>>();
        let fragments = visible_rects
            .iter()
            .map(|rect| bounds_from_rect(*rect))
            .collect();
        (
            union_layout_rects(&rects).unwrap_or_else(|| LayoutRect::new(0.0, 0.0, 0.0, 0.0)),
            union_layout_rects(&visual_rects),
            union_layout_rects(&visible_rects),
            fragments,
        )
    } else {
        let logical = snap
            .get_node_rect(layout_target)
            .unwrap_or_else(|| LayoutRect::new(0.0, 0.0, 0.0, 0.0));
        (
            logical,
            visual_rect_for_node(ir, snap, scroll, layout_target),
            clipped_visible_rect_for_node(ir, snap, scroll, layout_target),
            Vec::new(),
        )
    };
    let visibility = visibility_state(visual, visible);
    let visible_bounds = visible.map(bounds_from_rect);
    let legacy_bounds = visible_bounds.unwrap_or(fission_test_driver::Bounds {
        x: 0.0,
        y: 0.0,
        width: 0.0,
        height: 0.0,
    });
    let value_present = semantics
        .value
        .as_deref()
        .map(|value| !value.is_empty())
        .unwrap_or(false);
    let value = if semantics.masked {
        None
    } else {
        semantics.value.clone()
    };
    let semantic_node = fission_test_driver::SemanticNode {
        identifier: semantics.identifier.clone(),
        widget_id: id.to_string(),
        stable_node_id: id.to_string(),
        parent: nearest_semantic_parent(ir, id).map(|parent| parent.to_string()),
        children,
        role: format!("{:?}", semantics.role),
        label: semantics.label.clone(),
        value,
        text_range: None,
        heading_level: None,
        link_target: None,
        value_present,
        focusable: semantics.focusable,
        focused: focused_widget == Some(id),
        sequential_focusable: semantics.is_sequentially_focusable(),
        text_editable: semantics.supports_text_editing(),
        disabled: semantics.disabled,
        read_only: semantics.read_only,
        checked: semantics.checked,
        selected: semantics.selected,
        current_item: semantics
            .current_item
            .map(|current_item| current_item.as_aria_value().to_owned()),
        expanded: semantics.expanded,
        has_popup: semantics.has_popup.map(|value| format!("{value:?}")),
        orientation: semantics.orientation.map(|value| format!("{value:?}")),
        modal: semantics.modal,
        required: semantics.required,
        invalid: matches!(
            semantics.validation_state,
            fission_ir::TextFieldValidationState::Invalid
        ),
        controls: semantics.controls.iter().map(ToString::to_string).collect(),
        labelled_by: semantics
            .labelled_by
            .iter()
            .map(ToString::to_string)
            .collect(),
        described_by: semantics
            .described_by
            .iter()
            .map(ToString::to_string)
            .collect(),
        active_descendant: semantics.active_descendant.map(|id| id.to_string()),
        actions: semantics
            .actions
            .entries
            .iter()
            .map(|entry| format!("{:?}", entry.trigger))
            .collect(),
        text_selection: semantics.text_selection,
        masked: semantics.masked,
        scrollable_x: semantics.scrollable_x,
        scrollable_y: semantics.scrollable_y,
        logical_bounds: bounds_from_rect(logical),
        visible_bounds,
        visibility,
        x: legacy_bounds.x,
        y: legacy_bounds.y,
        width: legacy_bounds.width,
        height: legacy_bounds.height,
    };
    Some(SemanticRecord {
        id,
        semantics: semantics.clone(),
        node: semantic_node,
        accessible_name: None,
        link_fragments,
    })
}

fn visual_rect_for_layout_rect(
    ir: &CoreIR,
    scroll: &fission_core::ScrollStateMap,
    node_id: WidgetId,
    mut rect: LayoutRect,
) -> Option<LayoutRect> {
    let mut current = ir.nodes.get(&node_id).and_then(|node| node.parent);
    while let Some(parent_id) = current {
        let parent = ir.nodes.get(&parent_id)?;
        if let fission_ir::Op::Layout(fission_ir::LayoutOp::Scroll { direction, .. }) = &parent.op {
            let offset = scroll.get_offset(parent_id);
            match direction {
                fission_ir::FlexDirection::Row => rect.origin.x -= offset,
                fission_ir::FlexDirection::Column => rect.origin.y -= offset,
            }
        }
        current = parent.parent;
    }
    Some(rect)
}

fn clipped_visible_rect_for_layout_rect(
    ir: &CoreIR,
    snap: &fission_layout::LayoutSnapshot,
    scroll: &fission_core::ScrollStateMap,
    node_id: WidgetId,
    rect: LayoutRect,
) -> Option<LayoutRect> {
    let viewport = LayoutRect::new(
        0.0,
        0.0,
        snap.viewport_size.width,
        snap.viewport_size.height,
    );
    let mut visible = intersect_rect(rect, viewport)?;
    let mut current = ir.nodes.get(&node_id).and_then(|node| node.parent);
    while let Some(parent_id) = current {
        let parent = ir.nodes.get(&parent_id)?;
        if matches!(
            parent.op,
            fission_ir::Op::Layout(fission_ir::LayoutOp::Scroll { .. })
                | fission_ir::Op::Layout(fission_ir::LayoutOp::Clip { .. })
        ) {
            visible = intersect_rect(visible, visual_rect_for_node(ir, snap, scroll, parent_id)?)?;
        }
        current = parent.parent;
    }
    Some(visible)
}

fn union_layout_rects(rects: &[LayoutRect]) -> Option<LayoutRect> {
    let first = *rects.first()?;
    let (left, top, right, bottom) = rects.iter().skip(1).fold(
        (first.x(), first.y(), first.right(), first.bottom()),
        |(left, top, right, bottom), rect| {
            (
                left.min(rect.x()),
                top.min(rect.y()),
                right.max(rect.right()),
                bottom.max(rect.bottom()),
            )
        },
    );
    Some(LayoutRect::new(left, top, right - left, bottom - top))
}

fn selector_matches_semantics(
    id: WidgetId,
    semantics: &Semantics,
    selector: &fission_test_driver::Selector,
) -> bool {
    match selector {
        fission_test_driver::Selector::SemanticIdentifier { identifier }
        | fission_test_driver::Selector::AccessibilityIdentifier { identifier } => {
            semantics.identifier.as_deref() == Some(identifier.as_str())
        }
        fission_test_driver::Selector::TestId { test_id } => {
            semantics.identifier.as_deref() == Some(test_id.as_str())
        }
        fission_test_driver::Selector::WidgetId { widget_id } => {
            id == parse_widget_selector(widget_id)
        }
        fission_test_driver::Selector::RoleLabel { role, label } => {
            format!("{:?}", semantics.role).eq_ignore_ascii_case(role)
                && semantics.label.as_deref() == Some(label.as_str())
        }
        fission_test_driver::Selector::Label { label } => {
            semantics.label.as_deref() == Some(label.as_str())
        }
    }
}

pub(crate) fn parse_widget_selector(widget_id: &str) -> WidgetId {
    let trimmed = widget_id
        .strip_prefix("WidgetId(")
        .and_then(|value| value.strip_suffix(')'))
        .unwrap_or(widget_id)
        .trim_start_matches("0x");
    if trimmed.len() == 32 {
        if let Ok(raw) = u128::from_str_radix(trimmed, 16) {
            return WidgetId::from_u128(raw);
        }
    }
    WidgetId::explicit(widget_id)
}

pub(crate) fn selector_failure(
    query: fission_test_driver::SelectorQuery,
    kind: fission_test_driver::SelectorFailureKind,
    message: impl Into<String>,
    records: Vec<(SemanticRecord, Option<String>)>,
) -> fission_test_driver::TestResponse {
    fission_test_driver::TestResponse::SelectorError {
        failure: fission_test_driver::SelectorFailure {
            kind,
            selector: query,
            candidates: records
                .into_iter()
                .take(50)
                .map(
                    |(record, rejected_reason)| fission_test_driver::SelectorCandidate {
                        node: record.node,
                        rejected_reason,
                    },
                )
                .collect(),
            message: message.into(),
        },
    }
}

pub(crate) fn resolve_selector_record(
    pipeline: &Pipeline,
    scroll: &fission_core::ScrollStateMap,
    query: &fission_test_driver::SelectorQuery,
) -> std::result::Result<SemanticRecord, fission_test_driver::TestResponse> {
    let mut runtime = fission_core::Runtime::default();
    runtime.runtime_state.scroll = scroll.clone();
    if let Some(ir) = pipeline.prev_ir.as_ref() {
        runtime.runtime_state.viewport.reconcile(ir);
    }
    resolve_selector_record_with_runtime(pipeline, &runtime, query)
}

pub(crate) fn resolve_selector_record_with_runtime(
    pipeline: &Pipeline,
    runtime: &fission_core::Runtime,
    query: &fission_test_driver::SelectorQuery,
) -> std::result::Result<SemanticRecord, fission_test_driver::TestResponse> {
    super::record_web_test_diagnostic(
        200,
        pipeline
            .prev_ir
            .as_ref()
            .map_or(0, |ir| ir.nodes.len() as u32),
    );
    let (Some(ir), Some(snap)) = (&pipeline.prev_ir, &pipeline.last_snapshot) else {
        return Err(selector_failure(
            query.clone(),
            fission_test_driver::SelectorFailureKind::StaleFrame,
            "no frame rendered yet",
            Vec::new(),
        ));
    };

    super::record_web_test_diagnostic(201, ir.nodes.len() as u32);
    let scope_id = query
        .scope
        .as_ref()
        .map(|scope_query| resolve_selector_record_with_runtime(pipeline, runtime, scope_query))
        .transpose()?
        .map(|scope| scope.id);

    // Selector actions usually resolve a unique identifier. Avoid building and
    // measuring every semantic node for that common path: large retained trees
    // can contain thousands of nodes, and each node's visibility needs an
    // ancestor walk through clipping, scrolling, and viewport containers.
    super::record_web_test_diagnostic(202, ir.nodes.len() as u32);
    let mut matched_ids = Vec::new();
    for (index, (id, node)) in ir.nodes.iter().enumerate() {
        if index % 64 == 0 {
            super::record_web_test_diagnostic(203, index as u32);
        }
        let fission_ir::Op::Semantics(semantics) = &node.op else {
            continue;
        };
        if !selector_matches_semantics(*id, semantics, &query.selector) {
            continue;
        }
        if scope_id.is_some_and(|scope| !is_descendant_of(ir, *id, scope)) {
            continue;
        }
        if fission_core::hit_test::is_interaction_inert(ir, *id) {
            continue;
        }
        if !fission_core::hit_test::is_in_active_responsive_branch(ir, snap, *id) {
            continue;
        }
        matched_ids.push(*id);
    }
    super::record_web_test_diagnostic(204, matched_ids.len() as u32);
    matched_ids.sort_by_key(|id| id.as_u128());
    super::record_web_test_diagnostic(205, matched_ids.len() as u32);
    let mut matched: Vec<SemanticRecord> = matched_ids
        .into_iter()
        .filter_map(|id| {
            super::record_web_test_diagnostic(206, 0);
            semantic_record_for_node(
                ir,
                snap,
                &runtime.runtime_state.scroll,
                runtime.runtime_state.interaction.focused,
                id,
                semantic_children_for(ir, snap, id),
            )
        })
        .collect();
    update_runtime_semantic_bounds(ir, snap, runtime, &mut matched);
    super::record_web_test_diagnostic(207, matched.len() as u32);

    let scoped = if matched.is_empty() && query.include_candidates {
        // Keep the existing diagnostic candidate list when a selector misses.
        // This slower path is only needed to explain a failed selector; valid
        // selector actions and quiet polling do not materialize the whole tree.
        let all = collect_semantic_records_with_runtime(ir, snap, runtime);
        match scope_id {
            Some(scope) => all
                .into_iter()
                .filter(|record| is_descendant_of(ir, record.id, scope))
                .collect(),
            None => all,
        }
    } else {
        matched.clone()
    };

    if matched.is_empty() {
        return Err(selector_failure(
            query.clone(),
            fission_test_driver::SelectorFailureKind::NoMatch,
            "selector did not match any semantic node",
            scoped
                .into_iter()
                .map(|record| (record, Some("selector did not match".into())))
                .collect(),
        ));
    }

    let visible_matched: Vec<SemanticRecord> = matched
        .into_iter()
        .filter(|record| {
            query.include_hidden
                || record.node.visibility != fission_test_driver::VisibilityState::Hidden
        })
        .collect();
    if visible_matched.is_empty() {
        return Err(selector_failure(
            query.clone(),
            fission_test_driver::SelectorFailureKind::FoundButNotVisible,
            "selector matched node(s), but none are visible",
            scoped
                .into_iter()
                .map(|record| (record, Some("matched but hidden".into())))
                .collect(),
        ));
    }

    if let Some(index) = query.index {
        return visible_matched.get(index).cloned().ok_or_else(|| {
            selector_failure(
                query.clone(),
                fission_test_driver::SelectorFailureKind::NoMatch,
                format!("selector matched fewer than {} node(s)", index + 1),
                visible_matched
                    .into_iter()
                    .map(|record| (record, Some("candidate index out of range".into())))
                    .collect(),
            )
        });
    }

    if query.include_hidden && visible_matched.len() > 1 {
        let laid_out = visible_matched
            .iter()
            .filter(|record| {
                record.node.logical_bounds.width > 0.0 || record.node.logical_bounds.height > 0.0
            })
            .cloned()
            .collect::<Vec<_>>();
        if let [record] = laid_out.as_slice() {
            return Ok(record.clone());
        }
    }

    if visible_matched.len() > 1 {
        return Err(selector_failure(
            query.clone(),
            fission_test_driver::SelectorFailureKind::Ambiguous,
            "selector matched multiple semantic nodes; provide index or scope",
            visible_matched
                .into_iter()
                .map(|record| (record, Some("ambiguous match".into())))
                .collect(),
        ));
    }

    Ok(visible_matched.into_iter().next().unwrap())
}

fn semantic_children_for(
    ir: &CoreIR,
    snap: &fission_layout::LayoutSnapshot,
    parent_id: WidgetId,
) -> Vec<String> {
    let mut children = Vec::new();
    let mut stack = ir
        .nodes
        .get(&parent_id)
        .map(|node| node.children.clone())
        .unwrap_or_default();

    while let Some(id) = stack.pop() {
        let Some(node) = ir.nodes.get(&id) else {
            continue;
        };
        if matches!(node.op, fission_ir::Op::Semantics(_)) {
            if !fission_core::hit_test::is_interaction_inert(ir, id)
                && fission_core::hit_test::is_in_active_responsive_branch(ir, snap, id)
                && nearest_semantic_parent(ir, id) == Some(parent_id)
            {
                children.push(id);
            }
            // Descendant semantics belong to this semantic node, so they are
            // not children of `parent_id` in the flattened accessibility tree.
            continue;
        }
        stack.extend(node.children.iter().copied());
    }

    children.sort_by_key(|id| id.as_u128());
    children.into_iter().map(|id| id.to_string()).collect()
}

pub(crate) fn selector_center(record: &SemanticRecord) -> Option<LayoutPoint> {
    let bounds = record.node.visible_bounds?;
    (bounds.width > 0.0 && bounds.height > 0.0).then(|| {
        LayoutPoint::new(
            bounds.x + bounds.width / 2.0,
            bounds.y + bounds.height / 2.0,
        )
    })
}
