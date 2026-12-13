//! Deterministic UI checks: substitute snapshots, never a production data source.
use fission::prelude::{AsyncConnectionState, AsyncSnapshot};
use fission_test::{TestDriver, TestHarness};
use product_browser::{
    environment, ApiError, Product, ProductBrowserApp, ProductBrowserState, ProductCategory,
    ProductPage,
};

type Market = TestDriver<ProductBrowserState>;

fn products() -> ProductPage {
    ProductPage {
        products: [("Canvas bag", 15.0), ("Camera case", 26.0)]
            .into_iter()
            .enumerate()
            .map(|(index, (title, price))| Product {
                id: index as u64 + 1,
                title: title.into(),
                category: "bags".into(),
                thumbnail: String::new(),
                price,
                tags: Vec::new(),
                rating: 4.0,
                stock: 7,
                description: format!("Details for {title}"),
                discount_percentage: None,
                brand: None,
            })
            .collect(),
        skip: 0,
        limit: 30,
        total: 2,
    }
}

fn market(width: f32, mut state: ProductBrowserState) -> anyhow::Result<Market> {
    let choices = [
        "Accessories",
        "Books",
        "Kitchen",
        "Clothing",
        "Bags",
        "Shoes",
        "Toys",
    ]
    .into_iter()
    .map(|name| ProductCategory {
        name: name.into(),
        slug: name.to_lowercase(),
    })
    .collect();
    state.categories = AsyncSnapshot::with_data(AsyncConnectionState::Done, choices);
    let mut harness = TestHarness::new(state).with_root_widget(ProductBrowserApp);
    harness.env = environment();
    let mut app = TestDriver::new(harness);
    app.set_viewport(width, 812.0);
    app.pump()?;
    Ok(app)
}

fn tap(app: &mut Market, name: &str) -> anyhow::Result<()> {
    let bounds = app
        .find_semantics_identifier(name)
        .unwrap_or_else(|| panic!("missing {name}: {:?}", app.get_all_visible_text()))
        .bounds;
    app.tap_point(
        bounds.x() + bounds.width() / 2.0,
        bounds.y() + bounds.height() / 2.0,
    )
}

#[test]
fn the_header_names_the_standalone_app_only() -> anyhow::Result<()> {
    market(1000.0, ProductBrowserState::default())?.assert_text_visible("Market");
    market(390.0, product_browser::embedded_state())?.assert_text_not_visible("Market");
    Ok(())
}

#[test]
fn all_categories_are_reachable_and_detail_is_opt_in() -> anyhow::Result<()> {
    for width in [390.0, 960.0] {
        let mut app = market(
            width,
            ProductBrowserState {
                query: "old query".into(),
                ..Default::default()
            },
        )?;
        app.assert_text_not_visible("Bags");
        let trigger = app
            .find_semantics_identifier("product-browser.category.open")
            .unwrap()
            .bounds;
        if width == 390.0 {
            assert!(
                trigger.height() >= 44.0 && trigger.right() <= width,
                "{trigger:?}"
            );
        }
        tap(&mut app, "product-browser.category.open")?;
        for name in ["Bags", "Shoes", "Toys"] {
            app.assert_text_visible(name);
        }
        app.tap_text("Bags")?;
        let state = app
            .harness
            .runtime
            .get_global_state_mut::<ProductBrowserState>()
            .unwrap();
        assert_eq!(state.selected_category.as_deref(), Some("bags"));
        assert!(!state.categories_open);
        assert!(state.product_request().query.is_empty());
        state.products = AsyncSnapshot::with_data(AsyncConnectionState::Done, products());
        app.pump()?;
        app.assert_text_not_visible("Details for");
        let a = app.find_text("Canvas bag").expect("first tile").bounds;
        let b = app.find_text("Camera case").expect("second tile").bounds;
        assert!(
            a.right() <= b.x() && b.right() <= width && (a.y() - b.y()).abs() < 1.0,
            "{a:?} {b:?}"
        );
        app.tap_text("Camera case")?;
        app.assert_text_visible("Details for Camera case");
        tap(&mut app, "product-browser.back")?;
        app.assert_text_visible("Canvas bag");
        assert_eq!(
            app.harness
                .runtime
                .get_global_state::<ProductBrowserState>()
                .unwrap()
                .selected_category
                .as_deref(),
            Some("bags")
        );
    }
    Ok(())
}

#[test]
fn retry_restarts_the_request_and_empty_results_offer_a_way_out() -> anyhow::Result<()> {
    let mut app = market(
        390.0,
        ProductBrowserState {
            products: AsyncSnapshot::with_error(
                AsyncConnectionState::Done,
                ApiError {
                    message: "offline".into(),
                },
            ),
            ..Default::default()
        },
    )?;
    app.assert_text_visible("Products could not be loaded");
    tap(&mut app, "product-browser.retry")?;
    app.assert_text_visible("Loading products");
    let state = app
        .harness
        .runtime
        .get_global_state_mut::<ProductBrowserState>()
        .unwrap();
    assert_eq!(state.product_request().refresh_generation, 1);
    state.products = AsyncSnapshot::with_data(
        AsyncConnectionState::Done,
        ProductPage {
            products: vec![],
            total: 0,
            ..products()
        },
    );
    state.query = "unknown".into();
    app.pump()?;
    app.tap_text("Clear filters")?;
    assert!(app
        .harness
        .runtime
        .get_global_state::<ProductBrowserState>()
        .unwrap()
        .query
        .is_empty());
    Ok(())
}
