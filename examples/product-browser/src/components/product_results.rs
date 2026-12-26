use super::product_card::ProductCard;
use crate::model::{on_category_selected, CategorySelected, ProductBrowserState};
use fission::prelude::*;

fission_component! {
    pub(super) ProductResults<ProductBrowserState> {
        width: f32,
        retry: ActionEnvelope,
    }

    view(results, state, cx) {
        let tokens = &cx.view.env().theme.tokens;
        let columns = if results.width < 300.0 { 1 } else { 2 };
        let tile = (results.width - tokens.spacing.m * (columns - 1) as f32) / columns as f32;
    } => if state.products.has_error() {
        Center(
            Column(
                gap: tokens.spacing.s,
                align_items: ir_op::AlignItems::Center,
                children: [
                    Text(cx.view.tr("product_browser.results.failed")).color(tokens.colors.error),
                    Button(
                        child: Text(cx.view.tr("product_browser.retry")),
                        on_press: results.retry,
                    )
                        .semantics_identifier("product-browser.retry"),
                ],
            ),
        )
    } else if let Some(page) = state.products.data() {
        if page.products.is_empty() {
            Center(
                Column(
                    gap: tokens.spacing.s,
                    align_items: ir_op::AlignItems::Center,
                    children: [
                        Text(cx.view.tr("product_browser.results.empty")),
                        Button(
                            child: Text(cx.view.tr("product_browser.clear")),
                            on_press: with_reducer!(cx.build, CategorySelected(None), on_category_selected),
                        ),
                    ],
                ),
            )
        } else {
            Scroll(
                id: WidgetId::explicit(&format!(
                    "product-browser.results.{}",
                    state.product_generation
                )),
                flex_grow: 1.0,
                child: Grid(
                    columns: vec![GridTrack::Fr(1.0); columns],
                    rows: vec![GridTrack::Auto],
                    column_gap: tokens.spacing.m,
                    row_gap: tokens.spacing.l,
                    children: [
                        for product in &page.products {
                            ProductCard(product.clone(), tile, key: product.id)
                        },
                    ],
                ),
            )
        }
    } else {
        Center(
            Column(
                gap: tokens.spacing.s,
                align_items: ir_op::AlignItems::Center,
                children: [
                    CircularProgress(id: WidgetId::explicit("product-browser.loading")),
                    Text(cx.view.tr("product_browser.results.loading"))
                        .color(tokens.colors.text_secondary),
                ],
            ),
        )
    }
}
