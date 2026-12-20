//! Shared input adapters for native window events and LiveTest.
use super::*;

// ─── Extracted handler functions ─────────────────────────────────────────
// These are called by BOTH real WindowEvent handlers AND the TestEvent (UserEvent)
// handler, ensuring test infrastructure exercises the exact same code paths.

/// Map a test button index (0=left, 1=right, 2=middle) to a `PointerButton`.
pub(super) fn map_test_button(button: u8) -> PointerButton {
    match button {
        0 => PointerButton::Primary,
        1 => PointerButton::Secondary,
        2 => PointerButton::Middle,
        n => PointerButton::Other(n),
    }
}

pub(super) fn map_test_pointer_kind(kind: TestPointerKind) -> PointerKind {
    match kind {
        TestPointerKind::Mouse => PointerKind::Mouse,
        TestPointerKind::Touch => PointerKind::Touch,
        TestPointerKind::Stylus => PointerKind::Stylus,
        TestPointerKind::Unknown => PointerKind::Unknown,
    }
}

pub(super) fn map_test_pointer_id(id: u64, kind: TestPointerKind) -> PointerId {
    if matches!(kind, TestPointerKind::Mouse) {
        PointerId::MOUSE
    } else {
        PointerId::contact(id)
    }
}

pub(super) fn map_test_pointer_phase(phase: TestPointerPhase) -> PointerPhase {
    match phase {
        TestPointerPhase::Started => PointerPhase::Started,
        TestPointerPhase::Moved => PointerPhase::Moved,
        TestPointerPhase::Ended => PointerPhase::Ended,
        TestPointerPhase::Cancelled => PointerPhase::Cancelled,
    }
}

pub(super) fn map_test_scroll_delta_mode(mode: TestScrollDeltaMode) -> ScrollDeltaMode {
    match mode {
        TestScrollDeltaMode::Line => ScrollDeltaMode::Line,
        TestScrollDeltaMode::Pixel => ScrollDeltaMode::Pixel,
    }
}

pub(super) fn cursor_icon_for(cursor: MouseCursor) -> CursorIcon {
    match cursor {
        MouseCursor::Default => CursorIcon::Default,
        MouseCursor::Pointer => CursorIcon::Pointer,
        MouseCursor::Text => CursorIcon::Text,
        MouseCursor::Crosshair => CursorIcon::Crosshair,
        MouseCursor::Move => CursorIcon::Move,
        MouseCursor::NotAllowed => CursorIcon::NotAllowed,
        MouseCursor::Grab => CursorIcon::Grab,
        MouseCursor::Grabbing => CursorIcon::Grabbing,
        MouseCursor::Wait => CursorIcon::Wait,
        MouseCursor::Help => CursorIcon::Help,
        MouseCursor::VerticalText => CursorIcon::VerticalText,
    }
}

pub(super) fn sync_window_cursor(window: &Window, runtime: &Runtime) {
    window.set_cursor(cursor_icon_for(runtime.runtime_state.interaction.cursor()));
}

const LINE_SCROLL_POINTS: f32 = 50.0;

pub(super) fn normalize_winit_scroll_delta(
    delta: &MouseScrollDelta,
    scale_factor: f64,
) -> (f32, f32, ScrollDeltaMode) {
    let scale_factor = if scale_factor.is_finite() && scale_factor > 0.0 {
        scale_factor
    } else {
        1.0
    };
    match delta {
        // Fission scroll offsets increase down/right. Winit reports positive
        // wheel lines upward/leftward; the OS has already applied any natural
        // scrolling preference before the event reaches us.
        MouseScrollDelta::LineDelta(x, y) => (
            -x * LINE_SCROLL_POINTS,
            -y * LINE_SCROLL_POINTS,
            ScrollDeltaMode::Line,
        ),
        MouseScrollDelta::PixelDelta(p) => (
            -(p.x / scale_factor) as f32,
            -(p.y / scale_factor) as f32,
            ScrollDeltaMode::Pixel,
        ),
    }
}

pub(super) fn map_touch_phase(phase: TouchPhase) -> PointerPhase {
    match phase {
        TouchPhase::Started => PointerPhase::Started,
        TouchPhase::Moved => PointerPhase::Moved,
        TouchPhase::Ended => PointerPhase::Ended,
        TouchPhase::Cancelled => PointerPhase::Cancelled,
    }
}

pub(super) fn magnification_scale_factor(delta: f64) -> f32 {
    let factor = 1.0 + delta as f32;
    if factor.is_finite() && factor > 0.0 {
        factor
    } else {
        1.0
    }
}

pub(super) fn physical_position_to_layout_point(
    position: PhysicalPosition<f64>,
    scale_factor: f64,
    content_origin: PhysicalPosition<i32>,
) -> LayoutPoint {
    let scale_factor = normalize_scale_factor(scale_factor);
    LayoutPoint::new(
        ((position.x - content_origin.x as f64) / scale_factor) as f32,
        ((position.y - content_origin.y as f64) / scale_factor) as f32,
    )
}

pub(super) fn window_content_origin_physical(window: &Window) -> PhysicalPosition<i32> {
    #[cfg(target_os = "ios")]
    {
        // Layout uses the full iOS view. Safe-area avoidance is exposed through
        // `Env.window_insets`, so pointer coordinates stay in full-view space.
        let _ = window;
        PhysicalPosition::new(0, 0)
    }
    #[cfg(not(target_os = "ios"))]
    {
        let _ = window;
        PhysicalPosition::new(0, 0)
    }
}

pub(super) fn window_physical_position_to_layout_point(
    window: &Window,
    position: PhysicalPosition<f64>,
) -> LayoutPoint {
    physical_position_to_layout_point(
        position,
        window.scale_factor(),
        window_content_origin_physical(window),
    )
}

pub(super) fn pointer_move_needs_build(
    hover_changed: bool,
    pointer_sequence_active: bool,
    runtime_requires_build: bool,
) -> bool {
    hover_changed || pointer_sequence_active || runtime_requires_build
}

pub(super) fn text_input_focus_transition_can_be_coalesced(
    focused_text_input_before: Option<WidgetId>,
    focused_text_input_after: Option<WidgetId>,
) -> bool {
    focused_text_input_after.is_some()
        && (focused_text_input_before.is_none()
            || focused_text_input_before == focused_text_input_after)
}

