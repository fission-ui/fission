use crate::gallery::{gallery_widget, GallerySeed, GalleryState};
use crate::purchase::{quote_summary, PurchaseSeed};
use crate::{model::*, storefront_env};
use fission::prelude::*;
use fission::server::{
    FissionServerApp, ServerRenderContext, ServerRenderPolicy, ServerResponse, WasmIsland,
    WebRouteMode,
};
use serde::Serialize;

#[derive(Debug)]
struct ProductPageState {
    gallery: GallerySeed,
    purchase: PurchaseSeed,
}

impl GlobalState for ProductPageState {}

#[derive(Clone)]
struct ProductPage;

impl From<ProductPage> for Widget {
    fn from(_: ProductPage) -> Self {
        let (_, view) = fission::build::current::<ProductPageState>();
        let state = view.state();
        let env = view.env();
        let tokens = &env.theme.tokens;
        let typeface = &tokens.typography;
        let intro = SemanticsRegion::new(Column {
            gap: Some(tokens.spacing.s),
            children: vec![
                SemanticsRegion::new(
                    Text::new(env.tr("product.name"))
                        .size(typeface.heading1_size)
                        .weight(typeface.font_weight_bold),
                )
                .identifier("site-heading-1:product-name")
                .into(),
                Text::new(env.tr("product.summary"))
                    .size(typeface.body_large_size)
                    .color(tokens.colors.text_secondary)
                    .into(),
                Text::new(amount(UNIT_PRICE))
                    .size(typeface.heading2_size)
                    .weight(typeface.font_weight_semibold)
                    .color(tokens.colors.primary)
                    .into(),
            ],
            ..Default::default()
        })
        .identifier("site-header");
        let gallery = SemanticsRegion::new(gallery_widget(
            &GalleryState::new(state.gallery.clone(), false),
            env,
        ))
        .identifier(format!("site-section:{GALLERY_ID}"))
        .site_style(section_style());
        let purchase = SemanticsRegion::new(
            Container::new(Column {
                gap: Some(tokens.spacing.m),
                children: vec![
                    SemanticsRegion::new(
                        Text::new(env.tr("purchase.title"))
                            .size(typeface.heading2_size)
                            .weight(typeface.font_weight_semibold),
                    )
                    .identifier("site-heading-2:delivery-quote")
                    .into(),
                    SemanticsRegion::new(purchase_fallback(&state.purchase, env))
                        .identifier(PURCHASE_ID)
                        .into(),
                    Text::new(env.tr("purchase.demo"))
                        .color(tokens.colors.text_secondary)
                        .into(),
                ],
                ..Default::default()
            })
            .border_top(tokens.colors.border, 1.0)
            .padding_lengths([
                Length::points(0.0),
                Length::points(0.0),
                Length::rem(1.5),
                Length::points(0.0),
            ]),
        )
        .identifier("site-section:buy-now")
        .site_style(section_style());
        let layout = Grid {
            columns: vec![GridTrack::minmax(
                GridTrack::Points(0.0),
                GridTrack::Fr(1.0),
            )],
            row_gap: Some(tokens.spacing.l),
            children: vec![intro.into(), gallery, purchase],
            breakpoints: vec![GridBreakpoint::rem(
                56.0,
                GridTemplate {
                    columns: vec![
                        GridTrack::minmax(GridTrack::Points(0.0), GridTrack::Fr(3.0)),
                        GridTrack::minmax(GridTrack::RootEm(21.0), GridTrack::Fr(2.0)),
                    ],
                    rows: vec![GridTrack::Auto, GridTrack::Fr(1.0)],
                    row_gap: Some(Length::points(tokens.spacing.l)),
                    column_gap: Some(Length::clamp(
                        Length::rem(2.0),
                        Length::vw(4.0),
                        Length::rem(4.0),
                    )),
                    align_items: BoxAlignment::Start,
                    // Document and keyboard order stays title, gallery, purchase.
                    placements: vec![
                        BoxGridPlacement::cell(1, 2),
                        BoxGridPlacement::cell(1, 1).span(2, 1),
                        BoxGridPlacement::cell(2, 2),
                    ],
                },
            )],
            ..Default::default()
        };
        SemanticsRegion::new(layout)
            .identifier("site-main")
            .site_style(SiteStyle {
                layout: BoxStyle::default()
                    .max_width(Length::rem(74.0))
                    .margin_symmetric(Length::Auto, Length::points(0.0))
                    .padding_all(Length::clamp(
                        Length::rem(1.0),
                        Length::vw(4.0),
                        Length::rem(3.0),
                    )),
                system_font: true,
                ..Default::default()
            })
    }
}

