use crate::authoring::{IrBuilder, LowerWidget, LoweringContext};
use crate::env::{Env, ImeHandler, RuntimeState};
use crate::event::{
    ImeEvent, InputEvent, KeyCode, KeyEvent, PointerButton, PointerEvent, PointerId, PointerKind,
};
use crate::internal::{CustomEventResult, CustomRenderObject, InternalRenderNode};
use crate::ui::custom_render::{CustomHitResult, CustomPointerEvent, CustomPointerEventResult};
use crate::Runtime;
use fission_ir::{LayoutOp, Op, Role, Semantics, WidgetId};
use fission_layout::{LayoutEngine, LayoutPoint, LayoutRect, LayoutSize, LayoutSnapshot};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

#[derive(Debug)]
struct TextSurfaceLowerer {
    id: WidgetId,
}

impl LowerWidget for TextSurfaceLowerer {
    fn lower_dyn(&self, cx: &mut LoweringContext) -> WidgetId {
        IrBuilder::new(
            cx.next_node_id(),
            Op::Layout(LayoutOp::Box {
                width: Some(320.0),
                height: Some(180.0),
                min_width: None,
                max_width: None,
                min_height: None,
                max_height: None,
                padding: [0.0; 4],
                flex_grow: 0.0,
                flex_shrink: 1.0,
                aspect_ratio: None,
            }),
        )
        .build(cx)
    }

    fn widget_id(&self) -> Option<WidgetId> {
        Some(self.id)
    }
}

#[derive(Debug)]
struct TextSurfaceRenderObject;

impl CustomRenderObject for TextSurfaceRenderObject {
    fn accepts_text_input(&self) -> bool {
        true
    }
}

fn lower_text_surface(id: WidgetId) -> fission_ir::CoreIR {
    let widget = crate::internal::custom_render_widget(InternalRenderNode {
        debug_tag: "TextSurface".into(),
        lowerer: Some(Arc::new(TextSurfaceLowerer { id })),
        render_object: Some(Arc::new(TextSurfaceRenderObject)),
    });
    let env = Env::default();
    let runtime_state = RuntimeState::default();
    let mut cx = LoweringContext::new(&env, &runtime_state, None, None);
    let root = widget.lower(&mut cx);
    cx.ir.root = Some(root);
    cx.ir
}

#[test]
fn custom_text_input_keeps_focus_across_rebuilds() {
    let id = WidgetId::explicit("custom-text-surface");
    let first = lower_text_surface(id);
    let second = lower_text_surface(id);

    assert_eq!(first.root, Some(id));
    assert_eq!(second.root, Some(id));
    assert_eq!(second.custom_render_objects.len(), 1);
    assert!(second.custom_render_objects.contains_key(&id));

    let mut runtime = Runtime::default();
    runtime.runtime_state.interaction.set_focused(Some(id));

    assert!(!runtime.reconcile_focus(&second).unwrap());
    assert_eq!(runtime.runtime_state.interaction.focused, Some(id));
}

#[derive(Debug)]
struct AutofocusTextSurfaceLowerer {
    id: WidgetId,
    semantics_id: WidgetId,
    autofocus: bool,
}

impl LowerWidget for AutofocusTextSurfaceLowerer {
    fn lower_dyn(&self, cx: &mut LoweringContext) -> WidgetId {
        let content = IrBuilder::new(
            cx.next_node_id(),
            Op::Layout(LayoutOp::Box {
                width: Some(320.0),
                height: Some(180.0),
                min_width: None,
                max_width: None,
                min_height: None,
                max_height: None,
                padding: [0.0; 4],
                flex_grow: 0.0,
                flex_shrink: 1.0,
                aspect_ratio: None,
            }),
        )
        .build(cx);
        let mut builder = IrBuilder::new(
            self.semantics_id,
            Op::Semantics(fission_ir::Semantics {
                role: fission_ir::Role::TextInput,
                label: Some("Terminal".into()),
                focusable: true,
                autofocus: self.autofocus,
                ..Default::default()
            }),
        );
        builder.add_child(content);
        builder.build(cx)
    }

