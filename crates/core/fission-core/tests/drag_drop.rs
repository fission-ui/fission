use anyhow::Result;
use fission_core::event::{ExternalDragEvent, InputEvent, PointerButton, PointerEvent};
use fission_core::{
    Action, ActionId, ActionInput, ActionRegistry, GlobalState, ReducerContext, Runtime, WidgetId,
};
use fission_ir::op::{FlexDirection, LayoutOp};
use fission_ir::semantics::{ActionTrigger, Role};
use fission_ir::{ActionEntry, ActionSet, CoreIR, Op, Semantics, StructuralOp};
use fission_layout::{LayoutNodeGeometry, LayoutPoint, LayoutRect, LayoutSize, LayoutSnapshot};
use serde::{Deserialize, Serialize};

#[derive(Debug, Default)]
struct DragState {
    events: Vec<String>,
    update_deltas: Vec<f32>,
}

impl GlobalState for DragState {}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct RecordDrag {
    event: String,
}

impl Action for RecordDrag {
    fn static_id() -> ActionId {
        ActionId::from_name("tests::drag_drop::RecordDrag")
    }
}

fn record_drag(state: &mut DragState, action: RecordDrag, ctx: &mut ReducerContext<DragState>) {
    if action.event == "update" {
        if let Some((_, _, delta_x, _)) = ctx.input.as_pointer() {
            state.update_deltas.push(delta_x);
        }
    }
    let detail = match ctx.input.unscoped() {
        ActionInput::InternalDrop { payload, .. } => {
            format!("internal:{}", String::from_utf8_lossy(payload))
        }
        ActionInput::Drop { paths, .. } => format!("files:{}", paths.join(",")),
        ActionInput::Pointer { .. } => "pointer".into(),
        other => format!("{other:?}"),
    };
    state.events.push(format!("{}:{detail}", action.event));
}

fn action(event: &str) -> ActionEntry {
    let action = RecordDrag {
        event: event.into(),
    };
    ActionEntry {
        trigger: match event {
            "drop" => ActionTrigger::Drop,
            "enter" => ActionTrigger::DragEnter,
            "leave" => ActionTrigger::DragLeave,
            "start" => ActionTrigger::DragStart,
            "update" => ActionTrigger::DragUpdate,
            "end" => ActionTrigger::DragEnd,
            _ => ActionTrigger::Default,
        },
        action_id: RecordDrag::static_id().as_u128(),
        payload_data: Some(action.encode()),
    }
}

fn semantics(role: Role, entries: Vec<ActionEntry>) -> Op {
    Op::Semantics(Semantics {
        role,
        actions: ActionSet { entries },
        ..Default::default()
    })
}

fn drag_tree() -> (CoreIR, LayoutSnapshot, WidgetId, WidgetId, WidgetId) {
    let root = WidgetId::explicit("drag.root");
    let source = WidgetId::explicit("drag.source");
    let target = WidgetId::explicit("drag.target");

    let mut ir = CoreIR::default();
    let mut source_sem = Semantics {
        role: Role::Button,
        identifier: Some("demo.drag.source".into()),
        drag_payload: Some(b"card-1".to_vec()),
        actions: ActionSet {
            entries: vec![action("start"), action("end")],
        },
        ..Default::default()
    };
    source_sem.draggable = true;

    let target_sem = match semantics(
        Role::Generic,
        vec![action("enter"), action("leave"), action("drop")],
    ) {
        Op::Semantics(mut sem) => {
            sem.identifier = Some("demo.drop.target".into());
            Op::Semantics(sem)
        }
        op => op,
    };

    ir.add_node(source, Op::Semantics(source_sem), Vec::new());
    ir.add_node(target, target_sem, Vec::new());
    ir.add_node(root, Op::Layout(LayoutOp::ZStack), vec![source, target]);
    ir.set_root(root);

    let mut layout = LayoutSnapshot::new(LayoutSize::new(260.0, 120.0));
    layout.nodes.insert(
        root,
        LayoutNodeGeometry {
            rect: LayoutRect::new(0.0, 0.0, 260.0, 120.0),
            content_size: LayoutSize::new(260.0, 120.0),
        },
    );
    layout.nodes.insert(
        source,
        LayoutNodeGeometry {
            rect: LayoutRect::new(10.0, 10.0, 70.0, 50.0),
            content_size: LayoutSize::new(70.0, 50.0),
        },
    );
    layout.nodes.insert(
        target,
        LayoutNodeGeometry {
            rect: LayoutRect::new(130.0, 10.0, 90.0, 70.0),
            content_size: LayoutSize::new(90.0, 70.0),
        },
    );

    (ir, layout, root, source, target)
}

