use custom_title_bar::{environment, App, AppState};
use fission::prelude::*;

fn main() -> anyhow::Result<()> {
    let env = environment();
    let note = custom_title_bar::initial_note(&env);
    let title = env.tr("window.title");
    let app = DesktopApp::<AppState, _>::new(App)
        .with_fonts(custom_title_bar::FONTS)
        .with_env(env)
        .with_state_init(move |state| *state = note)
        .with_title(title)
        .with_decorations(false);
    #[cfg(not(any(target_arch = "wasm32", target_os = "android", target_os = "ios")))]
    let app = app.on_window_close_requested(reduce_with!(custom_title_bar::on_close_requested));
    app.run()
}