    fn widget_id(&self) -> Option<WidgetId> {
        Some(self.id)
    }
}

#[derive(Debug)]
struct RecordingTextSurface {
    received_events: Arc<AtomicUsize>,
}

impl CustomRenderObject for RecordingTextSurface {
    fn accepts_text_input(&self) -> bool {
        true
    }

    fn handle_event(
        &self,
        _node_id: WidgetId,
        event: &InputEvent,
        _node_rect: LayoutRect,
    ) -> CustomEventResult {
        if matches!(
            event,
            InputEvent::Ime(ImeEvent::Commit { .. })
                | InputEvent::Pointer(PointerEvent::Down {
                    button: PointerButton::Primary,
                    ..
                })
        ) {
            self.received_events.fetch_add(1, Ordering::Relaxed);
            CustomEventResult::consumed()
        } else {
            CustomEventResult::ignored()
        }
    }
}

#[derive(Default)]
struct RecordingImeHandler {
    allowed: AtomicBool,
    editing_value: Mutex<Option<crate::TextEditingValue>>,
}

impl ImeHandler for RecordingImeHandler {
    fn set_ime_allowed(&self, allowed: bool) {
        self.allowed.store(allowed, Ordering::Relaxed);
    }

    fn set_ime_cursor_area(&self, _rect: LayoutRect) {}

    fn set_editing_value(&self, value: &crate::TextEditingValue) {
        *self.editing_value.lock().unwrap() = Some(value.clone());
    }
}

#[test]
fn autofocus_text_input_routes_ime_to_its_custom_render_ancestor() {
    let id = WidgetId::explicit("custom-autofocus-surface");
    let semantics_id = WidgetId::explicit("custom-autofocus-surface.semantics");
    let received_events = Arc::new(AtomicUsize::new(0));
    let widget = crate::internal::custom_render_widget(InternalRenderNode {
        debug_tag: "AutofocusTextSurface".into(),
        lowerer: Some(Arc::new(AutofocusTextSurfaceLowerer {
            id,
            semantics_id,
            autofocus: true,
        })),
        render_object: Some(Arc::new(RecordingTextSurface {
            received_events: received_events.clone(),
        })),
    });
    let env = Env::default();
    let runtime_state = RuntimeState::default();
    let mut cx = LoweringContext::new(&env, &runtime_state, None, None);
    let root = widget.lower(&mut cx);
    cx.ir.root = Some(root);
    let layout = LayoutSnapshot::new(LayoutSize::new(320.0, 180.0));
    let ime = Arc::new(RecordingImeHandler::default());
    let mut runtime = Runtime::default().with_ime_handler(ime.clone());

    runtime
        .handle_input(
            InputEvent::Ime(ImeEvent::Commit { text: "x".into() }),
            &cx.ir,
            &layout,
        )
        .unwrap();

    assert_eq!(
        runtime.runtime_state.interaction.focused,
        Some(semantics_id)
    );
    assert!(ime.allowed.load(Ordering::Relaxed));
    assert_eq!(received_events.load(Ordering::Relaxed), 1);
}

