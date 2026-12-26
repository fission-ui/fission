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
    use crate::lowering::{build_layout_tree, LoweringContext};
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
    assert!(runtime
        .runtime_state
        .selectable_text
        .regions
        .values()
        .any(|region| region
            .selection
            .is_some_and(|selection| selection.base != selection.extent)));
}

mod selection_controls {
    use super::*;
    use crate::authoring::Lower;
    use crate::env::Env;
    use crate::lowering::{build_layout_tree, LoweringContext};
    use crate::ui::{
        Button, Column, Container, GestureDetector, Row, Scroll, SelectionRegion, SemanticsRegion,
        Spacer, Text, WidgetIdExt, ZStack,
    };

    #[derive(Debug, Default)]
    struct Activations(Vec<ActionId>);
    impl GlobalState for Activations {}

    const FAILED: ActionId = ActionId::from_u128(1);
    const PASSED: ActionId = ActionId::from_u128(2);
    const FIRST: ActionId = ActionId::from_u128(3);
    const SECOND: ActionId = ActionId::from_u128(4);
    const MOVE: ActionId = ActionId::from_u128(5);
    const END: ActionId = ActionId::from_u128(6);
    const CANCEL: ActionId = ActionId::from_u128(7);

    fn drag_detector(id: WidgetId, child: impl Into<crate::ui::Widget>) -> GestureDetector {
        let action = |id| {
            Some(ActionEnvelope {
                id,
                payload: vec![],
            })
        };
        GestureDetector {
            id: Some(id),
            on_drag_update: action(MOVE),
            on_drag_end: action(END),
            on_drag_cancel: action(CANCEL),
            ..GestureDetector::new(child)
        }
    }

    fn divider(id: WidgetId) -> SemanticsRegion {
        SemanticsRegion::new(drag_detector(
            id,
            Container::new(Spacer::default()).width(180.0).height(8.0),
        ))
        .role(Role::Separator)
    }

    fn vertical_split_divider(id: WidgetId) -> GestureDetector {
        // The visible rule, not the descriptive tooltip or the passive
        // separator, must be the initial hit. An empty spacer alone would
        // hit the detector directly and never test ancestor dispatch.
        let tooltip_trigger = SemanticsRegion::new(
            Container::new(ZStack {
                children: vec![Container::new(Spacer::default())
                    .width(8.0)
                    .height(160.0)
                    .bg(fission_ir::op::Color::BLACK)
                    .into()],
                ..Default::default()
            })
            .id(WidgetId::explicit("separator.tooltip-trigger")),
        )
        .id(WidgetId::explicit("separator.tooltip-semantics"))
        .described_by(vec![WidgetId::explicit("separator.tooltip")]);
        drag_detector(
            id,
            SemanticsRegion::new(tooltip_trigger).role(Role::Separator),
        )
    }

    struct Panel {
        runtime: Runtime,
        widget: Column,
    }

    impl Panel {
        fn new() -> Self {
            let button = |label: &str, id: ActionId, selectable| Button {
                id: Some(WidgetId::explicit(label)),
                child: Some(
                    Text {
                        id: Some(WidgetId::explicit(&format!("{label}.text"))),
                        selectable,
                        ..Text::new(label)
                    }
                    .into(),
                ),
                on_press: Some(ActionEnvelope {
                    id,
                    payload: vec![],
                }),
                width: Some(180.0),
                height: Some(48.0),
                ..Default::default()
            };
            let details = WidgetId::explicit("details");
            let widget = Column {
                children: vec![
                    button("Failed", FAILED, false).into(),
                    button("Passed", PASSED, false).into(),
                    SelectionRegion::new(Column {
                        children: vec![
                            button("First row", FIRST, true).into(),
                            button("Second row", SECOND, true).into(),
                        ],
                        ..Default::default()
                    })
                    .into(),
                    Scroll {
                        id: Some(details),
                        height: Some(48.0),
                        child: Some(
                            Column {
                                children: (0..8).map(|_| Text::new("Details").into()).collect(),
                                ..Default::default()
                            }
                            .into(),
                        ),
                        ..Default::default()
                    }
                    .into(),
                ],
                ..Default::default()
            };

            let mut runtime = Runtime::default()
                .with_global_state(Activations::default())
                .with_measurer(std::sync::Arc::new(SelectionTestMeasurer));
            for action in [FAILED, PASSED, FIRST, SECOND, MOVE, END, CANCEL] {
                runtime
                    .register_reducer::<Activations>(action, |log, action, _| {
                        log.0.push(action.id);
                        Ok(())
                    })
                    .unwrap();
            }

            Self { runtime, widget }
        }

