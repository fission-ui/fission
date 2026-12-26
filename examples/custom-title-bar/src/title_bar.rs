use crate::state::AppState;
use crate::window_buttons::WindowButtons;
use fission::op::AlignItems;
use fission::prelude::*;

fission_component! {
    pub(crate) TitleBar<AppState>
    view(_bar, state, cx) {
        let tokens = &cx.view.env().theme.tokens;
        let pencil = Icon::svg(material::image::edit::regular()).color(tokens.colors.accent);
    } => Container(
        Row(
            gap: tokens.spacing.s,
            align_items: AlignItems::Center,
            children: [
                pencil,
                Text(cx.view.tr("window.title"))
                    .family(tokens.typography.font_family_serif.clone())
                    .size(tokens.typography.body_large_size)
                    .weight(tokens.typography.font_weight_bold)
                    .color(tokens.colors.on_primary),
                Spacer(flex_grow: 1.0),
                if !state.embedded {
                    WindowButtons()
                },
            ],
        ),
    )
        .width_length(Length::percent(100.0))
        .padding_all(tokens.spacing.s)
        .bg(tokens.colors.primary)
}