#[test]
fn pointer_focus_targets_semantics_inside_custom_render_object() {
    let id = WidgetId::explicit("custom-pointer-surface");
    let semantics_id = WidgetId::explicit("custom-pointer-surface.semantics");
    let received_events = Arc::new(AtomicUsize::new(0));
    let widget = crate::internal::custom_render_widget(InternalRenderNode {
        debug_tag: "PointerTextSurface".into(),
        lowerer: Some(Arc::new(AutofocusTextSurfaceLowerer {
            id,
            semantics_id,
            autofocus: false,
        })),
        render_object: Some(Arc::new(RecordingTextSurface {
            received_events: received_events.clone(),
        })),
    });
    let env = Env::default();
    let runtime_state = RuntimeState::default();
    let mut cx = LoweringContext::new(&env, &runtime_state, None, None);
    let root = widget.lower(&mut cx);
    cx.ir.root = Some(root);

    let layout_nodes = crate::lowering::build_layout_tree(&cx.ir, &env);
    let mut layout_engine = LayoutEngine::new();
    layout_engine.rebuild(&layout_nodes).unwrap();
    let layout = layout_engine
        .compute_layout(&layout_nodes, root, LayoutSize::new(320.0, 180.0), &|_| 0.0)
        .unwrap();
    let bounds = layout.get_node_rect(semantics_id).unwrap();
    let point = LayoutPoint::new(
        bounds.origin.x + bounds.size.width / 2.0,
        bounds.origin.y + bounds.size.height / 2.0,
    );
    let mut runtime = Runtime::default();

    runtime
        .handle_input(
            InputEvent::Pointer(PointerEvent::Down {
                pointer_id: PointerId::MOUSE,
                kind: PointerKind::Mouse,
                point,
                button: PointerButton::Primary,
                modifiers: 0,
            }),
            &cx.ir,
            &layout,
        )
        .unwrap();

    assert_eq!(
        runtime.runtime_state.interaction.focused,
        Some(semantics_id)
    );
    runtime
        .handle_input(
            InputEvent::Ime(ImeEvent::Commit { text: "x".into() }),
            &cx.ir,
            &layout,
        )
        .unwrap();
    assert_eq!(received_events.load(Ordering::Relaxed), 2);
}

#[derive(Debug)]
struct ExternalFocusSurface {
    target: WidgetId,
}

impl CustomRenderObject for ExternalFocusSurface {
    fn handle_pointer_event(
        &self,
        _node_id: WidgetId,
        event: &CustomPointerEvent,
        _node_rect: LayoutRect,
    ) -> CustomPointerEventResult {
        if matches!(
            event.event,
            PointerEvent::Down {
                button: PointerButton::Primary,
                ..
            }
        ) {
            CustomEventResult::consumed()
                .capture_pointer()
                .focus_target(self.target)
        } else {
            CustomPointerEventResult::consumed()
        }
    }
}

#[test]
fn custom_pointer_can_focus_an_editable_control_outside_its_subtree() {
    let surface_id = WidgetId::explicit("external-focus-surface");
    let input_id = WidgetId::explicit("external-focus-input");
    let widget = crate::internal::custom_render_widget(InternalRenderNode {
        debug_tag: "ExternalFocusSurface".into(),
        lowerer: Some(Arc::new(TextSurfaceLowerer { id: surface_id })),
        render_object: Some(Arc::new(ExternalFocusSurface { target: input_id })),
    });
    let env = Env::default();
    let runtime_state = RuntimeState::default();
    let mut cx = LoweringContext::new(&env, &runtime_state, None, None);
    let root = widget.lower(&mut cx);
    cx.ir.root = Some(root);
    cx.ir.add_node(
        input_id,
        Op::Semantics(Semantics {
            role: Role::TextInput,
            identifier: Some("external-focus-input".into()),
            label: Some("Document text".into()),
            value: Some("draft".into()),
            text_selection: Some((5, 5)),
            focusable: true,
            sequential_focusable: true,
            ..Default::default()
        }),
        Vec::new(),
    );

    let layout_nodes = crate::lowering::build_layout_tree(&cx.ir, &env);
    let mut layout_engine = LayoutEngine::new();
    layout_engine.rebuild(&layout_nodes).unwrap();
    let layout = layout_engine
        .compute_layout(&layout_nodes, root, LayoutSize::new(320.0, 180.0), &|_| 0.0)
        .unwrap();
    let bounds = layout.get_node_rect(surface_id).unwrap();
    let point = LayoutPoint::new(
        bounds.origin.x + bounds.size.width / 2.0,
        bounds.origin.y + bounds.size.height / 2.0,
    );
    let ime = Arc::new(RecordingImeHandler::default());
    let mut runtime = Runtime::default().with_ime_handler(ime.clone());
    runtime
        .handle_input(
            InputEvent::Pointer(PointerEvent::Down {
                pointer_id: PointerId::MOUSE,
                kind: PointerKind::Mouse,
                point,
                button: PointerButton::Primary,
                modifiers: 0,
            }),
            &cx.ir,
            &layout,
        )
        .unwrap();

    assert_eq!(runtime.runtime_state.interaction.focused, Some(input_id));
    assert!(ime.allowed.load(Ordering::Relaxed));
    let value = ime.editing_value.lock().unwrap().clone().unwrap();
    assert_eq!(value.text, "draft");
    assert_eq!(value.selection.extent.utf8_offset(), 5);
}

