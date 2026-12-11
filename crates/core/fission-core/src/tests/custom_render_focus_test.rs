use crate::authoring::{IrBuilder, LowerWidget, LoweringContext};
use crate::env::{Env, ImeHandler, RuntimeState};
use crate::event::{
    ImeEvent, InputEvent, KeyCode, KeyEvent, PointerButton, PointerEvent, PointerId, PointerKind,
};
use crate::internal::{CustomEventResult, CustomRenderObject, InternalRenderNode};
use crate::ui::custom_render::{CustomHitResult, CustomPointerEvent, CustomPointerEventResult};
use crate::Runtime;
use fission_ir::{CoreIR, LayoutOp, Op, Role, Semantics, WidgetId};
use fission_layout::{
    LayoutEngine, LayoutNodeGeometry, LayoutPoint, LayoutRect, LayoutSize, LayoutSnapshot,
};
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

#[derive(Debug, Default)]
struct FocusableRenderRecorder {
    keys: AtomicUsize,
    clicks: AtomicUsize,
}

impl CustomRenderObject for FocusableRenderRecorder {
    fn handle_event(
        &self,
        _node_id: WidgetId,
        event: &InputEvent,
        _node_rect: LayoutRect,
    ) -> CustomEventResult {
        match event {
            InputEvent::Keyboard(
                KeyEvent::Down {
                    key_code: KeyCode::Char('k'),
                    ..
                }
                | KeyEvent::DownWithText {
                    key_code: KeyCode::Char('k'),
                    ..
                },
            ) => {
                self.keys.fetch_add(1, Ordering::Relaxed);
                CustomEventResult::consumed()
            }
            InputEvent::Pointer(PointerEvent::Down { .. }) => {
                self.clicks.fetch_add(1, Ordering::Relaxed);
                CustomEventResult::consumed()
            }
            _ => CustomEventResult::ignored(),
        }
    }
}

fn labeled_render_surface(
    id: WidgetId,
    label: &str,
    recorder: Arc<FocusableRenderRecorder>,
) -> crate::Widget {
    crate::authoring::CustomRender::new("Keyboard fixture", Arc::new(TextSurfaceLowerer { id }))
        .with_render_object(recorder)
        .with_semantics(Semantics {
            identifier: Some("custom-keyboard-surface".into()),
            label: Some(label.into()),
            focusable: true,
            ..Default::default()
        })
        .into()
}

fn keyboard_fixture_layout(ir: &CoreIR) -> LayoutSnapshot {
    let nodes = crate::lowering::build_layout_tree(ir, &Env::default());
    let mut engine = LayoutEngine::new();
    engine.rebuild(&nodes).unwrap();
    engine
        .compute_layout(
            &nodes,
            ir.root.unwrap(),
            LayoutSize::new(640.0, 480.0),
            &|_| 0.0,
        )
        .unwrap()
}

