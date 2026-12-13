use super::node;
use crate::{LayoutEngine, LayoutInputNode, LayoutRect, LayoutSize};
use fission_ir::op::{AlignItems, BoxStyle, FlexDirection, FlexWrap, JustifyContent, Length};
use fission_ir::{LayoutOp, WidgetId};

const ROOT: WidgetId = WidgetId::from_u128(10_000);
const FIRST: WidgetId = WidgetId::from_u128(10_001);
const SECOND: WidgetId = WidgetId::from_u128(10_002);
const THIRD: WidgetId = WidgetId::from_u128(10_003);

fn flex(
    direction: FlexDirection,
    wrap: FlexWrap,
    children: Vec<WidgetId>,
    padding: [f32; 4],
    gap: f32,
) -> LayoutInputNode {
    node(
        ROOT,
        None,
        children,
        LayoutOp::Flex {
            direction,
            wrap,
            padding,
            gap: Some(gap),
            line_gap: Some(5.0),
            align_items: AlignItems::Start,
            justify_content: JustifyContent::Start,
            flex_grow: 0.0,
            flex_shrink: 1.0,
        },
    )
}

fn item(id: WidgetId, style: BoxStyle, grow: f32) -> LayoutInputNode {
    node(
        id,
        Some(ROOT),
        vec![],
        LayoutOp::StyledBox {
            style,
            flex_grow: grow,
            flex_shrink: 1.0,
        },
    )
}

fn dimensions(width: f32, height: f32) -> BoxStyle {
    BoxStyle {
        width: Some(Length::points(width)),
        height: Some(Length::points(height)),
        ..Default::default()
    }
}

#[test]
fn grow_redistributes_space_past_a_capped_container() {
    // The first item is a typed Container-style box, not shorthand flex.
    // Percentages are relative to the containing row, never the child's share.
    for (width, cap, first, second) in [
        (1620.0, Length::points(500.0), 500.0, 1100.0),
        (400.0, Length::percent(30.0), 120.0, 260.0),
    ] {
        let nodes = [
            flex(
                FlexDirection::Row,
                FlexWrap::NoWrap,
                vec![FIRST, SECOND],
                [0.0; 4],
                20.0,
            ),
            item(
                FIRST,
                BoxStyle {
                    max_width: Some(cap),
                    ..dimensions(40.0, 20.0)
                },
                1.0,
            ),
            item(SECOND, dimensions(40.0, 20.0), 1.0),
        ];
        let snapshot = LayoutEngine::new()
            .compute_layout(&nodes, ROOT, LayoutSize::new(width, 90.0), &|_| 0.0)
            .expect("capped flex layout");

        assert_eq!(
            snapshot.nodes[&FIRST].rect,
            LayoutRect::new(0.0, 0.0, first, 20.0)
        );
        assert_eq!(
            snapshot.nodes[&SECOND].rect,
            LayoutRect::new(first + 20.0, 0.0, second, 20.0)
        );
    }
}

#[test]
fn wrapped_rows_grow_each_line_after_packing_intrinsic_bases() {
    let nodes = [
        flex(
            FlexDirection::Row,
            FlexWrap::Wrap,
            vec![FIRST, SECOND, THIRD],
            [5.0, 5.0, 0.0, 0.0],
            10.0,
        ),
        item(FIRST, dimensions(100.0, 20.0), 1.0),
        item(SECOND, dimensions(100.0, 30.0), 1.0),
        item(THIRD, dimensions(100.0, 25.0), 1.0),
    ];
    let snapshot = LayoutEngine::new()
        .compute_layout(&nodes, ROOT, LayoutSize::new(240.0, 100.0), &|_| 0.0)
        .expect("wrapped rows");

    assert_eq!(
        snapshot.nodes[&FIRST].rect,
        LayoutRect::new(5.0, 0.0, 110.0, 20.0)
    );
    assert_eq!(
        snapshot.nodes[&SECOND].rect,
        LayoutRect::new(125.0, 0.0, 110.0, 30.0)
    );
    assert_eq!(
        snapshot.nodes[&THIRD].rect,
        LayoutRect::new(5.0, 35.0, 230.0, 25.0)
    );
}

