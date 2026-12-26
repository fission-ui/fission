use crate::state::AppState;
use fission::op::AlignItems;
use fission::prelude::*;

fission_component! {
    pub(crate) ProjectRow<AppState> {
        id: i64,
        name: String,
    }

    view(row, _state, cx) {
        let tokens = &cx.view.env().theme.tokens;
        let typography = &tokens.typography;
    } => Container(
        Row(
            gap: tokens.spacing.m,
            align_items: AlignItems::Center,
            children: [
                Icon::svg(material::file::folder::outlined()).color(tokens.colors.primary),
                Container(
                    Text(row.name.clone())
                        .size(typography.body_large_size)
                        .family(typography.font_family_serif.clone())
                        .weight(typography.font_weight_semibold),
                )
                    .flex_grow(1.0)
                    .min_width(0.0),
                Text(format!("#{:03}", row.id))
                    .family(typography.font_family_mono.clone())
                    .color(tokens.colors.text_secondary),
            ],
        ),
    )
        .padding([0.0, 0.0, tokens.spacing.m, tokens.spacing.m])
        .border_bottom(tokens.colors.border, 1.0)
}