#[test]
fn authored_custom_semantics_routes_both_press_variants_and_keeps_separate_tab_stops() {
    use crate::ui::widgets::{Column, SemanticsRegion};

    let owner = WidgetId::explicit("custom-keyboard-owner");
    let other_owner = WidgetId::explicit("other-custom-keyboard-owner");
    let outside = WidgetId::explicit("outside-semantic-focus");
    let recorder = Arc::new(FocusableRenderRecorder::default());
    let other_recorder = Arc::new(FocusableRenderRecorder::default());
    let plain = |id, observer| -> crate::Widget {
        crate::authoring::CustomRender::new(
            "Unadorned fixture",
            Arc::new(TextSurfaceLowerer { id }),
        )
        .with_render_object(observer)
        .into()
    };

    let undecorated = crate::authoring::lower_widget_to_ir(&plain(owner, recorder.clone()));
    let content = undecorated.nodes[&owner].children[0];
    let standalone = crate::authoring::lower_widget_to_ir(&labeled_render_surface(
        owner,
        "Control",
        recorder.clone(),
    ));
    let semantic = standalone.nodes[&owner].children[0];
    assert_eq!(
        keyboard_fixture_layout(&standalone).get_node_rect(owner),
        keyboard_fixture_layout(&undecorated).get_node_rect(owner)
    );

    let widget: crate::Widget = Column::default()
        .children(vec![
            labeled_render_surface(owner, "Renamed control", recorder.clone()),
            SemanticsRegion::new(plain(other_owner, other_recorder.clone()))
                .id(outside)
                .focusable(true)
                .into(),
        ])
        .into();
    let ir = crate::authoring::lower_widget_to_ir(&widget);
    let layout = keyboard_fixture_layout(&ir);

    assert_eq!(ir.nodes[&owner].children, [semantic]);
    assert_eq!(ir.nodes[&semantic].parent, Some(owner));
    assert_eq!(ir.nodes[&semantic].children, [content]);
    assert_eq!(ir.nodes[&content].hash, undecorated.nodes[&content].hash);
    assert!(matches!(&ir.nodes[&semantic].op,
        Op::Semantics(s) if s.label.as_deref() == Some("Renamed control") && s.focusable));
    assert!(ir.custom_render_objects.contains_key(&owner));
    assert!(!ir.custom_render_objects.contains_key(&semantic));

    let mut runtime = Runtime::default();
    let tab = InputEvent::Keyboard(KeyEvent::Down {
        key_code: KeyCode::Tab,
        modifiers: 0,
    });
    let pressed = InputEvent::Keyboard(KeyEvent::Down {
        key_code: KeyCode::Char('k'),
        modifiers: 0,
    });
    let with_text = InputEvent::Keyboard(KeyEvent::DownWithText {
        key_code: KeyCode::Char('k'),
        modifiers: 0,
        text: "k".into(),
    });

    runtime.handle_input(tab.clone(), &ir, &layout).unwrap();
    assert_eq!(runtime.runtime_state.interaction.focused, Some(semantic));
    for event in [pressed, with_text.clone()] {
        assert!(
            runtime
                .handle_input_with_outcome(event, &ir, &layout)
                .unwrap()
                .custom_render_object_handled
        );
    }
    assert_eq!(recorder.keys.load(Ordering::Relaxed), 2);

    runtime.handle_input(tab, &ir, &layout).unwrap();
    assert_eq!(runtime.runtime_state.interaction.focused, Some(outside));
    assert!(
        !runtime
            .handle_input_with_outcome(with_text, &ir, &layout)
            .unwrap()
            .custom_render_object_handled
    );
    assert_eq!(recorder.keys.load(Ordering::Relaxed), 2);
    assert_eq!(other_recorder.keys.load(Ordering::Relaxed), 0);
}

#[test]
fn authored_custom_semantics_preserves_clip_and_inert_boundaries() {
    let owner = WidgetId::explicit("clipped-custom-keyboard-owner");
    let clip = WidgetId::explicit("custom-keyboard-clip");
    let inert = WidgetId::explicit("custom-keyboard-inert");
    let recorder = Arc::new(FocusableRenderRecorder::default());
    let widget = labeled_render_surface(owner, "Clipped control", recorder.clone());
    let mut ir = crate::authoring::lower_widget_to_ir(&widget);
    let root = ir.root.unwrap();
    let semantic = ir.nodes[&owner].children[0];
    ir.add_node(clip, Op::Layout(LayoutOp::Clip { path: None }), vec![root]);
    ir.set_root(clip);
    let mut layout = LayoutSnapshot::new(LayoutSize::new(320.0, 180.0));
    for id in ir.nodes.keys() {
        let size = if *id == clip {
            LayoutSize::new(20.0, 20.0)
        } else {
            LayoutSize::new(320.0, 180.0)
        };
        layout.nodes.insert(
            *id,
            LayoutNodeGeometry {
                rect: LayoutRect::new(0.0, 0.0, size.width, size.height),
                content_size: size,
            },
        );
    }
    let pointer = |x, y| {
        InputEvent::Pointer(PointerEvent::Down {
            pointer_id: PointerId::MOUSE,
            kind: PointerKind::Mouse,
            point: LayoutPoint::new(x, y),
            button: PointerButton::Primary,
            modifiers: 0,
        })
    };
    let mut runtime = Runtime::default();
    runtime
        .handle_input(pointer(80.0, 40.0), &ir, &layout)
        .unwrap();
    assert_eq!(recorder.clicks.load(Ordering::Relaxed), 0);
    runtime
        .handle_input(pointer(10.0, 10.0), &ir, &layout)
        .unwrap();
    assert_eq!(recorder.clicks.load(Ordering::Relaxed), 1);

    ir.add_node(
        inert,
        Op::Structural(fission_ir::StructuralOp::InteractionInert { stable_hash: 0 }),
        vec![clip],
    );
    ir.set_root(inert);
    layout.nodes.insert(inert, layout.nodes[&clip].clone());
    runtime
        .runtime_state
        .interaction
        .set_focused(Some(semantic));
    runtime
        .handle_input(
            InputEvent::Keyboard(KeyEvent::DownWithText {
                key_code: KeyCode::Char('k'),
                modifiers: 0,
                text: "k".into(),
            }),
            &ir,
            &layout,
        )
        .unwrap();
    assert_eq!(runtime.runtime_state.interaction.focused, None);
    assert_eq!(recorder.keys.load(Ordering::Relaxed), 0);
    runtime
        .handle_input(pointer(10.0, 10.0), &ir, &layout)
        .unwrap();
    assert_eq!(recorder.clicks.load(Ordering::Relaxed), 1);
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
    cursor_area: Mutex<Option<LayoutRect>>,
}

