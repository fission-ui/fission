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

#[derive(Debug, Default)]
struct SelectableButtonState(usize);

impl GlobalState for SelectableButtonState {}

struct SelectionTestMeasurer;

impl fission_layout::TextMeasurer for SelectionTestMeasurer {
    fn measure(&self, text: &str, _size: f32, avail: Option<f32>) -> (f32, f32) {
        let width = text.chars().count() as f32 * 10.0;
        (avail.map_or(width, |available| width.min(available)), 24.0)
    }

    fn hit_test(&self, text: &str, _size: f32, _width: Option<f32>, x: f32, _y: f32) -> usize {
        ((x / 10.0).round() as usize).min(text.len())
    }

    fn get_line_metrics(
        &self,
        _text: &str,
        _size: f32,
        _width: Option<f32>,
    ) -> Vec<fission_layout::LineMetric> {
        Vec::new()
    }

    fn get_caret_position(
        &self,
        _text: &str,
        _size: f32,
        _width: Option<f32>,
        index: usize,
    ) -> (f32, f32) {
        (index as f32 * 10.0, 0.0)
    }

    fn measure_rich_text(
        &self,
        runs: &[fission_ir::op::TextRun],
        avail: Option<f32>,
    ) -> (f32, f32) {
        let text: String = runs.iter().map(|run| run.text.as_str()).collect();
        self.measure(&text, 16.0, avail)
    }
}

#[test]
fn selectable_text_inside_button_clicks_and_still_supports_drag_selection() {
    use crate::action::{ActionEnvelope, ActionId};
    use crate::authoring::Lower;
    use crate::env::{Env, RuntimeState};
    use crate::event::{InputEvent, PointerEvent};
    use crate::lowering::{LoweringContext, build_layout_tree};
    use crate::ui::widgets::{Button, Text};
    use crate::{PointerId, Runtime};
    use fission_layout::{LayoutPoint, LayoutSize};

    let button_id = WidgetId::explicit("selectable-button");
    let text_id = WidgetId::explicit("selectable-button.label");
    let action_id = ActionId::from_name("tests::selectable_button_pressed");
    let label = Text {
        id: Some(text_id),
        selectable: true,
        ..Text::new("Raw output")
    };
    let widget = Button {
        id: Some(button_id),
        child: Some(label.into()),
        on_press: Some(ActionEnvelope {
            id: action_id,
            payload: Vec::new(),
        }),
        width: Some(180.0),
        height: Some(48.0),
        ..Default::default()
    };
    let env = Env::default();
    let runtime_state = RuntimeState::default();
    let mut lowering = LoweringContext::new(&env, &runtime_state, None, None);
    let root = widget.lower(&mut lowering);
    lowering.ir.root = Some(root);
    let layout_nodes = build_layout_tree(&lowering.ir, &env);
    let mut layout_engine = fission_layout::LayoutEngine::new()
        .with_measurer(std::sync::Arc::new(SelectionTestMeasurer));
    layout_engine.rebuild(&layout_nodes).unwrap();
    let mut layout = layout_engine
        .compute_layout(&layout_nodes, root, LayoutSize::new(240.0, 80.0), &|_| 0.0)
        .unwrap();
    // Exercise the controller's TextMeasurer fallback path rather than the
    // production resolved-paragraph hit testing, which has its own coverage.
    layout.paragraphs.clear();
    let text_rect = layout.get_node_rect(text_id).expect("label has geometry");
    let center = LayoutPoint::new(
        text_rect.origin.x + text_rect.size.width / 2.0,
        text_rect.origin.y + text_rect.size.height / 2.0,
    );

    let mut runtime = Runtime::default()
        .with_global_state(SelectableButtonState::default())
        .with_measurer(std::sync::Arc::new(SelectionTestMeasurer));
    runtime
        .register_reducer::<SelectableButtonState>(action_id, |state, _, _| {
            state.0 += 1;
            Ok(())
        })
        .unwrap();

    runtime
        .handle_input(
            InputEvent::Pointer(PointerEvent::Down {
                pointer_id: PointerId::MOUSE,
                kind: PointerKind::Mouse,
                point: center,
                button: crate::event::PointerButton::Primary,
                modifiers: 0,
            }),
            &lowering.ir,
            &layout,
        )
        .unwrap();
    runtime
        .handle_input(
            InputEvent::Pointer(PointerEvent::Up {
                pointer_id: PointerId::MOUSE,
                kind: PointerKind::Mouse,
                point: center,
                button: crate::event::PointerButton::Primary,
                modifiers: 0,
            }),
            &lowering.ir,
            &layout,
        )
        .unwrap();
    assert_eq!(
        runtime
            .get_global_state::<SelectableButtonState>()
            .unwrap()
            .0,
        1
    );

    let start = LayoutPoint::new(text_rect.origin.x + 5.0, center.y);
    let end = LayoutPoint::new(text_rect.origin.x + text_rect.size.width - 5.0, center.y);
    runtime
        .handle_input(
            InputEvent::Pointer(PointerEvent::Down {
                pointer_id: PointerId::MOUSE,
                kind: PointerKind::Mouse,
                point: start,
                button: crate::event::PointerButton::Primary,
                modifiers: 0,
            }),
            &lowering.ir,
            &layout,
        )
        .unwrap();
    runtime
        .handle_input(
            InputEvent::Pointer(PointerEvent::Move {
                pointer_id: PointerId::MOUSE,
                kind: PointerKind::Mouse,
                point: end,
                modifiers: 0,
            }),
            &lowering.ir,
            &layout,
        )
        .unwrap();
    runtime
        .handle_input(
            InputEvent::Pointer(PointerEvent::Up {
                pointer_id: PointerId::MOUSE,
                kind: PointerKind::Mouse,
                point: end,
                button: crate::event::PointerButton::Primary,
                modifiers: 0,
            }),
            &lowering.ir,
            &layout,
        )
        .unwrap();

    assert_eq!(
        runtime
            .get_global_state::<SelectableButtonState>()
            .unwrap()
            .0,
        1
    );
    assert!(
        runtime
            .runtime_state
            .selectable_text
            .regions
            .values()
            .any(|region| region
                .selection
                .is_some_and(|selection| selection.base != selection.extent))
    );
}

