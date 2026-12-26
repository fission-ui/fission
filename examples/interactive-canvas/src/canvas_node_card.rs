use crate::state::{CanvasExampleState, Stage};
use fission::op::AlignItems;
use fission::prelude::*;

fission_component! {
    pub(crate) CanvasNodeCard<CanvasExampleState> {
        stage: Stage,
        selected: bool,
    }

    view(card, _state, cx) {
        let tokens = &cx.view.env().theme.tokens;
        let (glyph, color) = match card.stage {
            Stage::Source => (material::action::sensors::regular(), tokens.colors.info),
            Stage::Transform => (material::maps::layers::outlined(), tokens.colors.primary),
            Stage::Output => (material::content::send::outlined(), tokens.colors.success),
        };
        let key = card.stage.key();
    } => Container(
        Row(
            gap: tokens.spacing.m,
            align_items: AlignItems::Center,
            children: [
                Container(Icon::svg(glyph)
                    .size(tokens.typography.heading2_size)
                    .color(tokens.colors.on_primary))
                    .padding_all(tokens.spacing.s)
                    .bg(color)
                    .border_radius(tokens.radii.medium),
                Column(
                    gap: tokens.spacing.xs,
                    flex_grow: 1.0,
                    children: [
                        Text(cx.view.tr(key))
                            .size(tokens.typography.heading_size)
                            .weight(tokens.typography.font_weight_bold)
                            .color(tokens.colors.text_primary),
                        Text(cx.view.tr(&format!("{key}.detail")))
                            .size(tokens.typography.body_medium_size)
                            .color(tokens.colors.text_secondary),
                    ],
                ),
            ],
        ),
    )
        .padding_all(tokens.spacing.m)
        .bg(tokens.colors.surface)
        .border(
            if card.selected {
                color
            } else {
                tokens.colors.border
            },
            if card.selected { 2.0 } else { 1.0 }
        )
        .border_radius(tokens.radii.large)
}