#[derive(Debug, Clone)]
struct RecordedPointerEvent {
    event: PointerEvent,
    local_point: LayoutPoint,
    node_rect: LayoutRect,
    hit: bool,
    byte_offset: Option<usize>,
    captured: bool,
}

#[derive(Debug)]
struct CapturingSurface {
    events: Arc<Mutex<Vec<RecordedPointerEvent>>>,
}

impl CustomRenderObject for CapturingSurface {
    fn hit_test(&self, local_point: LayoutPoint, node_rect: LayoutRect) -> CustomHitResult {
        if local_point.x >= 0.0
            && local_point.y >= 0.0
            && local_point.x < node_rect.width()
            && local_point.y < node_rect.height()
        {
            CustomHitResult::inside(Some(local_point.x as usize))
        } else {
            CustomHitResult::miss()
        }
    }

    fn handle_pointer_event(
        &self,
        _node_id: WidgetId,
        event: &CustomPointerEvent,
        node_rect: LayoutRect,
    ) -> CustomPointerEventResult {
        self.events.lock().unwrap().push(RecordedPointerEvent {
            event: event.event.clone(),
            local_point: event.local_point,
            node_rect,
            hit: event.hit_result.hit,
            byte_offset: event.hit_result.byte_offset,
            captured: event.captured,
        });
        if matches!(event.event, PointerEvent::Down { .. }) {
            CustomEventResult::consumed().capture_pointer()
        } else {
            CustomPointerEventResult::consumed()
        }
    }
}

#[derive(Debug)]
struct DefaultHitCaptureSurface {
    events: Arc<Mutex<Vec<RecordedPointerEvent>>>,
}

impl CustomRenderObject for DefaultHitCaptureSurface {
    fn handle_pointer_event(
        &self,
        _node_id: WidgetId,
        event: &CustomPointerEvent,
        node_rect: LayoutRect,
    ) -> CustomPointerEventResult {
        self.events.lock().unwrap().push(RecordedPointerEvent {
            event: event.event.clone(),
            local_point: event.local_point,
            node_rect,
            hit: event.hit_result.hit,
            byte_offset: event.hit_result.byte_offset,
            captured: event.captured,
        });
        if matches!(event.event, PointerEvent::Down { .. }) {
            CustomEventResult::consumed().capture_pointer()
        } else {
            CustomPointerEventResult::consumed()
        }
    }
}

