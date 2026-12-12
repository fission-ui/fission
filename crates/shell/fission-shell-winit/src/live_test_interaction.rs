//! Semantic LiveTest interactions against the retained runtime and layout.
use super::*;

pub(super) fn rects_intersect(a: LayoutRect, b: LayoutRect) -> bool {
    a.x() < b.right() && a.right() > b.x() && a.y() < b.bottom() && a.bottom() > b.y()
}

pub(super) fn visual_rect_for_node(
    ir: &CoreIR,
    snap: &fission_layout::LayoutSnapshot,
    scroll: &fission_core::ScrollStateMap,
    node_id: WidgetId,
) -> Option<LayoutRect> {
    let mut rect = snap.get_node_rect(node_id)?;
    let mut current = ir.nodes.get(&node_id).and_then(|node| node.parent);
    while let Some(parent_id) = current {
        let Some(parent) = ir.nodes.get(&parent_id) else {
            break;
        };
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

pub(super) fn rect_visible_in_scroll_ancestors(
    ir: &CoreIR,
    snap: &fission_layout::LayoutSnapshot,
    scroll: &fission_core::ScrollStateMap,
    node_id: WidgetId,
    rect: LayoutRect,
) -> bool {
    let viewport = LayoutRect::new(
        0.0,
        0.0,
        snap.viewport_size.width,
        snap.viewport_size.height,
    );
    if !rects_intersect(rect, viewport) {
        return false;
    }

    let mut current = ir.nodes.get(&node_id).and_then(|node| node.parent);
    while let Some(parent_id) = current {
        let Some(parent) = ir.nodes.get(&parent_id) else {
            break;
        };
        if matches!(
            parent.op,
            fission_ir::Op::Layout(fission_ir::LayoutOp::Scroll { .. })
                | fission_ir::Op::Layout(fission_ir::LayoutOp::Clip { .. })
        ) {
            let Some(parent_rect) = visual_rect_for_node(ir, snap, scroll, parent_id) else {
                return false;
            };
            if !rects_intersect(rect, parent_rect) {
                return false;
            }
        }
        current = parent.parent;
    }

    true
}

pub(super) fn intersect_rect(a: LayoutRect, b: LayoutRect) -> Option<LayoutRect> {
    let left = a.x().max(b.x());
    let top = a.y().max(b.y());
    let right = a.right().min(b.right());
    let bottom = a.bottom().min(b.bottom());
    (right > left && bottom > top).then(|| LayoutRect::new(left, top, right - left, bottom - top))
}

pub(super) fn clipped_visible_rect_for_node(
    ir: &CoreIR,
    snap: &fission_layout::LayoutSnapshot,
    scroll: &fission_core::ScrollStateMap,
    node_id: WidgetId,
) -> Option<LayoutRect> {
    let viewport = LayoutRect::new(
        0.0,
        0.0,
        snap.viewport_size.width,
        snap.viewport_size.height,
    );
    let mut visible = intersect_rect(visual_rect_for_node(ir, snap, scroll, node_id)?, viewport)?;

    let mut current = ir.nodes.get(&node_id).and_then(|node| node.parent);
    while let Some(parent_id) = current {
        let Some(parent) = ir.nodes.get(&parent_id) else {
            break;
        };
        if matches!(
            parent.op,
            fission_ir::Op::Layout(fission_ir::LayoutOp::Scroll { .. })
                | fission_ir::Op::Layout(fission_ir::LayoutOp::Clip { .. })
        ) {
            let parent_rect = visual_rect_for_node(ir, snap, scroll, parent_id)?;
            visible = intersect_rect(visible, parent_rect)?;
        }
        current = parent.parent;
    }

    Some(visible)
}

pub(super) fn dispatch_semantics_action(
    ir: &CoreIR,
    runtime: &mut Runtime,
    target: WidgetId,
    semantics: &Semantics,
    trigger: ActionTrigger,
    input: ActionInput,
) -> bool {
    if fission_core::hit_test::is_interaction_inert(ir, target) {
        return false;
    }
    let entry = semantics
        .actions
        .entries
        .iter()
        .find(|entry| entry.trigger == trigger);
    let input = scoped_action_input_for_node(ir, target, input);
    let mut handled = false;
    if let Some(entry) = entry {
        handled = runtime
            .dispatch_with_input(
                ActionEnvelope {
                    id: ActionId::from_u128(entry.action_id),
                    payload: entry.payload_data.clone().unwrap_or_default(),
                },
                target,
                &input,
            )
            .is_ok();
    }
    let activation_action_bound = entry.is_some();
    if trigger == ActionTrigger::Default && !activation_action_bound {
        if let Some(hyperlink) = semantics.hyperlink.clone() {
            handled |= runtime
                .dispatch_with_input(
                    fission_core::NavigationRequested::new(fission_core::NavigationCommand::Open(
                        hyperlink,
                    ))
                    .into(),
                    target,
                    &input,
                )
                .is_ok();
        }
    }
    handled
}

pub(super) fn scoped_action_input_for_node(
    ir: &CoreIR,
    target: WidgetId,
    input: ActionInput,
) -> ActionInput {
    let mut current_id = Some(target);
    while let Some(id) = current_id {
        let Some(node) = ir.nodes.get(&id) else {
            break;
        };
        if let Op::Semantics(semantics) = &node.op {
            if let Some(scope_id) = semantics.action_scope_id {
                return ActionInput::scoped_raw(scope_id, target, input);
            }
        }
        current_id = node.parent;
    }
    input
}

pub(super) fn log_input_dispatch_failure(origin: &str, target: Option<WidgetId>) {
    match target {
        Some(target) => eprintln!("Fission input dispatch failed ({origin}, target {target})"),
        None => eprintln!("Fission input dispatch failed ({origin})"),
    }
}

pub(super) fn set_focus_for_test(
    runtime: &mut Runtime,
    ir: &CoreIR,
    target: WidgetId,
    semantics: &Semantics,
) -> bool {
    if !semantics.focusable
        || semantics.disabled
        || fission_core::hit_test::is_interaction_inert(ir, target)
    {
        return false;
    }
    runtime
        .set_focused_widget(ir, Some(target), fission_core::TextEditSource::Programmatic)
        .unwrap_or(false)
}

pub(super) fn set_text_value_for_test(
    runtime: &mut Runtime,
    ir: &CoreIR,
    layout: &fission_layout::LayoutSnapshot,
    record: &SemanticRecord,
    value: &str,
) -> bool {
    if !record.semantics.supports_text_editing()
        || record.semantics.disabled
        || record.semantics.read_only
        || !record
            .semantics
            .actions
            .entries
            .iter()
            .any(|entry| entry.trigger == ActionTrigger::TextChanged)
    {
        return false;
    }
    // 450–466 are reserved for FillText dispatch. The bridge's submit/query/
    // poll diagnostics use 410–435 and are recorded in the same trace stream.
    record_web_test_diagnostic(455, 0);
    set_focus_for_test(runtime, ir, record.id, &record.semantics);
    record_web_test_diagnostic(456, 0);
    record_web_test_diagnostic(457, 0);
    let applied = runtime
        .apply_text_edit_command_to(
            ir,
            layout,
            record.id,
            fission_core::TextEditCommand::SetValue {
                value: fission_core::TextEditingValue::from_text(value),
                source: fission_core::TextEditSource::Programmatic,
                phase: fission_core::TextValuePhase::Committed,
            },
        )
        .unwrap_or(false);
    record_web_test_diagnostic(458, applied as u32);
    applied
}

pub(super) fn resolve_selector_response(
    pipeline: &Pipeline,
    runtime: &Runtime,
    query: &fission_test_driver::SelectorQuery,
) -> fission_test_driver::TestResponse {
    match resolve_selector_record_with_runtime(pipeline, runtime, query) {
        Ok(record) => fission_test_driver::TestResponse::SelectorResolved { node: record.node },
        Err(error) => error,
    }
}

pub(super) fn handle_scroll_into_view_selector(
    query: &fission_test_driver::SelectorQuery,
    runtime: &mut Runtime,
    pipeline: &Pipeline,
) -> (fission_test_driver::TestResponse, bool) {
    let mut hidden_query = query.clone();
    hidden_query.include_hidden = true;
    match resolve_selector_record_with_runtime(pipeline, runtime, &hidden_query) {
        Ok(record) => {
            let needs_scroll =
                record.node.visibility != fission_test_driver::VisibilityState::FullyVisible;
            if needs_scroll {
                let target = pipeline
                    .prev_ir
                    .as_ref()
                    .zip(pipeline.last_snapshot.as_ref())
                    .and_then(|(ir, snapshot)| layout_target_for_semantic(ir, snapshot, record.id))
                    .unwrap_or(record.id);
                runtime.queue_scroll_into_view(ScrollIntoViewRequest {
                    container: None,
                    target,
                    axis: ScrollAxis::Both,
                    alignment: ScrollAlignment::Nearest,
                    padding: [8.0, 8.0, 8.0, 8.0],
                    behavior: ScrollBehavior::Instant,
                    if_needed: true,
                });
            }
            (
                fission_test_driver::TestResponse::SelectorResolved { node: record.node },
                needs_scroll,
            )
        }
        Err(error) => (error, false),
    }
}

pub(super) fn handle_pointer_selector(
    query: &fission_test_driver::SelectorQuery,
    runtime: &mut Runtime,
    pipeline: &Pipeline,
    button: PointerButton,
    click: bool,
) -> fission_test_driver::TestResponse {
    let (Some(ir), Some(snap)) = (&pipeline.prev_ir, &pipeline.last_snapshot) else {
        return selector_failure(
            query.clone(),
            fission_test_driver::SelectorFailureKind::StaleFrame,
            "no frame rendered yet",
            Vec::new(),
        );
    };
    let record = match resolve_selector_record_with_runtime(pipeline, runtime, query) {
        Ok(record) => record,
        Err(error) => return error,
    };
    if record.semantics.disabled {
        return selector_failure(
            query.clone(),
            fission_test_driver::SelectorFailureKind::Disabled,
            "selector target is disabled",
            vec![(record, Some("disabled".into()))],
        );
    }
    let Some(point) = selector_center(&record) else {
        return selector_failure(
            query.clone(),
            fission_test_driver::SelectorFailureKind::FoundButNotVisible,
            "selector target is not visible",
            vec![(record, Some("not visible".into()))],
        );
    };
    let event = if click {
        PointerEvent::Down {
            pointer_id: Default::default(),
            kind: Default::default(),
            point,
            button: button.clone(),
            modifiers: 0,
        }
    } else {
        PointerEvent::Move {
            pointer_id: Default::default(),
            kind: Default::default(),
            point,
            modifiers: 0,
        }
    };
    let down = match runtime.handle_input_with_outcome(InputEvent::Pointer(event), ir, snap) {
        Ok(outcome) => outcome,
        Err(error) => {
            return fission_test_driver::TestResponse::Error {
                message: format!("pointer down for selector failed: {error:#}"),
            };
        }
    };
    let mut dispatched_actions = down.dispatched_actions;
    let mut custom_render_handled = down.custom_render_object_handled;
    if click {
        let up = match runtime.handle_input_with_outcome(
            InputEvent::Pointer(PointerEvent::Up {
                pointer_id: Default::default(),
                kind: Default::default(),
                point,
                button,
                modifiers: 0,
            }),
            ir,
            snap,
        ) {
            Ok(outcome) => outcome,
            Err(error) => {
                return fission_test_driver::TestResponse::Error {
                    message: format!("pointer up for selector failed: {error:#}"),
                };
            }
        };
        dispatched_actions |= up.dispatched_actions;
        custom_render_handled |= up.custom_render_object_handled;
        if !dispatched_actions
            && !custom_render_handled
            && has_default_activation_in_ancestry(ir, record.id)
        {
            return fission_test_driver::TestResponse::Error {
                message: format!(
                    "pointer tap resolved selector {:?} at ({:.1}, {:.1}) but did not dispatch its Default action",
                    query, point.x, point.y
                ),
            };
        }
    }
    fission_test_driver::TestResponse::Ok {}
}

fn has_default_activation_in_ancestry(ir: &CoreIR, start: WidgetId) -> bool {
    let mut current = Some(start);
    while let Some(node_id) = current {
        let Some(node) = ir.nodes.get(&node_id) else {
            break;
        };
        if let fission_ir::Op::Semantics(semantics) = &node.op {
            if semantics.hyperlink.is_some()
                || semantics
                    .actions
                    .entries
                    .iter()
                    .any(|entry| entry.trigger == ActionTrigger::Default)
            {
                return true;
            }
        }
        current = node.parent;
    }
    false
}

pub(super) fn handle_activate_selector(
    query: &fission_test_driver::SelectorQuery,
    runtime: &mut Runtime,
    pipeline: &Pipeline,
) -> fission_test_driver::TestResponse {
    let record = match resolve_selector_record_with_runtime(pipeline, runtime, query) {
        Ok(record) => record,
        Err(error) => return error,
    };
    if record.semantics.disabled {
        return selector_failure(
            query.clone(),
            fission_test_driver::SelectorFailureKind::Disabled,
            "selector target is disabled",
            vec![(record, Some("disabled".into()))],
        );
    }
    if !dispatch_semantics_action(
        pipeline
            .prev_ir
            .as_ref()
            .expect("selector resolved from rendered IR"),
        runtime,
        record.id,
        &record.semantics,
        ActionTrigger::Default,
        ActionInput::None,
    ) {
        return selector_failure(
            query.clone(),
            fission_test_driver::SelectorFailureKind::UnsupportedAction,
            "selector target has no default semantic action",
            vec![(record, Some("missing Default action".into()))],
        );
    }
    fission_test_driver::TestResponse::Ok {}
}

pub(super) fn handle_focus_selector(
    query: &fission_test_driver::SelectorQuery,
    runtime: &mut Runtime,
    pipeline: &Pipeline,
) -> fission_test_driver::TestResponse {
    let Some(ir) = pipeline.prev_ir.as_ref() else {
        return selector_failure(
            query.clone(),
            fission_test_driver::SelectorFailureKind::StaleFrame,
            "no frame rendered yet",
            Vec::new(),
        );
    };
    let record = match resolve_selector_record_with_runtime(pipeline, runtime, query) {
        Ok(record) => record,
        Err(error) => return error,
    };
    if record.semantics.disabled {
        return selector_failure(
            query.clone(),
            fission_test_driver::SelectorFailureKind::Disabled,
            "selector target is disabled",
            vec![(record, Some("disabled".into()))],
        );
    }
    if !record.semantics.focusable {
        return selector_failure(
            query.clone(),
            fission_test_driver::SelectorFailureKind::UnsupportedAction,
            "selector target is not focusable",
            vec![(record, Some("not focusable".into()))],
        );
    }
    set_focus_for_test(runtime, ir, record.id, &record.semantics);
    if let Some(layout) = pipeline.last_snapshot.as_ref() {
        runtime.update_focused_ime_state(ir, layout);
    }
    fission_test_driver::TestResponse::Ok {}
}

pub(super) fn handle_fill_text_selector(
    query: &fission_test_driver::SelectorQuery,
    text: &str,
    runtime: &mut Runtime,
    pipeline: &Pipeline,
) -> fission_test_driver::TestResponse {
    record_web_test_diagnostic(450, 0);
    let Some(ir) = pipeline.prev_ir.as_ref() else {
        return selector_failure(
            query.clone(),
            fission_test_driver::SelectorFailureKind::StaleFrame,
            "no frame rendered yet",
            Vec::new(),
        );
    };
    record_web_test_diagnostic(451, ir.nodes.len() as u32);
    let record = match resolve_selector_record_with_runtime(pipeline, runtime, query) {
        Ok(record) => record,
        Err(error) => return error,
    };
    record_web_test_diagnostic(452, 0);
    if record.semantics.disabled {
        return selector_failure(
            query.clone(),
            fission_test_driver::SelectorFailureKind::Disabled,
            "selector target is disabled",
            vec![(record, Some("disabled".into()))],
        );
    }
    if record.semantics.read_only {
        return selector_failure(
            query.clone(),
            fission_test_driver::SelectorFailureKind::ReadOnly,
            "selector target is read-only",
            vec![(record, Some("read-only".into()))],
        );
    }
    if !record.semantics.supports_text_editing() {
        return selector_failure(
            query.clone(),
            fission_test_driver::SelectorFailureKind::UnsupportedAction,
            "selector target is not a text input",
            vec![(record, Some("not a text input".into()))],
        );
    }
    let Some(layout) = pipeline.last_snapshot.as_ref() else {
        return selector_failure(
            query.clone(),
            fission_test_driver::SelectorFailureKind::StaleFrame,
            "no layout snapshot available",
            vec![(record, None)],
        );
    };
    record_web_test_diagnostic(453, 0);
    if set_text_value_for_test(runtime, ir, layout, &record, text) {
        record_web_test_diagnostic(454, 1);
        fission_test_driver::TestResponse::Ok {}
    } else {
        record_web_test_diagnostic(454, 0);
        selector_failure(
            query.clone(),
            fission_test_driver::SelectorFailureKind::UnsupportedAction,
            "text input edit could not be dispatched",
            vec![(
                record,
                Some("text input action unavailable or rejected".into()),
            )],
        )
    }
}

pub(super) fn handle_toggle_selector(
    query: &fission_test_driver::SelectorQuery,
    runtime: &mut Runtime,
    pipeline: &Pipeline,
) -> fission_test_driver::TestResponse {
    let record = match resolve_selector_record_with_runtime(pipeline, runtime, query) {
        Ok(record) => record,
        Err(error) => return error,
    };
    if record.semantics.disabled {
        return selector_failure(
            query.clone(),
            fission_test_driver::SelectorFailureKind::Disabled,
            "selector target is disabled",
            vec![(record, Some("disabled".into()))],
        );
    }
    if !matches!(record.semantics.role, Role::Checkbox | Role::Switch) {
        return selector_failure(
            query.clone(),
            fission_test_driver::SelectorFailureKind::UnsupportedAction,
            "selector target is not a checkbox or switch",
            vec![(record, Some("not toggleable".into()))],
        );
    }
    if !dispatch_semantics_action(
        pipeline
            .prev_ir
            .as_ref()
            .expect("selector resolved from rendered IR"),
        runtime,
        record.id,
        &record.semantics,
        ActionTrigger::Default,
        ActionInput::None,
    ) {
        return selector_failure(
            query.clone(),
            fission_test_driver::SelectorFailureKind::UnsupportedAction,
            "selector target has no toggle action",
            vec![(record, Some("missing Default action".into()))],
        );
    }
    fission_test_driver::TestResponse::Ok {}
}

/// Build the response for a GetText query.
pub(super) fn build_get_text_response(
    pipeline: &Pipeline,
    scroll: &fission_core::ScrollStateMap,
) -> fission_test_driver::TestResponse {
    use fission_test_driver::{TestResponse, TextItem};
    let mut items = Vec::new();
    if let (Some(ir), Some(snap)) = (pipeline.prev_ir.as_ref(), pipeline.last_snapshot.as_ref()) {
        let mut reachable = std::collections::HashSet::new();
        let mut stack = ir.root.into_iter().collect::<Vec<_>>();
        while let Some(node_id) = stack.pop() {
            if !reachable.insert(node_id) {
                continue;
            }
            if let Some(node) = ir.nodes.get(&node_id) {
                stack.extend(node.children.iter().copied());
            }
        }

        for id in reachable {
            let Some(node) = ir.nodes.get(&id) else {
                continue;
            };
            let text_content = match &node.op {
                fission_ir::Op::Paint(fission_ir::PaintOp::DrawText { text, .. }) => {
                    Some(text.clone())
                }
                fission_ir::Op::Paint(fission_ir::PaintOp::DrawRichText { runs, .. }) => {
                    Some(runs.iter().map(|r| r.text.clone()).collect::<String>())
                }
                _ => None,
            };
            if let Some(text) = text_content {
                if text.is_empty() {
                    continue;
                }
                let check_id = node.parent.unwrap_or(id);
                let rect = visual_rect_for_node(ir, snap, scroll, check_id)
                    .or_else(|| visual_rect_for_node(ir, snap, scroll, id));
                let (x, y, w, h) = rect
                    .filter(|r| rect_visible_in_scroll_ancestors(ir, snap, scroll, id, *r))
                    .map(|r| (r.x(), r.y(), r.width(), r.height()))
                    .unwrap_or((0.0, 0.0, 0.0, 0.0));
                if w <= 0.0 || h <= 0.0 {
                    continue;
                }
                items.push(TextItem {
                    text,
                    x,
                    y,
                    width: w,
                    height: h,
                });
            }
        }
    }
    items.sort_by(|left, right| {
        left.y
            .total_cmp(&right.y)
            .then_with(|| left.x.total_cmp(&right.x))
            .then_with(|| left.text.cmp(&right.text))
    });
    TestResponse::Text { items }
}

pub(super) fn find_visible_text_center(
    pipeline: &Pipeline,
    scroll: &fission_core::ScrollStateMap,
    text: &str,
) -> Option<(f32, f32)> {
    let fission_test_driver::TestResponse::Text { items } =
        build_get_text_response(pipeline, scroll)
    else {
        return None;
    };
    items
        .into_iter()
        .find(|item| item.text.contains(text) && item.width > 0.0 && item.height > 0.0)
        .map(|item| (item.x + item.width / 2.0, item.y + item.height / 2.0))
}

/// Build the response for a GetTree query.
pub(super) fn build_get_tree_response(
    pipeline: &Pipeline,
    runtime: &fission_core::Runtime,
) -> fission_test_driver::TestResponse {
    use fission_test_driver::TestResponse;
    if let (Some(ir), Some(snap)) = (&pipeline.prev_ir, &pipeline.last_snapshot) {
        let nodes = collect_semantic_records_with_runtime(ir, snap, runtime)
            .into_iter()
            .map(|record| record.node)
            .collect();
        TestResponse::Tree { nodes }
    } else {
        TestResponse::Tree { nodes: Vec::new() }
    }
}

/// Handle TapText — find text in the IR, tap at its center.
pub(super) fn handle_tap_text(
    text: &str,
    runtime: &mut Runtime,
    pipeline: &Pipeline,
) -> fission_test_driver::TestResponse {
    use fission_test_driver::TestResponse;
    if let (Some(ir), Some(snap)) = (pipeline.prev_ir.as_ref(), pipeline.last_snapshot.as_ref()) {
        if let Some((cx, cy)) =
            find_visible_text_center(pipeline, &runtime.runtime_state.scroll, text)
        {
            let point = LayoutPoint::new(cx, cy);
            let hit = fission_core::hit_test::hit_test_with_viewports(
                ir,
                snap,
                &runtime.runtime_state.scroll,
                &runtime.runtime_state.viewport,
                point,
            );
            let down = match runtime.handle_input_with_outcome(
                InputEvent::Pointer(PointerEvent::Down {
                    pointer_id: Default::default(),
                    kind: Default::default(),
                    point,
                    button: PointerButton::Primary,
                    modifiers: 0,
                }),
                ir,
                snap,
            ) {
                Ok(outcome) => outcome,
                Err(error) => {
                    return TestResponse::Error {
                        message: format!("pointer down for text {text:?} failed: {error:#}"),
                    };
                }
            };
            let up = match runtime.handle_input_with_outcome(
                InputEvent::Pointer(PointerEvent::Up {
                    pointer_id: Default::default(),
                    kind: Default::default(),
                    point,
                    button: PointerButton::Primary,
                    modifiers: 0,
                }),
                ir,
                snap,
            ) {
                Ok(outcome) => outcome,
                Err(error) => {
                    return TestResponse::Error {
                        message: format!("pointer up for text {text:?} failed: {error:#}"),
                    };
                }
            };
            let custom_render_handled =
                down.custom_render_object_handled || up.custom_render_object_handled;
            if !down.dispatched_actions
                && !up.dispatched_actions
                && !custom_render_handled
                && hit.is_some_and(|node_id| has_default_activation_in_ancestry(ir, node_id))
            {
                return TestResponse::Error {
                    message: format!(
                        "text tap {text:?} hit an actionable widget at ({cx:.1}, {cy:.1}) but did not dispatch its Default action"
                    ),
                };
            }
            TestResponse::Ok {}
        } else {
            TestResponse::Error {
                message: format!(
                    "no visible match for text {text:?}; it may be hidden or off-screen"
                ),
            }
        }
    } else {
        TestResponse::Error {
            message: "no frame rendered yet".into(),
        }
    }
}