impl ImeHandler for RecordingImeHandler {
    fn set_ime_allowed(&self, allowed: bool) {
        self.allowed.store(allowed, Ordering::Relaxed);
    }

    fn set_ime_cursor_area(&self, rect: LayoutRect) {
        *self.cursor_area.lock().unwrap() = Some(rect);
    }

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

#[cfg(feature = "interactive-canvas")]
#[derive(Debug)]
struct ViewportForwardingSurface {
    events: Arc<Mutex<Vec<RecordedPointerEvent>>>,
}

#[cfg(feature = "interactive-canvas")]
impl CustomRenderObject for ViewportForwardingSurface {
    fn accepts_text_input(&self) -> bool {
        true
    }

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
            CustomEventResult::consumed()
                .capture_pointer()
                .forward_touch_to_viewport()
        } else {
            CustomPointerEventResult::consumed()
        }
    }
}

#[cfg(feature = "interactive-canvas")]
fn lower_viewport_forwarding_surface(
    surface_id: WidgetId,
    viewport_id: WidgetId,
    events: Arc<Mutex<Vec<RecordedPointerEvent>>>,
) -> (fission_ir::CoreIR, LayoutSnapshot) {
    let surface = crate::internal::custom_render_widget(InternalRenderNode {
        debug_tag: "ViewportForwardingSurface".into(),
        lowerer: Some(Arc::new(TextSurfaceLowerer { id: surface_id })),
        render_object: Some(Arc::new(ViewportForwardingSurface { events })),
    });
    let widget: crate::Widget = crate::ui::widgets::InteractiveViewer {
        id: Some(viewport_id),
        semantic_label: Some("Reading area".into()),
        child: surface,
        pan_axis: crate::ui::widgets::ViewportPanAxis::Both,
        ..Default::default()
    }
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
    (cx.ir, layout)
}

#[cfg(feature = "interactive-canvas")]
fn lower_viewport_with_secondary_child(
    surface_id: WidgetId,
    viewport_id: WidgetId,
    events: Arc<Mutex<Vec<RecordedPointerEvent>>>,
) -> (fission_ir::CoreIR, LayoutSnapshot) {
    let surface = crate::internal::custom_render_widget(InternalRenderNode {
        debug_tag: "ViewportForwardingSurface".into(),
        lowerer: Some(Arc::new(TextSurfaceLowerer { id: surface_id })),
        render_object: Some(Arc::new(ViewportForwardingSurface { events })),
    });
    let secondary_id = WidgetId::explicit("touch-secondary-target");
    let secondary: crate::Widget = crate::ui::widgets::Container {
        id: Some(secondary_id),
        ..Default::default()
    }
    .size(320.0, 180.0)
    .into();
    let child: crate::Widget = crate::ui::widgets::Row {
        children: vec![surface, secondary],
        ..Default::default()
    }
    .into();
    let widget: crate::Widget = crate::ui::widgets::InteractiveViewer {
        id: Some(viewport_id),
        semantic_label: Some("Reading area".into()),
        child,
        pan_axis: crate::ui::widgets::ViewportPanAxis::Both,
        ..Default::default()
    }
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
        .compute_layout(&layout_nodes, root, LayoutSize::new(640.0, 180.0), &|_| 0.0)
        .unwrap();
    (cx.ir, layout)
}

