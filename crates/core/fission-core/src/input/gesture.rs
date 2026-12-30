use super::selectable_text::SelectableTextController;
use super::{ControllerContext, InputController};
use crate::env::ScrollUpdate;
use crate::event::{ExternalDragEvent, GestureEvent, InputEvent, PointerEvent};
use crate::scrollbar::{
    scrollbar_drag_offset, scrollbar_drag_offset_with_grab, scrollbar_geometry_for_node,
    scrollbar_hit_test, scrollbar_point_for_node, ScrollbarDragState, ScrollbarHitKind,
};
use crate::{ActionEnvelope, ActionId, ActionInput, DragSessionPayload, DragSessionState};
use fission_ir::op::RichTextAnnotation;
use fission_ir::{semantics::ActionTrigger, Op, WidgetId};
use fission_layout::{LayoutPoint, LayoutSnapshot};

fn interaction_target_is_unavailable(ir: &fission_ir::CoreIR, node_id: WidgetId) -> bool {
    !ir.nodes.contains_key(&node_id) || crate::hit_test::is_interaction_inert(ir, node_id)
}

pub(super) fn has_drag_handler(semantics: &fission_ir::Semantics) -> bool {
    semantics.actions.entries.iter().any(|entry| {
        matches!(
            entry.trigger,
            ActionTrigger::DragStart
                | ActionTrigger::DragUpdate
                | ActionTrigger::DragEnd
                | ActionTrigger::DragCancel
        )
    })
}

fn owns_custom_context_menu(semantics: &fission_ir::Semantics) -> bool {
    // Editable controls expose the availability of their editing menu through
    // semantics, but the text controller owns that menu's selection-aware
    // commands and surface. A surrounding ContextMenuRegion remains eligible
    // when an application intentionally overrides the editing menu.
    semantics.context_menu && !semantics.disabled && !semantics.text_editable
}

/// Reconciles pointer capture against the current retained tree.
///
/// An exit animation may keep the captured subtree mounted after it stops being
/// interactive. That transition cancels the complete pointer sequence without
/// sending `DragUpdate`, `DragEnd`, `DragLeave`, or drop actions into the visual-
/// only subtree. An unavailable hovered drop target is cleared independently so
/// a drag whose source is still active can continue over the rebuilt tree.
pub(crate) fn cancel_unavailable_pointer_sequence(
    ir: &fission_ir::CoreIR,
    gesture: &mut crate::env::GestureState,
    interaction: &mut crate::env::InteractionStateMap,
) -> bool {
    let pointer_sequence_active = gesture.pressed_button.is_some()
        || gesture.is_panning
        || gesture.scrollbar_drag.is_some()
        || gesture
            .drag_session
            .as_ref()
            .is_some_and(|session| session.source_node.is_some());
    let captured_target_unavailable = gesture
        .target_node
        .is_some_and(|target| interaction_target_is_unavailable(ir, target));
    if !pointer_sequence_active {
        interaction.gesture_pointer = None;
        interaction.gesture_drag_owner = None;
        interaction.gesture_pan_anchor = None;
        interaction.canvas_drag_origin = None;
    }
    let mut drag_owner_unavailable = interaction
        .gesture_drag_owner
        .is_some_and(|target| interaction_target_is_unavailable(ir, target));
    if drag_owner_unavailable
        && !gesture.is_panning
        && !captured_target_unavailable
        && gesture.target_node.is_some()
    {
        // A pending drag may be retired without affecting a live tap target.
        interaction.gesture_drag_owner = None;
        gesture.dragging_payload = None;
        drag_owner_unavailable = false;
    }
    let scrollbar_target_unavailable = gesture
        .scrollbar_drag
        .is_some_and(|drag| interaction_target_is_unavailable(ir, drag.node_id));
    let drag_source_unavailable = gesture
        .drag_session
        .as_ref()
        .and_then(|session| session.source_node)
        .is_some_and(|source| interaction_target_is_unavailable(ir, source));

    if captured_target_unavailable
        && interaction.gesture_drag_owner.is_some()
        && !drag_owner_unavailable
    {
        // The painted child disappeared, so it can no longer receive a tap.
        // The semantic drag owner still owns the press, including before the threshold.
        gesture.target_node = None;
        interaction.pressed.clear();
        interaction.last_down_point = None;
    }
    if (captured_target_unavailable && interaction.gesture_drag_owner.is_none())
        || drag_owner_unavailable
        || scrollbar_target_unavailable
        || drag_source_unavailable
    {
        gesture.start_point = None;
        gesture.last_point = None;
        gesture.press_started_at = None;
        gesture.long_press_dispatched = false;
        gesture.is_panning = false;
        gesture.target_node = None;
        interaction.gesture_pointer = None;
        interaction.gesture_drag_owner = None;
        interaction.gesture_pan_anchor = None;
        interaction.canvas_drag_origin = None;
        gesture.dragging_payload = None;
        gesture.pressed_button = None;
        gesture.scrollbar_drag = None;
        gesture.drag_session = None;
        interaction.pressed.clear();
        interaction.last_down_point = None;
        return pointer_sequence_active;
    }

    if let Some(session) = gesture.drag_session.as_mut() {
        if session
            .target_node
            .is_some_and(|target| interaction_target_is_unavailable(ir, target))
        {
            session.target_node = None;
            session.target_identifier = None;
        }
    }

    false
}

