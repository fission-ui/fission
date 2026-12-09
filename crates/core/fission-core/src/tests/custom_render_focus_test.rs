use crate::authoring::{IrBuilder, LowerWidget, LoweringContext};
use crate::env::{Env, ImeHandler, RuntimeState};
use crate::event::{ImeEvent, InputEvent, PointerButton, PointerEvent, PointerId, PointerKind};
use crate::internal::{CustomEventResult, CustomRenderObject, InternalRenderNode};
use crate::Runtime;
use fission_ir::{LayoutOp, Op, WidgetId};
use fission_layout::{LayoutEngine, LayoutPoint, LayoutRect, LayoutSize, LayoutSnapshot};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;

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
}

impl ImeHandler for RecordingImeHandler {
    fn set_ime_allowed(&self, allowed: bool) {
        self.allowed.store(allowed, Ordering::Relaxed);
    }

    fn set_ime_cursor_area(&self, _rect: LayoutRect) {}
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