fn section_style() -> SiteStyle {
    SiteStyle {
        scroll_margin_block: Some(Length::rem(1.0)),
        ..Default::default()
    }
}

fn purchase_fallback(state: &PurchaseSeed, env: &Env) -> Widget {
    let mut children = Vec::new();
    if let Some(quote) = &state.quote {
        children.push(quote_summary(quote, env));
        children.push(
            SemanticsRegion::new(Text::new(env.tr("purchase.edit")))
                .href(format!("{PATH}#buy-now"))
                .into(),
        );
    } else {
        if state.failed {
            children.push(
                SemanticsRegion::new(Text::new(env.tr("purchase.error")))
                    .role(Role::Alert)
                    .into(),
            );
        }
        let form = SiteForm::get("product-quote", PATH, env.tr("purchase.review"))
            .field(SiteFormField::hidden("step", "review"))
            .field(SiteFormField {
                value: Some(state.quantity.to_string()),
                required: true,
                max_length: Some(2),
                ..SiteFormField::text("quantity", env.tr("purchase.quantity"))
            })
            .field(SiteFormField::checkbox(
                "delivery",
                format!("{} +{}", env.tr("purchase.courier"), amount(COURIER_FEE)),
                "courier",
                state.delivery == Delivery::Courier,
            ))
            .submit_style(SiteStyle {
                layout: BoxStyle::default().width(Length::percent(100.0)),
                ..Default::default()
            });
        children.push(form.into());
    }
    Column {
        children,
        gap: Some(env.theme.tokens.spacing.m),
        ..Default::default()
    }
    .into()
}

fn gallery_seed(ctx: &ServerRenderContext<'_>) -> GallerySeed {
    let selected = ctx
        .request
        .query
        .get("photo")
        .and_then(|photo| photo.parse::<usize>().ok())
        .unwrap_or(1)
        .clamp(1, PHOTO_COUNT)
        - 1;
    let all = ctx
        .request
        .query
        .get("photos")
        .is_some_and(|photos| photos == "all")
        || selected >= 3;
    GallerySeed {
        selected,
        photos: (0..if all { PHOTO_COUNT } else { 3 })
            .map(photo_url)
            .collect(),
    }
}

fn purchase_seed(ctx: &ServerRenderContext<'_>) -> PurchaseSeed {
    let quantity = ctx
        .request
        .query
        .get("quantity")
        .map_or(1, |quantity| quantity.parse().unwrap_or(0));
    let delivery = if ctx
        .request
        .query
        .get("delivery")
        .is_some_and(|d| d == "courier")
    {
        Delivery::Courier
    } else {
        Delivery::Pickup
    };
    let review = ctx
        .request
        .query
        .get("step")
        .is_some_and(|step| step == "review");
    let quote = review
        .then(|| Quote::calculate(QuoteRequest { quantity, delivery }))
        .flatten();
    PurchaseSeed {
        quantity,
        delivery,
        failed: review && quote.is_none(),
        quote,
    }
}

fn json_response(status: u16, value: &impl Serialize) -> anyhow::Result<ServerResponse> {
    let mut response = ServerResponse::text(status, "application/json", serde_json::to_vec(value)?);
    response
        .headers
        .push(("cache-control".into(), "no-store".into()));
    Ok(response)
}

fn photo_svg(index: usize) -> String {
    let angle = [-18, -8, 2, 12, 22, 32][index];
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 640 480">
<rect width="640" height="480" fill="#e6edf2"/>
<ellipse cx="320" cy="414" rx="145" ry="14" fill="#cad6df"/>
<g transform="rotate({angle} 320 257)">
<path d="M320 260 L208 407 M320 260 L432 407 M320 260 L321 414" stroke="#293847" stroke-width="14" stroke-linecap="round"/>
<rect x="304" y="146" width="32" height="145" rx="13" fill="#293847"/>
<circle cx="320" cy="132" r="52" fill="#293847"/>
<circle cx="320" cy="132" r="31" fill="#748a9b"/>
</g></svg>"##
    )
}