pub(crate) fn cancel_active_drag_for_viewport(
    ir: &fission_ir::CoreIR,
    layout: &LayoutSnapshot,
    viewport: &crate::input::viewport::ViewportStateMap,
    gesture: &crate::env::GestureState,
    point: LayoutPoint,
    dispatched_actions: &mut Vec<(WidgetId, ActionEnvelope, ActionInput)>,
) {
    let Some(start_node) = gesture.target_node.filter(|_| gesture.is_panning) else {
        return;
    };
    if interaction_target_is_unavailable(ir, start_node) {
        return;
    }
    let mut current_id = Some(start_node);
    while let Some(node_id) = current_id {
        let Some(node) = ir.nodes.get(&node_id) else {
            break;
        };
        if let Op::Semantics(semantics) = &node.op {
            if let Some(entry) = semantics
                .actions
                .entries
                .iter()
                .find(|entry| entry.trigger == ActionTrigger::DragCancel)
                .or_else(|| {
                    semantics
                        .actions
                        .entries
                        .iter()
                        .find(|entry| entry.trigger == ActionTrigger::DragEnd)
                })
            {
                let input = if let Some(target) = &semantics.canvas_target {
                    ActionInput::CanvasInteraction(crate::input::canvas::canvas_interaction(
                        node_id,
                        target,
                        None,
                        crate::input::canvas::CanvasInteractionPhase::Cancel,
                        point,
                        LayoutPoint::ZERO,
                        gesture.start_point,
                        layout,
                        viewport,
                        gesture.pointer_kind,
                        gesture.modifiers,
                    ))
                } else if let Some(target) = &semantics.scene_target {
                    ActionInput::SceneInteraction(crate::input::scene::scene_interaction(
                        node_id,
                        target,
                        crate::input::scene::SceneInteractionPhase::Cancel,
                        point,
                        LayoutPoint::ZERO,
                        layout,
                        gesture.pointer_kind,
                        gesture.modifiers,
                    ))
                } else {
                    ActionInput::Pointer {
                        x: point.x,
                        y: point.y,
                        delta_x: 0.0,
                        delta_y: 0.0,
                    }
                };
                dispatched_actions.push((
                    node_id,
                    ActionEnvelope {
                        id: ActionId::from_u128(entry.action_id),
                        payload: entry.payload_data.clone().unwrap_or_default(),
                    },
                    crate::input::scoped_action_input(ir, node_id, input),
                ));
                return;
            }
        }
        current_id = node.parent;
    }
}

pub struct GestureController;

impl InputController for GestureController {
    fn handle_event(&mut self, ctx: &mut ControllerContext, event: &InputEvent) -> bool {
        self.handle_event_with_scroll(ctx, event, &mut ScrollUpdate::None)
    }
}

