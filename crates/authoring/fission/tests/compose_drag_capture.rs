//! Exercise scoped Compose drag registration with two independent dividers.

use fission::prelude::*;
use fission_core::authoring::{BuildCtx, LoweringContext};
use fission_core::event::{InputEvent, PointerButton, PointerEvent, PointerId, PointerKind};
use fission_core::internal::{build_layout_tree, lower_widget};
use fission_core::{build, ActionEnvelope, ActionId, ActionInput, Runtime, View};
use fission_ir::{ActionTrigger, CoreIR, Op};
use fission_layout::{LayoutEngine, LayoutSnapshot};
use serde::{Deserialize, Serialize};

const FIRST_WIDTH: f32 = 331.5;
const HANDLE_WIDTH: f32 = 8.0;
const PANE_HEIGHT: f32 = 220.0;
const VIEW_WIDTH: f32 = 720.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum Split {
    Panes,
    Footer,
}

#[derive(Clone, Debug, Default)]
struct SplitState {
    extra_width: f32,
    events: Vec<(Split, f32, f32)>,
}
impl GlobalState for SplitState {}

fission_component! {
    Divider<SplitState> {
        split: Split,
        extent: f32,
        identifier: String,
    } |divider, _state, _cx| {
        let horizontal = divider.split == Split::Panes;
        let width = if horizontal { HANDLE_WIDTH } else { VIEW_WIDTH };
        let height = if horizontal { PANE_HEIGHT } else { HANDLE_WIDTH };
    } =>
        SemanticsRegion(
            child: Some(
                Container(
                    GestureDetector(
                        id: Some(WidgetId::explicit(&format!("{}.gesture", divider.identifier))),
                        on_drag_update: |handle, state, cx| {
                            if let Some((_, _, dx, dy)) = cx.input.as_pointer() {
                                let delta = if handle.split == Split::Panes { dx } else { dy };
                                state.events.push((handle.split, handle.extent, delta));
                                if handle.split == Split::Panes {
                                    state.extra_width += delta;
                                }
                            }
                        },
                        child: Container(Center(
                            Container(Spacer())
                                .width(if horizontal { 1.0 } else { VIEW_WIDTH })
                                .height(if horizontal { PANE_HEIGHT } else { 1.0 })
                                .bg(Color::BLUE),
                        ))
                            .width(width)
                            .height(height)
                            .bg(Color::TRANSPARENT),
                    )
                    .semantics_identifier(format!("{}.drag", divider.identifier)),
                )
                .width(width)
                .height(height)
                .flex_shrink(0.0),
            ),
        )
        .identifier(divider.identifier.clone())
        .role(Role::Separator)
        .orientation(if horizontal {
            SemanticOrientation::Vertical
        } else {
            SemanticOrientation::Horizontal
        })
        .range(0.2, 0.8, 0.5)
}

fission_component! {
    SplitView<SplitState> |_split, state, _cx| =>
        Column(
            children: [
                Row(
                    children: [
                        Container(Spacer(), id: first_pane())
                            .width(FIRST_WIDTH + state.extra_width)
                            .height(PANE_HEIGHT)
                            .bg(Color::WHITE),
                        Divider(Split::Panes, VIEW_WIDTH, "split.panes".into(), key: "size-panes"),
                        Container(Spacer())
                            .height(PANE_HEIGHT)
                            .flex_grow(1.0)
                            .bg(Color::WHITE),
                    ],
                ),
                Divider(Split::Footer, PANE_HEIGHT, "split.footer".into(), key: "size-footer"),
            ],
        )
}

fn first_pane() -> WidgetId {
    WidgetId::explicit("split.first-pane")
}

fn rebuild(
    runtime: &mut Runtime,
    engine: &mut LayoutEngine,
    previous_layout: Option<&LayoutSnapshot>,
) -> (CoreIR, LayoutSnapshot) {
    let env = Env::default();
    let mut context = BuildCtx::<SplitState>::new();
    let widget: Widget = {
        let state = runtime.get_app_state::<SplitState>().expect("split state");
        let view = View::new(state, &runtime.runtime_state, &env, previous_layout);
        build::enter(&mut context, &view, || SplitView.into())
    };
    runtime.clear_reducers();
    runtime.absorb_registry(context.registry);

    let mut lowering = LoweringContext::new(&env, &runtime.runtime_state, None, previous_layout);
    let root = lower_widget(&widget, &mut lowering);
    lowering.set_root(root);
    let ir = lowering.into_ir();
    runtime.reconcile_ir(&ir);
    let tree = build_layout_tree(&ir, &env);
    let layout = engine
        .compute_layout(&tree, root, LayoutSize::new(VIEW_WIDTH, 300.0), &|_| 0.0)
        .expect("divider layout");
    runtime.post_layout_hook(&ir, &layout);
    (ir, layout)
}

