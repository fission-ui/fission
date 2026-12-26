use super::categories::Categories;
use super::header::MarketHeader;
use super::product_detail::ProductDetail;
use super::product_results::ProductResults;
use crate::api::{CATEGORIES_JOB, PRODUCTS_JOB};
use crate::model::*;
use fission::core::{JobResource, ResourceKey};
use fission::prelude::*;

pub(super) const MAX_WIDTH: f32 = 960.0;

fission_component! {
    pub ProductBrowserApp<ProductBrowserState>
    view(_app, state, cx) {
        let tokens = &cx.view.env().theme.tokens;

        let products_loaded = with_reducer!(cx.build, ProductsLoaded, on_products_loaded);
        let products_failed = with_reducer!(cx.build, ProductsFailed, on_products_failed);
        let categories_loaded = with_reducer!(cx.build, CategoriesLoaded, on_categories_loaded);
        let categories_failed = with_reducer!(cx.build, CategoriesFailed, on_categories_failed);
        let pull_started = with_reducer!(cx.build, PullStarted, on_pull_started);
        let pull_updated = with_reducer!(cx.build, PullUpdated, on_pull_updated);
        let pull_canceled = with_reducer!(cx.build, PullCanceled, on_pull_canceled);
        let refresh_products = with_reducer!(cx.build, RefreshProducts, on_refresh_products);

        let products_request = state.product_request();
        let categories_request = state.categories_request();
        cx.build.with_resources(|resources| {
            resources.job(
                JobResource::new(
                    ResourceKey::new("product-browser.categories"),
                    CATEGORIES_JOB,
                    categories_request.clone(),
                )
                .deps(categories_request)
                .on_ok(categories_loaded)
                .on_err(categories_failed),
            );
            resources.job(
                JobResource::new(
                    ResourceKey::new("product-browser.products"),
                    PRODUCTS_JOB,
                    products_request.clone(),
                )
                .deps(products_request)
                .on_ok(products_loaded)
                .on_err(products_failed),
            );
        });

        let compact = cx.view.viewport_size().width < 720.0;
        let inset = if compact {
            tokens.spacing.m
        } else {
            tokens.spacing.xl
        };
        let width = (cx.view.viewport_size().width - 2.0 * inset).clamp(1.0, MAX_WIDTH);
    } => Container(
        Column(
            align_items: ir_op::AlignItems::Center,
            children: [
                Container(
                    if let Some(product) = state.selected_product() {
                        ProductDetail(product, width)
                    } else {
                        Column(
                            gap: tokens.spacing.m,
                            children: [
                                MarketHeader(compact, refresh_products.clone()),
                                Categories(compact, width),
                                Container(
                                    RefreshIndicator(
                                        ProductResults(width, refresh_products.clone()),
                                        id: WidgetId::explicit("product-browser.refresh"),
                                        status: state.refresh_status,
                                        pulled_extent: state.pulled_extent,
                                        trigger_distance: REFRESH_TRIGGER,
                                        displacement: 64.0,
                                        on_pull_start: pull_started,
                                        on_pull_update: pull_updated,
                                        on_pull_cancel: pull_canceled,
                                        on_refresh: refresh_products,
                                    ),
                                )
                                    .flex_grow(1.0)
                                    .flex_shrink(1.0),
                            ],
                        )
                    },
                )
                    .width_length(Length::percent(100.0))
                    .max_width(MAX_WIDTH)
                    .flex_grow(1.0),
            ],
        ),
    )
        .height_length(Length::percent(100.0))
        .width_length(Length::percent(100.0))
        .bg(tokens.colors.background)
        .padding_all(inset)
}