impl GestureController {
    pub(crate) fn handle_event_with_scroll(
        &mut self,
        ctx: &mut ControllerContext,
        event: &InputEvent,
        scroll: &mut ScrollUpdate,
    ) -> bool {
        if cancel_unavailable_pointer_sequence(ctx.ir, ctx.gesture, ctx.interaction)
            && matches!(event, InputEvent::Pointer(_))
        {
            return true;
        }

        match event {
            InputEvent::Gesture(GestureEvent::LongPress { point }) => {
                let hit = ctx.gesture.target_node.or_else(|| {
                    crate::hit_test::hit_test_with_viewports(
                        ctx.ir,
                        ctx.layout,
                        ctx.scroll,
                        ctx.viewport,
                        *point,
                    )
                });
                let Some(hit) = hit else {
                    return false;
                };
                let handled =
                    self.dispatch_trigger(ctx, hit, ActionTrigger::LongPress, *point, None);
                if handled {
                    ctx.gesture.long_press_dispatched = true;
                    ctx.interaction.text_touch = None;
                }
                return handled;
            }
            InputEvent::Pointer(pe) => {
                match pe {
                    PointerEvent::Down {
                        pointer_id,
                        point,
                        button,
                        kind,
                        modifiers,
                        ..
                    } => {
                        // GestureState currently models one active pointer-button
                        // sequence. Do not let an additional button press replace
                        // the button that must match the eventual release.
                        if ctx.gesture.pressed_button.is_some() {
                            return true;
                        }

                        ctx.gesture.start_point = Some(*point);
                        ctx.gesture.last_point = Some(*point);
                        ctx.gesture.press_started_at = Some(ctx.current_time);
                        ctx.gesture.long_press_dispatched = false;
                        ctx.gesture.is_panning = false;
                        ctx.gesture.pressed_button = Some(button.clone());
                        ctx.gesture.pointer_kind = *kind;
                        ctx.gesture.modifiers = *modifiers;
                        ctx.gesture.scrollbar_drag = None;
                        ctx.interaction.gesture_pointer = Some(*pointer_id);
                        ctx.interaction.gesture_drag_owner = None;
                        ctx.interaction.gesture_pan_anchor = None;
                        ctx.interaction.canvas_drag_origin = None;

                        if matches!(button, crate::event::PointerButton::Primary) {
                            if let Some(hit) =
                                scrollbar_hit_test(ctx.ir, ctx.layout, ctx.scroll, *point)
                            {
                                let pointer_to_thumb_start = match hit.kind {
                                    ScrollbarHitKind::Thumb => hit.pointer_to_thumb_start,
                                    ScrollbarHitKind::Rail => hit.geometry.thumb_extent() * 0.5,
                                };
                                let new_offset = match hit.kind {
                                    ScrollbarHitKind::Thumb => hit.geometry.offset,
                                    ScrollbarHitKind::Rail => {
                                        scrollbar_drag_offset(hit.geometry, hit.layout_point)
                                    }
                                };
                                ctx.scroll.set_offset(hit.geometry.node_id, new_offset);
                                ctx.gesture.target_node = Some(hit.geometry.node_id);
                                ctx.gesture.dragging_payload = None;
                                ctx.gesture.scrollbar_drag = Some(ScrollbarDragState {
                                    pointer_id: *pointer_id,
                                    node_id: hit.geometry.node_id,
                                    pointer_to_thumb_start,
                                });
                                return true;
                            }
                        }

                        if let Some(hit) = crate::hit_test::hit_test_with_viewports(
                            ctx.ir,
                            ctx.layout,
                            ctx.scroll,
                            ctx.viewport,
                            *point,
                        ) {
                            ctx.gesture.target_node = Some(hit);
                            ctx.gesture.dragging_payload = None;
                            if matches!(button, crate::event::PointerButton::Primary) {
                                if let Some((owner, payload)) = self.find_drag_payload(ctx, hit) {
                                    ctx.interaction.gesture_drag_owner = Some(owner);
                                    ctx.gesture.dragging_payload = Some(payload);
                                } else {
                                    ctx.interaction.gesture_drag_owner =
                                        self.find_drag_handler(ctx, hit);
                                }
                            }
                        } else {
                            ctx.gesture.target_node = None;
                            ctx.gesture.dragging_payload = None;
                        }
                    }
                    PointerEvent::Move {
                        pointer_id,
                        point,
                        kind,
                        modifiers,
                        ..
                    } => {
                        if ctx
                            .gesture
                            .scrollbar_drag
                            .is_some_and(|drag| drag.pointer_id != *pointer_id)
                        {
                            return false;
                        }
                        ctx.gesture.pointer_kind = *kind;
                        ctx.gesture.modifiers = *modifiers;
                        if !matches!(
                            ctx.gesture.pressed_button,
                            Some(crate::event::PointerButton::Primary)
                        ) {
                            return false;
                        }

                        if SelectableTextController::active_region(ctx).is_some() {
                            if let Some(start) = ctx.gesture.start_point {
                                let dx = point.x - start.x;
                                let dy = point.y - start.y;
                                if dx * dx + dy * dy > 5.0 * 5.0 {
                                    // Selection owns this drag, but the enclosing
                                    // control must no longer treat release as a tap.
                                    ctx.gesture.long_press_dispatched = true;
                                }
                            }
                            ctx.gesture.last_point = Some(*point);
                            return false;
                        }

                        if let Some(drag) = ctx.gesture.scrollbar_drag {
                            if let Some(geometry) = scrollbar_geometry_for_node(
                                ctx.ir,
                                ctx.layout,
                                ctx.scroll,
                                drag.node_id,
                            ) {
                                let new_offset = scrollbar_drag_offset_with_grab(
                                    geometry,
                                    scrollbar_point_for_node(
                                        ctx.ir,
                                        ctx.scroll,
                                        drag.node_id,
                                        *point,
                                    ),
                                    drag.pointer_to_thumb_start,
                                );
                                *scroll = ctx.scroll.apply_input_offset(drag.node_id, new_offset);
                            }
                            ctx.gesture.last_point = Some(*point);
                            return true;
                        }

                        // A drag that starts on a focused text input selects text. It must not
                        // become a pan, which would scroll the surrounding view and swallow the
                        // moves before the text input sees them.
                        if let Some(focused) = ctx.interaction.focused {
                            let edits_text = ctx.ir.nodes.get(&focused).is_some_and(|node| {
                                matches!(&node.op, Op::Semantics(semantics) if semantics.supports_text_editing())
                            });
                            if edits_text && ctx.interaction.is_pressed(focused) {
                                return false;
                            }
                        }

                        if let Some(start) = ctx.gesture.start_point {
                            let dx = point.x - start.x;
                            let dy = point.y - start.y;
                            let dist_sq = dx * dx + dy * dy;
                            let threshold = 5.0 * 5.0;

                            if !ctx.gesture.long_press_dispatched
                                && !ctx.gesture.is_panning
                                && dist_sq <= threshold
                                && ctx.gesture.press_started_at.is_some_and(|started| {
                                    ctx.current_time.saturating_sub(started) >= 500
                                })
                            {
                                if let Some(target) = ctx.gesture.target_node {
                                    let dispatched = self.dispatch_trigger(
                                        ctx,
                                        target,
                                        ActionTrigger::LongPress,
                                        *point,
                                        None,
                                    );
                                    ctx.gesture.long_press_dispatched = dispatched;
                                }
                            }

                            if !ctx.gesture.long_press_dispatched
                                && !ctx.gesture.is_panning
                                && dist_sq > threshold
                            {
                                ctx.gesture.is_panning = true;
                                // Keep the original hit for taps, but route drag phases to
                                // the semantic owner that was under the pointer on press.
                                if let Some(owner) = ctx.interaction.gesture_drag_owner {
                                    // An ordinary detector's start/end hooks must not
                                    // take scrolling away from a descendant scroll view.
                                    if ctx.gesture.dragging_payload.is_none() {
                                        ctx.interaction.gesture_pan_anchor =
                                            ctx.gesture.target_node;
                                    }
                                    ctx.gesture.target_node = Some(owner);
                                }
                                if let Some(payload) = ctx.gesture.dragging_payload.clone() {
                                    let target = ctx.interaction.gesture_drag_owner;
                                    let source_identifier =
                                        target.and_then(|id| self.semantic_identifier(ctx, id));
                                    ctx.gesture.drag_session = Some(DragSessionState {
                                        source_node: target,
                                        source_identifier,
                                        payload: DragSessionPayload::Internal(payload),
                                        point: *point,
                                        target_node: None,
                                        target_identifier: None,
                                    });
                                    self.update_drag_target(ctx, *point);
                                }
                                // Dispatch DragStart now
                                if let Some(target) = ctx.gesture.target_node {
                                    self.dispatch_trigger(
                                        ctx,
                                        target,
                                        ActionTrigger::DragStart,
                                        *point,
                                        None,
                                    );
                                }
                            }

                            if ctx.gesture.is_panning {
                                if let Some(session) = ctx.gesture.drag_session.as_mut() {
                                    session.point = *point;
                                }
                                self.update_drag_target(ctx, *point);

                                let last = ctx.gesture.last_point.unwrap_or(start);
                                let delta = LayoutPoint {
                                    x: point.x - last.x,
                                    y: point.y - last.y,
                                };
                                ctx.gesture.last_point = Some(*point);

                                // Try dispatching DragUpdate
                                let dispatched = if let Some(target) = ctx.gesture.target_node {
                                    self.dispatch_trigger(
                                        ctx,
                                        target,
                                        ActionTrigger::DragUpdate,
                                        *point,
                                        Some(delta),
                                    )
                                } else {
                                    false
                                };

                                if dispatched {
                                    return true;
                                }

                                // Fallback to Scroll Panning if DragUpdate not handled
                                *scroll = self.handle_pan_update(ctx, delta);
                                if *scroll != ScrollUpdate::None {
                                    return true;
                                }
                            }
                        }
                    }
                    PointerEvent::Up {
                        pointer_id,
                        point,
                        button,
                        kind,
                        modifiers,
                        ..
                    } => {
                        if ctx
                            .gesture
                            .scrollbar_drag
                            .is_some_and(|drag| drag.pointer_id != *pointer_id)
                        {
                            return false;
                        }
                        ctx.gesture.pointer_kind = *kind;
                        ctx.gesture.modifiers = *modifiers;
                        let scrollbar_drag = ctx.gesture.scrollbar_drag.take();
                        let mut handled = false;
                        let pressed_button = ctx.gesture.pressed_button.clone();
                        let buttons_match = pressed_button.as_ref() == Some(button);
                        let was_primary =
                            matches!(pressed_button, Some(crate::event::PointerButton::Primary));
                        let was_secondary =
                            matches!(pressed_button, Some(crate::event::PointerButton::Secondary));
                        if pressed_button.is_some() && !buttons_match {
                            self.reset_pointer_sequence(ctx, *point);
                            return true;
                        }

                        if buttons_match && ctx.gesture.is_panning {
                            // Internal Drop
                            if let Some(payload) = ctx.gesture.dragging_payload.take() {
                                if let Some(up_hit) = crate::hit_test::hit_test_with_viewports(
                                    ctx.ir,
                                    ctx.layout,
                                    ctx.scroll,
                                    ctx.viewport,
                                    *point,
                                ) {
                                    let _ = self.dispatch_internal_drop(
                                        ctx, up_hit, payload, *point, *modifiers,
                                    );
                                }
                            }

                            if let Some(target) = ctx.gesture.target_node {
                                self.dispatch_trigger(
                                    ctx,
                                    target,
                                    ActionTrigger::DragEnd,
                                    *point,
                                    None,
                                );
                            }
                            handled = true;
                        } else if buttons_match && was_secondary {
                            // Secondary click (right-click)
                            if let Some(target) = ctx.gesture.target_node {
                                if let Some(up_hit) = crate::hit_test::hit_test_with_viewports(
                                    ctx.ir,
                                    ctx.layout,
                                    ctx.scroll,
                                    ctx.viewport,
                                    *point,
                                ) {
                                    if up_hit == target
                                        || self.is_descendant(ctx, up_hit, target)
                                        || self.is_descendant(ctx, target, up_hit)
                                    {
                                        if let Some(menu_owner) =
                                            self.find_context_menu_owner(ctx, up_hit)
                                        {
                                            ctx.context_menu.open(menu_owner, *point);
                                            handled = true;
                                        }

                                        let rich_text_path = self.path_for_node(ctx, up_hit);
                                        if !handled {
                                            if let Some((annotation_node_id, annotation)) =
                                                crate::input::hover::resolve_rich_text_annotation_at_point(
                                                    ctx,
                                                    &rich_text_path,
                                                    *point,
                                                )
                                            {
                                                handled = self.dispatch_annotation_trigger(
                                                    ctx,
                                                    annotation_node_id,
                                                    &annotation,
                                                    ActionTrigger::SecondaryClick,
                                                    *point,
                                                );
                                            }
                                        }

                                        if !handled
                                            && self.dispatch_trigger(
                                                ctx,
                                                target,
                                                ActionTrigger::SecondaryClick,
                                                *point,
                                                None,
                                            )
                                        {
                                            handled = true;
                                        }
                                    }
                                }
                            }
                        } else if buttons_match && was_primary && ctx.gesture.long_press_dispatched
                        {
                            handled = true;
                        } else if buttons_match && was_primary {
                            // Tap (primary click)
                            if let Some(target) = ctx.gesture.target_node {
                                if let Some(up_hit) = crate::hit_test::hit_test_with_viewports(
                                    ctx.ir,
                                    ctx.layout,
                                    ctx.scroll,
                                    ctx.viewport,
                                    *point,
                                ) {
                                    if up_hit == target
                                        || self.is_descendant(ctx, up_hit, target)
                                        || self.is_descendant(ctx, target, up_hit)
                                    {
                                        let rich_text_path = self.path_for_node(ctx, up_hit);
                                        if let Some((annotation_node_id, annotation)) =
                                            crate::input::hover::resolve_rich_text_annotation_at_point(
                                                ctx,
                                                &rich_text_path,
                                                *point,
                                            )
                                        {
                                            handled = self.dispatch_annotation_trigger(
                                                ctx,
                                                annotation_node_id,
                                                &annotation,
                                                ActionTrigger::Default,
                                                *point,
                                            );
                                        }

                                        if !handled
                                            && self.dispatch_trigger(
                                                ctx,
                                                target,
                                                ActionTrigger::Default,
                                                *point,
                                                None,
                                            )
                                        {
                                            handled = true;
                                        }
                                    }
                                }
                            }
                        }

                        // A secondary release never closes a menu. Selectable text opens its menu on the
                        // secondary press and consumes it, so this controller never recorded that press
                        // and must read the button from the release itself.
                        let secondary_release = was_secondary
                            || matches!(button, crate::event::PointerButton::Secondary);
                        if !secondary_release {
                            ctx.context_menu.close();
                        }
                        self.reset_pointer_sequence(ctx, *point);
                        if scrollbar_drag.is_some() {
                            ctx.gesture.target_node = None;
                            return true;
                        }
                        // A field with its own tap action still needs the release
                        // to finish a touch selection in TextInputController.
                        return handled
                            && !ctx
                                .interaction
                                .text_touch
                                .is_some_and(|t| t.owns(*pointer_id));
                    }
                    PointerEvent::Cancel {
                        pointer_id,
                        point,
                        kind,
                        modifiers,
                        ..
                    } => {
                        if ctx
                            .gesture
                            .scrollbar_drag
                            .is_some_and(|drag| drag.pointer_id != *pointer_id)
                        {
                            return false;
                        }
                        let had_sequence = ctx.gesture.pressed_button.is_some()
                            || ctx.gesture.drag_session.is_some()
                            || ctx.gesture.scrollbar_drag.is_some();
                        ctx.gesture.pointer_kind = *kind;
                        ctx.gesture.modifiers = *modifiers;
                        if ctx.gesture.is_panning {
                            if let Some(target) = ctx.gesture.target_node {
                                let cancelled = self.dispatch_trigger_with_phase(
                                    ctx,
                                    target,
                                    ActionTrigger::DragCancel,
                                    *point,
                                    None,
                                    Some(crate::input::canvas::CanvasInteractionPhase::Cancel),
                                );
                                if !cancelled {
                                    // Existing callers commonly model cancellation through
                                    // DragEnd. Keep that fallback while giving new callers an
                                    // explicit cancellation action.
                                    self.dispatch_trigger_with_phase(
                                        ctx,
                                        target,
                                        ActionTrigger::DragEnd,
                                        *point,
                                        None,
                                        Some(crate::input::canvas::CanvasInteractionPhase::Cancel),
                                    );
                                }
                            }
                        }
                        ctx.gesture.scrollbar_drag = None;
                        self.reset_pointer_sequence(ctx, *point);
                        ctx.gesture.target_node = None;
                        return super::text::TextInputController::cancel_touch(ctx, *pointer_id)
                            || had_sequence;
                    }
                    _ => {}
                }
            }
            InputEvent::ExternalDrag(event) => match event {
                ExternalDragEvent::Hover { point, paths, .. } => {
                    ctx.gesture.drag_session = Some(DragSessionState {
                        source_node: None,
                        source_identifier: None,
                        payload: DragSessionPayload::ExternalFiles(paths.clone()),
                        point: *point,
                        target_node: ctx
                            .gesture
                            .drag_session
                            .as_ref()
                            .and_then(|s| s.target_node),
                        target_identifier: ctx
                            .gesture
                            .drag_session
                            .as_ref()
                            .and_then(|s| s.target_identifier.clone()),
                    });
                    self.update_drag_target(ctx, *point);
                    return true;
                }
                ExternalDragEvent::Cancel => {
                    let point = ctx
                        .gesture
                        .drag_session
                        .as_ref()
                        .map(|session| session.point)
                        .unwrap_or(LayoutPoint::ZERO);
                    self.clear_drag_target(ctx, point);
                    ctx.gesture.drag_session = None;
                    return true;
                }
                ExternalDragEvent::Drop {
                    point,
                    paths,
                    modifiers,
                } => {
                    ctx.gesture.drag_session = Some(DragSessionState {
                        source_node: None,
                        source_identifier: None,
                        payload: DragSessionPayload::ExternalFiles(paths.clone()),
                        point: *point,
                        target_node: ctx
                            .gesture
                            .drag_session
                            .as_ref()
                            .and_then(|s| s.target_node),
                        target_identifier: ctx
                            .gesture
                            .drag_session
                            .as_ref()
                            .and_then(|s| s.target_identifier.clone()),
                    });
                    self.update_drag_target(ctx, *point);
                    if let Some(target) = ctx
                        .gesture
                        .drag_session
                        .as_ref()
                        .and_then(|s| s.target_node)
                    {
                        let _ = self.dispatch_external_drop(
                            ctx,
                            target,
                            paths.clone(),
                            *point,
                            *modifiers,
                        );
                    }
                    self.clear_drag_target(ctx, *point);
                    ctx.gesture.drag_session = None;
                    return true;
                }
            },
            InputEvent::ContextMenuRequested { point, .. } => {
                return self.handle_context_menu_request(ctx, *point);
            }
            _ => {}
        }
        false
    }
}