#[test]
fn pointer_click_dispatches_through_nested_lazy_columns() {
    use crate::action::{ActionEnvelope, ActionId};
    use crate::authoring::Lower;
    use crate::env::{Env, RuntimeState};
    use crate::event::{InputEvent, PointerButton, PointerEvent};
    use crate::lowering::{LoweringContext, build_layout_tree};
    use crate::ui::widgets::{Button, LazyColumn, Text};
    use crate::{PointerId, Runtime};
    use fission_layout::{LayoutPoint, LayoutSize};

    let outer_list_id = WidgetId::explicit("nested-lazy.outer");
    let inner_list_id = WidgetId::explicit("nested-lazy.inner");
    let button_id = WidgetId::explicit("nested-lazy.row");
    let action_id = ActionId::from_name("tests::nested_lazy_row_pressed");
    let inner = LazyColumn::with_item_builder(1, 36.0, move |_| {
        Button {
            id: Some(button_id),
            on_press: Some(ActionEnvelope {
                id: action_id,
                payload: Vec::new(),
            }),
            child: Some(Text::new("alpha/src").into()),
            width: Some(204.0),
            height: Some(36.0),
            ..Default::default()
        }
        .into()
    })
    .id(inner_list_id)
    .into();
    let widget = LazyColumn {
        id: Some(outer_list_id),
        children: vec![inner],
        item_height: 36.0,
    };

    let env = Env::default();
    let runtime_state = RuntimeState::default();
    let mut lowering = LoweringContext::new(&env, &runtime_state, None, None);
    let root = widget.lower(&mut lowering);
    lowering.ir.root = Some(root);
    let layout_nodes = build_layout_tree(&lowering.ir, &env);
    let mut layout_engine = fission_layout::LayoutEngine::new()
        .with_measurer(std::sync::Arc::new(SelectionTestMeasurer));
    layout_engine.rebuild(&layout_nodes).unwrap();
    let layout = layout_engine
        .compute_layout(&layout_nodes, root, LayoutSize::new(220.0, 140.0), &|_| 0.0)
        .unwrap();
    let row_rect = layout
        .get_node_rect(button_id)
        .expect("the nested lazy row has layout geometry");
    let point = LayoutPoint::new(
        row_rect.origin.x + row_rect.size.width / 2.0,
        row_rect.origin.y + row_rect.size.height / 2.0,
    );

    let mut runtime = Runtime::default().with_global_state(SelectableButtonState::default());
    runtime
        .register_reducer::<SelectableButtonState>(action_id, |state, _, _| {
            state.0 += 1;
            Ok(())
        })
        .unwrap();
    for event in [
        InputEvent::Pointer(PointerEvent::Down {
            pointer_id: PointerId::MOUSE,
            kind: PointerKind::Mouse,
            point,
            button: PointerButton::Primary,
            modifiers: 0,
        }),
        InputEvent::Pointer(PointerEvent::Up {
            pointer_id: PointerId::MOUSE,
            kind: PointerKind::Mouse,
            point,
            button: PointerButton::Primary,
            modifiers: 0,
        }),
    ] {
        runtime.handle_input(event, &lowering.ir, &layout).unwrap();
    }

    assert_eq!(
        runtime
            .get_global_state::<SelectableButtonState>()
            .unwrap()
            .0,
        1,
        "the row's Default action should bubble through both lazy scroll containers"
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
    assert!(
        runtime
            .custom_pointer_captures
            .contains_key(&PointerId::MOUSE)
    );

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