#[cfg(feature = "interactive-canvas")]
#[test]
fn second_non_custom_touch_claim_cancels_custom_capture_immediately() {
    let surface_id = WidgetId::explicit("multi-touch-forwarding-surface");
    let viewport_id = WidgetId::explicit("multi-touch-forwarding-viewport");
    let secondary_id = WidgetId::explicit("touch-secondary-target");
    let first_pointer = PointerId::contact(41);
    let second_pointer = PointerId::contact(42);
    let events = Arc::new(Mutex::new(Vec::new()));
    let (ir, layout) = lower_viewport_with_secondary_child(surface_id, viewport_id, events.clone());
    let secondary_bounds = layout.get_node_rect(secondary_id).unwrap();
    let secondary_point = LayoutPoint::new(
        secondary_bounds.x() + secondary_bounds.width() / 2.0,
        secondary_bounds.y() + secondary_bounds.height() / 2.0,
    );
    let first_point = LayoutPoint::new(40.0, 40.0);
    let mut runtime = Runtime::default();
    runtime.runtime_state.viewport.reconcile(&ir);

    runtime
        .handle_input(
            InputEvent::Pointer(PointerEvent::Down {
                pointer_id: first_pointer,
                kind: PointerKind::Touch,
                point: first_point,
                button: PointerButton::Primary,
                modifiers: 0,
            }),
            &ir,
            &layout,
        )
        .unwrap();
    runtime
        .handle_input(
            InputEvent::Pointer(PointerEvent::Down {
                pointer_id: second_pointer,
                kind: PointerKind::Touch,
                point: secondary_point,
                button: PointerButton::Primary,
                modifiers: 0,
            }),
            &ir,
            &layout,
        )
        .unwrap();
    {
        let recorded = events.lock().unwrap();
        assert_eq!(recorded.len(), 2);
        assert!(matches!(recorded[0].event, PointerEvent::Down { .. }));
        assert!(matches!(recorded[1].event, PointerEvent::Cancel { .. }));
        assert!(recorded[1].captured);
    }

    runtime
        .handle_input(
            InputEvent::Pointer(PointerEvent::Cancel {
                pointer_id: first_pointer,
                kind: PointerKind::Touch,
                point: first_point,
                modifiers: 0,
            }),
            &ir,
            &layout,
        )
        .unwrap();
    runtime
        .handle_input(
            InputEvent::Pointer(PointerEvent::Up {
                pointer_id: second_pointer,
                kind: PointerKind::Touch,
                point: secondary_point,
                button: PointerButton::Primary,
                modifiers: 0,
            }),
            &ir,
            &layout,
        )
        .unwrap();
    runtime
        .handle_input(
            InputEvent::Pointer(PointerEvent::Down {
                pointer_id: first_pointer,
                kind: PointerKind::Touch,
                point: first_point,
                button: PointerButton::Primary,
                modifiers: 0,
            }),
            &ir,
            &layout,
        )
        .unwrap();
    runtime
        .handle_input(
            InputEvent::Pointer(PointerEvent::Cancel {
                pointer_id: first_pointer,
                kind: PointerKind::Touch,
                point: first_point,
                modifiers: 0,
            }),
            &ir,
            &layout,
        )
        .unwrap();

    let recorded = events.lock().unwrap();
    assert_eq!(recorded.len(), 4);
    assert!(matches!(recorded[2].event, PointerEvent::Down { .. }));
    assert!(!recorded[2].captured);
    assert!(matches!(recorded[3].event, PointerEvent::Cancel { .. }));
    assert!(recorded[3].captured);
}