impl GestureController {
    fn handle_context_menu_request(
        &mut self,
        ctx: &mut ControllerContext,
        point: LayoutPoint,
    ) -> bool {
        let Some(hit) = crate::hit_test::hit_test_with_viewports(
            ctx.ir,
            ctx.layout,
            ctx.scroll,
            ctx.viewport,
            point,
        ) else {
            return false;
        };
        if let Some(menu_owner) = self.find_context_menu_owner(ctx, hit) {
            ctx.context_menu.open(menu_owner, point);
            return true;
        }
        let rich_text_path = self.path_for_node(ctx, hit);
        if let Some((annotation_node_id, annotation)) =
            crate::input::hover::resolve_rich_text_annotation_at_point(ctx, &rich_text_path, point)
        {
            if self.dispatch_annotation_trigger(
                ctx,
                annotation_node_id,
                &annotation,
                ActionTrigger::SecondaryClick,
                point,
            ) {
                return true;
            }
        }
        self.dispatch_trigger(ctx, hit, ActionTrigger::SecondaryClick, point, None)
    }

    fn reset_pointer_sequence(&self, ctx: &mut ControllerContext, point: LayoutPoint) {
        ctx.gesture.start_point = None;
        ctx.gesture.press_started_at = None;
        ctx.gesture.long_press_dispatched = false;
        ctx.gesture.is_panning = false;
        ctx.interaction.gesture_pointer = None;
        ctx.interaction.gesture_drag_owner = None;
        ctx.interaction.gesture_pan_anchor = None;
        ctx.interaction.canvas_drag_origin = None;
        ctx.gesture.dragging_payload = None;
        self.clear_drag_target(ctx, point);
        ctx.gesture.drag_session = None;
        ctx.gesture.pressed_button = None;
    }