pub(super) fn coalesced_text_input_needs_state_build(
    input_in_current_burst: Option<WidgetId>,
    input_id: WidgetId,
) -> bool {
    input_in_current_burst != Some(input_id)
}

pub(super) fn focus_path_has_action(ir: &CoreIR, start: WidgetId, trigger: ActionTrigger) -> bool {
    let mut current = Some(start);
    while let Some(id) = current {
        let Some(node) = ir.nodes.get(&id) else {
            break;
        };
        if matches!(&node.op, Op::Semantics(semantics)
            if semantics.actions.entries.iter().any(|entry| entry.trigger == trigger))
        {
            return true;
        }
        current = node.parent;
    }
    false
}

pub(super) fn focus_path_has_custom_render_object(ir: &CoreIR, start: WidgetId) -> bool {
    let mut current = Some(start);
    while let Some(id) = current {
        if ir.custom_render_objects.contains_key(&id) {
            return true;
        }
        current = ir.nodes.get(&id).and_then(|node| node.parent);
    }
    false
}

pub(super) fn focus_transition_requires_immediate_build(
    ir: &CoreIR,
    focused_before: Option<WidgetId>,
    focused_after: Option<WidgetId>,
) -> bool {
    if focused_before == focused_after {
        return false;
    }
    if let Some(id) = focused_before {
        if focus_path_has_action(ir, id, ActionTrigger::Blur)
            || focus_path_has_custom_render_object(ir, id)
        {
            return true;
        }
    }
    if let Some(id) = focused_after {
        if focus_path_has_action(ir, id, ActionTrigger::Focus) {
            return true;
        }
    }
    false
}

pub(super) fn should_defer_text_input_pointer_build(
    input_handled: bool,
    focus_transition_is_safe: bool,
    opted_in: bool,
    selection_changed: bool,
    selection_patch_applied: bool,
) -> bool {
    if !input_handled || !focus_transition_is_safe || !opted_in {
        return false;
    }
    !selection_changed || selection_patch_applied
}

pub(super) fn pointer_sequence_active(gesture: &fission_core::env::GestureState) -> bool {
    gesture.pressed_button.is_some()
        || gesture.is_panning
        || gesture.scrollbar_drag.is_some()
        || gesture.drag_session.is_some()
}

/// Handle cursor/mouse move — shared by WindowEvent::CursorMoved and TestEvent::MouseMove.
pub(super) fn handle_cursor_moved(
    x: f32,
    y: f32,
    pointer_id: PointerId,
    kind: PointerKind,
    modifiers: u8,
    runtime: &mut Runtime,
    pipeline: &Pipeline,
    effect_result_tx: &mpsc::Sender<EffectResult>,
    event_proxy: &EventLoopProxy<TestEvent>,
    async_registry: &AsyncRegistry,
    active_services: &mut HashMap<ServiceKey, ActiveServiceHandle>,
    service_bindings: &mut HashMap<ServiceBindingKey, ServiceBindings>,
    next_service_instance_id: &mut u64,
    window: &Window,
    elwt: &EventLoopWindowTarget,
    last_redraw_at: &mut Instant,
    min_frame: Duration,
    redraw_pending: &mut bool,
    frame_trace: &mut FrameScheduleState,
    invalidations: &mut InvalidationSet,
) {
    if let (Some(ir), Some(layout)) = (&pipeline.prev_ir, &pipeline.last_snapshot) {
        let point = LayoutPoint { x, y };
        let previous_hover_path = runtime.runtime_state.interaction.hovered_path().to_vec();
        let previous_hovered_annotation = runtime
            .runtime_state
            .interaction
            .hovered_rich_text_annotation()
            .cloned();
        let previous_cursor = runtime.runtime_state.interaction.cursor();
        let pointer_sequence_was_active = pointer_sequence_active(&runtime.runtime_state.gesture);
        let event = InputEvent::Pointer(PointerEvent::Move {
            pointer_id,
            kind,
            point,
            modifiers,
        });
        let input_needs_build = match runtime.handle_input_with_outcome(event, ir, layout) {
            Ok(outcome) => {
                let interaction = &runtime.runtime_state.interaction;
                let hover_changed = previous_hover_path != interaction.hovered_path()
                    || previous_hovered_annotation.as_ref()
                        != interaction.hovered_rich_text_annotation()
                    || previous_cursor != interaction.cursor();
                let pointer_sequence_is_active = pointer_sequence_was_active
                    || pointer_sequence_active(&runtime.runtime_state.gesture);
                pointer_move_needs_build(
                    hover_changed,
                    pointer_sequence_is_active,
                    outcome.requires_build,
                )
            }
            Err(error) => {
                eprintln!("Input handling error: {:?}", error);
                // Input handling may have changed retained runtime state before
                // failing. Keep the existing conservative redraw behavior.
                true
            }
        };
        sync_window_cursor(window, runtime);
        let effects_need_build = process_pending_effects(
            runtime,
            effect_result_tx,
            event_proxy,
            async_registry,
            active_services,
            service_bindings,
            next_service_instance_id,
        );
        let needs_build = input_needs_build || effects_need_build;
        if needs_build {
            invalidations.mark_build();
            request_redraw_logged(
                window,
                elwt,
                last_redraw_at,
                min_frame,
                redraw_pending,
                frame_trace,
                if effects_need_build {
                    "pointer_move:effects"
                } else {
                    "pointer_move"
                },
            );
        }
    }
}

