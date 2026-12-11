use fission_core::authoring::LoweringContext;
use fission_core::internal::{build_layout_tree, lower_widget};
use fission_core::ui::{Column, Container, Row};
use fission_core::{Env, RuntimeState, Widget, WidgetId};
use fission_ir::op::{AlignItems, FlexWrap};
use fission_layout::{LayoutEngine, LayoutRect, LayoutSize, LayoutSnapshot};

const FIRST: WidgetId = WidgetId::from_u128(10_001);
const SECOND: WidgetId = WidgetId::from_u128(10_002);
const THIRD: WidgetId = WidgetId::from_u128(10_003);

fn layout(widget: impl Into<Widget>) -> LayoutSnapshot {
    let runtime = RuntimeState::default();
    let env = Env::default();
    let mut lowering = LoweringContext::new(&env, &runtime, None, None);
    let root = lower_widget(&widget.into(), &mut lowering);
    lowering.set_root(root);
    let tree = build_layout_tree(lowering.ir(), &env);
    LayoutEngine::new()
        .compute_layout(&tree, root, LayoutSize::new(100.0, 100.0), &|_| 0.0)
        .expect("container margin layout")
}

fn cell(id: WidgetId, width: f32, height: f32, margin: [f32; 4]) -> Widget {
    Container {
        id: Some(id),
        ..Container::default()
            .width(width)
            .height(height)
            .margin(margin)
    }
    .into()
}

#[test]
fn a_row_gap_separates_the_outer_margins_of_adjacent_containers() {
    let snapshot = layout(
        Row::default()
            .gap(7.0)
            .align_items(AlignItems::Start)
            .children(vec![
                cell(FIRST, 20.0, 10.0, [5.0, 13.0, 0.0, 0.0]),
                cell(SECOND, 30.0, 10.0, [11.0, 3.0, 0.0, 0.0]),
            ]),
    );
    let first = snapshot.get_node_rect(FIRST).unwrap();
    let second = snapshot.get_node_rect(SECOND).unwrap();

    assert_eq!(first, LayoutRect::new(5.0, 0.0, 20.0, 10.0));
    assert_eq!(second, LayoutRect::new(56.0, 0.0, 30.0, 10.0));
    assert_eq!(second.x() - first.x() - first.width(), 13.0 + 7.0 + 11.0);
}

#[test]
fn a_column_gap_separates_the_outer_margins_of_adjacent_containers() {
    let snapshot = layout(
        Column::default()
            .gap(Some(7.0))
            .align_items(AlignItems::Start)
            .children(vec![
                cell(FIRST, 10.0, 20.0, [0.0, 0.0, 5.0, 13.0]),
                cell(SECOND, 10.0, 30.0, [0.0, 0.0, 11.0, 3.0]),
            ]),
    );
    let first = snapshot.get_node_rect(FIRST).unwrap();
    let second = snapshot.get_node_rect(SECOND).unwrap();

    assert_eq!(first, LayoutRect::new(0.0, 5.0, 10.0, 20.0));
    assert_eq!(second, LayoutRect::new(0.0, 56.0, 10.0, 30.0));
    assert_eq!(second.y() - first.y() - first.height(), 13.0 + 7.0 + 11.0);
}

#[test]
fn wrapping_row_accounts_for_margins_before_breaking_the_line() {
    for between in [0.0, 13.0] {
        let snapshot = layout(Row {
            wrap: FlexWrap::Wrap,
            ..Row::default()
                .gap(7.0)
                .line_gap(9.0)
                .align_items(AlignItems::Start)
                .children(vec![
                    cell(FIRST, 20.0, 10.0, [0.0, between, 0.0, 0.0]),
                    cell(SECOND, 30.0, 10.0, [0.0; 4]),
                    cell(THIRD, 30.0, 10.0, [0.0; 4]),
                ])
        });
        let third = snapshot.get_node_rect(THIRD).unwrap();

        // Without the first child's 13pt margin, all three fit in 94pt.
        let (x, y) = if between == 0.0 {
            (64.0, 0.0)
        } else {
            (0.0, 19.0)
        };
        assert_eq!(third, LayoutRect::new(x, y, 30.0, 10.0));
    }
}