    fn path_for_node(&self, ctx: &ControllerContext, node_id: WidgetId) -> Vec<WidgetId> {
        let mut path = Vec::new();
        let mut curr = Some(node_id);
        while let Some(id) = curr {
            path.push(id);
            curr = ctx.ir.nodes.get(&id).and_then(|node| node.parent);
        }
        path
    }

    fn is_descendant(&self, ctx: &ControllerContext, child: WidgetId, ancestor: WidgetId) -> bool {
        let mut curr = Some(child);
        while let Some(id) = curr {
            if id == ancestor {
                return true;
            }
            if let Some(node) = ctx.ir.nodes.get(&id) {
                curr = node.parent;
            } else {
                break;
            }
        }
        false
    }

    fn find_drag_handler(&self, ctx: &ControllerContext, start_node: WidgetId) -> Option<WidgetId> {
        let mut current_id = Some(start_node);
        while let Some(node_id) = current_id {
            let node = ctx.ir.nodes.get(&node_id)?;
            if matches!(&node.op, Op::Semantics(semantics) if has_drag_handler(semantics)) {
                return Some(node_id);
            }
            current_id = node.parent;
        }
        None
    }

    fn find_context_menu_owner(
        &self,
        ctx: &ControllerContext,
        start_node: WidgetId,
    ) -> Option<WidgetId> {
        let mut current_id = Some(start_node);
        while let Some(node_id) = current_id {
            let Some(node) = ctx.ir.nodes.get(&node_id) else {
                break;
            };
            if let Op::Semantics(semantics) = &node.op {
                if owns_custom_context_menu(semantics) {
                    return Some(node_id);
                }
            }
            current_id = node.parent;
        }
        None
    }