/// Handle OS drag-and-drop events such as files dragged from Finder/Explorer.
pub(super) fn handle_external_drag(
    event: ExternalDragEvent,
    runtime: &mut Runtime,
    pipeline: &Pipeline,
    effect_result_tx: &mpsc::Sender<EffectResult>,
    event_proxy: &EventLoopProxy<TestEvent>,
    async_registry: &AsyncRegistry,
    active_services: &mut HashMap<ServiceKey, ActiveServiceHandle>,
    service_bindings: &mut HashMap<ServiceBindingKey, ServiceBindings>,
    next_service_instance_id: &mut u64,
    window: &Window,
    elwt: &EventLoopWindowTarget,
    last_redraw_at: &mut Instant,
    min_frame: Duration,
    redraw_pending: &mut bool,
    frame_trace: &mut FrameScheduleState,
    invalidations: &mut InvalidationSet,
) {
    if let (Some(ir), Some(layout)) = (&pipeline.prev_ir, &pipeline.last_snapshot) {
        if let Err(e) = runtime.handle_input(InputEvent::ExternalDrag(event), ir, layout) {
            eprintln!("External drag handling error: {:?}", e);
        }
        invalidations.mark_build();
        if process_pending_effects(
            runtime,
            effect_result_tx,
            event_proxy,
            async_registry,
            active_services,
            service_bindings,
            next_service_instance_id,
        ) {
            invalidations.mark_build();
            request_redraw_logged(
                window,
                elwt,
                last_redraw_at,
                min_frame,
                redraw_pending,
                frame_trace,
                "external_drag:effects",
            );
        }
        request_redraw_logged(
            window,
            elwt,
            last_redraw_at,
            min_frame,
            redraw_pending,
            frame_trace,
            "external_drag",
        );
    }
}

/// Handle mouse button press/release — shared by WindowEvent::MouseInput and
/// TestEvent::MouseDown / TestEvent::MouseUp.
pub(super) fn handle_mouse_button(
    x: f32,
    y: f32,
    button: PointerButton,
    is_pressed: bool,
    pointer_id: PointerId,
    kind: PointerKind,
    modifiers: u8,
    runtime: &mut Runtime,
    pipeline: &mut Pipeline,
    env: &Env,
    coalesced_text_rebuild_deadline: &mut Option<Instant>,
    pending_coalesced_text_focus_build: &mut Option<WidgetId>,
    effect_result_tx: &mpsc::Sender<EffectResult>,
    event_proxy: &EventLoopProxy<TestEvent>,
    async_registry: &AsyncRegistry,
    active_services: &mut HashMap<ServiceKey, ActiveServiceHandle>,
    service_bindings: &mut HashMap<ServiceBindingKey, ServiceBindings>,
    next_service_instance_id: &mut u64,
    window: &Window,
    elwt: &EventLoopWindowTarget,
    last_redraw_at: &mut Instant,
    min_frame: Duration,
    redraw_pending: &mut bool,
    text_trace_enabled: bool,
    pending_text_traces: &mut VecDeque<PendingTextTrace>,
    next_text_trace_seq: &mut u64,
    presented_frames: u64,
    last_blink_toggle: &mut Instant,
    frame_trace: &mut FrameScheduleState,
    invalidations: &mut InvalidationSet,
) {
    if let (Some(ir), Some(layout)) = (&pipeline.prev_ir, &pipeline.last_snapshot) {
        let invalidations_before_input = *invalidations;
        let is_primary_button = matches!(&button, PointerButton::Primary);
        let focused_widget_before = runtime.runtime_state.interaction.focused;
        let focused_text_input_before = focused_text_input_id(runtime, pipeline.prev_ir.as_ref());
        let selection_before = focused_text_input_before
            .and_then(|id| runtime.runtime_state.text_edit.get(id))
            .map(|state| (state.anchor, state.caret));
        let point = LayoutPoint { x, y };
        let pointer_event = if is_pressed {
            PointerEvent::Down {
                pointer_id,
                kind,
                point,
                button,
                modifiers,
            }
        } else {
            PointerEvent::Up {
                pointer_id,
                kind,
                point,
                button,
                modifiers,
            }
        };
        let input_event = InputEvent::Pointer(pointer_event);

        let trace_seq = if text_trace_enabled && is_pressed {
            start_text_trace(
                text_trace_enabled,
                pending_text_traces,
                next_text_trace_seq,
                "pointer_down".to_string(),
                None,
                presented_frames,
            )
        } else {
            None
        };

        let (input_handled, input_outcome) = match dispatch_input_with_trace(
            runtime,
            input_event,
            ir,
            layout,
            (text_trace_enabled && is_pressed && is_primary_button).then_some("pointer_down"),
        ) {
            Ok(outcome) => (true, outcome),
            Err(error) => {
                eprintln!("Input handling error: {error:?}");
                (false, Default::default())
            }
        };
        sync_window_cursor(window, runtime);

        let focused_widget_after = runtime.runtime_state.interaction.focused;
        let focused_text_input_after = focused_text_input_id(runtime, pipeline.prev_ir.as_ref());
        let focus_transition_is_safe = text_input_focus_transition_can_be_coalesced(
            focused_text_input_before,
            focused_text_input_after,
        ) && !focus_transition_requires_immediate_build(
            ir,
            focused_widget_before,
            focused_widget_after,
        );
        // A toolbar action can preserve the editor's focus. Only a caret event
        // identified by the runtime, with no dispatched action or earlier
        // rebuild to preserve, is eligible for the retained edit path.
        let opted_in_text_input = input_handled
            && is_primary_button
            && focus_transition_is_safe
            && !input_outcome.dispatched_actions
            && !invalidations_before_input.build
            && focused_text_input_after.is_some_and(|id| {
                input_outcome.handled_text_input == Some(id)
                    && pipeline
                        .prev_ir
                        .as_ref()
                        .is_some_and(|ir| ir.coalesced_text_inputs.contains(&id))
            });
        let selection_after = focused_text_input_after
            .and_then(|id| runtime.runtime_state.text_edit.get(id))
            .map(|state| (state.anchor, state.caret));
        let selection_changed = selection_before != selection_after;
        let mut selection_patch_applied = false;

        if opted_in_text_input && selection_changed {
            if let Some(input_id) = focused_text_input_after {
                if let Some(patch_invalidations) =
                    patch_coalesced_text_input_ir(runtime, pipeline, env, input_id)
                {
                    invalidations.merge(patch_invalidations);
                    *coalesced_text_rebuild_deadline =
                        Some(Instant::now() + Duration::from_millis(100));
                    selection_patch_applied = true;
                }
            }
        }

        let defer_text_input_rebuild = should_defer_text_input_pointer_build(
            input_handled,
            focus_transition_is_safe,
            opted_in_text_input,
            selection_changed,
            selection_patch_applied,
        );
        if defer_text_input_rebuild && is_pressed && focused_text_input_before.is_none() {
            if let Some(input_id) = focused_text_input_after {
                // The retained text-input patch already reflects the new focus
                // and selection. Let it present immediately, then reconcile the
                // app tree with the existing coalescing deadline.
                *pending_coalesced_text_focus_build = Some(input_id);
                *coalesced_text_rebuild_deadline =
                    Some(Instant::now() + Duration::from_millis(100));
            }
        }
        if defer_text_input_rebuild && is_pressed && !selection_changed {
            // The focused input's selection is unchanged; repaint its caret
            // without rebuilding the app tree.
            invalidations.mark_paint();
        } else if !defer_text_input_rebuild {
            invalidations.mark_build();
        }

        mark_text_trace_handled(pending_text_traces, trace_seq);
        let effects_changed = process_pending_effects(
            runtime,
            effect_result_tx,
            event_proxy,
            async_registry,
            active_services,
            service_bindings,
            next_service_instance_id,
        );
        if effects_changed {
            mark_text_trace_effects(pending_text_traces, trace_seq);
            invalidations.mark_build();
            request_redraw_logged(
                window,
                elwt,
                last_redraw_at,
                min_frame,
                redraw_pending,
                frame_trace,
                if is_pressed {
                    "pointer_down:effects"
                } else {
                    "pointer_up:effects"
                },
            );
        }
        if build_phase_trace_enabled()
            && (focused_text_input_before.is_some()
                || focused_text_input_after.is_some()
                || opted_in_text_input)
        {
            eprintln!(
                "[fission-perf] text_input_pointer_input handled={input_handled} custom_render_object_handled={} focus_safe={focus_transition_is_safe} opted_in={opted_in_text_input} selection_changed={selection_changed} patch_applied={selection_patch_applied} defer_build={defer_text_input_rebuild} effects_changed={effects_changed} invalidations_before=build:{} layout:{} paint:{} composite:{} invalidations_after=build:{} layout:{} paint:{} composite:{}",
                input_outcome.custom_render_object_handled,
                invalidations_before_input.build,
                invalidations_before_input.layout,
                invalidations_before_input.paint,
                invalidations_before_input.composite,
                invalidations.build,
                invalidations.layout,
                invalidations.paint,
                invalidations.composite,
            );
        }
        if is_pressed {
            let target = focused_text_input_id(runtime, pipeline.prev_ir.as_ref());
            if target.is_some() {
                set_text_trace_target(pending_text_traces, trace_seq, target);
            } else {
                cancel_text_trace(pending_text_traces, trace_seq);
            }
            reset_text_input_caret(runtime, pipeline.prev_ir.as_ref(), last_blink_toggle);
        }
        request_redraw_logged(
            window,
            elwt,
            last_redraw_at,
            min_frame,
            redraw_pending,
            frame_trace,
            if is_pressed {
                "pointer_down"
            } else {
                "pointer_up"
            },
        );
    }
}