#[test]
fn captured_pointer_default_hit_test_reports_miss_outside_bounds() {
    let id = WidgetId::explicit("default-hit-capture-surface");
    let events = Arc::new(Mutex::new(Vec::new()));
    let widget = crate::internal::custom_render_widget(InternalRenderNode {
        debug_tag: "DefaultHitCaptureSurface".into(),
        lowerer: Some(Arc::new(TextSurfaceLowerer { id })),
        render_object: Some(Arc::new(DefaultHitCaptureSurface {
            events: events.clone(),
        })),
    });
    let env = Env::default();
    let runtime_state = RuntimeState::default();
    let mut cx = LoweringContext::new(&env, &runtime_state, None, None);
    let root = widget.lower(&mut cx);
    cx.ir.root = Some(root);
    let layout_nodes = crate::lowering::build_layout_tree(&cx.ir, &env);
    let mut layout_engine = LayoutEngine::new();
    layout_engine.rebuild(&layout_nodes).unwrap();
    let layout = layout_engine
        .compute_layout(&layout_nodes, root, LayoutSize::new(320.0, 180.0), &|_| 0.0)
        .unwrap();
    let bounds = layout.get_node_rect(id).unwrap();
    let inside = LayoutPoint::new(
        bounds.x() + bounds.width() / 2.0,
        bounds.y() + bounds.height() / 2.0,
    );
    let outside = LayoutPoint::new(bounds.right() + 10.0, inside.y);
    let pointer_id = PointerId::contact(9);
    let mut runtime = Runtime::default();

    let down = InputEvent::Pointer(PointerEvent::Down {
        pointer_id,
        kind: PointerKind::Touch,
        point: inside,
        button: PointerButton::Primary,
        modifiers: 0,
    });
    let moved = InputEvent::Pointer(PointerEvent::Move {
        pointer_id,
        kind: PointerKind::Touch,
        point: outside,
        modifiers: 0,
    });
    let up = InputEvent::Pointer(PointerEvent::Up {
        pointer_id,
        kind: PointerKind::Touch,
        point: outside,
        button: PointerButton::Primary,
        modifiers: 0,
    });

    runtime
        .handle_input_with_outcome(down, &cx.ir, &layout)
        .unwrap();
    runtime.runtime_state.gesture.scrollbar_drag = Some(crate::scrollbar::ScrollbarDragState {
        pointer_id: PointerId::MOUSE,
        node_id: id,
        pointer_to_thumb_start: 0.0,
    });
    runtime.runtime_state.gesture.pressed_button = Some(PointerButton::Primary);
    assert!(
        runtime
            .handle_input_with_outcome(moved, &cx.ir, &layout)
            .unwrap()
            .custom_render_object_handled
    );
    assert!(
        runtime
            .handle_input_with_outcome(up, &cx.ir, &layout)
            .unwrap()
            .custom_render_object_handled
    );

    let unrelated_up = InputEvent::Pointer(PointerEvent::Up {
        pointer_id,
        kind: PointerKind::Touch,
        point: outside,
        button: PointerButton::Primary,
        modifiers: 0,
    });
    assert!(
        !runtime
            .handle_input_with_outcome(unrelated_up, &cx.ir, &layout)
            .unwrap()
            .custom_render_object_handled
    );
    assert!(runtime.runtime_state.gesture.scrollbar_drag.is_some());

    let events = events.lock().unwrap();
    assert_eq!(events.len(), 3);
    assert!(events[0].hit);
    assert!(!events[0].captured);
    assert!(!events[1].hit);
    assert!(events[1].captured);
    assert!(!events[2].hit);
    assert!(events[2].captured);
}