#[test]
fn wrapped_columns_redistribute_grow_on_the_vertical_axis() {
    let nodes = [
        flex(
            FlexDirection::Column,
            FlexWrap::Wrap,
            vec![FIRST, SECOND, THIRD],
            [0.0; 4],
            10.0,
        ),
        item(
            FIRST,
            BoxStyle {
                max_height: Some(Length::points(105.0)),
                ..dimensions(20.0, 100.0)
            },
            1.0,
        ),
        item(SECOND, dimensions(20.0, 100.0), 1.0),
        item(THIRD, dimensions(20.0, 100.0), 1.0),
    ];
    let snapshot = LayoutEngine::new()
        .compute_layout(&nodes, ROOT, LayoutSize::new(80.0, 230.0), &|_| 0.0)
        .expect("wrapped columns");

    assert_eq!(
        snapshot.nodes[&FIRST].rect,
        LayoutRect::new(0.0, 0.0, 20.0, 105.0)
    );
    assert_eq!(
        snapshot.nodes[&SECOND].rect,
        LayoutRect::new(0.0, 115.0, 20.0, 115.0)
    );
    assert_eq!(
        snapshot.nodes[&THIRD].rect,
        LayoutRect::new(25.0, 0.0, 20.0, 230.0)
    );
}

#[test]
fn oversized_wrapped_items_respect_their_shrink_factor_and_floor() {
    for (shrink, minimum, expected) in [(1.0, 0.0, 100.0), (1.0, 120.0, 120.0), (0.0, 0.0, 180.0)] {
        let mut content = item(THIRD, dimensions(180.0, 20.0), 0.0);
        content.parent_id = Some(FIRST);
        let nodes = [
            flex(
                FlexDirection::Row,
                FlexWrap::Wrap,
                vec![FIRST, SECOND],
                [0.0; 4],
                10.0,
            ),
            node(
                FIRST,
                Some(ROOT),
                vec![THIRD],
                LayoutOp::Box {
                    width: None,
                    height: Some(20.0),
                    min_width: Some(minimum),
                    max_width: None,
                    min_height: None,
                    max_height: None,
                    padding: [0.0; 4],
                    flex_grow: 0.0,
                    flex_shrink: shrink,
                    aspect_ratio: None,
                },
            ),
            item(SECOND, dimensions(40.0, 20.0), 0.0),
            content,
        ];
        let snapshot = LayoutEngine::new()
            .compute_layout(&nodes, ROOT, LayoutSize::new(100.0, 100.0), &|_| 0.0)
            .expect("oversized wrapped item");

        assert_eq!(
            snapshot.nodes[&FIRST].rect,
            LayoutRect::new(0.0, 0.0, expected, 20.0)
        );
        assert_eq!(
            snapshot.nodes[&SECOND].rect,
            LayoutRect::new(0.0, 25.0, 40.0, 20.0)
        );
    }
}

#[test]
fn a_row_must_include_the_extra_lines_created_by_flex_shrink() {
    // At its natural width the text is one line, too wide for the row.
    // The row holding the label beside a fixed icon must keep all three lines.
    let row_id = WidgetId::from_u128(10_004);
    let icon = node(
        FIRST,
        Some(row_id),
        vec![],
        LayoutOp::StyledBox {
            style: dimensions(20.0, 20.0),
            flex_grow: 0.0,
            flex_shrink: 0.0,
        },
    );
    let mut label = item(SECOND, BoxStyle::default(), 0.0);
    label.parent_id = Some(row_id);
    label.rich_text = Some(vec![super::text_run("a very long task label")]);
    let mut row = flex(
        FlexDirection::Row,
        FlexWrap::NoWrap,
        vec![FIRST, SECOND],
        [0.0; 4],
        10.0,
    );
    row.id = row_id;
    row.parent_id = Some(ROOT);
    let column = flex(
        FlexDirection::Column,
        FlexWrap::NoWrap,
        vec![row_id, THIRD],
        [0.0; 4],
        0.0,
    );
    let nodes = [
        column,
        row,
        icon,
        label,
        item(THIRD, dimensions(100.0, 1.0), 0.0),
    ];
    let mut engine =
        LayoutEngine::new().with_measurer(std::sync::Arc::new(super::WrappingMeasurer));
    for (width, height) in [(300.0, 20.0), (130.0, 60.0), (300.0, 20.0)] {
        let snapshot = engine
            .compute_layout(&nodes, ROOT, LayoutSize::new(width, 200.0), &|_| 0.0)
            .unwrap();
        assert_eq!(snapshot.nodes[&FIRST].rect.width(), 20.0);
        assert_eq!(snapshot.nodes[&SECOND].rect.height(), height);
        assert_eq!(snapshot.nodes[&row_id].rect.height(), height);
        assert_eq!(snapshot.nodes[&THIRD].rect.y(), height);
    }
}