#[cfg(feature = "interactive-canvas")]
#[test]
fn custom_touch_tap_remains_custom_and_pan_claim_cancels_capture_until_up() {
    let surface_id = WidgetId::explicit("touch-forwarding-surface");
    let viewport_id = WidgetId::explicit("touch-forwarding-viewport");
    let pointer_id = PointerId::contact(31);
    let events = Arc::new(Mutex::new(Vec::new()));
    let (ir, layout) = lower_viewport_forwarding_surface(surface_id, viewport_id, events.clone());
    let mut runtime = Runtime::default();
    runtime.runtime_state.viewport.reconcile(&ir);
    let initial_transform = runtime
        .runtime_state
        .viewport
        .transform(viewport_id)
        .unwrap();
    let down = |point| {
        InputEvent::Pointer(PointerEvent::Down {
            pointer_id,
            kind: PointerKind::Touch,
            point,
            button: PointerButton::Primary,
            modifiers: 0,
        })
    };
    let moved = |point| {
        InputEvent::Pointer(PointerEvent::Move {
            pointer_id,
            kind: PointerKind::Touch,
            point,
            modifiers: 0,
        })
    };
    let up = |point| {
        InputEvent::Pointer(PointerEvent::Up {
            pointer_id,
            kind: PointerKind::Touch,
            point,
            button: PointerButton::Primary,
            modifiers: 0,
        })
    };
    let cancel = |point| {
        InputEvent::Pointer(PointerEvent::Cancel {
            pointer_id,
            kind: PointerKind::Touch,
            point,
            modifiers: 0,
        })
    };
    let origin = LayoutPoint::new(40.0, 40.0);

    runtime.handle_input(down(origin), &ir, &layout).unwrap();
    runtime
        .handle_input(moved(LayoutPoint::new(42.0, 42.0)), &ir, &layout)
        .unwrap();
    runtime
        .handle_input(up(LayoutPoint::new(42.0, 42.0)), &ir, &layout)
        .unwrap();
    {
        let recorded = events.lock().unwrap();
        assert_eq!(recorded.len(), 3);
        assert!(matches!(recorded[0].event, PointerEvent::Down { .. }));
        assert!(matches!(recorded[1].event, PointerEvent::Move { .. }));
        assert!(matches!(recorded[2].event, PointerEvent::Up { .. }));
        assert!(recorded[0].hit);
        assert!(recorded[0].byte_offset.is_some());
        assert!(!recorded[0].captured);
        assert!(recorded[1].captured);
        assert!(recorded[2].captured);
    }
    assert_eq!(
        runtime
            .runtime_state
            .viewport
            .transform(viewport_id)
            .unwrap()
            .translation,
        initial_transform.translation
    );

    let drag_start = LayoutPoint::new(40.0, 40.0);
    let drag_end = LayoutPoint::new(70.0, 60.0);
    runtime
        .handle_input(down(drag_start), &ir, &layout)
        .unwrap();
    runtime.handle_input(moved(drag_end), &ir, &layout).unwrap();
    runtime
        .handle_input(moved(LayoutPoint::new(100.0, 90.0)), &ir, &layout)
        .unwrap();
    runtime
        .handle_input(up(LayoutPoint::new(100.0, 90.0)), &ir, &layout)
        .unwrap();
    runtime
        .handle_input(down(LayoutPoint::new(70.0, 60.0)), &ir, &layout)
        .unwrap();
    runtime
        .handle_input(cancel(LayoutPoint::new(70.0, 60.0)), &ir, &layout)
        .unwrap();

    let transform = runtime
        .runtime_state
        .viewport
        .transform(viewport_id)
        .unwrap();
    assert!(transform.translation[0] > initial_transform.translation[0]);
    assert!(transform.translation[1] > initial_transform.translation[1]);
    let recorded = events.lock().unwrap();
    assert_eq!(recorded.len(), 7);
    assert!(matches!(recorded[3].event, PointerEvent::Down { .. }));
    assert!(!recorded[3].captured);
    assert!(matches!(recorded[4].event, PointerEvent::Cancel { .. }));
    assert!(recorded[4].captured);
    assert!(matches!(recorded[5].event, PointerEvent::Down { .. }));
    assert!(!recorded[5].captured);
    assert!(matches!(recorded[6].event, PointerEvent::Cancel { .. }));
    assert!(recorded[6].captured);
}