fn runtime() -> Result<Runtime> {
    let mut runtime = Runtime::default();
    runtime.add_app_state(Box::new(DragState::default()))?;
    let mut registry = ActionRegistry::<DragState>::new();
    registry
        .register(record_drag as fn(&mut DragState, RecordDrag, &mut ReducerContext<DragState>));
    runtime.absorb_registry(registry);
    Ok(runtime)
}

fn state(runtime: &Runtime) -> &DragState {
    runtime.get_app_state::<DragState>().expect("drag state")
}

#[test]
fn rendered_transparent_divider_tracks_pointer_motion_during_layout_updates() -> Result<()> {
    use fission_core::authoring::LoweringContext;
    use fission_core::internal::{build_layout_tree, lower_widget};
    use fission_core::ui::{Align, Container, GestureDetector, Row, SemanticsRegion, Spacer};
    use fission_core::{ActionEnvelope, Env, PointerId, PointerKind};
    use fission_ir::op::Color;
    use fission_layout::LayoutEngine;

    let mut runtime = runtime()?;
    let env = Env::default();
    let pane = WidgetId::explicit("divider.first-pane");
    let lower = |runtime: &Runtime| {
        let delta: f32 = state(runtime).update_deltas.iter().sum();
        let detector = GestureDetector {
            on_drag_update: Some(ActionEnvelope {
                id: RecordDrag::static_id(),
                payload: RecordDrag {
                    event: "update".into(),
                }
                .encode(),
            }),
            ..GestureDetector::new(
                Container::new(Align::new(
                    Container::new(Spacer::default())
                        .width(1.0)
                        .height(220.0)
                        .bg(Color::BLUE),
                ))
                .width(8.0)
                .height(220.0)
                .bg(Color::TRANSPARENT),
            )
            .semantics_identifier("divider.drag")
        };
        let widget = Row::default().children(vec![
            Container {
                id: Some(pane),
                ..Container::new(Spacer::default())
                    .width(331.5 + delta)
                    .height(220.0)
                    .bg(Color::WHITE)
            }
            .into(),
            Container::new(
                SemanticsRegion::new(detector)
                    .identifier("divider")
                    .role(Role::Separator),
            )
            .width(8.0)
            .height(220.0)
            .flex_shrink(0.0)
            .into(),
            Container::new(Spacer::default())
                .height(220.0)
                .flex_grow(1.0)
                .bg(Color::WHITE)
                .into(),
        ]);
        let mut cx = LoweringContext::new(&env, &runtime.runtime_state, None, None);
        let root = lower_widget(&widget.into(), &mut cx);
        cx.set_root(root);
        let tree = build_layout_tree(cx.ir(), &env);
        let layout = LayoutEngine::new()
            .compute_layout(&tree, root, LayoutSize::new(720.0, 220.0), &|_| 0.0)
            .expect("divider layout");
        (cx.into_ir(), layout)
    };

    let (mut ir, mut layout) = lower(&runtime);
    let detector = ir
        .nodes
        .iter()
        .find_map(|(&id, node)| match &node.op {
            Op::Semantics(value) if value.identifier.as_deref() == Some("divider.drag") => Some(id),
            _ => None,
        })
        .expect("drag action target");
    let rect = layout.get_node_rect(detector).expect("drag action bounds");
    assert_eq!(rect.width(), 8.0);
    let start = LayoutPoint::new(
        rect.x() + rect.width() / 2.0,
        rect.y() + rect.height() / 2.0,
    );
    let pointer_id = PointerId::MOUSE;
    runtime.handle_input(
        InputEvent::Pointer(PointerEvent::Down {
            pointer_id,
            kind: PointerKind::Mouse,
            point: start,
            button: PointerButton::Primary,
            modifiers: 0,
        }),
        &ir,
        &layout,
    )?;
    for step in 1..=12 {
        runtime.handle_input(
            InputEvent::Pointer(PointerEvent::Move {
                pointer_id,
                kind: PointerKind::Mouse,
                point: LayoutPoint::new(start.x + 80.0 * step as f32 / 12.0, start.y),
                modifiers: 0,
            }),
            &ir,
            &layout,
        )?;
        (ir, layout) = lower(&runtime);
        runtime.reconcile_ir(&ir);
    }

    let width = layout.get_node_rect(pane).expect("resized pane").width();
    assert_eq!(state(&runtime).update_deltas.len(), 12);
    assert!(
        (width - 411.5).abs() < 0.01,
        "drag left the pane at {width}"
    );
    Ok(())
}

