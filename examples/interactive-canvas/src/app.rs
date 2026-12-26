use crate::canvas_panel::CanvasPanel;
use crate::example_header::ExampleHeader;
use crate::state::{reset_graph, CanvasExampleState, ResetGraph};
use crate::viewer_panel::ViewerPanel;
use fission::op::AlignItems;
use fission::prelude::*;

fission_component! {
    pub InteractiveCanvasExample<CanvasExampleState>
    view(_app, state, cx) {
        let tokens = &cx.view.env().theme.tokens;
        let size = cx.view.viewport_size();
        let compact = size.width < 740.0;
        let height = (size.height - 144.0).max(160.0);
        let width = if compact { 350.0 } else { 880.0 };
        let scale = (size.width / width).min(height / 520.0).clamp(0.35, 1.15);
        let camera = ViewportTransform::new(size.width * 0.5, height * 0.5, scale);
        let reset = cx.build.bind(ResetGraph, reduce!(reset_graph));
        let status = if state.preview {
            cx.view.tr("flow.navigate")
        } else if !state.selected_edges.is_empty() {
            cx.view.tr("flow.connection")
        } else if state.selected_nodes.len() > 1 {
            cx.view
                .tr("flow.several")
                .replace("{n}", &state.selected_nodes.len().to_string())
        } else if let Some(node) = state
            .nodes
            .iter()
            .find(|node| state.selected_nodes.contains(&node.id))
        {
            cx.view
                .tr("flow.selected")
                .replace("{name}", &cx.view.tr(node.stage.key()))
        } else {
            cx.view.tr("flow.none")
        };
    } => Container(
        Column(
            children: [
                ExampleHeader(),
                Container(
                    if state.preview {
                        ViewerPanel(compact, camera)
                    } else {
                        CanvasPanel(compact, camera)
                    },
                )
                    .flex_grow(1.0)
                    .min_height(0.0)
                    .bg(tokens.colors.background),
                Container(
                    Row(
                        align_items: AlignItems::Center,
                        children: [
                            Text(status).color(tokens.colors.text_secondary),
                            Spacer(flex_grow: 1.0),
                            Button(
                                variant: ButtonVariant::Ghost,
                                child: Text(cx.view.tr("flow.reset")).color(tokens.colors.primary),
                                on_press: reset,
                            )
                                .semantics_identifier("flow.reset"),
                        ],
                    ),
                )
                    .padding([
                        tokens.spacing.s,
                        tokens.spacing.m,
                        tokens.spacing.s,
                        tokens.spacing.m,
                    ]),
            ],
        ),
    )
        .width_length(Length::percent(100.0))
        .height_length(Length::percent(100.0))
        .bg(tokens.colors.surface)
}
