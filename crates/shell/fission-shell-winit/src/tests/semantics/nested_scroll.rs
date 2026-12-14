//! Selection belongs to the row. Visibility belongs to the current viewport.

use crate::live_test_interaction::{build_get_tree_response, handle_pointer_selector};
use crate::pipeline::Pipeline;
use fission_core::event::{InputEvent, PointerButton, PointerEvent};
use fission_core::ui::{Button, Column, Container, Scroll, Spacer, Text};
use fission_core::{
    internal, ActionEnvelope, ActionId, Env, GlobalState, Runtime, ScrollAlignment, ScrollAxis,
    ScrollBehavior, ScrollIntoViewRequest, WidgetId,
};
use fission_ir::{Role, Semantics};
use fission_layout::{LayoutEngine, LayoutPoint, LayoutSize};
use fission_test_driver::{SelectorQuery, TestResponse, VisibilityState};

const LAST: u8 = 23;
const ROW_HEIGHT: f32 = 38.0;
const VIEWPORT_HEIGHT: f32 = 187.0;

#[derive(Debug, Default)]
struct Selection(u8);
impl GlobalState for Selection {}

fn list_id() -> WidgetId {
    WidgetId::explicit("choices.list")
}

fn row_id(index: u8) -> WidgetId {
    WidgetId::explicit(&format!("row.{index}"))
}

fn choice(index: u8) -> String {
    format!("choice.{index}")
}

fn select() -> ActionId {
    ActionId::from_name("tests::select_choice")
}

fn frame(runtime: &mut Runtime) -> Pipeline {
    let selected = runtime.get_global_state::<Selection>().unwrap().0;
    let rows = Column {
        children: (0..=LAST)
            .map(|index| {
                let button = Button {
                    id: Some(WidgetId::explicit(&choice(index))),
                    width: Some(672.0),
                    height: Some(ROW_HEIGHT),
                    child: Some(Text::new(format!("Choice {index}")).into()),
                    semantics: Some(Semantics {
                        identifier: Some(choice(index)),
                        role: Role::Button,
                        selected: Some(index == selected),
                        focusable: true,
                        ..Default::default()
                    }),
                    on_press: Some(ActionEnvelope {
                        id: select(),
                        payload: vec![index],
                    }),
                    ..Default::default()
                };
                // Reveal the measured row, not its semantic button.
                Container {
                    id: Some(row_id(index)),
                    ..Container::new(button)
                }
                .into()
            })
            .collect(),
        ..Default::default()
    };
    let list = Scroll {
        id: Some(list_id()),
        semantic_label: Some("Choices".into()),
        width: Some(680.0),
        height: Some(VIEWPORT_HEIGHT),
        show_scrollbar: true,
        child: Some(rows.into()),
        ..Default::default()
    };
    let body = Scroll {
        semantic_label: Some("Options".into()),
        width: Some(688.0),
        height: Some(300.0),
        show_scrollbar: true,
        child: Some(
            Column {
                children: vec![
                    Spacer {
                        height: Some(78.0),
                        ..Default::default()
                    }
                    .into(),
                    list.into(),
                    Spacer {
                        height: Some(150.0),
                        ..Default::default()
                    }
                    .into(),
                ],
                ..Default::default()
            }
            .into(),
        ),
        ..Default::default()
    };
    let widget = Container::new(body).padding([56.0, 0.0, 104.46, 0.0]);
    let mut env = Env::default();
    env.viewport_size = LayoutSize::new(800.0, 600.0);
    let mut cx = internal::LoweringContext::new(&env, &runtime.runtime_state, None, None);
    let root = internal::lower_widget(&widget.into(), &mut cx);
    cx.set_root(root);
    let ir = cx.into_ir();
    runtime.reconcile_ir(&ir);
    let tree = internal::build_layout_tree(&ir, &env);
    let mut engine = LayoutEngine::new();
    engine.rebuild(&tree).unwrap();
    let layout = engine
        .compute_layout(&tree, root, env.viewport_size, &|_| 0.0)
        .unwrap();
    runtime.post_layout_hook(&ir, &layout);
    let mut pipeline = Pipeline::new();
    pipeline.prev_ir = Some(ir);
    pipeline.last_snapshot = Some(layout);
    pipeline
}