pub(super) fn scroll_build_dependency_offsets(
    ir: &CoreIR,
    scroll: &fission_core::ScrollStateMap,
) -> Vec<(WidgetId, f32)> {
    ir.scroll_build_dependencies
        .iter()
        .map(|id| (*id, scroll.get_offset(*id)))
        .collect()
}

pub(super) fn scroll_build_dependency_offsets_changed(
    before: &[(WidgetId, f32)],
    after: &fission_core::ScrollStateMap,
) -> bool {
    before
        .iter()
        .any(|(id, previous)| after.get_offset(*id).to_bits() != previous.to_bits())
}

/// Handle scroll — shared by WindowEvent::MouseWheel and TestEvent::Scroll.
pub(super) fn handle_scroll(
    point_x: f32,
    point_y: f32,
    delta_x: f32,
    delta_y: f32,
    delta_mode: ScrollDeltaMode,
    phase: PointerPhase,
    modifiers: u8,
    runtime: &mut Runtime,
    pipeline: &Pipeline,
    effect_result_tx: &mpsc::Sender<EffectResult>,
    event_proxy: &EventLoopProxy<TestEvent>,
    async_registry: &AsyncRegistry,
    active_services: &mut HashMap<ServiceKey, ActiveServiceHandle>,
    service_bindings: &mut HashMap<ServiceBindingKey, ServiceBindings>,
    next_service_instance_id: &mut u64,
    window: &Window,
    elwt: &EventLoopWindowTarget,
    last_redraw_at: &mut Instant,
    min_frame: Duration,
    redraw_pending: &mut bool,
    frame_trace: &mut FrameScheduleState,
    invalidations: &mut InvalidationSet,
) {
    if let (Some(ir), Some(layout)) = (&pipeline.prev_ir, &pipeline.last_snapshot) {
        let build_dependency_offsets =
            scroll_build_dependency_offsets(ir, &runtime.runtime_state.scroll);
        let point = LayoutPoint {
            x: point_x,
            y: point_y,
        };
        let scroll_delta = LayoutPoint {
            x: delta_x,
            y: delta_y,
        };
        let event = InputEvent::Pointer(PointerEvent::Scroll {
            point,
            delta: scroll_delta,
            delta_mode,
            phase,
            modifiers,
        });
        if let Err(e) = runtime.handle_input(event, ir, layout) {
            eprintln!("Scroll error: {:?}", e);
        }
        sync_window_cursor(window, runtime);
        let rebuild = scroll_build_dependency_offsets_changed(
            &build_dependency_offsets,
            &runtime.runtime_state.scroll,
        );
        if rebuild {
            invalidations.mark_build();
        } else {
            // The retained scene owns ordinary scroll translation and scrollbar
            // presentation, so scrolling it needs no authored-tree rebuild.
            invalidations.mark_composite();
        }
        if process_pending_effects(
            runtime,
            effect_result_tx,
            event_proxy,
            async_registry,
            active_services,
            service_bindings,
            next_service_instance_id,
        ) {
            invalidations.mark_build();
            request_redraw_logged(
                window,
                elwt,
                last_redraw_at,
                min_frame,
                redraw_pending,
                frame_trace,
                "scroll:effects",
            );
        }
        request_redraw_logged(
            window,
            elwt,
            last_redraw_at,
            min_frame,
            redraw_pending,
            frame_trace,
            "scroll",
        );
    }
}