#[test]
fn thin_divider_keeps_drag_owner_when_pressed_paint_is_replaced() -> Result<()> {
    let (mut ir, mut layout, root, source, _) = drag_tree();
    let Op::Semantics(source_semantics) = &mut ir.nodes.get_mut(&source).unwrap().op else {
        panic!("expected a semantic drag owner");
    };
    source_semantics.drag_payload = None;
    source_semantics.actions.entries.push(action("update"));

    let geometry = LayoutNodeGeometry {
        rect: LayoutRect::new(0.0, 0.0, 8.0, 80.0),
        content_size: LayoutSize::new(8.0, 80.0),
    };
    let add_paint = |id, ir: &mut CoreIR| {
        ir.add_node(
            id,
            Op::Paint(fission_ir::PaintOp::DrawRect {
                fill: Some(fission_ir::op::Fill::Solid(fission_ir::op::Color::RED)),
                stroke: None,
                corner_radius: 0.0,
                shadow: None,
                corner_radii: None,
                border_sides: None,
            }),
            Vec::new(),
        );
        ir.nodes.get_mut(&id).unwrap().parent = Some(source);
        ir.nodes.get_mut(&source).unwrap().children.push(id);
    };
    let idle_paint = WidgetId::explicit("divider.idle.paint");
    add_paint(idle_paint, &mut ir);
    layout.nodes.insert(source, geometry.clone());
    layout.nodes.insert(idle_paint, geometry.clone());

    let mut runtime = runtime()?;
    let press = || {
        InputEvent::Pointer(PointerEvent::Down {
            pointer_id: Default::default(),
            kind: Default::default(),
            point: LayoutPoint::new(4.0, 40.0),
            button: PointerButton::Primary,
            modifiers: 0,
        })
    };
    runtime.handle_input(press(), &ir, &layout)?;
    assert_eq!(runtime.runtime_state.gesture.target_node, Some(idle_paint));
    let mut tap_runtime = crate::runtime()?;
    tap_runtime.handle_input(press(), &ir, &layout)?;

    ir.nodes.remove(&idle_paint);
    ir.nodes.get_mut(&source).unwrap().children.clear();
    layout.nodes.remove(&idle_paint);
    let replacement = WidgetId::explicit("divider.replacement.button");
    ir.add_node(
        replacement,
        semantics(Role::Button, vec![action("tap")]),
        Vec::new(),
    );
    ir.nodes.get_mut(&replacement).unwrap().parent = Some(source);
    ir.nodes
        .get_mut(&source)
        .unwrap()
        .children
        .push(replacement);
    layout.nodes.insert(replacement, geometry);
    runtime.reconcile_ir(&ir);

    let release = || {
        InputEvent::Pointer(PointerEvent::Up {
            pointer_id: Default::default(),
            kind: Default::default(),
            point: LayoutPoint::new(4.0, 40.0),
            button: PointerButton::Primary,
            modifiers: 0,
        })
    };
    tap_runtime.reconcile_ir(&ir);
    tap_runtime.handle_input(release(), &ir, &layout)?;
    assert!(state(&tap_runtime).events.is_empty());
    tap_runtime.handle_input(press(), &ir, &layout)?;
    tap_runtime.handle_input(release(), &ir, &layout)?;
    assert_eq!(state(&tap_runtime).events, ["tap:pointer"]);

    let move_to = |x| {
        InputEvent::Pointer(PointerEvent::Move {
            pointer_id: Default::default(),
            kind: Default::default(),
            point: LayoutPoint::new(x, 40.0),
            modifiers: 0,
        })
    };
    runtime.handle_input(move_to(15.25), &ir, &layout)?;
    assert_eq!(runtime.runtime_state.gesture.target_node, Some(source));
    assert_eq!(state(&runtime).events, ["start:pointer", "update:pointer"]);
    assert_eq!(state(&runtime).update_deltas, [11.25]);

    // Unlike a paint replacement, retiring the semantic source cancels delivery.
    ir.nodes.get_mut(&root).unwrap().op =
        Op::Structural(StructuralOp::InteractionInert { stable_hash: 1 });
    runtime.reconcile_ir(&ir);
    runtime.handle_input(move_to(27.5), &ir, &layout)?;
    assert_eq!(state(&runtime).update_deltas, [11.25]);
    assert!(runtime.runtime_state.gesture.pressed_button.is_none());
    Ok(())
}