fn click(runtime: &mut Runtime, pipeline: &Pipeline, index: u8) -> Pipeline {
    let query = SelectorQuery::semantic_identifier(choice(index));
    let response = handle_pointer_selector(&query, runtime, pipeline, PointerButton::Primary, true);
    assert!(matches!(response, TestResponse::Ok {}), "{response:?}");
    assert_eq!(runtime.get_global_state::<Selection>().unwrap().0, index);
    runtime.queue_scroll_into_view(ScrollIntoViewRequest {
        target: row_id(index),
        container: Some(list_id()),
        axis: ScrollAxis::Vertical,
        alignment: ScrollAlignment::Nearest,
        padding: [0.0, 0.0, 4.0, 4.0],
        behavior: ScrollBehavior::Instant,
        if_needed: true,
    });
    let next = frame(runtime);
    let layout = next.last_snapshot.as_ref().unwrap();
    assert!(layout.get_node_geometry(row_id(index)).is_some());
    next
}

fn wheel(runtime: &mut Runtime, pipeline: &Pipeline, delta: f32) {
    runtime
        .handle_input(
            InputEvent::Pointer(PointerEvent::Scroll {
                point: LayoutPoint::new(392.0, 276.0),
                delta: LayoutPoint::new(0.0, delta),
                delta_mode: Default::default(),
                phase: Default::default(),
                modifiers: 0,
            }),
            pipeline.prev_ir.as_ref().unwrap(),
            pipeline.last_snapshot.as_ref().unwrap(),
        )
        .unwrap();
}

#[test]
fn nested_scroll_keeps_the_visible_row_when_reselecting_and_clips_it_when_scrolled_out() {
    use VisibilityState::{FullyVisible, Hidden};

    let mut runtime = Runtime::default().with_global_state(Selection::default());
    runtime
        .register_reducer::<Selection>(select(), |state, action, _| {
            state.0 = action.payload[0];
            Ok(())
        })
        .unwrap();

    let check = |runtime: &Runtime, pipeline: &Pipeline, index: u8, selected, visibility| {
        let TestResponse::Tree { nodes } = build_get_tree_response(pipeline, runtime) else {
            panic!("expected a semantic tree");
        };
        let id = choice(index);
        let mut matches = nodes
            .iter()
            .filter(|node| node.identifier.as_ref() == Some(&id));
        let row = matches.next().unwrap_or_else(|| panic!("missing {id}"));
        assert!(matches.next().is_none(), "duplicate {id}");
        assert_eq!(row.role, "Button");
        assert_eq!(row.selected, Some(selected));
        assert_eq!(row.visibility, visibility, "choice {index}: {row:?}");
        assert_eq!(row.logical_bounds.x, 56.0);
        assert_eq!(row.logical_bounds.width, 672.0);
        assert_eq!(row.logical_bounds.height, ROW_HEIGHT);
        assert!((row.logical_bounds.y - (182.46 + f32::from(index) * ROW_HEIGHT)).abs() < 0.01);
        if visibility == Hidden {
            assert_eq!(row.visible_bounds, None);
            assert_eq!((row.x, row.y, row.width, row.height), (0.0, 0.0, 0.0, 0.0));
        } else {
            let bounds = row.visible_bounds.unwrap();
            assert!((bounds.height - ROW_HEIGHT).abs() < 0.01);
            assert!(
                (bounds.y
                    - (row.logical_bounds.y - runtime.runtime_state.scroll.get_offset(list_id())))
                .abs()
                    < 0.01
            );
        }
    };

    let pipeline = frame(&mut runtime);
    check(&runtime, &pipeline, 0, true, FullyVisible);
    check(&runtime, &pipeline, LAST, false, Hidden);
    let pipeline = click(&mut runtime, &pipeline, 1);
    check(&runtime, &pipeline, 0, false, FullyVisible);
    check(&runtime, &pipeline, 1, true, FullyVisible);

    let pipeline = click(&mut runtime, &pipeline, 0);
    check(&runtime, &pipeline, 0, true, FullyVisible);
    wheel(&mut runtime, &pipeline, 420.0);
    wheel(&mut runtime, &pipeline, 420.0);
    check(&runtime, &pipeline, 0, true, Hidden);
    check(&runtime, &pipeline, LAST, false, FullyVisible);
    let pipeline = click(&mut runtime, &pipeline, LAST);
    check(&runtime, &pipeline, LAST, true, FullyVisible);
    check(&runtime, &pipeline, 0, false, Hidden);

    wheel(&mut runtime, &pipeline, -420.0);
    wheel(&mut runtime, &pipeline, -420.0);
    check(&runtime, &pipeline, 0, false, FullyVisible);
    check(&runtime, &pipeline, LAST, true, Hidden);
}