pub(super) fn handle_pointer_signal(
    event: PointerEvent,
    redraw_reason: &'static str,
    runtime: &mut Runtime,
    pipeline: &Pipeline,
    effect_result_tx: &mpsc::Sender<EffectResult>,
    event_proxy: &EventLoopProxy<TestEvent>,
    async_registry: &AsyncRegistry,
    active_services: &mut HashMap<ServiceKey, ActiveServiceHandle>,
    service_bindings: &mut HashMap<ServiceBindingKey, ServiceBindings>,
    next_service_instance_id: &mut u64,
    window: &Window,
    elwt: &EventLoopWindowTarget,
    last_redraw_at: &mut Instant,
    min_frame: Duration,
    redraw_pending: &mut bool,
    frame_trace: &mut FrameScheduleState,
    invalidations: &mut InvalidationSet,
) {
    if let (Some(ir), Some(layout)) = (&pipeline.prev_ir, &pipeline.last_snapshot) {
        if let Err(error) = runtime.handle_input(InputEvent::Pointer(event), ir, layout) {
            eprintln!("Pointer input error: {error:?}");
        }
        sync_window_cursor(window, runtime);
        invalidations.mark_build();
        if process_pending_effects(
            runtime,
            effect_result_tx,
            event_proxy,
            async_registry,
            active_services,
            service_bindings,
            next_service_instance_id,
        ) {
            invalidations.mark_build();
        }
        request_redraw_logged(
            window,
            elwt,
            last_redraw_at,
            min_frame,
            redraw_pending,
            frame_trace,
            redraw_reason,
        );
    }
}

pub(super) fn handle_cursor_left(
    last_cursor_position: Option<PhysicalPosition<f64>>,
    runtime: &mut Runtime,
    pipeline: &Pipeline,
    effect_result_tx: &mpsc::Sender<EffectResult>,
    event_proxy: &EventLoopProxy<TestEvent>,
    async_registry: &AsyncRegistry,
    active_services: &mut HashMap<ServiceKey, ActiveServiceHandle>,
    service_bindings: &mut HashMap<ServiceBindingKey, ServiceBindings>,
    next_service_instance_id: &mut u64,
    window: &Window,
    elwt: &EventLoopWindowTarget,
    last_redraw_at: &mut Instant,
    min_frame: Duration,
    redraw_pending: &mut bool,
    frame_trace: &mut FrameScheduleState,
    invalidations: &mut InvalidationSet,
) {
    if let Some(ir) = &pipeline.prev_ir {
        let point = last_cursor_position
            .map(|position| window_physical_position_to_layout_point(window, position));
        match runtime.clear_hover_state(ir, point) {
            Ok(changed) => {
                sync_window_cursor(window, runtime);
                if changed {
                    invalidations.mark_build();
                    if process_pending_effects(
                        runtime,
                        effect_result_tx,
                        event_proxy,
                        async_registry,
                        active_services,
                        service_bindings,
                        next_service_instance_id,
                    ) {
                        invalidations.mark_build();
                        request_redraw_logged(
                            window,
                            elwt,
                            last_redraw_at,
                            min_frame,
                            redraw_pending,
                            frame_trace,
                            "cursor_left:effects",
                        );
                    }
                    request_redraw_logged(
                        window,
                        elwt,
                        last_redraw_at,
                        min_frame,
                        redraw_pending,
                        frame_trace,
                        "cursor_left",
                    );
                }
            }
            Err(error) => eprintln!("Cursor-left handling error: {:?}", error),
        }
    } else {
        sync_window_cursor(window, runtime);
    }
}

/// Parse a LiveTest key name without guessing when the caller supplied a typo.
pub(super) fn parse_key_code(key: &str) -> Option<KeyCode> {
    Some(match key {
        "Shift" | "ShiftLeft" | "ShiftRight" => KeyCode::Shift,
        "Enter" => KeyCode::Enter,
        "Escape" => KeyCode::Escape,
        "Tab" => KeyCode::Tab,
        "Backspace" => KeyCode::Backspace,
        "Delete" => KeyCode::Delete,
        "Left" => KeyCode::Left,
        "Right" => KeyCode::Right,
        "Up" => KeyCode::Up,
        "Down" => KeyCode::Down,
        "Home" => KeyCode::Home,
        "End" => KeyCode::End,
        "PageUp" => KeyCode::PageUp,
        "PageDown" => KeyCode::PageDown,
        "Insert" => KeyCode::Insert,
        "Space" => KeyCode::Space,
        _ => {
            let mut chars = key.chars();
            match (chars.next(), chars.next()) {
                (Some(character), None) => KeyCode::Char(character),
                _ => key
                    .strip_prefix('F')
                    .filter(|number| {
                        !number.starts_with('0') && number.bytes().all(|c| c.is_ascii_digit())
                    })
                    .and_then(|number| number.parse().ok())
                    .and_then(KeyCode::from_function_number)?,
            }
        }
    })
}

// Both command dispatchers are compiled on their respective targets. Web
// gates the test bridge's installation, not type-checking its dispatcher.
pub(super) fn unsupported_live_test_key(key: &str) -> fission_test_driver::TestResponse {
    fission_test_driver::TestResponse::Error {
        message: format!(
            "unsupported PressKey name {key:?}; pass a character or a documented key name"
        ),
    }
}