#[cfg(feature = "interactive-canvas")]
#[test]
fn custom_touch_viewport_pan_cancel_releases_custom_capture() {
    let surface_id = WidgetId::explicit("touch-cancel-surface");
    let viewport_id = WidgetId::explicit("touch-cancel-viewport");
    let pointer_id = PointerId::contact(32);
    let events = Arc::new(Mutex::new(Vec::new()));
    let (ir, layout) = lower_viewport_forwarding_surface(surface_id, viewport_id, events.clone());
    let mut runtime = Runtime::default();
    runtime.runtime_state.viewport.reconcile(&ir);
    let down = |point| {
        InputEvent::Pointer(PointerEvent::Down {
            pointer_id,
            kind: PointerKind::Touch,
            point,
            button: PointerButton::Primary,
            modifiers: 0,
        })
    };
    let moved = |point| {
        InputEvent::Pointer(PointerEvent::Move {
            pointer_id,
            kind: PointerKind::Touch,
            point,
            modifiers: 0,
        })
    };
    let cancel = |point| {
        InputEvent::Pointer(PointerEvent::Cancel {
            pointer_id,
            kind: PointerKind::Touch,
            point,
            modifiers: 0,
        })
    };
    let start = LayoutPoint::new(50.0, 50.0);

    runtime.handle_input(down(start), &ir, &layout).unwrap();
    runtime
        .handle_input(moved(LayoutPoint::new(80.0, 70.0)), &ir, &layout)
        .unwrap();
    runtime
        .handle_input(cancel(LayoutPoint::new(80.0, 70.0)), &ir, &layout)
        .unwrap();
    runtime
        .handle_input(down(LayoutPoint::new(80.0, 70.0)), &ir, &layout)
        .unwrap();
    runtime
        .handle_input(moved(LayoutPoint::new(82.0, 72.0)), &ir, &layout)
        .unwrap();

    let recorded = events.lock().unwrap();
    assert_eq!(recorded.len(), 4);
    assert!(matches!(recorded[0].event, PointerEvent::Down { .. }));
    assert!(matches!(recorded[1].event, PointerEvent::Cancel { .. }));
    assert!(matches!(recorded[2].event, PointerEvent::Down { .. }));
    assert!(matches!(recorded[3].event, PointerEvent::Move { .. }));
    assert!(recorded[1].captured);
    assert!(!recorded[2].captured);
    assert!(recorded[3].captured);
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

#[test]
fn custom_render_geometry_maps_through_transforms_and_clips_at_scroll_edges() {
    let owner = WidgetId::explicit("geometry-owner");
    let transform = WidgetId::explicit("geometry-transform");
    let mut ir = CoreIR::new();
    ir.add_node(
        owner,
        Op::Structural(fission_ir::StructuralOp::Group { stable_hash: 1 }),
        Vec::new(),
    );
    ir.add_node(
        transform,
        Op::Layout(LayoutOp::Transform {
            transform: [
                2.0, 0.0, 0.0, 0.0, 0.0, 2.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 40.0, 30.0, 0.0, 1.0,
            ],
        }),
        vec![owner],
    );
    ir.set_root(transform);
    let mut layout = LayoutSnapshot::new(LayoutSize::new(240.0, 200.0));
    for (id, rect) in [
        (transform, LayoutRect::new(0.0, 0.0, 200.0, 160.0)),
        (owner, LayoutRect::new(10.0, 20.0, 100.0, 50.0)),
    ] {
        layout.nodes.insert(
            id,
            LayoutNodeGeometry {
                rect,
                content_size: LayoutSize::new(rect.width(), rect.height()),
            },
        );
    }
    let runtime = Runtime::default();
    let mapped = runtime
        .map_custom_render_local_rect(&ir, &layout, owner, LayoutRect::new(5.0, 6.0, 2.0, 12.0))
        .unwrap();
    assert_eq!(mapped, LayoutRect::new(70.0, 82.0, 4.0, 24.0));

    let scroll = WidgetId::explicit("geometry-scroll");
    let clipped_owner = WidgetId::explicit("geometry-clipped-owner");
    let mut clipped_ir = CoreIR::new();
    clipped_ir.add_node(
        clipped_owner,
        Op::Structural(fission_ir::StructuralOp::Group { stable_hash: 2 }),
        Vec::new(),
    );
    clipped_ir.add_node(
        scroll,
        Op::Layout(LayoutOp::Scroll {
            direction: fission_ir::FlexDirection::Row,
            show_scrollbar: false,
            width: None,
            height: None,
            min_width: None,
            max_width: None,
            min_height: None,
            max_height: None,
            padding: [0.0; 4],
            flex_grow: 0.0,
            flex_shrink: 0.0,
        }),
        vec![clipped_owner],
    );
    clipped_ir.set_root(scroll);
    let mut clipped_layout = LayoutSnapshot::new(LayoutSize::new(200.0, 120.0));
    for (id, rect) in [
        (scroll, LayoutRect::new(20.0, 20.0, 50.0, 50.0)),
        (clipped_owner, LayoutRect::new(60.0, 25.0, 40.0, 20.0)),
    ] {
        clipped_layout.nodes.insert(
            id,
            LayoutNodeGeometry {
                rect,
                content_size: LayoutSize::new(rect.width(), rect.height()),
            },
        );
    }
    let local = LayoutRect::new(0.0, 0.0, 20.0, 10.0);
    let mapped = runtime
        .map_custom_render_local_rect(&clipped_ir, &clipped_layout, clipped_owner, local)
        .unwrap();
    let clipped = runtime
        .clip_custom_render_geometry_rect(&clipped_ir, &clipped_layout, clipped_owner, mapped)
        .unwrap();
    let scroll_bounds = clipped_layout.get_node_rect(scroll).unwrap();
    assert!(clipped.x() >= scroll_bounds.x());
    assert!(clipped.right() <= scroll_bounds.right());
    assert_eq!(clipped.y(), mapped.y());
    assert!(clipped.width() < mapped.width());
    assert_eq!(clipped.height(), mapped.height());
    let offscreen = runtime
        .map_custom_render_local_rect(
            &clipped_ir,
            &clipped_layout,
            clipped_owner,
            LayoutRect::new(40.0, 0.0, 10.0, 10.0),
        )
        .unwrap();
    let caret = runtime
        .clip_custom_render_geometry_rect_or_caret(
            &clipped_ir,
            &clipped_layout,
            clipped_owner,
            offscreen,
        )
        .unwrap();
    assert_eq!(caret.width(), 0.0);
    assert_eq!(caret.height(), 0.0);
    assert_eq!(caret.x(), scroll_bounds.right());
    assert!(caret.y() >= scroll_bounds.y());
    assert!(caret.y() <= scroll_bounds.bottom());
}

#[derive(Debug)]
struct RecordingCaretSurface {
    received_node_rect: Arc<Mutex<Option<LayoutRect>>>,
}

impl CustomRenderObject for RecordingCaretSurface {
    fn accepts_text_input(&self) -> bool {
        true
    }

    fn ime_cursor_area(&self, node_rect: LayoutRect) -> Option<LayoutRect> {
        *self.received_node_rect.lock().unwrap() = Some(node_rect);
        Some(LayoutRect::new(4.0, 6.0, 1.0, 12.0))
    }
}

#[test]
fn custom_render_ime_caret_uses_owner_local_geometry_without_viewport_clipping() {
    let id = WidgetId::explicit("caret-owner");
    let semantics_id = WidgetId::explicit("caret-owner.semantics");
    let received_node_rect = Arc::new(Mutex::new(None));
    let surface = crate::internal::custom_render_widget(InternalRenderNode {
        debug_tag: "CaretSurface".into(),
        lowerer: Some(Arc::new(AutofocusTextSurfaceLowerer {
            id,
            semantics_id,
            autofocus: true,
        })),
        render_object: Some(Arc::new(RecordingCaretSurface {
            received_node_rect: received_node_rect.clone(),
        })),
    });
    let transform: crate::Widget = crate::ui::widgets::Transform::new(
        surface,
        [
            2.0, 0.0, 0.0, 0.0, 0.0, 2.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 500.0, 400.0, 0.0, 1.0,
        ],
    )
    .into();
    let env = Env::default();
    let runtime_state = RuntimeState::default();
    let mut cx = LoweringContext::new(&env, &runtime_state, None, None);
    let root = transform.lower(&mut cx);
    cx.ir.root = Some(root);
    let layout_nodes = crate::lowering::build_layout_tree(&cx.ir, &env);
    let mut layout_engine = LayoutEngine::new();
    layout_engine.rebuild(&layout_nodes).unwrap();
    let layout = layout_engine
        .compute_layout(&layout_nodes, root, LayoutSize::new(320.0, 180.0), &|_| 0.0)
        .unwrap();
    let owner_rect = layout.get_node_rect(id).unwrap();
    let transform_rect = layout.get_node_rect(root).unwrap();
    let ime = Arc::new(RecordingImeHandler::default());
    let mut runtime = Runtime::default().with_ime_handler(ime.clone());
    runtime.reconcile_focus(&cx.ir).unwrap();
    runtime.update_focused_ime_state(&cx.ir, &layout);

    assert_eq!(*received_node_rect.lock().unwrap(), Some(owner_rect));
    let caret = ime.cursor_area.lock().unwrap().unwrap();
    let expected_x = transform_rect.x() + 2.0 * (owner_rect.x() + 4.0 - transform_rect.x()) + 500.0;
    let expected_y = transform_rect.y() + 2.0 * (owner_rect.y() + 6.0 - transform_rect.y()) + 400.0;
    assert_eq!(caret, LayoutRect::new(expected_x, expected_y, 2.0, 24.0));
    assert!(caret.x() > layout.viewport_size.width);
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