    fn dispatch_annotation_trigger(
        &self,
        ctx: &mut ControllerContext,
        node_id: WidgetId,
        annotation: &RichTextAnnotation,
        trigger: ActionTrigger,
        point: LayoutPoint,
    ) -> bool {
        let action_entry = annotation
            .actions
            .iter()
            .find(|entry| entry.trigger == trigger);
        let input = crate::input::scoped_action_input(
            ctx.ir,
            node_id,
            ActionInput::Pointer {
                x: point.x,
                y: point.y,
                delta_x: 0.0,
                delta_y: 0.0,
            },
        );
        let mut handled = false;
        if let Some(action_entry) = action_entry {
            ctx.dispatched_actions.push((
                node_id,
                ActionEnvelope {
                    id: ActionId::from_u128(action_entry.action_id),
                    payload: action_entry.payload_data.clone().unwrap_or_default(),
                },
                input.clone(),
            ));
            handled = true;
        }

        // A declared Default action owns activation; retain hyperlink metadata
        // for semantics without also dispatching implicit shell navigation.
        let activation_action_bound = action_entry.is_some();
        if trigger == ActionTrigger::Default && !activation_action_bound {
            if let Some(hyperlink) = annotation.hyperlink.clone() {
                ctx.dispatched_actions.push((
                    node_id,
                    crate::NavigationRequested::new(crate::NavigationCommand::Open(hyperlink))
                        .into(),
                    input,
                ));
                handled = true;
            }
        }

        handled
    }

    fn find_drag_payload(
        &self,
        ctx: &ControllerContext,
        start_node: WidgetId,
    ) -> Option<(WidgetId, Vec<u8>)> {
        let mut current_id = Some(start_node);
        while let Some(node_id) = current_id {
            if let Some(node) = ctx.ir.nodes.get(&node_id) {
                if let Op::Semantics(sem) = &node.op {
                    if let Some(p) = &sem.drag_payload {
                        return Some((node_id, p.clone()));
                    }
                }
                current_id = node.parent;
            } else {
                break;
            }
        }
        None
    }

    fn semantic_identifier(&self, ctx: &ControllerContext, start_node: WidgetId) -> Option<String> {
        let mut current_id = Some(start_node);
        while let Some(node_id) = current_id {
            if let Some(node) = ctx.ir.nodes.get(&node_id) {
                if let Op::Semantics(sem) = &node.op {
                    if let Some(identifier) = &sem.identifier {
                        return Some(identifier.clone());
                    }
                }
                current_id = node.parent;
            } else {
                break;
            }
        }
        None
    }

    fn find_drop_target(&self, ctx: &ControllerContext, start_node: WidgetId) -> Option<WidgetId> {
        let mut current_id = Some(start_node);
        while let Some(node_id) = current_id {
            if let Some(node) = ctx.ir.nodes.get(&node_id) {
                if let Op::Semantics(sem) = &node.op {
                    if sem
                        .actions
                        .entries
                        .iter()
                        .any(|entry| entry.trigger == ActionTrigger::Drop)
                    {
                        return Some(node_id);
                    }
                }
                current_id = node.parent;
            } else {
                break;
            }
        }
        None
    }

    fn update_drag_target(&self, ctx: &mut ControllerContext, point: LayoutPoint) {
        let next_target = crate::hit_test::hit_test_with_viewports(
            ctx.ir,
            ctx.layout,
            ctx.scroll,
            ctx.viewport,
            point,
        )
        .and_then(|hit| self.find_drop_target(ctx, hit));

        let previous_target = ctx
            .gesture
            .drag_session
            .as_ref()
            .and_then(|s| s.target_node);
        if previous_target == next_target {
            return;
        }

        if let Some(previous) = previous_target {
            self.dispatch_trigger(ctx, previous, ActionTrigger::DragLeave, point, None);
        }
        if let Some(next) = next_target {
            self.dispatch_trigger(ctx, next, ActionTrigger::DragEnter, point, None);
        }

        let next_identifier = next_target.and_then(|id| self.semantic_identifier(ctx, id));
        if let Some(session) = ctx.gesture.drag_session.as_mut() {
            session.target_node = next_target;
            session.target_identifier = next_identifier;
        }
    }

    fn clear_drag_target(&self, ctx: &mut ControllerContext, point: LayoutPoint) {
        if let Some(previous) = ctx
            .gesture
            .drag_session
            .as_ref()
            .and_then(|s| s.target_node)
        {
            self.dispatch_trigger(ctx, previous, ActionTrigger::DragLeave, point, None);
        }
        if let Some(session) = ctx.gesture.drag_session.as_mut() {
            session.target_node = None;
            session.target_identifier = None;
        }
    }

    fn dispatch_internal_drop(
        &self,
        ctx: &mut ControllerContext,
        target_node: WidgetId,
        payload: Vec<u8>,
        point: LayoutPoint,
        modifiers: u8,
    ) -> bool {
        if interaction_target_is_unavailable(ctx.ir, target_node) {
            return false;
        }

        let mut current_id = Some(target_node);
        while let Some(node_id) = current_id {
            if let Some(node) = ctx.ir.nodes.get(&node_id) {
                if let Op::Semantics(sem) = &node.op {
                    for entry in &sem.actions.entries {
                        if entry.trigger == ActionTrigger::Drop {
                            let envelope = ActionEnvelope {
                                id: ActionId::from_u128(entry.action_id),
                                payload: entry.payload_data.clone().unwrap_or_default(),
                            };

                            let input = crate::input::scoped_action_input(
                                ctx.ir,
                                node_id,
                                ActionInput::InternalDrop {
                                    payload: payload.clone(),
                                    x: point.x,
                                    y: point.y,
                                    modifiers,
                                },
                            );

                            ctx.dispatched_actions.push((node_id, envelope, input));
                            return true;
                        }
                    }
                }
                current_id = node.parent;
            } else {
                break;
            }
        }
        false
    }