pub(super) fn winit_named_key_code(key: &winit::keyboard::NamedKey) -> Option<KeyCode> {
    use winit::keyboard::NamedKey;

    match key {
        NamedKey::Shift => Some(KeyCode::Shift),
        NamedKey::Space => Some(KeyCode::Space),
        NamedKey::Enter => Some(KeyCode::Enter),
        NamedKey::Escape => Some(KeyCode::Escape),
        NamedKey::Backspace => Some(KeyCode::Backspace),
        NamedKey::Delete => Some(KeyCode::Delete),
        NamedKey::Tab => Some(KeyCode::Tab),
        NamedKey::ArrowLeft => Some(KeyCode::Left),
        NamedKey::ArrowRight => Some(KeyCode::Right),
        NamedKey::ArrowUp => Some(KeyCode::Up),
        NamedKey::ArrowDown => Some(KeyCode::Down),
        NamedKey::Home => Some(KeyCode::Home),
        NamedKey::End => Some(KeyCode::End),
        NamedKey::PageUp => Some(KeyCode::PageUp),
        NamedKey::PageDown => Some(KeyCode::PageDown),
        NamedKey::Insert => Some(KeyCode::Insert),
        NamedKey::F1 => Some(KeyCode::F1),
        NamedKey::F2 => Some(KeyCode::F2),
        NamedKey::F3 => Some(KeyCode::F3),
        NamedKey::F4 => Some(KeyCode::F4),
        NamedKey::F5 => Some(KeyCode::F5),
        NamedKey::F6 => Some(KeyCode::F6),
        NamedKey::F7 => Some(KeyCode::F7),
        NamedKey::F8 => Some(KeyCode::F8),
        NamedKey::F9 => Some(KeyCode::F9),
        NamedKey::F10 => Some(KeyCode::F10),
        NamedKey::F11 => Some(KeyCode::F11),
        NamedKey::F12 => Some(KeyCode::F12),
        NamedKey::F13 => Some(KeyCode::F13),
        NamedKey::F14 => Some(KeyCode::F14),
        NamedKey::F15 => Some(KeyCode::F15),
        NamedKey::F16 => Some(KeyCode::F16),
        NamedKey::F17 => Some(KeyCode::F17),
        NamedKey::F18 => Some(KeyCode::F18),
        NamedKey::F19 => Some(KeyCode::F19),
        NamedKey::F20 => Some(KeyCode::F20),
        NamedKey::F21 => Some(KeyCode::F21),
        NamedKey::F22 => Some(KeyCode::F22),
        NamedKey::F23 => Some(KeyCode::F23),
        NamedKey::F24 => Some(KeyCode::F24),
        _ => None,
    }
}

pub(super) fn winit_key_code(event: &winit::event::KeyEvent) -> Option<KeyCode> {
    use winit::keyboard::{Key, NamedKey};

    // Modifier repeats do not carry a useful application action. In
    // particular, app-level double-press shortcuts should only see distinct
    // presses, not the platform's auto-repeat while a modifier is held.
    if event.repeat && matches!(&event.logical_key, Key::Named(NamedKey::Shift)) {
        return None;
    }

    match &event.logical_key {
        Key::Named(key) => winit_named_key_code(key).or_else(|| {
            event
                .text
                .as_ref()
                .and_then(|text| text.chars().next())
                .map(KeyCode::Char)
        }),
        Key::Character(text) => text.chars().next().map(KeyCode::Char),
        _ => event
            .text
            .as_ref()
            .and_then(|text| text.chars().next())
            .map(KeyCode::Char),
    }
}

/// A shortcut recorder can use a separate key identity without changing what
/// widgets see. A native dead key can have a shortcut identity but no logical
/// Fission key to dispatch.
pub(super) struct KeyDownIdentity {
    pub(super) logical: Option<KeyCode>,
    shortcut: Option<KeyCode>,
}

impl KeyDownIdentity {
    fn handler_key(&self) -> Option<&KeyCode> {
        self.shortcut.as_ref().or(self.logical.as_ref())
    }
}

impl From<KeyCode> for KeyDownIdentity {
    fn from(code: KeyCode) -> Self {
        Self {
            logical: Some(code),
            shortcut: None,
        }
    }
}

pub(super) fn winit_key_down_identity(
    event: &winit::event::KeyEvent,
    #[cfg_attr(not(target_os = "macos"), allow(unused_variables))] modifiers: u8,
    #[cfg_attr(not(target_os = "macos"), allow(unused_variables))] macos_option_shortcuts: bool,
) -> KeyDownIdentity {
    #[cfg(target_os = "macos")]
    use winit::platform::modifier_supplement::KeyEventExtModifierSupplement;

    KeyDownIdentity {
        logical: winit_key_code(event),
        #[cfg(target_os = "macos")]
        shortcut: macos_option_shortcuts
            .then(|| macos_option_shortcut_key(modifiers, || event.key_without_modifiers()))
            .flatten(),
        #[cfg(not(target_os = "macos"))]
        shortcut: None,
    }
}

#[cfg(any(test, target_os = "macos"))]
fn macos_option_shortcut_key(
    modifiers: u8,
    unmodified_key: impl FnOnce() -> winit::keyboard::Key,
) -> Option<KeyCode> {
    use fission_core::event::{MOD_ALT, MOD_CTRL, MOD_SUPER};
    use winit::keyboard::Key;

    // Use the active keyboard layout, not a physical US key mapping. Keep
    // Command and Control chords on the existing logical-key path.
    if modifiers & (MOD_ALT | MOD_CTRL | MOD_SUPER) != MOD_ALT {
        return None;
    }
    let Key::Character(text) = unmodified_key() else {
        return None;
    };
    let mut chars = text.chars();
    let key = chars.next()?;
    // KeyCode cannot represent multiple code points. Named keys (including
    // Space) keep their normal identity.
    (!key.is_control() && !key.is_whitespace() && chars.next().is_none())
        .then_some(KeyCode::Char(key))
}

/// Reports a frame the renderer could not draw. The frame is skipped and the app keeps running;
/// the first few failures are logged, then one in every few hundred so a persistent failure
/// cannot flood the log.
pub(super) fn report_frame_failure(stage: &str, error: &dyn std::fmt::Display) {
    use std::sync::atomic::{AtomicU64, Ordering};
    static FAILURES: AtomicU64 = AtomicU64::new(0);
    let count = FAILURES.fetch_add(1, Ordering::Relaxed);
    if count < 5 || count.is_multiple_of(600) {
        #[cfg(target_arch = "wasm32")]
        log::error!("fission-shell-winit: failed to {stage}; skipping frame ({count}): {error}");
        #[cfg(not(target_arch = "wasm32"))]
        eprintln!("fission-shell-winit: failed to {stage}; skipping frame ({count}): {error}");
    }
}

pub(super) fn build_phase_trace_enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var_os("FISSION_BUILD_PHASE_TRACE").is_some())
}

pub(super) fn fission_key_down_event(
    code: KeyCode,
    modifiers: u8,
    produced_text: Option<&str>,
) -> InputEvent {
    // Native backends also attach control text to Tab/Enter/Escape. Preserve
    // their key identity so ordinary focus traversal and activation still run.
    // A literal Space follows the same path; layout-produced text (e.g. "t"
    // from a remapped Space key) must keep its actual text.
    let accepts_produced_text = matches!(code, KeyCode::Char(_) | KeyCode::Space);
    produced_text
        .filter(|text| {
            accepts_produced_text
                && !text.is_empty()
                && !text.chars().all(char::is_control)
                && !(code == KeyCode::Space && *text == " ")
        })
        .map_or_else(
            || {
                InputEvent::Keyboard(FissionKeyEvent::Down {
                    key_code: code.clone(),
                    modifiers,
                })
            },
            |text| {
                InputEvent::Keyboard(FissionKeyEvent::DownWithText {
                    key_code: code.clone(),
                    modifiers,
                    text: text.to_owned(),
                })
            },
        )
}

