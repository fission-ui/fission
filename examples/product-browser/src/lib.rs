mod api;
mod components;
mod model;
mod translations;

pub use api::{
    fetch_categories, fetch_products, ApiError, Product, ProductCategory, ProductPage,
    CATEGORIES_JOB, PRODUCTS_JOB,
};
pub use components::browser::ProductBrowserApp;
pub use model::ProductBrowserState;
pub use translations::translation_bundles;

/// The browser as another app mounts it, such as the example showcase. The host
/// already names the example, so the header drops the app title.
pub fn embedded_state() -> ProductBrowserState {
    ProductBrowserState {
        embedded: true,
        ..ProductBrowserState::default()
    }
}

pub fn environment() -> fission::core::Env {
    use fission::prelude::*;
    use fission::theme::{ComponentSize, ComponentState};
    let mut env = Env::default();
    for bundle in translation_bundles() {
        env.i18n.add_bundle(bundle);
    }
    let mut tokens = env.theme.tokens.clone();
    let colors = &mut tokens.colors;
    colors.primary = Color {
        r: 179,
        g: 59,
        b: 7,
        a: 255,
    };
    colors.primary_hover = Color {
        r: 146,
        g: 41,
        b: 0,
        a: 255,
    };
    colors.background = Color {
        r: 253,
        g: 249,
        b: 244,
        a: 255,
    };
    colors.surface = Color {
        r: 242,
        g: 235,
        b: 227,
        a: 255,
    };
    colors.text_primary = Color {
        r: 40,
        g: 26,
        b: 18,
        a: 255,
    };
    colors.text_secondary = Color {
        r: 106,
        g: 86,
        b: 72,
        a: 255,
    };
    colors.border = colors.surface;
    env.theme = Theme::from_tokens(tokens, DesignMode::Light);

    // Keep the compact category picker as tall as the search field. The
    // desktop toolbar still uses the default, denser select recipe.
    let text_size = env.theme.tokens.typography.body_large_size;
    let select = &mut env.theme.components_mut().select;
    let mut touch = select.resolve_trigger(ComponentSize::Md, ComponentState::Default);
    touch.height = Some(48.0);
    touch.font_size = Some(text_size);
    select.sizes.push((ComponentSize::Xl, touch));
    env
}

#[cfg(not(any(target_arch = "wasm32", target_os = "android", target_os = "ios")))]
pub fn run_desktop() -> anyhow::Result<()> {
    let env = environment();
    fission::prelude::DesktopApp::<ProductBrowserState, _>::new(ProductBrowserApp)
        .with_title(env.tr("product_browser.title"))
        .with_env(env)
        .with_async(|asyncs| {
            asyncs.register_job(PRODUCTS_JOB, |request, _| fetch_products(request));
            asyncs.register_job(CATEGORIES_JOB, |request, _| fetch_categories(request));
        })
        .run()
}