pub fn storefront_server() -> FissionServerApp {
    FissionServerApp::new("Storefront Islands")
        .with_env(storefront_env())
        .http_handler("GET", "/", |_| Ok(ServerResponse::found(PATH)))
        .route_widget_with_state::<ProductPageState, _, _>(
            PATH,
            "Foldaway phone tripod",
            None,
            WebRouteMode::Server(ServerRenderPolicy::default()),
            ProductPage,
            |ctx| {
                Ok(ProductPageState {
                    gallery: gallery_seed(ctx),
                    purchase: purchase_seed(ctx),
                })
            },
        )
        .island_with_props(
            PATH,
            WasmIsland::new(GALLERY_ID, "/assets/islands/storefront.mjs", GALLERY_ID)
                .entry("storefront_islands::gallery_entry"),
            |ctx| Ok(gallery_seed(ctx)),
        )
        .island_with_props(
            PATH,
            WasmIsland::new(PURCHASE_ID, "/assets/islands/storefront.mjs", PURCHASE_ID)
                .entry("storefront_islands::purchase_entry"),
            |ctx| Ok(purchase_seed(ctx)),
        )
        .http_handler("GET", "/demo/photos", |ctx| {
            let start = ctx
                .request
                .query
                .get("start")
                .and_then(|start| start.parse::<usize>().ok());
            match start {
                Some(start) if start <= PHOTO_COUNT => json_response(200, &PhotoPage::at(start)),
                _ => json_response(400, &"Invalid photo offset"),
            }
        })
        .http_handler("GET", "/demo/photos/:file", |ctx| {
            let index = ctx
                .request
                .path
                .rsplit('/')
                .next()
                .and_then(|name| name.strip_suffix(".svg"))
                .and_then(|name| name.parse::<usize>().ok())
                .filter(|&index| index < PHOTO_COUNT);
            match index {
                Some(index) => Ok(ServerResponse::text(200, "image/svg+xml", photo_svg(index))),
                None => Ok(ServerResponse::text(404, "text/plain", "Missing photo")),
            }
        })
        .http_handler(
            "POST",
            "/demo/quote",
            |ctx| match serde_json::from_slice::<QuoteRequest>(&ctx.request.body)
                .ok()
                .and_then(Quote::calculate)
            {
                Some(quote) => json_response(200, &quote),
                None => json_response(422, &"Invalid quantity or delivery method"),
            },
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    use fission::server::{ServerRenderer, ServerRequest};

    #[test]
    fn product_html_has_three_photos_and_a_native_quote_form_before_hydration() {
        let response = ServerRenderer::new(storefront_server())
            .handle(ServerRequest::get(PATH))
            .unwrap();
        assert_eq!(response.status, 200);
        let html = response.body_string();
        for expected in [
            GALLERY_ID,
            PURCHASE_ID,
            "/assets/islands/storefront.mjs",
            "method=\"get\"",
            "/demo/photos/2.svg",
            "<h1 ",
            "Foldaway phone tripod",
            "Product photos",
            "Review quote",
            "89.99 PLN",
            "Courier +15.99 PLN",
            "id=\"product-gallery\"",
            "id=\"buy-now\"",
            "aria-current=\"true\"",
            "fission-site-grid",
            "fission-site-form-submit fs_rules_",
        ] {
            assert!(html.contains(expected), "product page missing {expected}");
        }
        for key in [
            "product.name",
            "product.summary",
            "purchase.title",
            "gallery.view",
        ] {
            assert!(!html.contains(key), "untranslated storefront key: {key}");
        }
        assert!(!html.contains("/demo/photos/3.svg"));
        // All presentation on the initial document comes from the site
        // renderer, including the responsive grid and the native form.
        assert!(!html.contains("<style"));
        assert!(!html.contains(" style=\""));
        assert_eq!(html.matches("aria-current=\"true\"").count(), 1);
        assert_eq!(html.matches("rel=\"stylesheet\"").count(), 2);
    }

    #[test]
    fn quote_endpoint_and_no_script_review_use_the_same_price_rule() {
        let renderer = ServerRenderer::new(storefront_server());
        let request = QuoteRequest {
            quantity: 2,
            delivery: Delivery::Courier,
        };
        let json = renderer
            .handle(ServerRequest::post(
                "/demo/quote",
                serde_json::to_vec(&request).unwrap(),
            ))
            .unwrap();
        assert_eq!(json.status, 200);
        let quote: Quote = serde_json::from_slice(&json.body).unwrap();
        assert_eq!(quote.total_minor, 19_597);
        let mut fallback = ServerRequest::get(PATH);
        fallback.query.extend([
            ("step".into(), "review".into()),
            ("quantity".into(), "2".into()),
            ("delivery".into(), "courier".into()),
        ]);
        assert!(renderer
            .handle(fallback)
            .unwrap()
            .body_string()
            .contains("195.97 PLN"));
        let rejected = renderer
            .handle(ServerRequest::post(
                "/demo/quote",
                br#"{"quantity":99,"delivery":"courier"}"#.to_vec(),
            ))
            .unwrap();
        assert_eq!(rejected.status, 422);
    }
}
