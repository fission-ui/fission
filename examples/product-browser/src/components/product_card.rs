use crate::api::Product;
use crate::model::{on_product_selected, ProductBrowserState, ProductSelected};
use fission::prelude::*;

fission_component! {
    pub(super) ProductCard<ProductBrowserState> {
        product: Product,
        width: f32,
    }

    view(tile, state, cx) {
        let tokens = &cx.view.env().theme.tokens;
        let ty = &tokens.typography;
        let product = &tile.product;
        let identifier = format!("product-browser.product.{}", product.id);
        let category = state
            .categories
            .data()
            .and_then(|categories| categories.iter().find(|cat| cat.slug == product.category))
            .map_or_else(|| product.category.clone(), |cat| cat.name.clone());
        let compact = tile.width < 310.0;
        let height = tile.width.min(260.0);
    } => Pressable(
        Column(
            gap: tokens.spacing.xs,
            children: [
                Container(
                    Center(Image::network(product.thumbnail.clone())
                        .size(height, height)
                        .fit(ir_op::ImageFit::Contain)),
                )
                    .width(tile.width)
                    .height(height)
                    .bg(tokens.colors.surface),
                Row(
                    gap: tokens.spacing.s,
                    align_items: ir_op::AlignItems::Start,
                    children: [
                        Container(
                            Text(product.title.clone())
                                .family(ty.font_family_serif.clone())
                                .size(if compact {
                                    ty.body_large_size
                                } else {
                                    ty.heading_size
                                })
                                .weight(ty.font_weight_bold)
                                .max_lines(2),
                        )
                            .flex_grow(1.0)
                            .flex_shrink(1.0),
                        if !compact {
                            Price(product.price)
                        },
                    ],
                ),
                Text(category)
                    .size(ty.body_medium_size)
                    .color(tokens.colors.text_secondary)
                    .max_lines(1),
                if compact {
                    Price(product.price)
                },
            ],
        ),
    )
        .id(WidgetId::explicit(&identifier))
        .semantics_identifier(identifier)
        .label(format!("{}, ${:.2}", product.title, product.price))
        .role(PressableRole::Button)
        .on_press(with_reducer!(cx.build, ProductSelected(product.id), on_product_selected))
        .hover(PressableStyle {
            opacity: Some(0.9),
            ..Default::default()
        })
        .pressed(PressableStyle {
            scale: Some(0.99),
            ..Default::default()
        })
}

fission_component! {
    pub(super) Price<ProductBrowserState> {
        amount: f64,
    }

    view(price, _state, cx) {
        let tokens = &cx.view.env().theme.tokens;
    } => Text(format!("${:.2}", price.amount))
        .family(tokens.typography.font_family_serif.clone())
        .size(tokens.typography.body_large_size)
        .weight(tokens.typography.font_weight_bold)
        .color(tokens.colors.primary)
}