#[test]
fn boundary_only_drag_handler_does_not_take_pan_away_from_nested_scroll() -> Result<()> {
    let (mut ir, mut layout, _, source, _) = drag_tree();
    let Op::Semantics(source_semantics) = &mut ir.nodes.get_mut(&source).unwrap().op else {
        panic!("expected a semantic drag owner");
    };
    source_semantics.drag_payload = None;
    let scroll = WidgetId::explicit("drag.source.scroll");
    ir.add_node(
        scroll,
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
        Vec::new(),
    );
    ir.nodes.get_mut(&scroll).unwrap().parent = Some(source);
    ir.nodes.get_mut(&source).unwrap().children.push(scroll);
    layout.nodes.insert(
        scroll,
        LayoutNodeGeometry {
            rect: layout.nodes[&source].rect,
            content_size: LayoutSize::new(70.0, 150.0),
        },
    );
    let mut runtime = runtime()?;
    runtime.handle_input(
        InputEvent::Pointer(PointerEvent::Down {
            pointer_id: Default::default(),
            kind: Default::default(),
            point: LayoutPoint::new(20.0, 40.0),
            button: PointerButton::Primary,
            modifiers: 0,
        }),
        &ir,
        &layout,
    )?;
    runtime.handle_input(
        InputEvent::Pointer(PointerEvent::Move {
            pointer_id: Default::default(),
            kind: Default::default(),
            point: LayoutPoint::new(20.0, 20.0),
            modifiers: 0,
        }),
        &ir,
        &layout,
    )?;
    runtime.handle_input(
        InputEvent::Pointer(PointerEvent::Up {
            pointer_id: Default::default(),
            kind: Default::default(),
            point: LayoutPoint::new(20.0, 20.0),
            button: PointerButton::Primary,
            modifiers: 0,
        }),
        &ir,
        &layout,
    )?;
    assert_eq!(runtime.runtime_state.scroll.get_offset(scroll), 20.0);
    assert_eq!(state(&runtime).events, ["start:pointer", "end:pointer"]);
    Ok(())
}