    fn dispatch_external_drop(
        &self,
        ctx: &mut ControllerContext,
        target_node: WidgetId,
        paths: Vec<String>,
        point: LayoutPoint,
        modifiers: u8,
    ) -> bool {
        if interaction_target_is_unavailable(ctx.ir, target_node) {
            return false;
        }

        let mut current_id = Some(target_node);
        while let Some(node_id) = current_id {
            if let Some(node) = ctx.ir.nodes.get(&node_id) {
                if let Op::Semantics(sem) = &node.op {
                    for entry in &sem.actions.entries {
                        if entry.trigger == ActionTrigger::Drop {
                            let envelope = ActionEnvelope {
                                id: ActionId::from_u128(entry.action_id),
                                payload: entry.payload_data.clone().unwrap_or_default(),
                            };

                            let input = crate::input::scoped_action_input(
                                ctx.ir,
                                node_id,
                                ActionInput::Drop {
                                    paths: paths.clone(),
                                    x: point.x,
                                    y: point.y,
                                    modifiers,
                                },
                            );

                            ctx.dispatched_actions.push((node_id, envelope, input));
                            return true;
                        }
                    }
                }
                current_id = node.parent;
            } else {
                break;
            }
        }
        false
    }

    fn dispatch_trigger(
        &self,
        ctx: &mut ControllerContext,
        start_node: WidgetId,
        trigger: ActionTrigger,
        point: LayoutPoint,
        delta: Option<LayoutPoint>,
    ) -> bool {
        self.dispatch_trigger_with_phase(ctx, start_node, trigger, point, delta, None)
    }

    fn dispatch_trigger_with_phase(
        &self,
        ctx: &mut ControllerContext,
        start_node: WidgetId,
        trigger: ActionTrigger,
        point: LayoutPoint,
        delta: Option<LayoutPoint>,
        phase: Option<crate::input::canvas::CanvasInteractionPhase>,
    ) -> bool {
        if interaction_target_is_unavailable(ctx.ir, start_node) {
            return false;
        }

        let mut current_id = Some(start_node);
        while let Some(node_id) = current_id {
            if let Some(node) = ctx.ir.nodes.get(&node_id) {
                if let Op::Semantics(sem) = &node.op {
                    let mut handled = false;
                    for entry in &sem.actions.entries {
                        if entry.trigger == trigger {
                            let envelope = ActionEnvelope {
                                id: ActionId::from_u128(entry.action_id),
                                payload: entry.payload_data.clone().unwrap_or_default(),
                            };

                            let delta = delta.unwrap_or(LayoutPoint::ZERO);
                            let input = if let Some(target) = &sem.canvas_target {
                                let hovered_connection_target =
                                    self.hovered_canvas_port(ctx, target, point);
                                if trigger == ActionTrigger::DragStart
                                    && matches!(
                                        target.kind,
                                        fission_ir::CanvasTargetKind::Node { .. }
                                            | fission_ir::CanvasTargetKind::ResizeHandle { .. }
                                    )
                                {
                                    ctx.interaction.canvas_drag_origin =
                                        Some(Box::new((node_id, target.clone())));
                                }
                                let origin = ctx.interaction.canvas_drag_origin.as_deref().filter(
                                    |(id, origin)| {
                                        *id == node_id && origin.canvas_id == target.canvas_id
                                    },
                                );
                                let drag_start = ctx.gesture.start_point.filter(|_| {
                                    origin.is_some()
                                        || matches!(
                                            target.kind,
                                            fission_ir::CanvasTargetKind::Marquee
                                        )
                                });
                                let target = origin.map_or(target, |(_, origin)| origin);
                                ActionInput::CanvasInteraction(
                                    crate::input::canvas::canvas_interaction(
                                        node_id,
                                        target,
                                        hovered_connection_target,
                                        phase.unwrap_or_else(|| canvas_phase(trigger)),
                                        point,
                                        delta,
                                        drag_start,
                                        ctx.layout,
                                        ctx.viewport,
                                        ctx.gesture.pointer_kind,
                                        ctx.gesture.modifiers,
                                    ),
                                )
                            } else if let Some(target) = &sem.scene_target {
                                ActionInput::SceneInteraction(
                                    crate::input::scene::scene_interaction(
                                        node_id,
                                        target,
                                    phase.map_or_else(
                                        || scene_phase(trigger),
                                        |phase| match phase {
                                            crate::input::canvas::CanvasInteractionPhase::Start => crate::input::scene::SceneInteractionPhase::Start,
                                            crate::input::canvas::CanvasInteractionPhase::Update => crate::input::scene::SceneInteractionPhase::Update,
                                            crate::input::canvas::CanvasInteractionPhase::End => crate::input::scene::SceneInteractionPhase::End,
                                            crate::input::canvas::CanvasInteractionPhase::Activate => crate::input::scene::SceneInteractionPhase::Activate,
                                            crate::input::canvas::CanvasInteractionPhase::Cancel => crate::input::scene::SceneInteractionPhase::Cancel,
                                        },
                                    ),
                                        point,
                                        delta,
                                        ctx.layout,
                                        ctx.gesture.pointer_kind,
                                        ctx.gesture.modifiers,
                                    ),
                                )
                            } else {
                                if trigger == ActionTrigger::Default && ctx.gesture.modifiers != 0 {
                                    ActionInput::PointerWithModifiers {
                                        x: point.x,
                                        y: point.y,
                                        delta_x: delta.x,
                                        delta_y: delta.y,
                                        modifiers: ctx.gesture.modifiers,
                                    }
                                } else {
                                    ActionInput::Pointer {
                                        x: point.x,
                                        y: point.y,
                                        delta_x: delta.x,
                                        delta_y: delta.y,
                                    }
                                }
                            };
                            let input = crate::input::scoped_action_input(ctx.ir, node_id, input);

                            ctx.dispatched_actions.push((node_id, envelope, input));
                            handled = true;
                            break;
                        }
                    }
                    if trigger == ActionTrigger::Default {
                        if let Some(hyperlink) = &sem.hyperlink {
                            let activation_action_bound = sem
                                .actions
                                .entries
                                .iter()
                                .any(|entry| entry.trigger == ActionTrigger::Default);
                            if !activation_action_bound {
                                ctx.dispatched_actions.push((
                                    node_id,
                                    crate::NavigationRequested::new(
                                        crate::NavigationCommand::Open(hyperlink.clone()),
                                    )
                                    .into(),
                                    crate::input::scoped_action_input(
                                        ctx.ir,
                                        node_id,
                                        ActionInput::Pointer {
                                            x: point.x,
                                            y: point.y,
                                            delta_x: 0.0,
                                            delta_y: 0.0,
                                        },
                                    ),
                                ));
                            }
                            handled = true;
                        }
                    }
                    if handled {
                        return true;
                    }
                }
                current_id = node.parent;
            } else {
                break;
            }
        }
        false
    }

