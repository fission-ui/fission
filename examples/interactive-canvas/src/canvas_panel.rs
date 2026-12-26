use crate::canvas_node_card::CanvasNodeCard;
use crate::state::{
    change_camera, edit_canvas, CanvasExampleState, ChangeCamera, EditCanvas, Stage,
};
use fission::op::{Fill, LineCap, LineJoin, Stroke};
use fission::prelude::*;

const GRID: f32 = 20.0;
const PORT: f32 = 10.0;

fission_component! {
    pub(crate) CanvasPanel<CanvasExampleState> {
        compact: bool,
        origin: ViewportTransform,
    }

    view(panel, state, cx) {
        let tokens = &cx.view.env().theme.tokens;
        let edit = with_reducer!(cx.build, EditCanvas(panel.compact), edit_canvas);
        let source = CanvasNodeId::explicit(Stage::Source.key());
        let output = CanvasNodeId::explicit(Stage::Output.key());
        let input_port = CanvasPortId::explicit("input");
        let output_port = CanvasPortId::explicit("output");
        let half = PORT * 0.5;
        let nodes: Vec<_> = state
            .nodes
            .iter()
            .map(|record| {
                let b = record.placed(panel.compact);
                let selected = !state.preview && state.selected_nodes.contains(&record.id);
                // Canvas nodes own their child widgets, so key the conversion just as
                // a Compose loop would key a regular list of cards.
                let mut node =
                    fission::compose::identity::with_node("stage", &record.stage.key(), || {
                        InfiniteCanvasNode::new(
                            record.id,
                            b,
                            CanvasNodeCard::new(record.stage, selected),
                        )
                    });
                node.z_index = record.z_index;
                node.movable = !state.preview;
                node.resizable = !state.preview;
                let port = |id, x, y| {
                    InfiniteCanvasPort::new(
                        id,
                        LayoutRect::new(x - half, y - half, PORT, PORT),
                        CanvasNodeAnchor::Center,
                        Container::new(Spacer::default())
                            .bg(tokens.colors.text_secondary)
                            .border(tokens.colors.surface, 1.0)
                            .border_radius(half),
                    )
                };
                if record.id != source {
                    node.ports.push(port(input_port, b.width() * 0.5, 0.0));
                }
                if record.id != output {
                    let (x, y) = if panel.compact {
                        (b.width() * 0.5, b.height())
                    } else {
                        (b.width(), b.height() * 0.5)
                    };
                    node.ports.push(port(output_port, x, y));
                }
                node
            })
            .collect();

        let edges: Vec<_> = nodes
            .windows(2)
            .map(|pair| {
                let from = &pair[0];
                let to = &pair[1];
                let x = to.bounds.x() + to.bounds.width() * 0.5;
                let y = from.bounds.y() + from.bounds.height() * 0.5;
                InfiniteCanvasEdge {
                    id: CanvasEdgeId::from_u128(from.id.0),
                    from: CanvasEdgeEndpoint::Port(CanvasPortRef::new(from.id, output_port)),
                    to: CanvasEdgeEndpoint::Port(CanvasPortRef::new(to.id, input_port)),
                    route: if panel.compact {
                        CanvasEdgeRoute::Straight
                    } else {
                        CanvasEdgeRoute::Polyline {
                            points: vec![LayoutPoint::new(x, y)],
                        }
                    },
                    stroke: Stroke {
                        fill: Fill::Solid(tokens.colors.text_secondary),
                        width: 2.0,
                        dash_array: None,
                        dash_offset: 0.0,
                        trim: None,
                        line_cap: LineCap::Round,
                        line_join: LineJoin::Round,
                    },
                    start_marker: None,
                    end_marker: Some(CanvasEdgeMarker::Arrow {
                        length: 12.0,
                        width: 10.0,
                        fill: None,
                    }),
                    label: None,
                }
            })
            .collect();
        let id = WidgetId::explicit(&format!(
            "pipeline.{}.{}.{}",
            state.preview, panel.compact, state.generation
        ));
        let camera = state
            .camera
            .filter(|(fit, _)| !state.preview && *fit == panel.origin)
            .map_or(panel.origin, |(_, current)| current);
        let actions = if state.preview {
            InfiniteCanvasActions::default()
        } else {
            InfiniteCanvasActions {
                on_interaction_update: Some(with_reducer!(
                    cx.build,
                    ChangeCamera(panel.origin),
                    change_camera
                )),
                on_selection_change: Some(edit.clone()),
                on_node_move: Some(edit.clone()),
                on_node_resize: Some(edit.clone()),
                on_edge_selection: Some(edit),
                ..Default::default()
            }
        };
    } => InfiniteCanvas(
        id: id,
        nodes: nodes,
        edges: edges,
        selected_nodes: if state.preview {
            Default::default()
        } else {
            state.selected_nodes.clone()
        },
        selected_edges: if state.preview {
            Default::default()
        } else {
            state.selected_edges.clone()
        },
        selection_policy: CanvasSelectionPolicy::Marquee,
        snap: CanvasSnap {
            enabled: true,
            spacing: GRID,
            threshold: 5.0,
        },
        grid: CanvasGrid::dots(GRID, tokens.colors.border, 1.3),
        transform: Some(camera),
        min_scale: 0.25,
        max_scale: 4.0,
        actions: actions,
    )
}