fn drag_action(ir: &CoreIR, name: &str) -> (WidgetId, ActionEnvelope) {
    let (id, semantics) = ir
        .nodes
        .iter()
        .find_map(|(&id, node)| match &node.op {
            Op::Semantics(value) if value.identifier.as_deref() == Some(name) => Some((id, value)),
            _ => None,
        })
        .expect("divider dragged by its semantic frame");
    let entry = semantics
        .actions
        .entries
        .iter()
        .find(|entry| entry.trigger == ActionTrigger::DragUpdate)
        .expect("on_drag_update registered");
    (
        id,
        ActionEnvelope {
            id: ActionId::from_u128(entry.action_id),
            payload: entry
                .payload_data
                .clone()
                .expect("scoped Compose action payload"),
        },
    )
}

#[test]
fn scoped_drag_envelope_reaches_the_correct_legacy_compose_handler_after_rebuild() {
    let mut runtime = Runtime::default().with_global_state(SplitState::default());
    let mut engine = LayoutEngine::new();
    let (ir, layout) = rebuild(&mut runtime, &mut engine, None);
    let (pane, action) = drag_action(&ir, "split.panes.drag");
    let (footer, footer_action) = drag_action(&ir, "split.footer.drag");
    assert_ne!(pane, footer);
    assert_ne!(action.id, footer_action.id);

    let (rebuilt, _) = rebuild(&mut runtime, &mut engine, Some(&layout));
    let (current_pane, current_action) = drag_action(&rebuilt, "split.panes.drag");
    assert_eq!(current_pane, pane);
    assert_eq!(current_action.id, action.id);
    // The previously emitted action is still live; only retiring the control
    // should invalidate its captured props/incarnation.
    runtime
        .dispatch_with_input(
            action,
            pane,
            &ActionInput::Pointer {
                x: 360.0,
                y: 80.0,
                delta_x: 7.0,
                delta_y: 1.0,
            },
        )
        .expect("dispatch scoped drag envelope");

    let state = runtime.get_app_state::<SplitState>().unwrap();
    assert_eq!(state.events, [(Split::Panes, VIEW_WIDTH, 7.0)]);
    assert_eq!(state.extra_width, 7.0);
}

#[test]
fn legacy_compose_divider_keeps_its_drag_through_twelve_rebuilds() {
    let mut runtime = Runtime::default().with_global_state(SplitState::default());
    let mut engine = LayoutEngine::new();
    let (mut ir, mut layout) = rebuild(&mut runtime, &mut engine, None);
    let (pane, action) = drag_action(&ir, "split.panes.drag");
    let (footer, footer_action) = drag_action(&ir, "split.footer.drag");
    assert_ne!(pane, footer);
    assert_ne!(action.id, footer_action.id);
    let bounds = layout.get_node_rect(pane).expect("drag target bounds");
    assert_eq!(bounds.width(), HANDLE_WIDTH);
    let start = LayoutPoint::new(
        bounds.x() + bounds.width() / 2.0,
        bounds.y() + bounds.height() / 2.0,
    );
    runtime
        .handle_input(
            InputEvent::Pointer(PointerEvent::Down {
                pointer_id: PointerId::MOUSE,
                kind: PointerKind::Mouse,
                point: start,
                button: PointerButton::Primary,
                modifiers: 0,
            }),
            &ir,
            &layout,
        )
        .expect("divider pointer down");

    (ir, layout) = rebuild(&mut runtime, &mut engine, Some(&layout));
    let mut previous_x = start.x;
    for step in 1..=12 {
        let point = LayoutPoint::new(start.x + 80.0 * step as f32 / 12.0, start.y);
        runtime
            .handle_input(
                InputEvent::Pointer(PointerEvent::Move {
                    pointer_id: PointerId::MOUSE,
                    kind: PointerKind::Mouse,
                    point,
                    modifiers: 0,
                }),
                &ir,
                &layout,
            )
            .expect("divider pointer move");

        let state = runtime.get_app_state::<SplitState>().unwrap();
        assert_eq!(state.events.len(), step, "step {step} should dispatch once");
        assert_eq!(
            state.events[step - 1],
            (Split::Panes, VIEW_WIDTH, point.x - previous_x)
        );
        previous_x = point.x;

        (ir, layout) = rebuild(&mut runtime, &mut engine, Some(&layout));
        let (current_id, current_action) = drag_action(&ir, "split.panes.drag");
        assert_eq!(
            current_id, pane,
            "frame {step} replaced the captured divider"
        );
        assert_eq!(current_action.id, action.id);
        let width = layout
            .get_node_rect(first_pane())
            .expect("first pane")
            .width();
        assert!(
            (width - (FIRST_WIDTH + point.x - start.x)).abs() < 0.01,
            "frame {step} did not resize the first pane: width = {width}"
        );
    }

    runtime
        .handle_input(
            InputEvent::Pointer(PointerEvent::Up {
                pointer_id: PointerId::MOUSE,
                kind: PointerKind::Mouse,
                point: LayoutPoint::new(previous_x, start.y),
                button: PointerButton::Primary,
                modifiers: 0,
            }),
            &ir,
            &layout,
        )
        .expect("divider pointer up");
    assert_eq!(
        runtime.get_app_state::<SplitState>().unwrap().events.len(),
        12
    );
    assert!((layout.get_node_rect(first_pane()).unwrap().width() - 411.5).abs() < 0.01);
}