        // Lower a fresh tree between physical events, including down and up.
        fn frame(&mut self) -> (CoreIR, LayoutSnapshot) {
            let env = Env::default();
            let mut lowering = LoweringContext::new(&env, &self.runtime.runtime_state, None, None);
            let root = self.widget.lower(&mut lowering);
            let mut ir = lowering.into_ir();
            ir.root = Some(root);
            self.runtime.reconcile_ir(&ir);
            let nodes = build_layout_tree(&ir, &env);
            let mut engine = fission_layout::LayoutEngine::new()
                .with_measurer(std::sync::Arc::new(SelectionTestMeasurer));
            engine.rebuild(&nodes).unwrap();
            let layout = engine
                .compute_layout(&nodes, root, LayoutSize::new(240.0, 280.0), &|_| 0.0)
                .unwrap();
            (ir, layout)
        }

        fn center(&mut self, id: WidgetId) -> LayoutPoint {
            let (_, layout) = self.frame();
            let rect = layout.get_node_rect(id).unwrap();
            LayoutPoint::new(
                rect.origin.x + rect.size.width / 2.0,
                rect.origin.y + rect.size.height / 2.0,
            )
        }

        fn send(&mut self, event: InputEvent) {
            let (ir, layout) = self.frame();
            self.runtime.handle_input(event, &ir, &layout).unwrap();
        }

        fn click(&mut self, label: &str) {
            let point = self.center(WidgetId::explicit(&format!("{label}.text")));
            for event in [pointer_move(point), down(point), up(point)] {
                self.send(event);
            }
        }

        fn activations(&self) -> &[ActionId] {
            &self.runtime.get_global_state::<Activations>().unwrap().0
        }
    }

    fn down(point: LayoutPoint) -> InputEvent {
        InputEvent::Pointer(PointerEvent::Down {
            pointer_id: PointerId::MOUSE,
            kind: PointerKind::Mouse,
            point,
            button: PointerButton::Primary,
            modifiers: 0,
        })
    }

    fn up(point: LayoutPoint) -> InputEvent {
        InputEvent::Pointer(PointerEvent::Up {
            pointer_id: PointerId::MOUSE,
            kind: PointerKind::Mouse,
            point,
            button: PointerButton::Primary,
            modifiers: 0,
        })
    }

    #[test]
    fn filter_clicks_work_after_scrolling_and_after_a_selectable_row_click() {
        let mut panel = Panel::new();
        let details = WidgetId::explicit("details");
        let point = panel.center(details);
        panel.send(InputEvent::Pointer(PointerEvent::Scroll {
            point,
            delta: LayoutPoint::new(0.0, 2000.0),
            delta_mode: Default::default(),
            phase: Default::default(),
            modifiers: 0,
        }));
        assert!(panel.runtime.runtime_state.scroll.get_offset(details) > 0.0);
        panel.click("Failed");
        panel.click("Passed");
        panel.click("Failed");
        assert_eq!(panel.activations(), [FAILED, PASSED, FAILED]);
        panel.click("First row");
        panel.click("Passed");
        assert_eq!(panel.activations(), [FAILED, PASSED, FAILED, FIRST, PASSED]);
    }

    #[test]
    fn a_region_does_not_redirect_control_presses_to_nearby_text() {
        let mut panel = Panel::new();
        let handle = WidgetId::explicit("separator.gesture");
        let text = Text {
            selectable: true,
            id: Some(WidgetId::explicit("details.label")),
            ..Text::new("Details")
        };
        let mut children = panel.widget.children.drain(..2).collect::<Vec<_>>();
        children.push(divider(handle).into());
        children.push(text.into());
        panel.widget.children = vec![SelectionRegion::new(Column {
            children,
            ..Default::default()
        })
        .into()];

        panel.click("Failed");
        panel.click("Passed");
        assert_eq!(panel.activations(), [FAILED, PASSED]);
        let from = panel.center(handle);
        let to = LayoutPoint::new(from.x, from.y + 12.0);
        panel.send(down(from));
        panel.send(pointer_move(to));
        panel.send(up(to));
        assert_eq!(panel.activations(), [FAILED, PASSED, MOVE, END]);
        assert!(panel
            .runtime
            .runtime_state
            .selectable_text
            .regions
            .values()
            .all(|s| s.selection.is_none()));
    }

