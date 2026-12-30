use super::*;
use crate::effect::KeyPressInput;
use crate::env::ScrollUpdate;
use crate::{KeyCode, KeyEvent, PointerEvent};

#[cfg(test)]
#[path = "runtime_input_tests.rs"]
mod tests;

fn focus_snapshot(
    interaction: &crate::env::InteractionStateMap,
) -> (Option<WidgetId>, bool, Option<WidgetId>) {
    let focused = interaction.focused;
    (
        focused,
        interaction.focus_visible,
        focused.and_then(|id| interaction.active_descendant(id)),
    )
}

fn custom_pointer_owner_is_active(ir: &CoreIR, owner: WidgetId) -> bool {
    if !ir.custom_render_objects.contains_key(&owner) {
        return false;
    }
    let mut current = Some(owner);
    while let Some(node_id) = current {
        let Some(node) = ir.nodes.get(&node_id) else {
            return false;
        };
        if matches!(
            &node.op,
            Op::Structural(
                fission_ir::StructuralOp::InteractionInert { .. }
                    | fission_ir::StructuralOp::PointerTransparent { .. }
            )
        ) {
            return false;
        }
        current = node.parent;
    }
    true
}

impl Runtime {
    /// Account for time since the last frame when routing a host pointer event.
    /// A frame-driven clock can be idle for seconds before the next press.
    /// Do not tick timers or animations, or affect subsequent synthetic input.
    #[doc(hidden)]
    pub fn with_pointer_time_offset<R>(
        &mut self,
        elapsed_ms: crate::time::CurrentTime,
        dispatch: impl FnOnce(&mut Self) -> R,
    ) -> R {
        let previous = std::mem::replace(
            &mut self.runtime_state.interaction.pointer_time_offset,
            elapsed_ms,
        );
        let result = dispatch(self);
        self.runtime_state.interaction.pointer_time_offset = previous;
        result
    }

    /// Monotonic clock deadline for the active long press, when one is pending.
    pub fn next_long_press_deadline(&self) -> Option<crate::time::CurrentTime> {
        let gesture = &self.runtime_state.gesture;
        if gesture.long_press_dispatched
            || gesture.is_panning
            || gesture.target_node.is_none()
            || !matches!(
                gesture.pressed_button,
                Some(crate::event::PointerButton::Primary)
            )
        {
            return None;
        }
        gesture
            .press_started_at
            .map(|started| started.saturating_add(500))
    }

    /// Dispatch a due long press without waiting for another pointer event.
    ///
    /// Shells call this after advancing the shared runtime clock. Returning
    /// `true` means the semantic action was dispatched and the retained tree
    /// may need rebuilding.
    pub fn dispatch_due_long_press(
        &mut self,
        ir: &CoreIR,
        layout: &LayoutSnapshot,
    ) -> Result<bool> {
        let Some(deadline) = self.next_long_press_deadline() else {
            return Ok(false);
        };
        if self.clock().current_time() < deadline {
            return Ok(false);
        }
        let Some(point) = self.runtime_state.gesture.last_point else {
            return Ok(false);
        };
        self.handle_input(
            InputEvent::Gesture(crate::event::GestureEvent::LongPress { point }),
            ir,
            layout,
        )?;
        Ok(self.runtime_state.gesture.long_press_dispatched)
    }

    pub fn handle_input(
        &mut self,
        event: InputEvent,
        ir: &CoreIR,
        layout: &LayoutSnapshot,
    ) -> Result<()> {
        self.handle_input_with_outcome(event, ir, layout)
            .map(|_| ())
    }

    /// Handles input and reports whether it may require an authored-tree rebuild.
    pub fn handle_input_with_outcome(
        &mut self,
        event: InputEvent,
        ir: &CoreIR,
        layout: &LayoutSnapshot,
    ) -> Result<InputOutcome> {
        self.handle_input_with_scroll_outcome(event, ir, layout)
            .map(|(outcome, _)| outcome)
    }

    /// Also report the precise scroll target to retained shells, without diffing
    /// every scroll offset or changing the public InputOutcome struct.
    #[doc(hidden)]
    pub fn handle_input_with_scroll_outcome(
        &mut self,
        event: InputEvent,
        ir: &CoreIR,
        layout: &LayoutSnapshot,
    ) -> Result<(InputOutcome, ScrollUpdate)> {
        let dispatch_before = self.action_dispatch_epoch;
        let pointer_scroll = matches!(&event, InputEvent::Pointer(PointerEvent::Scroll { .. }));
        let captured_before = self.custom_pointer_captures.len();
        let interaction = &self.runtime_state.interaction;
        let focus_before = focus_snapshot(interaction);
        let pressed_before = !interaction.pressed.is_empty();
        let hover_before = matches!(&event, InputEvent::Pointer(_)).then(|| {
            (
                interaction.hover_path.clone(),
                interaction.hovered_rich_text_annotation().cloned(),
                interaction.cursor(),
            )
        });
        let mut scroll = ScrollUpdate::None;
        let mut outcome = self.route_input(event, ir, layout, &mut scroll)?;
        let tracked_scroll =
            matches!(scroll, ScrollUpdate::Moved(id) if ir.scroll_build_dependencies.contains(&id));
        outcome.requires_build |= tracked_scroll;
        if tracked_scroll || pointer_scroll {
            outcome.requires_build |= crate::text_control::update_text_input_scroll_snapshots(
                &mut self.runtime_state,
                ir,
                layout,
            );
        }
        let interaction = &self.runtime_state.interaction;
        let hover_changed = hover_before.is_some_and(|(path, annotation, cursor)| {
            path != interaction.hovered_path()
                || annotation.as_ref() != interaction.hovered_rich_text_annotation()
                || cursor != interaction.cursor()
        });
        outcome.dispatched_actions = dispatch_before != self.action_dispatch_epoch;
        outcome.requires_build |= outcome.dispatched_actions
            || outcome.custom_render_object_handled
            || captured_before != self.custom_pointer_captures.len()
            || focus_before != focus_snapshot(interaction)
            || pressed_before != !interaction.pressed.is_empty()
            || hover_changed;
        Ok((outcome, scroll))
    }

