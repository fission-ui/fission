mod app;
mod canvas_node_card;
mod canvas_panel;
mod example_header;
mod state;
mod viewer_panel;

#[cfg(any(not(target_arch = "wasm32"), feature = "standalone-entry"))]
use anyhow::Result;
pub use app::InteractiveCanvasExample;
use fission::i18n::{Locale, TranslationBundle};
use fission::prelude::*;

pub fn translation_bundles() -> Vec<TranslationBundle> {
    [
        ("en-US", include_str!("../i18n/en-US.json")),
        ("es-ES", include_str!("../i18n/es-ES.json")),
    ]
    .into_iter()
    .map(|(locale, json)| TranslationBundle {
        locale: Locale::from(locale),
        messages: serde_json::from_str(json).expect("checked-in translations"),
    })
    .collect()
}

pub fn environment() -> Env {
    let mut env = Env::default();
    for bundle in translation_bundles() {
        env.i18n.add_bundle(bundle);
    }
    let mut tokens = env.theme.tokens.clone();
    let colors = &mut tokens.colors;
    colors.primary = Color {
        r: 68,
        g: 72,
        b: 216,
        a: 255,
    };
    colors.surface = Color::WHITE;
    colors.background = Color {
        r: 239,
        g: 241,
        b: 251,
        a: 255,
    };
    colors.border = Color {
        r: 201,
        g: 206,
        b: 228,
        a: 255,
    };
    colors.text_primary = Color {
        r: 20,
        g: 22,
        b: 45,
        a: 255,
    };
    colors.text_secondary = Color {
        r: 78,
        g: 83,
        b: 113,
        a: 255,
    };
    env.theme = Theme::from_tokens(tokens, DesignMode::Light);
    env
}

pub use state::CanvasExampleState;

#[cfg(target_os = "android")]
const ANDROID_TEST_CONTROL_PORT: u16 = 48763;

#[cfg(all(target_arch = "wasm32", feature = "standalone-entry"))]
fn web_app() -> WebApp<CanvasExampleState, InteractiveCanvasExample> {
    WebApp::<CanvasExampleState, _>::new(InteractiveCanvasExample)
        .with_title(environment().tr("flow.title"))
        .with_env(environment())
        .mount("#fission-web-mount")
}

#[cfg(any(target_os = "android", target_os = "ios"))]
fn mobile_app() -> MobileApp<CanvasExampleState, InteractiveCanvasExample> {
    let app = MobileApp::<CanvasExampleState, _>::new(InteractiveCanvasExample)
        .with_title(environment().tr("flow.title"))
        .with_env(environment());
    #[cfg(target_os = "android")]
    let app = app.with_test_control_port(ANDROID_TEST_CONTROL_PORT);
    app
}

#[cfg(not(any(target_arch = "wasm32", target_os = "android", target_os = "ios")))]
pub fn run_desktop() -> Result<()> {
    DesktopApp::<CanvasExampleState, _>::new(InteractiveCanvasExample)
        .with_title(environment().tr("flow.title"))
        .with_env(environment())
        .run()
}

#[cfg(any(target_os = "android", target_os = "ios"))]
pub fn run_mobile() -> Result<()> {
    mobile_app().run()
}

#[cfg(target_os = "android")]
#[no_mangle]
fn android_main(app_handle: AndroidApp) {
    let _ = mobile_app().run_with_android_app(app_handle);
}

#[cfg(all(target_arch = "wasm32", feature = "standalone-entry"))]
#[wasm_bindgen::prelude::wasm_bindgen(start)]
pub fn run_web() -> Result<(), wasm_bindgen::JsValue> {
    console_error_panic_hook::set_once();
    web_app()
        .run()
        .map_err(|error| wasm_bindgen::JsValue::from_str(&error.to_string()))
}
