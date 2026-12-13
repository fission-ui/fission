use crate::catalog::Example;
use fission::prelude::*;
use wasm_bindgen::prelude::*;

const MOUNT: &str = "#fission-web-mount";

/// Let the selected example own its WebApp, including jobs and platform callbacks.
/// There is no second state store, proxy action registry or simulated host.
#[wasm_bindgen]
pub fn mount(slug: &str) -> Result<(), JsValue> {
    console_error_panic_hook::set_once();
    let example = Example::from_slug(slug).ok_or_else(|| JsValue::from_str("Unknown example"))?;
    run(example).map_err(|error| JsValue::from_str(&error.to_string()))
}

fn run(example: Example) -> anyhow::Result<()> {
    match example {
        Example::Counter => WebApp::<(), _>::new(counter::CounterApp::new())
            .mount(MOUNT)
            .run(),
        Example::Tasks => {
            use todo_design_system_example as todo;
            let mut env = Env::default();
            for bundle in todo::translation_bundles() {
                env.i18n.add_bundle(bundle);
            }
            WebApp::<todo::TodoState, _>::new(todo::TodoApp)
                .mount(MOUNT)
                .with_env(env)
                .with_design_system::<todo::TodoDesignSystem>(DesignMode::Light)
                .with_sync_env(todo::configure_env)
                .run()
        }
        Example::Market => {
            use product_browser as market;
            WebApp::<market::ProductBrowserState, _>::new(market::ProductBrowserApp)
                .mount(MOUNT)
                .with_env(market::environment())
                .with_state_init(|state| *state = market::embedded_state())
                .with_async(|registry| {
                    registry
                        .register_job(market::PRODUCTS_JOB, |req, _| market::fetch_products(req));
                    registry.register_job(market::CATEGORIES_JOB, |req, _| {
                        market::fetch_categories(req)
                    });
                })
                .run()
        }
        Example::Pipeline => {
            use interactive_canvas_example as flow;
            WebApp::<flow::CanvasExampleState, _>::new(flow::InteractiveCanvasExample)
                .mount(MOUNT)
                .with_env(flow::environment())
                .run()
        }
        Example::Projects => WebApp::<store_sqlite::AppState, _>::new(store_sqlite::Projects)
            .mount(MOUNT)
            .with_env(store_sqlite::environment())
            .with_fonts(store_sqlite::FONTS)
            .with_startup_action(store_sqlite::PrepareDatabase)
            .run(),
        Example::Scratchpad => {
            use custom_title_bar as note;
            let env = note::environment();
            WebApp::<note::AppState, _>::new(note::App)
                .mount(MOUNT)
                .with_fonts(note::FONTS)
                .with_env(env.clone())
                .with_state_init(move |state| {
                    *state = note::initial_note(&env);
                    state.embedded = true;
                })
                .run()
        }
        Example::FieldInspector => field_inspector::web_app().run(),
    }
}