#[test]
fn custom_pointer_capture_maps_nested_transforms_and_releases_on_up_or_cancel() {
    let id = WidgetId::explicit("custom-capture-surface");
    let events = Arc::new(Mutex::new(Vec::new()));
    let surface = crate::internal::custom_render_widget(InternalRenderNode {
        debug_tag: "CaptureSurface".into(),
        lowerer: Some(Arc::new(TextSurfaceLowerer { id })),
        render_object: Some(Arc::new(CapturingSurface {
            events: events.clone(),
        })),
    });
    let inner: crate::Widget = crate::ui::widgets::Transform::new(
        surface,
        [
            1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 10.0, 5.0, 0.0, 1.0,
        ],
    )
    .into();
    let widget: crate::Widget = crate::ui::widgets::Transform::new(
        inner,
        [
            2.0, 0.0, 0.0, 0.0, 0.0, 2.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 50.0, 30.0, 0.0, 1.0,
        ],
    )
    .into();
    let env = Env::default();
    let runtime_state = RuntimeState::default();
    let mut cx = LoweringContext::new(&env, &runtime_state, None, None);
    let root = widget.lower(&mut cx);
    cx.ir.root = Some(root);
    let layout_nodes = crate::lowering::build_layout_tree(&cx.ir, &env);
    let mut layout_engine = LayoutEngine::new();
    layout_engine.rebuild(&layout_nodes).unwrap();
    let layout = layout_engine
        .compute_layout(&layout_nodes, root, LayoutSize::new(320.0, 180.0), &|_| 0.0)
        .unwrap();
    let bounds = layout.get_node_rect(id).unwrap();
    let root_bounds = layout.get_node_rect(root).unwrap();
    let inner_id = cx.ir.nodes.get(&root).unwrap().children[0];
    let inner_bounds = layout.get_node_rect(inner_id).unwrap();
    let after_inner = LayoutPoint::new(
        inner_bounds.x() + 10.0 + (bounds.x() - inner_bounds.x() + 12.0),
        inner_bounds.y() + 5.0 + (bounds.y() - inner_bounds.y() + 20.0),
    );
    let inside = LayoutPoint::new(
        root_bounds.x() + 50.0 + 2.0 * (after_inner.x - root_bounds.x()),
        root_bounds.y() + 30.0 + 2.0 * (after_inner.y - root_bounds.y()),
    );
    let outside_local = LayoutPoint::new(bounds.width() + 90.0, 20.0);
    let outside_after_inner = LayoutPoint::new(
        inner_bounds.x() + 10.0 + (bounds.x() - inner_bounds.x()) + outside_local.x,
        inner_bounds.y() + 5.0 + (bounds.y() - inner_bounds.y()) + outside_local.y,
    );
    let outside = LayoutPoint::new(
        root_bounds.x() + 50.0 + 2.0 * (outside_after_inner.x - root_bounds.x()),
        root_bounds.y() + 30.0 + 2.0 * (outside_after_inner.y - root_bounds.y()),
    );
    let primary = PointerId::contact(1);
    let secondary = PointerId::contact(2);
    let mut runtime = Runtime::default();

    let down = |pointer_id, point| {
        InputEvent::Pointer(PointerEvent::Down {
            pointer_id,
            kind: PointerKind::Mouse,
            point,
            button: PointerButton::Primary,
            modifiers: 0,
        })
    };
    let moved = |pointer_id, point| {
        InputEvent::Pointer(PointerEvent::Move {
            pointer_id,
            kind: PointerKind::Mouse,
            point,
            modifiers: 0,
        })
    };
    let up = |pointer_id, point, button| {
        InputEvent::Pointer(PointerEvent::Up {
            pointer_id,
            kind: PointerKind::Mouse,
            point,
            button,
            modifiers: 0,
        })
    };
    let cancel = |pointer_id, point| {
        InputEvent::Pointer(PointerEvent::Cancel {
            pointer_id,
            kind: PointerKind::Mouse,
            point,
            modifiers: 0,
        })
    };

    assert!(
        runtime
            .handle_input_with_outcome(down(primary, inside), &cx.ir, &layout)
            .unwrap()
            .custom_render_object_handled
    );
    assert!(
        runtime
            .handle_input_with_outcome(
                up(primary, outside, PointerButton::Secondary),
                &cx.ir,
                &layout
            )
            .unwrap()
            .custom_render_object_handled
    );
    runtime
        .handle_input_with_outcome(moved(secondary, outside), &cx.ir, &layout)
        .unwrap();
    assert!(
        runtime
            .handle_input_with_outcome(moved(primary, outside), &cx.ir, &layout)
            .unwrap()
            .custom_render_object_handled
    );
    assert!(
        runtime
            .handle_input_with_outcome(
                up(primary, outside, PointerButton::Primary),
                &cx.ir,
                &layout
            )
            .unwrap()
            .custom_render_object_handled
    );
    runtime
        .handle_input_with_outcome(moved(primary, outside), &cx.ir, &layout)
        .unwrap();
    assert!(
        runtime
            .handle_input_with_outcome(down(primary, inside), &cx.ir, &layout)
            .unwrap()
            .custom_render_object_handled
    );
    assert!(
        runtime
            .handle_input_with_outcome(cancel(primary, outside), &cx.ir, &layout)
            .unwrap()
            .custom_render_object_handled
    );
    runtime
        .handle_input_with_outcome(moved(primary, outside), &cx.ir, &layout)
        .unwrap();

    let events = events.lock().unwrap();
    assert_eq!(events.len(), 6);
    assert!(matches!(events[0].event, PointerEvent::Down { .. }));
    assert!(events[0].hit);
    assert_eq!(events[0].byte_offset, Some(12));
    assert_eq!(events[0].local_point.x, 12.0);
    assert_eq!(
        events[0].node_rect.x(),
        root_bounds.x() + 50.0 + 2.0 * (bounds.x() + 10.0 - root_bounds.x())
    );
    assert_eq!(events[0].node_rect.width(), bounds.width() * 2.0);
    assert!(matches!(
        events[1].event,
        PointerEvent::Up {
            button: PointerButton::Secondary,
            ..
        }
    ));
    assert!(events[1].captured);
    assert!(matches!(events[2].event, PointerEvent::Move { .. }));
    assert!(!events[2].hit);
    assert!(events[2].captured);
    assert_eq!(events[2].local_point.x, bounds.width() + 90.0);
    assert!(matches!(
        events[3].event,
        PointerEvent::Up {
            button: PointerButton::Primary,
            ..
        }
    ));
    assert!(events[3].captured);
    assert!(matches!(events[4].event, PointerEvent::Down { .. }));
    assert!(matches!(events[5].event, PointerEvent::Cancel { .. }));
    assert!(events[5].captured);
}