#[test]
fn internal_drag_captures_the_stable_payload_owner_when_its_painted_child_is_replaced() -> Result<()>
{
    let (mut ir, mut layout, _, source, _) = drag_tree();
    let painted = WidgetId::explicit("drag.source.idle.paint");
    ir.add_node(
        painted,
        Op::Paint(fission_ir::PaintOp::DrawRect {
            fill: Some(fission_ir::op::Fill::Solid(fission_ir::op::Color::RED)),
            stroke: None,
            corner_radius: 0.0,
            shadow: None,
            corner_radii: None,
            border_sides: None,
        }),
        Vec::new(),
    );
    ir.nodes.get_mut(&painted).unwrap().parent = Some(source);
    ir.nodes.get_mut(&source).unwrap().children.push(painted);
    layout.nodes.insert(painted, layout.nodes[&source].clone());
    let mut runtime = runtime()?;
    runtime.handle_input(
        InputEvent::Pointer(PointerEvent::Down {
            pointer_id: Default::default(),
            kind: Default::default(),
            point: LayoutPoint::new(20.0, 20.0),
            button: PointerButton::Primary,
            modifiers: 0,
        }),
        &ir,
        &layout,
    )?;
    assert_eq!(runtime.runtime_state.gesture.target_node, Some(painted));
    runtime.handle_input(
        InputEvent::Pointer(PointerEvent::Move {
            pointer_id: Default::default(),
            kind: Default::default(),
            point: LayoutPoint::new(60.0, 20.0),
            modifiers: 0,
        }),
        &ir,
        &layout,
    )?;
    assert_eq!(runtime.runtime_state.gesture.target_node, Some(source));
    assert_eq!(
        runtime
            .runtime_state
            .gesture
            .drag_session
            .as_ref()
            .unwrap()
            .source_node,
        Some(source)
    );

    // The active panel may rebuild its paint, but the draggable itself remains.
    ir.nodes.remove(&painted);
    ir.nodes.get_mut(&source).unwrap().children.clear();
    layout.nodes.remove(&painted);
    runtime.reconcile_ir(&ir);
    assert!(runtime.runtime_state.gesture.drag_session.is_some());
    runtime.handle_input(
        InputEvent::Pointer(PointerEvent::Move {
            pointer_id: Default::default(),
            kind: Default::default(),
            point: LayoutPoint::new(150.0, 30.0),
            modifiers: 0,
        }),
        &ir,
        &layout,
    )?;
    assert!(runtime.runtime_state.gesture.drag_session.is_some());
    runtime.handle_input(
        InputEvent::Pointer(PointerEvent::Up {
            pointer_id: Default::default(),
            kind: Default::default(),
            point: LayoutPoint::new(150.0, 30.0),
            button: PointerButton::Primary,
            modifiers: 0,
        }),
        &ir,
        &layout,
    )?;
    assert!(state(&runtime)
        .events
        .contains(&"drop:internal:card-1".into()));
    Ok(())
}

#[test]
fn internal_drag_dispatches_drop_payload_and_drag_boundaries() -> Result<()> {
    let (ir, layout, _, _, _) = drag_tree();
    let mut runtime = runtime()?;
    let source_point = LayoutPoint::new(20.0, 20.0);
    let target_point = LayoutPoint::new(150.0, 30.0);

    runtime.handle_input(
        InputEvent::Pointer(PointerEvent::Down {
            pointer_id: Default::default(),
            kind: Default::default(),
            point: source_point,
            button: PointerButton::Primary,
            modifiers: 0,
        }),
        &ir,
        &layout,
    )?;
    runtime.handle_input(
        InputEvent::Pointer(PointerEvent::Move {
            pointer_id: Default::default(),
            kind: Default::default(),
            point: target_point,
            modifiers: 0,
        }),
        &ir,
        &layout,
    )?;
    runtime.handle_input(
        InputEvent::Pointer(PointerEvent::Up {
            pointer_id: Default::default(),
            kind: Default::default(),
            point: target_point,
            button: PointerButton::Primary,
            modifiers: 0,
        }),
        &ir,
        &layout,
    )?;

    assert_eq!(
        state(&runtime).events,
        vec![
            "enter:pointer",
            "start:pointer",
            "drop:internal:card-1",
            "end:pointer",
            "leave:pointer",
        ]
    );
    assert!(runtime.runtime_state.gesture.drag_session.is_none());
    Ok(())
}