/// The LiveTest spelling is already the logical character, not a physical key
/// position. Do not invent text for a shortcut or simulate a keyboard layout.
pub(super) fn live_test_keyboard_text<'a>(
    key: &KeyCode,
    logical_name: &'a str,
    modifiers: u8,
) -> Option<&'a str> {
    use fission_core::event::{MOD_ALT, MOD_CTRL, MOD_SUPER};

    (matches!(key, KeyCode::Char(_)) && modifiers & (MOD_ALT | MOD_CTRL | MOD_SUPER) == 0)
        .then_some(logical_name)
}

// Never format a KeyCode for diagnostics: Char contains what the user typed.
fn key_trace_source(key: Option<&KeyCode>) -> &'static str {
    match key {
        Some(KeyCode::Char(_) | KeyCode::Space) => "keyboard:character",
        Some(KeyCode::Enter) => "keyboard:enter",
        Some(_) => "keyboard:other",
        None => "keyboard:unmapped",
    }
}

fn trace_input_route(source: &str, before: Option<WidgetId>, runtime: &Runtime, route: &str) {
    let before = before.map(|id| id.as_u128());
    let after = runtime
        .runtime_state
        .interaction
        .focused
        .map(|id| id.as_u128());
    eprintln!(
        "[text-trace] source={source} focus_before={before:?} focus_after={after:?} route={route}"
    );
}

// Report the dispatch result immediately, even when there is no editable focus
// or no subsequent frame to flush a latency trace.
pub(super) fn dispatch_input_with_trace(
    runtime: &mut Runtime,
    event: InputEvent,
    ir: &CoreIR,
    layout: &fission_layout::LayoutSnapshot,
    trace_source: Option<&str>,
) -> anyhow::Result<fission_core::runtime::InputOutcome> {
    let before = runtime.runtime_state.interaction.focused;
    let outcome = runtime.handle_input_with_outcome(event, ir, layout);
    if let Some(source) = trace_source {
        let route = match &outcome {
            Ok(result) if result.custom_render_object_handled => "custom",
            Ok(result) if result.dispatched_actions => "action",
            Ok(_) => "runtime",
            Err(_) => "error",
        };
        trace_input_route(source, before, runtime, route);
    }
    outcome
}

/// Handle a key press from a native window, LiveTest key down or LiveTest text
/// input. Returns whether the app key handler consumed the event.
pub(super) fn handle_key_down<S: GlobalState>(
    identity: KeyDownIdentity,
    modifiers: u8,
    produced_text: Option<&str>,
    runtime: &mut Runtime,
    pipeline: &Pipeline,
    effect_result_tx: &mpsc::Sender<EffectResult>,
    event_proxy: &EventLoopProxy<TestEvent>,
    async_registry: &AsyncRegistry,
    active_services: &mut HashMap<ServiceKey, ActiveServiceHandle>,
    service_bindings: &mut HashMap<ServiceBindingKey, ServiceBindings>,
    next_service_instance_id: &mut u64,
    window: &Window,
    elwt: &EventLoopWindowTarget,
    last_redraw_at: &mut Instant,
    min_frame: Duration,
    redraw_pending: &mut bool,
    text_trace_enabled: bool,
    pending_text_traces: &mut VecDeque<PendingTextTrace>,
    next_text_trace_seq: &mut u64,
    presented_frames: u64,
    last_blink_toggle: &mut Instant,
    key_handler: Option<&KeyHandler<S>>,
    frame_trace: &mut FrameScheduleState,
    invalidations: &mut InvalidationSet,
) -> bool {
    let ir_and_snap = match (&pipeline.prev_ir, &pipeline.last_snapshot) {
        (Some(ir), Some(snap)) => Some((ir, snap)),
        _ => None,
    };

    let source = key_trace_source(identity.logical.as_ref());
    // App-level key handler intercepts before widget routing, at most once.
    if let (Some(handler), Some(handler_key)) = (key_handler, identity.handler_key()) {
        let handler = handler.clone();
        if let Some(state) = runtime.get_global_state_mut::<S>() {
            if handler(state, handler_key, modifiers) {
                if text_trace_enabled {
                    trace_input_route(
                        source,
                        runtime.runtime_state.interaction.focused,
                        runtime,
                        "app",
                    );
                }
                if process_pending_effects(
                    runtime,
                    effect_result_tx,
                    event_proxy,
                    async_registry,
                    active_services,
                    service_bindings,
                    next_service_instance_id,
                ) {
                    invalidations.mark_build();
                    request_redraw_logged(
                        window,
                        elwt,
                        last_redraw_at,
                        min_frame,
                        redraw_pending,
                        frame_trace,
                        "key_handler:effects",
                    );
                }
                invalidations.mark_build();
                request_redraw_logged(
                    window,
                    elwt,
                    last_redraw_at,
                    min_frame,
                    redraw_pending,
                    frame_trace,
                    "key_handler",
                );
                return true;
            }
        }
    }

    if let (Some(code), Some((ir, layout))) = (identity.logical, ir_and_snap) {
        let target = focused_text_input_id(runtime, pipeline.prev_ir.as_ref());
        let trace_seq = start_text_trace(
            text_trace_enabled && target.is_some(),
            pending_text_traces,
            next_text_trace_seq,
            source,
            target,
            presented_frames,
        );
        let input_event = fission_key_down_event(code, modifiers, produced_text);
        let _ = dispatch_input_with_trace(
            runtime,
            input_event,
            ir,
            layout,
            text_trace_enabled.then_some(source),
        );
        invalidations.mark_build();
        mark_text_trace_handled(pending_text_traces, trace_seq);
        if process_pending_effects(
            runtime,
            effect_result_tx,
            event_proxy,
            async_registry,
            active_services,
            service_bindings,
            next_service_instance_id,
        ) {
            mark_text_trace_effects(pending_text_traces, trace_seq);
            invalidations.mark_build();
            request_redraw_logged(
                window,
                elwt,
                last_redraw_at,
                min_frame,
                redraw_pending,
                frame_trace,
                "keyboard:effects",
            );
        }
        reset_text_input_caret(runtime, pipeline.prev_ir.as_ref(), last_blink_toggle);
        request_redraw_logged(
            window,
            elwt,
            last_redraw_at,
            min_frame,
            redraw_pending,
            frame_trace,
            "keyboard",
        );
    } else if text_trace_enabled {
        let route = if ir_and_snap.is_none() {
            "no-layout"
        } else {
            "unmapped"
        };
        trace_input_route(
            source,
            runtime.runtime_state.interaction.focused,
            runtime,
            route,
        );
    }

    false
}

