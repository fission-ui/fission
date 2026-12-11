use super::*;
use crate::event::PointerKind;
use crate::ui::custom_render::{
    CustomEventResult, CustomPointerEvent, CustomPointerEventResult, CustomRenderObject,
    RenderObjectHolder,
};
use fission_ir::{ActionEntry, ActionSet, ActionTrigger, Role, Semantics, StructuralOp};
use fission_layout::LayoutNodeGeometry;
use std::sync::Mutex;

#[derive(Debug, Default)]
struct HoverState(usize);

impl GlobalState for HoverState {}

fn pointer_move(point: LayoutPoint) -> InputEvent {
    InputEvent::Pointer(PointerEvent::Move {
        pointer_id: PointerId::MOUSE,
        kind: PointerKind::Mouse,
        point,
        modifiers: 0,
    })
}

fn set_geometry(layout: &mut LayoutSnapshot, id: WidgetId, rect: LayoutRect) {
    layout.nodes.insert(
        id,
        LayoutNodeGeometry {
            content_size: rect.size,
            rect,
        },
    );
}

#[test]
fn hover_reducer_rebuilds_without_hover_path_change_or_custom_handling() {
    let node_id = WidgetId::explicit("outcome.hover");
    let action_id = ActionId::from_name("tests::outcome_hover");
    let mut runtime = Runtime::default().with_global_state(HoverState::default());
    runtime
        .register_reducer::<HoverState>(action_id, |state, _, _| {
            state.0 += 1;
            Ok(())
        })
        .unwrap();
    let mut ir = CoreIR::new();
    ir.add_node(
        node_id,
        Op::Semantics(Semantics {
            role: Role::Button,
            actions: ActionSet {
                entries: vec![ActionEntry {
                    trigger: ActionTrigger::HoverMove,
                    action_id: action_id.as_u128(),
                    payload_data: Some(Vec::new()),
                }],
            },
            ..Semantics::default()
        }),
        Vec::new(),
    );
    ir.set_root(node_id);
    let mut layout = LayoutSnapshot::new(LayoutSize::new(100.0, 100.0));
    set_geometry(&mut layout, node_id, LayoutRect::new(0.0, 0.0, 70.0, 70.0));

    runtime
        .handle_input(pointer_move(LayoutPoint::new(10.0, 10.0)), &ir, &layout)
        .unwrap();
    let hover = runtime.runtime_state.interaction.hover_path.clone();
    let outcome = runtime
        .handle_input_with_outcome(pointer_move(LayoutPoint::new(11.0, 10.0)), &ir, &layout)
        .unwrap();

    assert_eq!(runtime.runtime_state.interaction.hover_path, hover);
    assert_eq!(runtime.get_global_state::<HoverState>().unwrap().0, 2);
    assert!(runtime.pending_effects.is_empty());
    assert!(outcome.dispatched_actions);
    assert!(outcome.requires_build);
    assert!(!outcome.custom_render_object_handled);
    assert_eq!(outcome.handled_text_input, None);
}

#[derive(Debug, Default)]
struct PointerRecorder(Mutex<Vec<&'static str>>);

impl CustomRenderObject for PointerRecorder {
    fn handle_pointer_event(
        &self,
        _id: WidgetId,
        event: &CustomPointerEvent,
        _rect: LayoutRect,
    ) -> CustomPointerEventResult {
        let name = match event.event {
            PointerEvent::Down { .. } => "down",
            PointerEvent::Cancel { .. } => "cancel",
            PointerEvent::Up { .. } => "up",
            _ => "move",
        };
        self.0.lock().unwrap().push(name);
        if name == "down" {
            CustomEventResult::consumed().capture_pointer()
        } else {
            CustomEventResult::consumed().into()
        }
    }
}

#[test]
fn clipped_custom_objects_do_not_receive_input_and_inert_owners_lose_capture() {
    let viewport = WidgetId::explicit("outcome.viewport");
    let owner = WidgetId::explicit("outcome.owner");
    let recorder = Arc::new(PointerRecorder::default());
    let mut ir = CoreIR::new();
    ir.add_node(owner, Op::Semantics(Semantics::default()), Vec::new());
    ir.custom_render_objects
        .insert(owner, Arc::new(RenderObjectHolder(recorder.clone())));
    ir.add_node(
        viewport,
        Op::Layout(LayoutOp::Scroll {
            direction: FlexDirection::Column,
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
        vec![owner],
    );
    ir.set_root(viewport);
    let mut layout = LayoutSnapshot::new(LayoutSize::new(100.0, 100.0));
    set_geometry(&mut layout, viewport, LayoutRect::new(0.0, 0.0, 45.0, 20.0));
    set_geometry(&mut layout, owner, LayoutRect::new(0.0, 50.0, 45.0, 30.0));
    let point = LayoutPoint::new(10.0, 55.0);
    let mut runtime = Runtime::default();
    let clipped = runtime
        .handle_input_with_outcome(pointer_move(point), &ir, &layout)
        .unwrap();
    assert!(!clipped.custom_render_object_handled);
    assert!(recorder.0.lock().unwrap().is_empty());

    set_geometry(&mut layout, viewport, LayoutRect::new(0.0, 0.0, 45.0, 90.0));
    let visible = runtime
        .handle_input_with_outcome(
            InputEvent::Pointer(PointerEvent::Down {
                pointer_id: PointerId::MOUSE,
                kind: PointerKind::Mouse,
                point,
                button: PointerButton::Primary,
                modifiers: 0,
            }),
            &ir,
            &layout,
        )
        .unwrap();
    assert!(visible.custom_render_object_handled);
    assert_eq!(visible.handled_text_input, None);
    assert!(runtime
        .custom_pointer_captures
        .contains_key(&PointerId::MOUSE));

    ir.nodes.get_mut(&viewport).unwrap().op =
        Op::Structural(StructuralOp::InteractionInert { stable_hash: 1 });
    runtime
        .handle_input(
            InputEvent::Pointer(PointerEvent::Up {
                pointer_id: PointerId::MOUSE,
                kind: PointerKind::Mouse,
                point,
                button: PointerButton::Primary,
                modifiers: 0,
            }),
            &ir,
            &layout,
        )
        .unwrap();
    assert!(runtime.custom_pointer_captures.is_empty());
    assert_eq!(&*recorder.0.lock().unwrap(), &["down", "cancel"]);
}