#[test]
fn drag_leave_fires_when_internal_drag_moves_off_target() -> Result<()> {
    let (ir, layout, _, _, _) = drag_tree();
    let mut runtime = runtime()?;

    runtime.handle_input(
        InputEvent::Pointer(PointerEvent::Down {
            pointer_id: Default::default(),
            kind: Default::default(),
            point: LayoutPoint::new(20.0, 20.0),
            button: PointerButton::Primary,
            modifiers: 0,
        }),
        &ir,
        &layout,
    )?;
    runtime.handle_input(
        InputEvent::Pointer(PointerEvent::Move {
            pointer_id: Default::default(),
            kind: Default::default(),
            point: LayoutPoint::new(150.0, 30.0),
            modifiers: 0,
        }),
        &ir,
        &layout,
    )?;
    runtime.handle_input(
        InputEvent::Pointer(PointerEvent::Move {
            pointer_id: Default::default(),
            kind: Default::default(),
            point: LayoutPoint::new(245.0, 100.0),
            modifiers: 0,
        }),
        &ir,
        &layout,
    )?;

    assert!(state(&runtime).events.contains(&"enter:pointer".into()));
    assert!(state(&runtime).events.contains(&"leave:pointer".into()));
    Ok(())
}

#[test]
fn active_drag_is_cancelled_when_its_retained_subtree_becomes_interaction_inert() -> Result<()> {
    let (mut ir, layout, root, source, _) = drag_tree();
    let Op::Semantics(source_semantics) = &mut ir.nodes.get_mut(&source).unwrap().op else {
        panic!("drag source must be semantic");
    };
    source_semantics.actions.entries.push(action("update"));

    let mut runtime = runtime()?;
    let source_point = LayoutPoint::new(20.0, 20.0);
    let drag_point = LayoutPoint::new(150.0, 30.0);

    runtime.handle_input(
        InputEvent::Pointer(PointerEvent::Down {
            pointer_id: Default::default(),
            kind: Default::default(),
            point: source_point,
            button: PointerButton::Primary,
            modifiers: 0,
        }),
        &ir,
        &layout,
    )?;
    runtime.handle_input(
        InputEvent::Pointer(PointerEvent::Move {
            pointer_id: Default::default(),
            kind: Default::default(),
            point: drag_point,
            modifiers: 0,
        }),
        &ir,
        &layout,
    )?;

    assert_eq!(
        state(&runtime).events,
        vec!["enter:pointer", "start:pointer", "update:pointer"]
    );
    assert!(runtime.runtime_state.gesture.is_panning);
    assert!(runtime
        .runtime_state
        .gesture
        .drag_session
        .as_ref()
        .is_some_and(|session| session.target_node.is_some()));

    ir.nodes.get_mut(&root).unwrap().op =
        Op::Structural(StructuralOp::InteractionInert { stable_hash: 1 });
    runtime.reconcile_ir(&ir);

    assert!(!runtime.runtime_state.gesture.is_panning);
    assert!(runtime.runtime_state.gesture.start_point.is_none());
    assert!(runtime.runtime_state.gesture.last_point.is_none());
    assert!(runtime.runtime_state.gesture.target_node.is_none());
    assert!(runtime.runtime_state.gesture.dragging_payload.is_none());
    assert!(runtime.runtime_state.gesture.pressed_button.is_none());
    assert!(runtime.runtime_state.gesture.drag_session.is_none());
    assert!(runtime.runtime_state.interaction.pressed.is_empty());
    assert!(runtime.runtime_state.interaction.last_down_point.is_none());

    runtime.handle_input(
        InputEvent::Pointer(PointerEvent::Move {
            pointer_id: Default::default(),
            kind: Default::default(),
            point: LayoutPoint::new(45.0, 30.0),
            modifiers: 0,
        }),
        &ir,
        &layout,
    )?;
    runtime.handle_input(
        InputEvent::Pointer(PointerEvent::Up {
            pointer_id: Default::default(),
            kind: Default::default(),
            point: LayoutPoint::new(45.0, 30.0),
            button: PointerButton::Primary,
            modifiers: 0,
        }),
        &ir,
        &layout,
    )?;

    assert_eq!(
        state(&runtime).events,
        vec!["enter:pointer", "start:pointer", "update:pointer"],
        "the inert exit frame must receive no update, end, leave, or drop action"
    );
    Ok(())
}

