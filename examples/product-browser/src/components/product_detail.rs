use super::product_card::Price;
use crate::api::Product;
use crate::model::{on_close_product_detail, CloseProductDetail, ProductBrowserState};
use fission::prelude::*;

fission_component! {
    pub(super) ProductDetail<ProductBrowserState> {
        product: Product,
        width: f32,
    }

    view(detail, _state, cx) {
        let tokens = &cx.view.env().theme.tokens;
        let product = &detail.product;
        let size = detail.width.min(320.0);
    } => Column(
        gap: tokens.spacing.s,
        children: [
            Row(
                children: [
                    Button(
                        variant: ButtonVariant::Ghost,
                        child: Text(cx.view.tr("product_browser.detail.back")),
                        on_press: with_reducer!(cx.build, CloseProductDetail, on_close_product_detail),
                    )
                        .semantics_identifier("product-browser.back"),
                ],
            ),
            Scroll(
                id: WidgetId::explicit("product-browser.detail"),
                flex_grow: 1.0,
                child: Column(
                    gap: tokens.spacing.m,
                    children: [
                        Container(
                            Center(Image::network(product.thumbnail.clone())
                                .size(size, size)
                                .fit(ir_op::ImageFit::Contain)),
                        )
                            .height(size)
                            .bg(tokens.colors.surface),
                        Text(product.title.clone())
                            .family(tokens.typography.font_family_serif.clone())
                            .size(tokens.typography.heading2_size)
                            .weight(tokens.typography.font_weight_bold),
                        Price(product.price),
                        Text(cx
                            .view
                            .tr("product_browser.detail.facts")
                            .replace("{rating}", &format!("{:.1}", product.rating))
                            .replace("{stock}", &product.stock.to_string())
                            .replace("{category}", &product.category))
                            .color(tokens.colors.text_secondary),
                        Text(product.description.clone())
                            .size(tokens.typography.body_large_size)
                            .line_height(
                                tokens.typography.body_large_size * tokens.typography.line_height_normal
                            ),
                        if !product.tags.is_empty() {
                            Text(cx
                                .view
                                .tr("product_browser.detail.tags")
                                .replace("{tags}", &product.tags.join(", ")))
                                .color(tokens.colors.text_secondary)
                        },
                    ],
                ),
            ),
        ],
    )
}
