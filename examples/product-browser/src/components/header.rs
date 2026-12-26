use crate::model::{on_search_changed, ProductBrowserState, SearchChanged};
use fission::prelude::*;

fission_component! {
    pub(super) MarketHeader<ProductBrowserState> {
        compact: bool,
        refresh: ActionEnvelope,
    }

    view(header, state, cx) {
        let tokens = &cx.view.env().theme.tokens;
        let ty = &tokens.typography;
    } => Column(
        gap: tokens.spacing.m,
        children: [
            if !state.embedded {
                Row(
                    align_items: ir_op::AlignItems::Center,
                    children: [
                        Text(cx.view.tr("product_browser.title"))
                            .family(ty.font_family_serif.clone())
                            .size(if header.compact {
                                ty.heading1_size
                            } else {
                                ty.display_md_size
                            })
                            .weight(ty.font_weight_bold)
                            .color(tokens.colors.text_primary),
                        Spacer(flex_grow: 1.0),
                        RefreshButton(header.refresh.clone()),
                    ],
                )
            }
            Row(
                gap: tokens.spacing.s,
                align_items: ir_op::AlignItems::Center,
                children: [
                    Container(
                        Row(
                            align_items: ir_op::AlignItems::Center,
                            children: [
                                Icon::svg(material::action::search::round()).color(tokens.colors.text_secondary),
                                Container(
                                    TextInput(
                                        id: WidgetId::explicit("product-browser.search"),
                                        size: fission::theme::ComponentSize::Xl,
                                        height: 48.0,
                                        semantics_identifier: "product-browser.search".to_string(),
                                        value: state.query.clone(),
                                        placeholder: Some(
                                            cx.view.tr("product_browser.search.placeholder").into(),
                                        ),
                                        on_input: with_reducer!(cx.build, SearchChanged, on_search_changed),
                                    ),
                                )
                                    .flex_grow(1.0),
                            ],
                        ),
                    )
                        .flex_grow(1.0)
                        .bg(tokens.colors.surface)
                        .border_radius(tokens.radii.medium)
                        .padding([tokens.spacing.s, 0.0, 0.0, 0.0]),
                    if state.embedded {
                        RefreshButton(header.refresh.clone())
                    },
                ],
            ),
        ],
    )
}

fission_component! {
    RefreshButton<ProductBrowserState> {
        refresh: ActionEnvelope,
    }

    view(button, _state, cx) {} => Pressable(
        Container(Icon::svg(material::navigation::refresh::round())
            .size(cx.view.env().theme.tokens.typography.heading2_size))
            .padding_all(cx.view.env().theme.tokens.spacing.s),
    )
        .id(WidgetId::explicit("product-browser.refresh-button"))
        .label(cx.view.tr("product_browser.refresh"))
        .role(PressableRole::Button)
        .semantics_identifier("product-browser.refresh-button")
        .on_press(button.refresh.clone())
}