#[derive(Debug)]
struct EditingValueSurface(crate::TextEditingValue);

impl CustomRenderObject for EditingValueSurface {
    fn accepts_text_input(&self) -> bool {
        true
    }

    fn editing_value(&self) -> Option<crate::TextEditingValue> {
        Some(self.0.clone())
    }
}

#[test]
fn custom_focused_text_surface_synchronizes_its_editing_value_to_the_ime() {
    let id = WidgetId::explicit("custom-editing-value-surface");
    let text = "a😀b";
    let value = crate::TextEditingValue::new(
        text,
        crate::TextSelection::new(text, 6, 1, crate::TextAffinity::Downstream).unwrap(),
        Some(crate::TextRange::new(text, 1, 5).unwrap()),
    )
    .unwrap();
    let widget = crate::internal::custom_render_widget(InternalRenderNode {
        debug_tag: "EditingValueSurface".into(),
        lowerer: Some(Arc::new(TextSurfaceLowerer { id })),
        render_object: Some(Arc::new(EditingValueSurface(value.clone()))),
    });
    let env = Env::default();
    let runtime_state = RuntimeState::default();
    let mut cx = LoweringContext::new(&env, &runtime_state, None, None);
    let root = widget.lower(&mut cx);
    cx.ir.root = Some(root);
    let layout_nodes = crate::lowering::build_layout_tree(&cx.ir, &env);
    let mut layout_engine = LayoutEngine::new();
    layout_engine.rebuild(&layout_nodes).unwrap();
    let layout = layout_engine
        .compute_layout(&layout_nodes, root, LayoutSize::new(320.0, 180.0), &|_| 0.0)
        .unwrap();
    let ime = Arc::new(RecordingImeHandler::default());
    let mut runtime = Runtime::default().with_ime_handler(ime.clone());
    runtime
        .set_focused_widget(&cx.ir, Some(id), crate::TextEditSource::Programmatic)
        .unwrap();

    runtime
        .handle_input(
            InputEvent::Keyboard(KeyEvent::Down {
                key_code: KeyCode::Char('q'),
                modifiers: 0,
            }),
            &cx.ir,
            &layout,
        )
        .unwrap();

    assert!(ime.allowed.load(Ordering::Relaxed));
    assert_eq!(ime.editing_value.lock().unwrap().as_ref(), Some(&value));
}

#[derive(Debug)]
struct EditingPipelineSurface {
    value: Mutex<crate::TextEditingValue>,
    received: Mutex<Vec<crate::TextEditResult>>,
}

impl CustomRenderObject for EditingPipelineSurface {
    fn receives_text_edit_results(&self) -> bool {
        true
    }