pub(super) fn handle_key_up(
    code: KeyCode,
    modifiers: u8,
    runtime: &mut Runtime,
    pipeline: &Pipeline,
    effect_result_tx: &mpsc::Sender<EffectResult>,
    event_proxy: &EventLoopProxy<TestEvent>,
    async_registry: &AsyncRegistry,
    active_services: &mut HashMap<ServiceKey, ActiveServiceHandle>,
    service_bindings: &mut HashMap<ServiceBindingKey, ServiceBindings>,
    next_service_instance_id: &mut u64,
    window: &Window,
    elwt: &EventLoopWindowTarget,
    last_redraw_at: &mut Instant,
    min_frame: Duration,
    redraw_pending: &mut bool,
    frame_trace: &mut FrameScheduleState,
    invalidations: &mut InvalidationSet,
) {
    let (Some(ir), Some(layout)) = (&pipeline.prev_ir, &pipeline.last_snapshot) else {
        return;
    };
    let focus_before = runtime.runtime_state.interaction.focused;
    let focus_visible_before = runtime.runtime_state.interaction.focus_visible;
    let outcome = runtime.handle_input_with_outcome(
        InputEvent::Keyboard(FissionKeyEvent::Up {
            key_code: code,
            modifiers,
        }),
        ir,
        layout,
    );
    let focus_changed = focus_before != runtime.runtime_state.interaction.focused;
    let focus_visibility_changed =
        focus_visible_before != runtime.runtime_state.interaction.focus_visible;
    let effects_changed = process_pending_effects(
        runtime,
        effect_result_tx,
        event_proxy,
        async_registry,
        active_services,
        service_bindings,
        next_service_instance_id,
    );
    if key_up_requires_build(
        &outcome,
        focus_changed,
        focus_visibility_changed,
        effects_changed,
    ) {
        invalidations.mark_build();
        request_redraw_logged(
            window,
            elwt,
            last_redraw_at,
            min_frame,
            redraw_pending,
            frame_trace,
            "keyboard:release",
        );
    }
}

pub(super) fn key_up_requires_build(
    outcome: &anyhow::Result<fission_core::runtime::InputOutcome>,
    focus_changed: bool,
    focus_visibility_changed: bool,
    effects_changed: bool,
) -> bool {
    outcome.as_ref().map_or(true, |outcome| {
        outcome.requires_build || outcome.custom_render_object_handled
    }) || focus_changed
        || focus_visibility_changed
        || effects_changed
}

#[cfg(test)]
mod tests {
    use super::*;
    use fission_core::event::{MOD_ALT, MOD_CTRL, MOD_SHIFT, MOD_SUPER};
    use winit::keyboard::{Key, NamedKey};

    #[test]
    fn key_trace_does_not_log_typed_characters() {
        for key in [KeyCode::Char('x'), KeyCode::Char('絵'), KeyCode::Space] {
            assert_eq!(key_trace_source(Some(&key)), "keyboard:character");
        }
        assert_eq!(key_trace_source(Some(&KeyCode::Enter)), "keyboard:enter");
        assert_eq!(key_trace_source(None), "keyboard:unmapped");
    }

    #[test]
    fn macos_option_shortcuts_use_the_keyboard_layout() {
        assert_eq!(
            macos_option_shortcut_key(MOD_ALT, || Key::Character("k".into())),
            Some(KeyCode::Char('k'))
        );
        assert_eq!(
            macos_option_shortcut_key(MOD_ALT | MOD_SHIFT, || Key::Character("ä".into())),
            Some(KeyCode::Char('ä'))
        );
        for modifiers in [0, MOD_SHIFT, MOD_ALT | MOD_CTRL, MOD_ALT | MOD_SUPER] {
            assert_eq!(
                macos_option_shortcut_key(modifiers, || panic!("ordinary chords keep their key")),
                None
            );
        }
        assert_eq!(
            macos_option_shortcut_key(MOD_ALT, || Key::Named(NamedKey::ArrowLeft)),
            None
        );
        assert_eq!(
            macos_option_shortcut_key(MOD_ALT, || Key::Character("e\u{301}".into())),
            None
        );
    }

    #[test]
    fn macos_option_shortcut_identity_does_not_replace_produced_text() {
        let produced = '˚';
        let identity = KeyDownIdentity {
            logical: Some(KeyCode::Char(produced)),
            shortcut: macos_option_shortcut_key(MOD_ALT, || Key::Character("k".into())),
        };
        assert_eq!(identity.handler_key(), Some(&KeyCode::Char('k')));
        assert!(matches!(
            fission_key_down_event(identity.logical.unwrap(), MOD_ALT, Some("˚")),
            InputEvent::Keyboard(FissionKeyEvent::DownWithText {
                key_code: KeyCode::Char('˚'),
                modifiers: MOD_ALT,
                text,
            }) if text == "˚"
        ));
        let ordinary = KeyDownIdentity::from(KeyCode::Char(produced));
        assert_eq!(ordinary.handler_key(), Some(&KeyCode::Char(produced)));
    }

    #[test]
    fn macos_option_dead_key_can_be_recorded_without_dispatching_a_widget_key() {
        let identity = KeyDownIdentity {
            logical: None,
            shortcut: macos_option_shortcut_key(MOD_ALT, || Key::Character("e".into())),
        };
        assert_eq!(identity.handler_key(), Some(&KeyCode::Char('e')));
        assert_eq!(identity.logical, None);
    }
}