    #[test]
    fn separator_keeps_its_drag_when_the_first_move_lands_on_a_custom_pane() {
        assert_separator_capture(false);
    }

    #[test]
    fn painted_separator_keeps_horizontal_drag_when_the_first_move_enters_a_custom_pane() {
        assert_separator_capture(true);
    }

    fn assert_separator_capture(horizontal_drag: bool) {
        let mut panel = Panel::new();
        let handle = WidgetId::explicit("separator.gesture");
        let area = WidgetId::explicit("custom.pane");
        let pane = Container {
            id: Some(area),
            ..Container::new(Spacer::default()).width(180.0).height(160.0)
        };
        let next_control = panel.widget.children.remove(1);
        panel.widget.children = if horizontal_drag {
            vec![
                Row {
                    children: vec![vertical_split_divider(handle).into(), pane.into()],
                    ..Default::default()
                }
                .into(),
                next_control,
            ]
        } else {
            vec![divider(handle).into(), pane.into(), next_control]
        };
        let from = panel.center(handle);
        let moves: Vec<_> = if horizontal_drag {
            (1..=8)
                .map(|step| LayoutPoint::new(from.x + step as f32 * 10.0, from.y))
                .collect()
        } else {
            vec![
                LayoutPoint::new(from.x, from.y + 7.0),
                LayoutPoint::new(from.x, from.y + 80.0),
            ]
        };
        let to = *moves.last().unwrap();
        let button = panel.center(WidgetId::explicit("Passed.text"));
        let recorder = Arc::new(PointerRecorder::default());

        // Record the initial hit path as well as the owner selected from that
        // path. A later capture failure is only actionable once we know the
        // press actually reached the detector ancestor.
        let (mut ir, layout) = panel.frame();
        ir.custom_render_objects
            .insert(area, Arc::new(RenderObjectHolder(recorder.clone())));
        let hit = crate::hit_test::hit_test_with_viewports(
            &ir,
            &layout,
            &panel.runtime.runtime_state.scroll,
            &panel.runtime.runtime_state.viewport,
            from,
        )
        .expect("the divider center should hit a widget");
        let mut hit_path = Vec::new();
        let mut current = Some(hit);
        while let Some(node_id) = current {
            hit_path.push(node_id);
            current = ir.nodes.get(&node_id).and_then(|node| node.parent);
        }
        assert!(
            hit_path.contains(&handle),
            "divider hit path {hit_path:?} must include detector {handle:?}"
        );
        let separator_index = hit_path
            .iter()
            .position(|node_id| {
                matches!(
                    ir.nodes.get(node_id).map(|node| &node.op),
                    Some(Op::Semantics(semantics)) if semantics.role == Role::Separator
                )
            })
            .expect("the hit path should contain the separator semantics");
        let detector_index = hit_path
            .iter()
            .position(|node_id| *node_id == handle)
            .expect("the hit path should contain the drag detector");
        assert_eq!(
            separator_index < detector_index,
            horizontal_drag,
            "unexpected nesting of the separator and drag detector: {hit_path:?}"
        );
        panel
            .runtime
            .handle_input(down(from), &ir, &layout)
            .unwrap();
        assert_eq!(
            panel.runtime.runtime_state.interaction.gesture_drag_owner,
            Some(handle),
            "the initial hit path must select the enclosing drag detector"
        );
        assert!(recorder.0.lock().unwrap().is_empty());

        let mut send = |event| {
            let (mut ir, layout) = panel.frame();
            ir.custom_render_objects
                .insert(area, Arc::new(RenderObjectHolder(recorder.clone())));
            panel.runtime.handle_input(event, &ir, &layout).unwrap();
        };
        for &point in &moves {
            send(pointer_move(point));
        }
        send(up(to));
        assert!(recorder.0.lock().unwrap().is_empty());
        send(pointer_move(to));
        assert_eq!(recorder.0.lock().unwrap().as_slice(), ["move"]);
        // A release off the button without an intervening move must also
        // clear the press. The next click must not finish the old sequence.
        send(down(button));
        send(up(to));
        assert_eq!(recorder.0.lock().unwrap().as_slice(), ["move"]);
        assert!(panel.runtime.runtime_state.gesture.pressed_button.is_none());
        let mut expected = vec![MOVE; moves.len()];
        expected.push(END);
        assert_eq!(panel.activations(), expected);
        panel.click("Passed");
        expected.push(PASSED);
        assert_eq!(panel.activations(), expected);
    }