    fn hovered_canvas_port(
        &self,
        ctx: &ControllerContext,
        source: &fission_ir::CanvasTarget,
        point: LayoutPoint,
    ) -> Option<crate::input::canvas::CanvasConnectionTarget> {
        let fission_ir::CanvasTargetKind::Port {
            node_id: source_node_id,
            port_id: source_port_id,
        } = &source.kind
        else {
            return None;
        };
        let mut current_id = crate::hit_test::hit_test_with_viewports(
            ctx.ir,
            ctx.layout,
            ctx.scroll,
            ctx.viewport,
            point,
        );
        while let Some(node_id) = current_id {
            let node = ctx.ir.nodes.get(&node_id)?;
            if let Op::Semantics(semantics) = &node.op {
                if let Some(target) = &semantics.canvas_target {
                    if target.canvas_id == source.canvas_id {
                        if let fission_ir::CanvasTargetKind::Port { node_id, port_id } =
                            &target.kind
                        {
                            if node_id != source_node_id || port_id != source_port_id {
                                return Some(crate::input::canvas::CanvasConnectionTarget {
                                    node_id: *node_id,
                                    port_id: *port_id,
                                });
                            }
                        }
                    }
                }
            }
            current_id = node.parent;
        }
        None
    }

    fn handle_pan_update(&self, ctx: &mut ControllerContext, delta: LayoutPoint) -> ScrollUpdate {
        if let Some(target) = ctx
            .interaction
            .gesture_pan_anchor
            .filter(|id| ctx.ir.nodes.contains_key(id))
            .or(ctx.gesture.target_node)
        {
            let mut current = Some(target);
            while let Some(id) = current {
                if let Some(node) = ctx.ir.nodes.get(&id) {
                    if let fission_ir::Op::Semantics(sem) = &node.op {
                        if sem.draggable {
                            return ScrollUpdate::None;
                        }
                    }
                    if let fission_ir::Op::Layout(fission_ir::op::LayoutOp::Scroll {
                        direction,
                        ..
                    }) = &node.op
                    {
                        let current_offset = ctx.scroll.get_offset(id);
                        let move_val = match direction {
                            fission_ir::op::FlexDirection::Row => -delta.x,
                            fission_ir::op::FlexDirection::Column => -delta.y,
                        };

                        let mut new_offset = current_offset + move_val;

                        if let Some(geom) = ctx.layout.get_node_geometry(id) {
                            let max_offset =
                                if matches!(direction, fission_ir::op::FlexDirection::Row) {
                                    (geom.content_size.width - geom.rect.width()).max(0.0)
                                } else {
                                    (geom.content_size.height - geom.rect.height()).max(0.0)
                                };
                            new_offset = new_offset.clamp(0.0, max_offset);
                        }

                        return ctx.scroll.apply_input_offset(id, new_offset);
                    }
                    current = node.parent;
                } else {
                    break;
                }
            }
        }
        ScrollUpdate::None
    }
}

fn canvas_phase(trigger: ActionTrigger) -> crate::input::canvas::CanvasInteractionPhase {
    use crate::input::canvas::CanvasInteractionPhase;
    match trigger {
        ActionTrigger::DragStart => CanvasInteractionPhase::Start,
        ActionTrigger::DragUpdate => CanvasInteractionPhase::Update,
        ActionTrigger::DragEnd => CanvasInteractionPhase::End,
        ActionTrigger::DragCancel => CanvasInteractionPhase::Cancel,
        _ => CanvasInteractionPhase::Activate,
    }
}

fn scene_phase(trigger: ActionTrigger) -> crate::input::scene::SceneInteractionPhase {
    use crate::input::scene::SceneInteractionPhase;
    match trigger {
        ActionTrigger::DragStart => SceneInteractionPhase::Start,
        ActionTrigger::DragUpdate => SceneInteractionPhase::Update,
        ActionTrigger::DragEnd => SceneInteractionPhase::End,
        ActionTrigger::DragCancel => SceneInteractionPhase::Cancel,
        ActionTrigger::LongPress => SceneInteractionPhase::LongPress,
        _ => SceneInteractionPhase::Activate,
    }
}

#[cfg(test)]
mod tests {
    use super::owns_custom_context_menu;
    use fission_ir::Semantics;

    #[test]
    fn editable_controls_leave_context_menu_dispatch_to_the_text_controller() {
        let semantics = Semantics {
            context_menu: true,
            text_editable: true,
            ..Semantics::default()
        };

        assert!(!owns_custom_context_menu(&semantics));
    }

    #[test]
    fn non_editable_context_menu_regions_remain_gesture_owned() {
        let semantics = Semantics {
            context_menu: true,
            ..Semantics::default()
        };

        assert!(owns_custom_context_menu(&semantics));
    }
}