#[test]
fn inert_drop_target_is_cleared_without_cancelling_its_active_drag_source() -> Result<()> {
    let (mut ir, mut layout, root, source, target) = drag_tree();
    let Op::Semantics(source_semantics) = &mut ir.nodes.get_mut(&source).unwrap().op else {
        panic!("drag source must be semantic");
    };
    source_semantics.actions.entries.push(action("update"));

    let mut runtime = runtime()?;
    runtime.handle_input(
        InputEvent::Pointer(PointerEvent::Down {
            pointer_id: Default::default(),
            kind: Default::default(),
            point: LayoutPoint::new(20.0, 20.0),
            button: PointerButton::Primary,
            modifiers: 0,
        }),
        &ir,
        &layout,
    )?;
    runtime.handle_input(
        InputEvent::Pointer(PointerEvent::Move {
            pointer_id: Default::default(),
            kind: Default::default(),
            point: LayoutPoint::new(150.0, 30.0),
            modifiers: 0,
        }),
        &ir,
        &layout,
    )?;

    assert_eq!(
        state(&runtime).events,
        vec!["enter:pointer", "start:pointer", "update:pointer"]
    );

    let inert_target = WidgetId::explicit("drag.target.exit");
    ir.add_node(
        inert_target,
        Op::Structural(StructuralOp::InteractionInert { stable_hash: 2 }),
        vec![target],
    );
    ir.nodes.get_mut(&inert_target).unwrap().parent = Some(root);
    ir.nodes.get_mut(&root).unwrap().children = vec![source, inert_target];
    layout.nodes.insert(
        inert_target,
        LayoutNodeGeometry {
            rect: LayoutRect::new(130.0, 10.0, 90.0, 70.0),
            content_size: LayoutSize::new(90.0, 70.0),
        },
    );

    runtime.reconcile_ir(&ir);

    let session = runtime
        .runtime_state
        .gesture
        .drag_session
        .as_ref()
        .expect("the active source keeps its drag session");
    assert_eq!(session.source_node, Some(source));
    assert!(session.target_node.is_none());
    assert!(session.target_identifier.is_none());
    assert!(runtime.runtime_state.gesture.is_panning);

    runtime.handle_input(
        InputEvent::Pointer(PointerEvent::Move {
            pointer_id: Default::default(),
            kind: Default::default(),
            point: LayoutPoint::new(160.0, 35.0),
            modifiers: 0,
        }),
        &ir,
        &layout,
    )?;
    runtime.handle_input(
        InputEvent::Pointer(PointerEvent::Up {
            pointer_id: Default::default(),
            kind: Default::default(),
            point: LayoutPoint::new(160.0, 35.0),
            button: PointerButton::Primary,
            modifiers: 0,
        }),
        &ir,
        &layout,
    )?;

    assert_eq!(
        state(&runtime).events,
        vec![
            "enter:pointer",
            "start:pointer",
            "update:pointer",
            "update:pointer",
            "end:pointer",
        ],
        "the inert target must receive neither leave nor drop while the active source continues"
    );
    assert!(runtime.runtime_state.gesture.drag_session.is_none());
    Ok(())
}

#[test]
fn external_file_drop_dispatches_paths_to_hovered_drop_target() -> Result<()> {
    let (ir, layout, _, _, _) = drag_tree();
    let mut runtime = runtime()?;
    let point = LayoutPoint::new(150.0, 30.0);

    runtime.handle_input(
        InputEvent::ExternalDrag(ExternalDragEvent::Hover {
            point,
            paths: vec!["/tmp/report.pdf".into()],
            modifiers: 0,
        }),
        &ir,
        &layout,
    )?;
    runtime.handle_input(
        InputEvent::ExternalDrag(ExternalDragEvent::Drop {
            point,
            paths: vec!["/tmp/report.pdf".into(), "/tmp/photo.png".into()],
            modifiers: 0,
        }),
        &ir,
        &layout,
    )?;

    assert_eq!(
        state(&runtime).events,
        vec![
            "enter:pointer",
            "drop:files:/tmp/report.pdf,/tmp/photo.png",
            "leave:pointer",
        ]
    );
    assert!(runtime.runtime_state.gesture.drag_session.is_none());
    Ok(())
}