    #[test]
    fn only_the_pressing_pointer_can_move_or_cancel_a_divider() {
        let mut panel = Panel::new();
        let id = WidgetId::explicit("divider");
        panel.widget.children.insert(0, divider(id).into());
        let from = panel.center(id);
        let to = LayoutPoint::new(from.x, from.y + 35.0);
        let other = PointerId::contact(1);
        panel.send(down(from));
        panel.send(InputEvent::Pointer(PointerEvent::Move {
            pointer_id: other,
            kind: PointerKind::Touch,
            point: to,
            modifiers: 0,
        }));
        assert!(panel.activations().is_empty());
        panel.send(pointer_move(to));
        let cancel = |pointer_id, kind| {
            InputEvent::Pointer(PointerEvent::Cancel {
                pointer_id,
                kind,
                point: to,
                modifiers: 0,
            })
        };
        panel.send(cancel(other, PointerKind::Touch));
        assert_eq!(panel.activations(), [MOVE]);
        panel.send(cancel(PointerId::MOUSE, PointerKind::Mouse));
        panel.click("Failed");
        assert_eq!(panel.activations(), [MOVE, CANCEL, FAILED]);
    }

    #[test]
    fn dragging_across_row_buttons_selects_text_without_activating_either() {
        let mut panel = Panel::new();
        let first = WidgetId::explicit("First row.text");
        let second = WidgetId::explicit("Second row.text");
        let start = panel.center(first);
        let end = panel.center(second);
        panel.send(down(start));
        panel.send(pointer_move(end));
        panel.send(up(end));
        for label in [first, second] {
            assert!(panel
                .runtime
                .runtime_state
                .selectable_text
                .selection_range(label)
                .is_some());
        }
        panel.click("Failed");
        assert_eq!(panel.activations(), [FAILED]);
    }

    #[test]
    fn cancelled_row_press_does_not_consume_the_next_filter_click() {
        let mut panel = Panel::new();
        let point = panel.center(WidgetId::explicit("First row.text"));
        panel.send(down(point));
        panel.send(InputEvent::Pointer(PointerEvent::Cancel {
            pointer_id: PointerId::MOUSE,
            kind: PointerKind::Mouse,
            point,
            modifiers: 0,
        }));
        assert!(panel.runtime.runtime_state.gesture.pressed_button.is_none());
        panel.click("Passed");
        assert_eq!(panel.activations(), [PASSED]);
    }

    #[test]
    fn extra_press_on_a_row_cannot_steal_an_existing_control_gesture() {
        let mut panel = Panel::new();
        let filter = panel.center(WidgetId::explicit("Passed.text"));
        let row = panel.center(WidgetId::explicit("First row.text"));
        panel.send(down(filter));
        panel.send(down(row));
        assert!(panel
            .runtime
            .runtime_state
            .selectable_text
            .regions
            .values()
            .all(|region| !region.selecting));
        panel.send(up(filter));
        panel.click("Second row");
        assert_eq!(panel.activations(), [PASSED, SECOND]);
    }
}

#[test]
fn pointer_click_dispatches_through_nested_lazy_columns() {
    use crate::action::{ActionEnvelope, ActionId};
    use crate::authoring::Lower;
    use crate::env::{Env, RuntimeState};
    use crate::event::{InputEvent, PointerButton, PointerEvent};
    use crate::lowering::{build_layout_tree, LoweringContext};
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
            child: Some(Text::new("group/one").into()),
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
    assert!(runtime
        .custom_pointer_captures
        .contains_key(&PointerId::MOUSE));

    let (motion, scroll) = runtime
        .handle_input_with_scroll_outcome(pointer_move(point), &ir, &layout)
        .unwrap();
    assert!(motion.custom_render_object_handled);
    assert!(motion.requires_build);
    assert_eq!(scroll, crate::internal::ScrollUpdate::None);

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
    assert_eq!(&*recorder.0.lock().unwrap(), &["down", "move", "cancel"]);
}
