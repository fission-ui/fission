use super::*;
use fission_ir::op::{BoxAlignment, BoxGridPlacement, GridBreakpoint, GridTemplate};

#[test]
fn a_single_grid_reflows_its_children_in_place_across_viewport_changes() {
    let root = WidgetId::explicit("grid");
    let [intro, image, details] = ["intro", "image", "details"].map(WidgetId::explicit);
    let nodes = [
        node(
            root,
            None,
            vec![intro, image, details],
            LayoutOp::ResponsiveGrid {
                base: Box::new(GridTemplate {
                    columns: vec![GridTrack::Fr(1.0)],
                    row_gap: Some(Length::points(4.0)),
                    ..Default::default()
                }),
                breakpoints: vec![
                    GridBreakpoint::rem(
                        25.0,
                        GridTemplate {
                            columns: vec![GridTrack::Fr(1.0), GridTrack::RootEm(10.0)],
                            rows: vec![GridTrack::Points(60.0), GridTrack::Fr(1.0)],
                            column_gap: Some(Length::vw(5.0)),
                            placements: vec![
                                BoxGridPlacement::cell(1, 2),
                                BoxGridPlacement::cell(1, 1).span(2, 1),
                                BoxGridPlacement::cell(2, 2),
                            ],
                            align_items: BoxAlignment::Center,
                            ..Default::default()
                        },
                    ),
                    GridBreakpoint::points(
                        800.0,
                        GridTemplate {
                            columns: vec![GridTrack::Fr(1.0); 3],
                            ..Default::default()
                        },
                    ),
                ],
                padding: [0.0; 4],
            },
        ),
        box_node(intro, Some(root), vec![]),
        box_node(image, Some(root), vec![]),
        box_node(details, Some(root), vec![]),
    ];
    let mut engine = LayoutEngine::new();
    for (width, intro_x, image_y, details_x) in [
        (399.0, 0.0, 24.0, 0.0),
        (400.0, 240.0, 90.0, 240.0),
        (900.0, 0.0, 0.0, 600.0),
        (399.0, 0.0, 24.0, 0.0),
    ] {
        let snapshot = engine
            .compute_layout(&nodes, root, LayoutSize::new(width, 200.0), &|_| 0.0)
            .unwrap();
        assert_eq!(snapshot.nodes.len(), 4);
        assert_eq!(snapshot.nodes[&intro].rect.x(), intro_x, "width {width}");
        assert_eq!(snapshot.nodes[&image].rect.y(), image_y, "width {width}");
        assert_eq!(
            snapshot.nodes[&details].rect.x(),
            details_x,
            "width {width}"
        );
    }
}