    fn route_input(
        &mut self,
        event: InputEvent,
        ir: &CoreIR,
        layout: &LayoutSnapshot,
        scroll: &mut ScrollUpdate,
    ) -> Result<InputOutcome> {
        use crate::hit_test::{
            find_neighbor_focus_node, find_next_focus_node, hit_test_with_viewports, FocusDirection,
        };
        use crate::input::gesture::GestureController;
        use crate::input::hover::HoverController;
        use crate::input::selectable_text::SelectableTextController;
        use crate::input::slider::SliderController;
        use crate::input::text::TextInputController;
        use crate::input::{ControllerContext, InputController};
        use crate::scrollbar::scrollbar_hit_test;
        use crate::ui::custom_render::downcast_render_object;

        let focus_before_reconcile = self.runtime_state.interaction.focused;
        self.reconcile_focus_with_layout(ir, layout)?;
        let retired_captures: Vec<_> = self
            .custom_pointer_captures
            .iter()
            .filter(|(_, capture)| !custom_pointer_owner_is_active(ir, capture.node_id))
            .map(|(id, capture)| (*id, capture.clone()))
            .collect();
        let event_capture = match &event {
            InputEvent::Pointer(pointer) if !matches!(pointer, PointerEvent::Down { .. }) => {
                Self::pointer_event_id(pointer)
            }
            _ => None,
        };
        let mut cancelled_custom_pointer_sequence = false;
        for (id, capture) in retired_captures {
            self.custom_pointer_captures.remove(&id);
            if !capture.viewport_claimed {
                self.dispatch_custom_pointer_cancel(ir, layout, id, &capture)?;
            }
            cancelled_custom_pointer_sequence |= Some(id) == event_capture;
        }
        crate::input::update_focus_modality(&mut self.runtime_state.interaction, &event);
        let cancelled_pointer_sequence = crate::input::gesture::cancel_unavailable_pointer_sequence(
            ir,
            &mut self.runtime_state.gesture,
            &mut self.runtime_state.interaction,
        );
        if cancelled_custom_pointer_sequence
            || cancelled_pointer_sequence && matches!(&event, InputEvent::Pointer(_))
        {
            if cancelled_custom_pointer_sequence {
                self.runtime_state.interaction.pressed.clear();
                self.runtime_state.interaction.last_down_point = None;
            }
            self.update_focused_ime_state(ir, layout);
            return Ok(InputOutcome {
                requires_build: true,
                ..InputOutcome::default()
            });
        }
        let mut input_time = self.clock().current_time();
        if matches!(event, InputEvent::Pointer(_)) {
            input_time =
                input_time.saturating_add(self.runtime_state.interaction.pointer_time_offset);
        }

        if self.runtime_state.interaction.focused.is_none() {
            if let Some(autofocus_id) = Self::find_autofocus_node(ir) {
                self.set_focused_widget(
                    ir,
                    Some(autofocus_id),
                    crate::TextEditSource::Programmatic,
                )?;
            }
        }

        // Declared shortcuts belong to the semantic focus chain, so resolve
        // them before custom render objects and input controllers get a chance
        // to consume the event. This lets an editor handle its own text keys
        // while application shortcuts such as Ctrl+F still reach an ancestor.
        // Tab remains reserved for tree-wide focus traversal, except when the
        // focused text editor explicitly opts into handling it (for example,
        // to commit a spreadsheet cell and move to its neighbour).
        let declared_key = match &event {
            InputEvent::Keyboard(key) => key.as_press(),
            _ => None,
        };
        if let Some((key_code, modifiers, text)) = declared_key {
            if self.runtime_state.interaction.focused.is_some_and(|id| {
                Some(id) != focus_before_reconcile
                    && self.pending_text_editing.iter().any(|(target, command)| {
                        *target == id && matches!(command, crate::TextEditingCommand::SelectAll)
                    })
            }) {
                // Reconciliation can autofocus an input on this very key. Apply
                // select-all before the key can insert text that would otherwise
                // be selected by the next frame and replaced by the second key.
                self.apply_pending_text_editing(ir, layout);
            }
            let action = if matches!(key_code, KeyCode::Tab) {
                crate::hit_test::declared_text_input_tab_action(
                    ir,
                    self.runtime_state.interaction.focused,
                    modifiers,
                )
            } else {
                crate::hit_test::declared_key_action(
                    ir,
                    self.runtime_state.interaction.focused,
                    key_code,
                    modifiers,
                )
            };
            if let Some((node_id, action)) = action {
                let input = crate::input::scoped_action_input(
                    ir,
                    node_id,
                    ActionInput::KeyPress(KeyPressInput {
                        key_code: key_code.clone(),
                        modifiers,
                        text: text.map(str::to_owned),
                    }),
                );
                self.dispatch_node_with_input(
                    ActionEnvelope {
                        id: ActionId::from_u128(action.action_id),
                        payload: action.payload_data.unwrap_or_default(),
                    },
                    node_id,
                    &input,
                )?;
                self.update_focused_ime_state(ir, layout);
                return Ok(InputOutcome::default());
            }
        }

        if matches!(event, InputEvent::Pointer(_)) {
            let dispatched_actions = {
                let mut ctx = ControllerContext {
                    ir,
                    layout,
                    text_edit: &mut self.runtime_state.text_edit,
                    selectable_text: &mut self.runtime_state.selectable_text,
                    context_menu: &mut self.runtime_state.context_menu,
                    interaction: &mut self.runtime_state.interaction,
                    scroll: &mut self.runtime_state.scroll,
                    viewport: &self.runtime_state.viewport,
                    gesture: &mut self.runtime_state.gesture,
                    editing_convention: self.editing_convention,
                    current_time: input_time,
                    clipboard: self.clipboard_backend.as_ref(),
                    measurer: self.measurer.as_ref(),
                    dispatched_actions: Vec::new(),
                };
                let mut hover_controller = HoverController;
                let _ = hover_controller.handle_event(&mut ctx, &event);
                ctx.dispatched_actions
            };
            self.dispatch_input_actions(dispatched_actions)?;
        }

        // --- Custom render object event handling (runs first) ----------------
        // For pointer events we hit-test, then walk up from the hit node to
        // check whether any ancestor carries a custom render object.  The
        // first one that returns `handled = true` short-circuits the entire
        // standard controller chain.
        let pointer_has_custom_capture = match &event {
            InputEvent::Pointer(pointer_event) => Self::pointer_event_id(pointer_event)
                .is_some_and(|pointer_id| self.custom_pointer_captures.contains_key(&pointer_id)),
            _ => false,
        };
        let pointer_targets_scrollbar = !pointer_has_custom_capture
            && match &event {
                InputEvent::Pointer(PointerEvent::Down { point, button, .. })
                    if matches!(button, PointerButton::Primary) =>
                {
                    scrollbar_hit_test(ir, layout, &self.runtime_state.scroll, *point).is_some()
                }
                InputEvent::Pointer(PointerEvent::Move { pointer_id, .. })
                | InputEvent::Pointer(PointerEvent::Up { pointer_id, .. }) => self
                    .runtime_state
                    .gesture
                    .scrollbar_drag
                    .is_some_and(|drag| drag.pointer_id == *pointer_id),
                InputEvent::Pointer(PointerEvent::Scroll { point, .. }) => {
                    scrollbar_hit_test(ir, layout, &self.runtime_state.scroll, *point).is_some()
                }
                _ => false,
            };

        // Hover still follows the cursor, but a custom surface entered after
        // a press must not steal a detector's very first move (before pan
        // slop), or swallow the release and leave the next press blocked.
        let gesture_pointer = self.runtime_state.interaction.gesture_pointer;
        let continuing_gesture = !pointer_has_custom_capture
            && event_capture.is_some()
            && event_capture == gesture_pointer
            && (self.runtime_state.interaction.gesture_drag_owner.is_some()
                || matches!(
                    &event,
                    InputEvent::Pointer(PointerEvent::Up { .. } | PointerEvent::Cancel { .. })
                ));
        if !pointer_targets_scrollbar && !continuing_gesture {
            if let (Some(point), InputEvent::Pointer(pointer_event)) =
                (Self::event_point(&event), &event)
            {
                let pointer_id = Self::pointer_event_id(pointer_event);
                let captured_node_id = pointer_id.and_then(|id| {
                    self.custom_pointer_captures
                        .get(&id)
                        .map(|capture| capture.node_id)
                });
                let mut hit_node_id = None;
                let mut target_ro: Option<(WidgetId, &fission_ir::AnyRenderObject)> =
                    captured_node_id.and_then(|id| {
                        ir.custom_render_objects.get(&id).map(|object| (id, object))
                    });

                if target_ro.is_none() {
                    hit_node_id = hit_test_with_viewports(
                        ir,
                        layout,
                        &self.runtime_state.scroll,
                        &self.runtime_state.viewport,
                        point,
                    );
                    if let Some(hit_node) = hit_node_id {
                        let mut walk = Some(hit_node);
                        while let Some(node_id) = walk {
                            if let Some(object) = ir.custom_render_objects.get(&node_id) {
                                target_ro = Some((node_id, object));
                                break;
                            }
                            walk = ir.nodes.get(&node_id).and_then(|node| node.parent);
                        }
                    }

                    // The canonical hit already visits custom objects in paint
                    // order. Do not recover a miss from unclipped rectangles:
                    // a clipped, inert, or obscured owner must not get input.
                }

                if let Some((node_id, any_object)) = target_ro {
                    if let Some(render_object) = downcast_render_object(any_object) {
                        let node_layout_rect = layout
                            .get_node_rect(node_id)
                            .unwrap_or(LayoutRect::new(0.0, 0.0, 0.0, 0.0));
                        let node_rect = Self::visual_node_rect(
                            ir,
                            layout,
                            &self.runtime_state.scroll,
                            &self.runtime_state.viewport,
                            node_id,
                        )
                        .unwrap_or(node_layout_rect);
                        let node_space_point = crate::hit_test::point_to_node_space(
                            ir,
                            layout,
                            &self.runtime_state.scroll,
                            &self.runtime_state.viewport,
                            node_id,
                            point,
                        );
                        let local_point = LayoutPoint::new(
                            node_space_point.x - node_layout_rect.origin.x,
                            node_space_point.y - node_layout_rect.origin.y,
                        );
                        let hit_result = render_object.hit_test(local_point, node_layout_rect);
                        let captured = pointer_id.is_some_and(|id| {
                            self.custom_pointer_captures
                                .get(&id)
                                .is_some_and(|capture| capture.node_id == node_id)
                        });

                        if hit_result.hit || captured {
                            let existing_capture = pointer_id
                                .and_then(|id| self.custom_pointer_captures.get(&id).cloned());
                            let is_touch_event = matches!(
                                pointer_event,
                                PointerEvent::Down {
                                    kind: crate::event::PointerKind::Touch,
                                    ..
                                } | PointerEvent::Move {
                                    kind: crate::event::PointerKind::Touch,
                                    ..
                                } | PointerEvent::Up {
                                    kind: crate::event::PointerKind::Touch,
                                    ..
                                } | PointerEvent::Cancel {
                                    kind: crate::event::PointerKind::Touch,
                                    ..
                                }
                            );
                            if let (Some(pointer_id), Some(capture)) =
                                (pointer_id, existing_capture.as_ref())
                            {
                                if capture.forward_touch_to_viewport && is_touch_event {
                                    if let Some(active) =
                                        self.custom_pointer_captures.get_mut(&pointer_id)
                                    {
                                        match pointer_event {
                                            PointerEvent::Down {
                                                point, modifiers, ..
                                            }
                                            | PointerEvent::Move {
                                                point, modifiers, ..
                                            }
                                            | PointerEvent::Up {
                                                point, modifiers, ..
                                            }
                                            | PointerEvent::Cancel {
                                                point, modifiers, ..
                                            } => {
                                                active.last_point = *point;
                                                active.modifiers = *modifiers;
                                            }
                                            _ => {}
                                        }
                                    }
                                    let viewport_handled =
                                        self.handle_viewport_input(ir, layout, &event)?;
                                    if viewport_handled {
                                        if let Some(viewport_id) = capture.viewport_node_id {
                                            self.cancel_viewport_custom_pointer_captures(
                                                ir,
                                                layout,
                                                viewport_id,
                                            )?;
                                        }
                                    }
                                    let claimed = self
                                        .custom_pointer_captures
                                        .get(&pointer_id)
                                        .is_some_and(|active| active.viewport_claimed);
                                    if claimed {
                                        if matches!(
                                            pointer_event,
                                            PointerEvent::Up { .. } | PointerEvent::Cancel { .. }
                                        ) {
                                            self.custom_pointer_captures.remove(&pointer_id);
                                            self.runtime_state.interaction.pressed.clear();
                                            self.runtime_state.interaction.last_down_point = None;
                                        }
                                        self.update_focused_ime_state(ir, layout);
                                        return Ok(InputOutcome {
                                            custom_render_object_handled: true,
                                            ..InputOutcome::default()
                                        });
                                    }
                                }
                            }

                            let pointer = crate::ui::custom_render::CustomPointerEvent {
                                event: pointer_event.clone(),
                                local_point,
                                hit_result,
                                captured,
                            };
                            let crate::ui::custom_render::CustomPointerEventResult {
                                result,
                                capture_pointer,
                                forward_touch_to_viewport,
                                focus_target,
                            } = render_object.handle_pointer_event(node_id, &pointer, node_rect);
                            let handled = result.handled || captured;
                            let is_down = matches!(pointer_event, PointerEvent::Down { .. });
                            let mut forward_viewport_down = None;
                            if let Some(pointer_id) = pointer_id {
                                if is_down
                                    && result.handled
                                    && capture_pointer
                                    && !self.custom_pointer_captures.contains_key(&pointer_id)
                                {
                                    if let PointerEvent::Down {
                                        button,
                                        kind,
                                        point,
                                        modifiers,
                                        ..
                                    } = pointer_event
                                    {
                                        let viewport_node_id = (forward_touch_to_viewport
                                            && matches!(kind, crate::event::PointerKind::Touch))
                                        .then(|| Self::interactive_viewport_ancestor(ir, node_id))
                                        .flatten();
                                        let forward_touch_to_viewport = viewport_node_id.is_some();
                                        self.custom_pointer_captures.insert(
                                            pointer_id,
                                            CustomPointerCapture {
                                                node_id,
                                                button: (*button).clone(),
                                                forward_touch_to_viewport,
                                                viewport_node_id,
                                                viewport_claimed: false,
                                                kind: *kind,
                                                last_point: *point,
                                                modifiers: *modifiers,
                                            },
                                        );
                                        if forward_touch_to_viewport {
                                            forward_viewport_down =
                                                viewport_node_id.map(|id| (pointer_id, id));
                                        }
                                    }
                                }
                                let release_capture = match pointer_event {
                                    PointerEvent::Up { button, .. } => self
                                        .custom_pointer_captures
                                        .get(&pointer_id)
                                        .is_some_and(|capture| capture.button == (*button).clone()),
                                    PointerEvent::Cancel { .. } => true,
                                    _ => false,
                                };
                                if release_capture {
                                    self.custom_pointer_captures.remove(&pointer_id);
                                }
                            }

                            if handled {
                                if matches!(
                                    pointer_event,
                                    PointerEvent::Down {
                                        button: PointerButton::Primary,
                                        ..
                                    }
                                ) {
                                    let focus_source = hit_node_id.unwrap_or(node_id);
                                    let requested_focus_target = focus_target.filter(|target| {
                                        crate::hit_test::is_enabled_focus_node(ir, *target)
                                    });
                                    self.set_focused_widget(
                                        ir,
                                        Some(requested_focus_target.unwrap_or_else(|| {
                                            Self::custom_render_focus_target(
                                                ir,
                                                focus_source,
                                                node_id,
                                            )
                                        })),
                                        crate::TextEditSource::Pointer,
                                    )?;
                                    if requested_focus_target.is_none() {
                                        if let Some(ime_handler) = &self.ime_handler {
                                            let accepts_text = render_object.accepts_text_input();
                                            ime_handler.set_ime_allowed(accepts_text);
                                            if accepts_text {
                                                if let Some(local_rect) =
                                                    render_object.ime_cursor_area(node_layout_rect)
                                                {
                                                    if let Some(rect) = self
                                                        .map_custom_render_local_rect(
                                                            ir, layout, node_id, local_rect,
                                                        )
                                                    {
                                                        ime_handler.set_ime_cursor_area(rect);
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                                self.dispatch_custom_event_result(ir, result)?;
                                if let Some((pointer_id, viewport_node_id)) = forward_viewport_down
                                {
                                    let viewport_handled =
                                        self.handle_viewport_input(ir, layout, &event)?;
                                    self.runtime_state
                                        .viewport
                                        .allow_pan_for_pointer(pointer_id);
                                    if viewport_handled {
                                        self.cancel_viewport_custom_pointer_captures(
                                            ir,
                                            layout,
                                            viewport_node_id,
                                        )?;
                                    }
                                }
                                self.update_focused_ime_state(ir, layout);
                                return Ok(InputOutcome {
                                    custom_render_object_handled: true,
                                    ..InputOutcome::default()
                                });
                            }
                        }
                    }
                }
            }
        }

        // --- Keyboard events → focused node's custom render object -----------
        // Keyboard events have no point, so we route them to the focused node
        // (if any) and walk up its ancestor chain looking for a custom render
        // object.  This allows custom editor nodes to handle arrow keys,
        // typing, etc. before the framework's default focus-navigation logic.
        if matches!(
            event,
            InputEvent::Keyboard(_)
                | InputEvent::Ime(_)
                | InputEvent::Editing(_)
                | InputEvent::TextEdit(_)
        ) {
            if let Some(focused_id) = self.runtime_state.interaction.focused {
                let mut walk_id = Some(focused_id);
                while let Some(nid) = walk_id {
                    if let Some(any_ro) = ir.custom_render_objects.get(&nid) {
                        if let Some(render_obj) = downcast_render_object(any_ro) {
                            if render_obj.uses_text_edit_pipeline() {
                                break;
                            }
                            let node_rect = layout
                                .get_node_rect(nid)
                                .unwrap_or(LayoutRect::new(0.0, 0.0, 0.0, 0.0));
                            let result = render_obj.handle_event(nid, &event, node_rect);
                            if result.handled {
                                for (target, envelope) in result.actions {
                                    self.dispatch_node(envelope, target)?;
                                }
                                self.dispatch_input_actions(
                                    result
                                        .input_actions
                                        .into_iter()
                                        .map(|(target, envelope, input)| {
                                            let input = crate::input::scoped_action_input(
                                                ir, target, input,
                                            );
                                            (target, envelope, input)
                                        })
                                        .collect(),
                                )?;
                                self.update_focused_ime_state(ir, layout);
                                return Ok(InputOutcome {
                                    custom_render_object_handled: true,
                                    ..InputOutcome::default()
                                });
                            }
                        }
                    }
                    walk_id = ir.nodes.get(&nid).and_then(|n| n.parent);
                }
            }
        }

        // An editable combobox owns platform focus while its runtime-active
        // option receives virtual focus. Accept that option before the text
        // controller can reinterpret Enter as an input submission.
        if matches!(
            &event,
            InputEvent::Keyboard(KeyEvent::Down {
                key_code: KeyCode::Enter,
                ..
            })
        ) {
            if let Some((controller, target)) = self
                .runtime_state
                .interaction
                .focused
                .and_then(|controller| {
                    let runtime_active =
                        self.runtime_state.interaction.active_descendant(controller);
                    let semantic_active = ir.nodes.get(&controller).and_then(|node| {
                        if let Op::Semantics(semantics) = &node.op {
                            semantics.active_descendant
                        } else {
                            None
                        }
                    });
                    runtime_active
                        .or(semantic_active)
                        .map(|target| (controller, target))
                })
                .filter(|(controller, target)| {
                    crate::hit_test::is_valid_editable_combobox_active_descendant(
                        ir,
                        *controller,
                        *target,
                    )
                })
            {
                let action = ir.nodes.get(&target).and_then(|node| match &node.op {
                    Op::Semantics(semantics) => semantics
                        .actions
                        .entries
                        .iter()
                        .find(|entry| {
                            entry.trigger == fission_ir::semantics::ActionTrigger::Default
                        })
                        .map(|entry| ActionEnvelope {
                            id: ActionId::from_u128(entry.action_id),
                            payload: entry.payload_data.clone().unwrap_or_default(),
                        }),
                    _ => None,
                });
                if let Some(action) = action {
                    let input = crate::input::scoped_action_input(ir, target, ActionInput::None);
                    self.dispatch_node_with_input(action, target, &input)?;
                }
                self.update_focused_ime_state(ir, layout);
                debug_assert_eq!(
                    self.runtime_state.interaction.focused,
                    Some(controller),
                    "editable combobox activation must retain controller focus"
                );
                return Ok(InputOutcome::default());
            }
        }

        let (range_slider_handled, range_slider_actions) = {
            let mut ctx = crate::input::range_slider::RangeSliderControllerContext {
                ir,
                layout,
                scroll: &self.runtime_state.scroll,
                viewport: &self.runtime_state.viewport,
                interaction: &mut self.runtime_state.interaction,
                state: &mut self.runtime_state.range_slider,
                dispatched_actions: Vec::new(),
            };
            let mut controller = crate::input::range_slider::RangeSliderController;
            let handled = controller.handle_event(&mut ctx, &event);
            (handled, ctx.dispatched_actions)
        };
        self.dispatch_input_actions(range_slider_actions)?;
        if range_slider_handled {
            if matches!(
                event,
                InputEvent::Pointer(PointerEvent::Up { .. } | PointerEvent::Cancel { .. })
            ) {
                self.runtime_state.interaction.pressed.clear();
                self.runtime_state.interaction.last_down_point = None;
            }
            self.update_focused_ime_state(ir, layout);
            return Ok(InputOutcome {
                requires_build: true,
                ..InputOutcome::default()
            });
        }

        let (viewport_handled, viewport_actions) = {
            let current_time = self.clock().current_time();
            let mut ctx = crate::input::viewport::ViewportControllerContext {
                ir,
                layout,
                scroll: &self.runtime_state.scroll,
                viewport: &mut self.runtime_state.viewport,
                gesture: &mut self.runtime_state.gesture,
                current_time,
                dispatched_actions: Vec::new(),
            };
            let mut controller = crate::input::viewport::ViewportController;
            let handled = controller.handle_event(&mut ctx, &event);
            (handled, ctx.dispatched_actions)
        };
        self.dispatch_input_actions(viewport_actions)?;
        if viewport_handled {
            let captured_viewport = match &event {
                InputEvent::Pointer(pointer_event) => Self::pointer_event_id(pointer_event)
                    .and_then(|pointer_id| {
                        self.runtime_state.viewport.captured_viewport(pointer_id)
                    }),
                _ => None,
            };
            if let Some(viewport_id) = captured_viewport {
                self.cancel_viewport_custom_pointer_captures(ir, layout, viewport_id)?;
            }
            if matches!(
                event,
                InputEvent::Pointer(PointerEvent::Up { .. } | PointerEvent::Cancel { .. })
            ) {
                self.runtime_state.interaction.pressed.clear();
                self.runtime_state.interaction.last_down_point = None;
            }
            self.update_focused_ime_state(ir, layout);
            return Ok(InputOutcome {
                requires_build: true,
                ..InputOutcome::default()
            });
        }

        // Custom surfaces, range sliders and multi-contact viewports have had
        // their turn. Only the original contact can advance or end the
        // single-pointer press shared by selection and gesture controllers.
        if let (Some(active), Some(incoming)) = (gesture_pointer, event_capture) {
            if active != incoming {
                return Ok(InputOutcome::default());
            }
        }

        let mut pointer_select_all_target = None;

        // Establish pointer focus before the standard controllers run. Text
        // editing, selection, and gesture controllers can then observe one
        // authoritative focus transition instead of each partially recreating
        // focus/blur behavior.
        if let InputEvent::Pointer(PointerEvent::Down {
            point,
            kind,
            button: PointerButton::Primary,
            ..
        }) = &event
        {
            let mut candidate = crate::hit_test::hit_test_with_min_target(
                ir,
                layout,
                &self.runtime_state.scroll,
                &self.runtime_state.viewport,
                *point,
                self.hit_targets.min_size(*kind),
            );
            let mut preserve_current = false;
            let mut next = None;
            let editable_combobox_option = candidate
                .and_then(|hit| crate::hit_test::editable_combobox_option_for_descendant(ir, hit));
            if let Some((controller, option)) = editable_combobox_option {
                self.runtime_state
                    .interaction
                    .set_active_descendant(controller, Some(option));
                self.set_focused_widget(ir, Some(controller), crate::TextEditSource::Pointer)?;
                preserve_current = true;
            } else {
                while let Some(node_id) = candidate {
                    let Some(node) = ir.nodes.get(&node_id) else {
                        break;
                    };
                    if let Op::Semantics(semantics) = &node.op {
                        if semantics.focusable {
                            if semantics.focus_policy == FocusPolicy::PreserveCurrentOnPointer {
                                preserve_current = true;
                            } else {
                                next = Some(node_id);
                            }
                            break;
                        }
                    }
                    if ir
                        .custom_render_objects
                        .get(&node_id)
                        .and_then(crate::ui::custom_render::downcast_render_object)
                        .is_some_and(|render_object| render_object.uses_text_edit_pipeline())
                    {
                        next = Some(node_id);
                        break;
                    }
                    candidate = node.parent;
                }
            }
            if !preserve_current {
                let changed = self.set_focused_widget(ir, next, crate::TextEditSource::Pointer)?;
                if changed
                    && next.is_some_and(|id| {
                        ir.custom_render_objects
                            .get(&id)
                            .and_then(
                                crate::ui::widgets::text_input::downcast_text_input_runtime_config,
                            )
                            .is_some_and(|config| config.select_all_on_focus)
                    })
                {
                    pointer_select_all_target = next;
                }
            }
        }

        let (handled, handled_text_input, dispatched_actions) = {
            let mut ctx = ControllerContext {
                ir,
                layout,
                text_edit: &mut self.runtime_state.text_edit,
                selectable_text: &mut self.runtime_state.selectable_text,
                context_menu: &mut self.runtime_state.context_menu,
                interaction: &mut self.runtime_state.interaction,
                scroll: &mut self.runtime_state.scroll,
                viewport: &self.runtime_state.viewport,
                gesture: &mut self.runtime_state.gesture,
                editing_convention: self.editing_convention,
                current_time: input_time,
                clipboard: self.clipboard_backend.as_ref(),
                measurer: self.measurer.as_ref(),
                dispatched_actions: Vec::new(),
            };

            let mut handled_text_input = None;
            let mut selectable_text_controller = SelectableTextController;
            let handled = if selectable_text_controller.handle_event(&mut ctx, &event) {
                true
            } else {
                let mut gesture_controller = GestureController;
                if gesture_controller.handle_event_with_scroll(&mut ctx, &event, scroll) {
                    true
                } else {
                    let text_handled = if pointer_select_all_target.is_some() {
                        true
                    } else {
                        let mut text_controller = TextInputController;
                        text_controller.handle_event_with_caret_target(
                            &mut ctx,
                            &event,
                            &mut handled_text_input,
                        )
                    };
                    if text_handled {
                        true
                    } else {
                        let mut slider_controller = SliderController;
                        slider_controller.handle_event(&mut ctx, &event)
                    }
                }
            };
            (handled, handled_text_input, ctx.dispatched_actions)
        };

        self.dispatch_input_actions(dispatched_actions)?;

        if handled {
            if matches!(
                event,
                InputEvent::Pointer(PointerEvent::Up { .. } | PointerEvent::Cancel { .. })
            ) {
                self.runtime_state.interaction.pressed.clear();
                self.runtime_state.interaction.last_down_point = None;
            }
            self.update_focused_ime_state(ir, layout);
            return Ok(InputOutcome {
                handled_text_input,
                // A plain pan or thumb drag only moves retained content. Other
                // controllers and drag previews still own authored state.
                requires_build: *scroll == ScrollUpdate::None
                    || self.runtime_state.gesture.drag_session.is_some(),
                ..InputOutcome::default()
            });
        }

        match event {
            InputEvent::Pointer(PointerEvent::Scroll { point, delta, .. }) => {
                let trace_scroll =
                    std::env::var("FISSION_SCROLL_TRACE").ok().as_deref() == Some("1");
                if trace_scroll {
                    eprintln!(
                        "[scroll-trace] event point=({:.1},{:.1}) delta=({:.1},{:.1})",
                        point.x, point.y, delta.x, delta.y
                    );
                }
                let hit_node_id = scrollbar_hit_test(ir, layout, &self.runtime_state.scroll, point)
                    .map(|hit| hit.geometry.node_id)
                    .or_else(|| {
                        hit_test_with_viewports(
                            ir,
                            layout,
                            &self.runtime_state.scroll,
                            &self.runtime_state.viewport,
                            point,
                        )
                    });
                if let Some(hit_node_id) = hit_node_id {
                    if trace_scroll {
                        eprintln!("[scroll-trace] hit_node={}", hit_node_id.as_u128());
                    }
                    let mut current_id = Some(hit_node_id);
                    while let Some(node_id) = current_id {
                        if let Some(node) = ir.nodes.get(&node_id) {
                            if let Op::Layout(LayoutOp::Scroll { direction, .. }) = &node.op {
                                if crate::ui::widgets::text_input::text_input_scroll_physics_for_node(
                                    ir, node_id,
                                ) == Some(crate::ui::widgets::text_input::TextScrollPhysics::NeverScrollable)
                                {
                                    current_id = node.parent;
                                    continue;
                                }
                                let current_offset = self.runtime_state.scroll.get_offset(node_id);
                                let delta_val = match direction {
                                    FlexDirection::Row => delta.x,
                                    FlexDirection::Column => delta.y,
                                };
                                let mut new_offset = current_offset + delta_val;

                                let mut max_offset = 0.0f32;
                                let mut viewport_w = 0.0f32;
                                let mut viewport_h = 0.0f32;
                                let mut content_w = 0.0f32;
                                let mut content_h = 0.0f32;
                                if let Some(geom) = layout.get_node_geometry(node_id) {
                                    viewport_w = geom.rect.width();
                                    viewport_h = geom.rect.height();
                                    content_w = geom.content_size.width;
                                    content_h = geom.content_size.height;
                                    max_offset = if matches!(direction, FlexDirection::Row) {
                                        (geom.content_size.width - geom.rect.width()).max(0.0)
                                    } else {
                                        (geom.content_size.height - geom.rect.height()).max(0.0)
                                    };
                                    new_offset = new_offset.clamp(0.0, max_offset);
                                }

                                if trace_scroll {
                                    eprintln!(
                                        "[scroll-trace] scroll_node={} axis={} offset={:.1}->{:.1} max={:.1} viewport=({:.1},{:.1}) content=({:.1},{:.1})",
                                        node_id.as_u128(),
                                        match direction {
                                            FlexDirection::Row => "x",
                                            FlexDirection::Column => "y",
                                        },
                                        current_offset,
                                        new_offset,
                                        max_offset,
                                        viewport_w,
                                        viewport_h,
                                        content_w,
                                        content_h
                                    );
                                }

                                {
                                    use fission_diagnostics::prelude as diag;
                                    diag::emit(
                                        diag::DiagCategory::Input,
                                        diag::DiagLevel::Debug,
                                        diag::DiagEventKind::ScrollUpdate {
                                            node: node_id.as_u128(),
                                            axis: match direction {
                                                FlexDirection::Row => "x".into(),
                                                FlexDirection::Column => "y".into(),
                                            },
                                            point_x: point.x,
                                            point_y: point.y,
                                            delta: delta_val,
                                            old_offset: current_offset,
                                            new_offset,
                                            max_offset,
                                            viewport_w,
                                            viewport_h,
                                            content_w,
                                            content_h,
                                        },
                                    );
                                }

                                *scroll = self
                                    .runtime_state
                                    .scroll
                                    .apply_input_offset(node_id, new_offset);
                                // If scroll actually changed, consume the event.
                                // If it didn't (clamped to same value, e.g. max_offset==0),
                                // propagate to parent scroll nodes.
                                if matches!(scroll, ScrollUpdate::Moved(_)) {
                                    break;
                                }
                                // Fall through to parent
                            }
                            current_id = node.parent;
                        } else {
                            break;
                        }
                    }
                } else if trace_scroll {
                    eprintln!("[scroll-trace] hit_test: no node");
                }
            }
            InputEvent::Keyboard(KeyEvent::Down {
                key_code,
                modifiers,
            }) => {
                match key_code {
                    KeyCode::Tab => {
                        let reverse = (modifiers & 1) != 0;
                        let old_focus = self.runtime_state.interaction.focused;
                        if let Some((controller, popup, dismiss)) = old_focus.and_then(|focused| {
                            crate::hit_test::controlled_popup_dismissal_for_descendant(ir, focused)
                        }) {
                            self.runtime_state
                                .interaction
                                .clear_active_descendant(controller);
                            let next = crate::hit_test::next_focus_outside_controlled_popup(
                                ir, controller, popup, reverse,
                            );
                            if let Some(frame) = self
                                .focus_barriers
                                .iter_mut()
                                .rev()
                                .find(|frame| frame.id == popup)
                            {
                                // Tab is an explicit traversal out of a transient
                                // popup. Preserve that destination when the next
                                // rebuild removes the popup's focus barrier instead
                                // of restoring the control that originally opened it.
                                frame.restore_target = next;
                            }
                            let input =
                                crate::input::scoped_action_input(ir, popup, ActionInput::None);
                            self.dispatch_node_with_input(
                                ActionEnvelope {
                                    id: ActionId::from_u128(dismiss.action_id),
                                    payload: dismiss.payload_data.unwrap_or_default(),
                                },
                                popup,
                                &input,
                            )?;
                            if next != old_focus {
                                self.set_focused_widget(ir, next, crate::TextEditSource::Keyboard)?;
                            }
                        } else {
                            let next = find_next_focus_node(
                                ir,
                                self.runtime_state.interaction.focused,
                                reverse,
                            );
                            if next != old_focus {
                                self.set_focused_widget(ir, next, crate::TextEditSource::Keyboard)?;
                            }
                        }
                    }
                    KeyCode::Escape => {
                        // An open context menu is the topmost surface, so Escape closes it first.
                        if self.runtime_state.context_menu.owner.is_some() {
                            self.runtime_state.context_menu.close();
                            return Ok(InputOutcome {
                                requires_build: true,
                                ..InputOutcome::default()
                            });
                        }
                        if let Some((node_id, action)) = crate::hit_test::topmost_semantics_action(
                            ir,
                            fission_ir::ActionTrigger::Dismiss,
                        ) {
                            if let Some(focused) = self.runtime_state.interaction.focused {
                                if let Some((controller, popup, _)) =
                                    crate::hit_test::controlled_popup_dismissal_for_descendant(
                                        ir, focused,
                                    )
                                {
                                    if node_id == popup {
                                        self.runtime_state
                                            .interaction
                                            .clear_active_descendant(controller);
                                        self.set_focused_widget(
                                            ir,
                                            Some(controller),
                                            crate::TextEditSource::Keyboard,
                                        )?;
                                    }
                                }
                            }
                            let envelope = ActionEnvelope {
                                id: ActionId::from_u128(action.action_id),
                                payload: action.payload_data.unwrap_or_default(),
                            };
                            let input =
                                crate::input::scoped_action_input(ir, node_id, ActionInput::None);
                            self.dispatch_node_with_input(envelope, node_id, &input)?;
                            return Ok(InputOutcome::default());
                        }
                    }
                    KeyCode::Up | KeyCode::Down | KeyCode::Left | KeyCode::Right => {
                        let reverse = matches!(key_code, KeyCode::Up | KeyCode::Left);
                        let old_focus = self.runtime_state.interaction.focused;
                        if matches!(key_code, KeyCode::Up | KeyCode::Down) {
                            if let Some((controller, action)) = old_focus.and_then(|focused| {
                                crate::hit_test::collapsed_popup_open_action(ir, focused)
                            }) {
                                let input = crate::input::scoped_action_input(
                                    ir,
                                    controller,
                                    ActionInput::None,
                                );
                                self.dispatch_node_with_input(
                                    ActionEnvelope {
                                        id: ActionId::from_u128(action.action_id),
                                        payload: action.payload_data.unwrap_or_default(),
                                    },
                                    controller,
                                    &input,
                                )?;
                                return Ok(InputOutcome::default());
                            }
                            if let Some(focused) = old_focus {
                                let runtime_active =
                                    self.runtime_state.interaction.active_descendant(focused);
                                if let Some((controller, target)) =
                                    crate::hit_test::editable_combobox_popup_navigation_target(
                                        ir,
                                        focused,
                                        runtime_active,
                                        reverse,
                                    )
                                {
                                    self.runtime_state
                                        .interaction
                                        .set_active_descendant(controller, target);
                                    if old_focus != Some(controller) {
                                        self.set_focused_widget(
                                            ir,
                                            Some(controller),
                                            crate::TextEditSource::Keyboard,
                                        )?;
                                    }
                                    self.update_focused_ime_state(ir, layout);
                                    return Ok(InputOutcome::default());
                                }
                            }
                        }
                        let semantic_navigation = if let Some(focused) = old_focus {
                            let dir = match key_code {
                                KeyCode::Up => FocusDirection::Up,
                                KeyCode::Down => FocusDirection::Down,
                                KeyCode::Left => FocusDirection::Left,
                                KeyCode::Right => FocusDirection::Right,
                                _ => unreachable!(),
                            };
                            let popup_entry = if matches!(key_code, KeyCode::Up | KeyCode::Down) {
                                crate::hit_test::controlled_popup_entry_target(ir, focused, reverse)
                            } else {
                                crate::hit_test::SemanticFocusNavigation::NotApplicable
                            };
                            match popup_entry {
                                crate::hit_test::SemanticFocusNavigation::NotApplicable => {
                                    crate::hit_test::composite_focus_target(
                                        ir,
                                        focused,
                                        Some(dir),
                                        None,
                                    )
                                }
                                result => result,
                            }
                        } else {
                            crate::hit_test::SemanticFocusNavigation::NotApplicable
                        };
                        let next = match semantic_navigation {
                            crate::hit_test::SemanticFocusNavigation::Handled(Some(target)) => {
                                Some(target)
                            }
                            crate::hit_test::SemanticFocusNavigation::Handled(None) => old_focus,
                            crate::hit_test::SemanticFocusNavigation::NotApplicable => {
                                if let Some(focused) = old_focus {
                                    let dir = match key_code {
                                        KeyCode::Up => FocusDirection::Up,
                                        KeyCode::Down => FocusDirection::Down,
                                        KeyCode::Left => FocusDirection::Left,
                                        KeyCode::Right => FocusDirection::Right,
                                        _ => unreachable!(),
                                    };
                                    find_neighbor_focus_node(ir, layout, focused, dir).or_else(
                                        || find_next_focus_node(ir, Some(focused), reverse),
                                    )
                                } else {
                                    find_next_focus_node(ir, None, reverse)
                                }
                            }
                        };
                        if next != old_focus {
                            self.set_focused_widget(ir, next, crate::TextEditSource::Keyboard)?;
                        }
                    }
                    KeyCode::Home | KeyCode::End => {
                        if let Some(focused) = self.runtime_state.interaction.focused {
                            let boundary = if key_code == KeyCode::Home {
                                crate::hit_test::CompositeMove::First
                            } else {
                                crate::hit_test::CompositeMove::Last
                            };
                            if let crate::hit_test::SemanticFocusNavigation::Handled(Some(next)) =
                                crate::hit_test::composite_focus_target(
                                    ir,
                                    focused,
                                    None,
                                    Some(boundary),
                                )
                            {
                                if next != focused {
                                    self.set_focused_widget(
                                        ir,
                                        Some(next),
                                        crate::TextEditSource::Keyboard,
                                    )?;
                                }
                            }
                        }
                    }
                    KeyCode::Char(character)
                        if modifiers
                            & (crate::event::MOD_ALT
                                | crate::event::MOD_CTRL
                                | crate::event::MOD_SUPER)
                            == 0 =>
                    {
                        if let Some(focused) = self.runtime_state.interaction.focused {
                            if let crate::hit_test::SemanticFocusNavigation::Handled(Some(next)) =
                                crate::hit_test::composite_typeahead_target(ir, focused, character)
                            {
                                if next != focused {
                                    self.set_focused_widget(
                                        ir,
                                        Some(next),
                                        crate::TextEditSource::Keyboard,
                                    )?;
                                }
                            }
                        }
                    }
                    KeyCode::Enter | KeyCode::Space => {
                        if let Some(focused_id) = self.runtime_state.interaction.focused {
                            // A text field takes Enter and Space as input: Space is typed and Enter
                            // submits through the field's own actions. Activating a surrounding
                            // control would act on it and move focus out of the field.
                            let edits_text = ir.nodes.get(&focused_id).is_some_and(|node| {
                                matches!(&node.op, Op::Semantics(semantics) if semantics.supports_text_editing())
                            });
                            let mut current_id = (!edits_text).then_some(focused_id);
                            while let Some(node_id) = current_id {
                                if let Some(node) = ir.nodes.get(&node_id) {
                                    if let Op::Semantics(semantics) = &node.op {
                                        let action_entry = semantics
                                            .actions
                                            .entries
                                            .iter()
                                            .find(|entry| {
                                                entry.trigger
                                                    == fission_ir::semantics::ActionTrigger::Default
                                            })
                                            // An action without a payload is
                                            // still an action. Requiring one
                                            // here made Enter and Space do
                                            // nothing on every control whose
                                            // handler takes no data, which is
                                            // most of them.
                                            .map(|entry| ActionEnvelope {
                                                id: ActionId::from_u128(entry.action_id),
                                                payload: entry
                                                    .payload_data
                                                    .clone()
                                                    .unwrap_or_default(),
                                            });
                                        let hyperlink = semantics.hyperlink.clone();
                                        if action_entry.is_some() || hyperlink.is_some() {
                                            let input = crate::input::scoped_action_input(
                                                ir,
                                                node_id,
                                                ActionInput::None,
                                            );
                                            // An explicit Default action owns activation. Link
                                            // metadata remains available to native/web semantics,
                                            // but must not also trigger implicit shell navigation.
                                            let activation_action_bound = action_entry.is_some();
                                            if let Some(envelope) = action_entry {
                                                self.dispatch_node_with_input(
                                                    envelope, node_id, &input,
                                                )?;
                                            }
                                            if let Some(hyperlink) =
                                                hyperlink.filter(|_| !activation_action_bound)
                                            {
                                                self.dispatch_node_with_input(
                                                    crate::NavigationRequested::new(
                                                        crate::NavigationCommand::Open(hyperlink),
                                                    )
                                                    .into(),
                                                    node_id,
                                                    &input,
                                                )?;
                                            }
                                            return Ok(InputOutcome::default());
                                        }
                                    }
                                    current_id = node.parent;
                                } else {
                                    break;
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
            InputEvent::Keyboard(KeyEvent::DownWithText {
                key_code: _,
                modifiers,
                text,
            }) => {
                let mut characters = text.chars();
                let character = characters.next().filter(|_| characters.next().is_none());
                if modifiers
                    & (crate::event::MOD_ALT | crate::event::MOD_CTRL | crate::event::MOD_SUPER)
                    == 0
                {
                    if let (Some(focused), Some(character)) =
                        (self.runtime_state.interaction.focused, character)
                    {
                        if let crate::hit_test::SemanticFocusNavigation::Handled(Some(next)) =
                            crate::hit_test::composite_typeahead_target(ir, focused, character)
                        {
                            if next != focused {
                                self.set_focused_widget(
                                    ir,
                                    Some(next),
                                    crate::TextEditSource::Keyboard,
                                )?;
                            }
                        }
                    }
                }
            }
            InputEvent::Pointer(PointerEvent::Down {
                point,
                kind,
                button: PointerButton::Primary,
                ..
            }) => {
                if let Some(hit_node_id) = crate::hit_test::hit_test_with_min_target(
                    ir,
                    layout,
                    &self.runtime_state.scroll,
                    &self.runtime_state.viewport,
                    point,
                    self.hit_targets.min_size(kind),
                ) {
                    diag::emit(
                        diag::DiagCategory::Input,
                        diag::DiagLevel::Debug,
                        diag::DiagEventKind::InputEvent {
                            kind: "pointer_down_hit".into(),
                            target: Some(hit_node_id.as_u128()),
                            position: Some((point.x, point.y)),
                        },
                    );
                    let mut focus_candidate = Some(hit_node_id);
                    while let Some(node_id) = focus_candidate {
                        if let Some(node) = ir.nodes.get(&node_id) {
                            if let Op::Semantics(s) = &node.op {
                                if s.focusable {
                                    if s.focus_policy == FocusPolicy::PreserveCurrentOnPointer {
                                        break;
                                    }
                                    self.set_focused_widget(
                                        ir,
                                        Some(node_id),
                                        crate::TextEditSource::Pointer,
                                    )?;
                                    break;
                                }
                            }
                            focus_candidate = node.parent;
                        } else {
                            break;
                        }
                    }
                    if focus_candidate.is_none() {
                        self.set_focused_widget(ir, None, crate::TextEditSource::Pointer)?;
                    }

                    let mut current_pressed_id = Some(hit_node_id);
                    while let Some(node_id) = current_pressed_id {
                        self.runtime_state.interaction.set_pressed(node_id, true);
                        if let Some(node) = ir.nodes.get(&node_id) {
                            current_pressed_id = node.parent;
                        } else {
                            break;
                        }
                    }
                    self.runtime_state.interaction.last_down_point = Some(point);

                    if let Some(focused_id) = self.runtime_state.interaction.focused {
                        if let Some(node) = ir.nodes.get(&focused_id) {
                            if let Op::Semantics(s) = &node.op {
                                if s.supports_text_editing() {
                                    if let Some(ime_handler) = &self.ime_handler {
                                        ime_handler.set_ime_cursor_area(LayoutRect::new(
                                            point.x, point.y, 2.0, 16.0,
                                        ));
                                    }
                                }
                            }
                        }
                    }
                } else {
                    self.set_focused_widget(ir, None, crate::TextEditSource::Pointer)?;
                }
            }
            InputEvent::Pointer(PointerEvent::Up {
                point,
                kind,
                button: PointerButton::Primary,
                ..
            }) => {
                self.runtime_state.interaction.pressed.clear();
                let had_primary_down = self
                    .runtime_state
                    .interaction
                    .last_down_point
                    .take()
                    .is_some();
                if had_primary_down {
                    if let Some(hit_node_id) = crate::hit_test::hit_test_with_min_target(
                        ir,
                        layout,
                        &self.runtime_state.scroll,
                        &self.runtime_state.viewport,
                        point,
                        self.hit_targets.min_size(kind),
                    ) {
                        let mut current_id = Some(hit_node_id);
                        while let Some(node_id) = current_id {
                            if let Some(node) = ir.nodes.get(&node_id) {
                                if let Op::Semantics(semantics) = &node.op {
                                    if semantics.supports_text_editing() {
                                        // No action
                                    } else if let Some(action_entry) =
                                        semantics.actions.entries.iter().find(|entry| {
                                            entry.trigger
                                                == fission_ir::semantics::ActionTrigger::Default
                                        })
                                    {
                                        if let Some(payload) = &action_entry.payload_data {
                                            let envelope = ActionEnvelope {
                                                id: ActionId::from_u128(action_entry.action_id),
                                                payload: payload.clone(),
                                            };
                                            diag::emit(
                                                diag::DiagCategory::Input,
                                                diag::DiagLevel::Debug,
                                                diag::DiagEventKind::InputEvent {
                                                    kind: "pointer_up_dispatch".into(),
                                                    target: Some(node_id.as_u128()),
                                                    position: Some((point.x, point.y)),
                                                },
                                            );
                                            let input = crate::input::scoped_action_input(
                                                ir,
                                                node_id,
                                                ActionInput::None,
                                            );
                                            self.dispatch_node_with_input(
                                                envelope, node_id, &input,
                                            )?;
                                            return Ok(InputOutcome::default());
                                        }
                                    }
                                }
                                current_id = node.parent;
                            } else {
                                break;
                            }
                        }
                    }
                }
            }
            _ => {}
        }
        self.update_focused_ime_state(ir, layout);
        Ok(InputOutcome::default())
    }

    fn interactive_viewport_ancestor(ir: &CoreIR, node_id: WidgetId) -> Option<WidgetId> {
        let mut current = Some(node_id);
        while let Some(id) = current {
            let node = ir.nodes.get(&id)?;
            if matches!(node.op, Op::Layout(LayoutOp::InteractiveViewport { .. })) {
                return Some(id);
            }
            current = node.parent;
        }
        None
    }

    fn handle_viewport_input(
        &mut self,
        ir: &CoreIR,
        layout: &LayoutSnapshot,
        event: &InputEvent,
    ) -> Result<bool> {
        let current_time = self.clock().current_time();
        let (handled, actions) = {
            let mut context = crate::input::viewport::ViewportControllerContext {
                ir,
                layout,
                scroll: &self.runtime_state.scroll,
                viewport: &mut self.runtime_state.viewport,
                gesture: &mut self.runtime_state.gesture,
                current_time,
                dispatched_actions: Vec::new(),
            };
            let mut controller = crate::input::viewport::ViewportController;
            let handled = controller.handle_event(&mut context, event);
            (handled, context.dispatched_actions)
        };
        self.dispatch_input_actions(actions)?;
        Ok(handled)
    }

    fn dispatch_custom_event_result(
        &mut self,
        ir: &CoreIR,
        result: crate::ui::custom_render::CustomEventResult,
    ) -> Result<()> {
        for (target, envelope) in result.actions {
            self.dispatch_node(envelope, target)?;
        }
        self.dispatch_input_actions(
            result
                .input_actions
                .into_iter()
                .map(|(target, envelope, input)| {
                    let input = crate::input::scoped_action_input(ir, target, input);
                    (target, envelope, input)
                })
                .collect(),
        )
    }

    fn dispatch_custom_pointer_cancel(
        &mut self,
        ir: &CoreIR,
        layout: &LayoutSnapshot,
        pointer_id: PointerId,
        capture: &CustomPointerCapture,
    ) -> Result<()> {
        let Some(any_object) = ir.custom_render_objects.get(&capture.node_id) else {
            return Ok(());
        };
        let Some(render_object) = crate::ui::custom_render::downcast_render_object(any_object)
        else {
            return Ok(());
        };
        let node_layout_rect = layout
            .get_node_rect(capture.node_id)
            .unwrap_or(LayoutRect::new(0.0, 0.0, 0.0, 0.0));
        let node_rect = Self::visual_node_rect(
            ir,
            layout,
            &self.runtime_state.scroll,
            &self.runtime_state.viewport,
            capture.node_id,
        )
        .unwrap_or(node_layout_rect);
        let node_space_point = crate::hit_test::point_to_node_space(
            ir,
            layout,
            &self.runtime_state.scroll,
            &self.runtime_state.viewport,
            capture.node_id,
            capture.last_point,
        );
        let local_point = LayoutPoint::new(
            node_space_point.x - node_layout_rect.origin.x,
            node_space_point.y - node_layout_rect.origin.y,
        );
        let pointer = crate::ui::custom_render::CustomPointerEvent {
            event: PointerEvent::Cancel {
                pointer_id,
                kind: capture.kind,
                point: capture.last_point,
                modifiers: capture.modifiers,
            },
            local_point,
            hit_result: render_object.hit_test(local_point, node_layout_rect),
            captured: true,
        };
        let result = render_object.handle_pointer_event(capture.node_id, &pointer, node_rect);
        self.dispatch_custom_event_result(ir, result.result)
    }

    fn cancel_viewport_custom_pointer_captures(
        &mut self,
        ir: &CoreIR,
        layout: &LayoutSnapshot,
        viewport_id: WidgetId,
    ) -> Result<()> {
        let captures: Vec<_> = self
            .custom_pointer_captures
            .iter()
            .filter_map(|(pointer_id, capture)| {
                (capture.forward_touch_to_viewport
                    && capture.viewport_node_id == Some(viewport_id)
                    && !capture.viewport_claimed)
                    .then_some((*pointer_id, capture.clone()))
            })
            .collect();
        for (pointer_id, capture) in captures {
            if let Some(active) = self.custom_pointer_captures.get_mut(&pointer_id) {
                active.viewport_claimed = true;
            }
            self.dispatch_custom_pointer_cancel(ir, layout, pointer_id, &capture)?;
        }
        Ok(())
    }

    /// Extract the pointer position from an input event, if applicable.
    ///
    /// Used by the custom-render-object event dispatch to perform a hit-test
    /// before delegating to render objects.  Returns `None` for keyboard and
    /// other non-positional events.
    fn event_point(event: &InputEvent) -> Option<LayoutPoint> {
        match event {
            InputEvent::Pointer(PointerEvent::Down { point, .. })
            | InputEvent::Pointer(PointerEvent::Up { point, .. })
            | InputEvent::Pointer(PointerEvent::Move { point, .. })
            | InputEvent::Pointer(PointerEvent::Cancel { point, .. })
            | InputEvent::Pointer(PointerEvent::Scroll { point, .. })
            | InputEvent::Pointer(PointerEvent::Magnify { point, .. }) => Some(*point),
            _ => None,
        }
    }

    fn pointer_event_id(event: &PointerEvent) -> Option<PointerId> {
        match event {
            PointerEvent::Down { pointer_id, .. }
            | PointerEvent::Move { pointer_id, .. }
            | PointerEvent::Up { pointer_id, .. }
            | PointerEvent::Cancel { pointer_id, .. } => Some(*pointer_id),
            PointerEvent::Scroll { .. } | PointerEvent::Magnify { .. } => None,
        }
    }

    fn custom_render_focus_target(
        ir: &CoreIR,
        hit_node_id: WidgetId,
        render_object_id: WidgetId,
    ) -> WidgetId {
        let mut current = Some(hit_node_id);
        while let Some(node_id) = current {
            if node_id == render_object_id {
                break;
            }
            if matches!(
                ir.nodes.get(&node_id).map(|node| &node.op),
                Some(Op::Semantics(semantics)) if semantics.focusable && !semantics.disabled
            ) {
                return node_id;
            }
            current = ir.nodes.get(&node_id).and_then(|node| node.parent);
        }
        render_object_id
    }
}