    fn editing_value(&self) -> Option<crate::TextEditingValue> {
        Some(self.value.lock().unwrap().clone())
    }

    fn on_text_edit_result(
        &self,
        _node_id: WidgetId,
        result: &crate::TextEditResult,
    ) -> CustomEventResult {
        *self.value.lock().unwrap() = result.new_value.clone();
        self.received.lock().unwrap().push(result.clone());
        CustomEventResult::consumed()
    }
}

#[test]
fn custom_text_surface_receives_ordered_selection_and_composition_results() {
    let id = WidgetId::explicit("custom-editing-pipeline-surface");
    let render_object = Arc::new(EditingPipelineSurface {
        value: Mutex::new(crate::TextEditingValue::from_text("ab")),
        received: Mutex::new(Vec::new()),
    });
    let widget = crate::internal::custom_render_widget(InternalRenderNode {
        debug_tag: "EditingPipelineSurface".into(),
        lowerer: Some(Arc::new(TextSurfaceLowerer { id })),
        render_object: Some(render_object.clone()),
    });
    let env = Env::default();
    let runtime_state = RuntimeState::default();
    let mut cx = LoweringContext::new(&env, &runtime_state, None, None);
    let root = widget.lower(&mut cx);
    cx.ir.root = Some(root);
    let layout = LayoutSnapshot::new(LayoutSize::new(320.0, 180.0));
    let mut runtime = Runtime::default();
    runtime
        .set_focused_widget(&cx.ir, Some(id), crate::TextEditSource::Programmatic)
        .unwrap();

    let first_composition = "a😀";
    let second_composition = "a😀🧪";
    let events = [
        InputEvent::TextEdit(crate::TextEditCommand::SetSelection {
            selection: crate::TextSelection::new("ab", 2, 1, crate::TextAffinity::Downstream)
                .unwrap(),
            source: crate::TextEditSource::Programmatic,
        }),
        InputEvent::Ime(ImeEvent::Preedit {
            text: "😀".into(),
            cursor: Some((4, 4)),
        }),
        InputEvent::Ime(ImeEvent::Preedit {
            text: "😀".into(),
            cursor: Some((4, 4)),
        }),
        InputEvent::Ime(ImeEvent::Commit {
            text: "😀".into()
        }),
        InputEvent::Ime(ImeEvent::Preedit {
            text: "🧪".into(),
            cursor: Some((4, 4)),
        }),
        InputEvent::Ime(ImeEvent::Cancel),
        InputEvent::Keyboard(KeyEvent::DownWithText {
            key_code: KeyCode::Char('x'),
            modifiers: 0,
            text: "x".into(),
        }),
    ];
    for event in events {
        runtime.handle_input(event, &cx.ir, &layout).unwrap();
    }

    let received = render_object.received.lock().unwrap();
    assert_eq!(
        received
            .iter()
            .map(|result| result.phase)
            .collect::<Vec<_>>(),
        [
            crate::TextEditPhase::Selection,
            crate::TextEditPhase::CompositionStarted,
            crate::TextEditPhase::CompositionUpdated,
            crate::TextEditPhase::CompositionCommitted,
            crate::TextEditPhase::CompositionStarted,
            crate::TextEditPhase::CompositionCancelled,
            crate::TextEditPhase::Committed,
        ]
    );
    assert_eq!(received[0].new_value.selection.base.utf8_offset(), 2);
    assert_eq!(received[0].new_value.selection.extent.utf8_offset(), 1);
    assert_eq!(received[2].old_value, received[2].new_value);
    assert_eq!(received[3].new_value.text, first_composition);
    assert_eq!(received[3].new_value.composing, None);
    assert_eq!(received[4].new_value.text, second_composition);
    assert!(received[4].new_value.composing.is_some());
    assert_eq!(received[5].new_value.text, first_composition);
    assert_eq!(received[5].new_value.composing, None);
    assert_eq!(received[6].new_value.text, "a😀x");
    assert_eq!(received[6].source, crate::TextEditSource::Keyboard);
}
