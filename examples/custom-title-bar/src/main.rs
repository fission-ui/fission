use custom_title_bar::{environment, App, AppState};
use fission::prelude::*;

fn main() -> anyhow::Result<()> {
    let env = environment();
    let note = custom_title_bar::initial_note(&env);
    let title = env.tr("window.title");
    DesktopApp::<AppState, _>::new(App)
        .with_fonts(custom_title_bar::FONTS)
        .with_env(env)
        .with_state_init(move |state| *state = note)
        .with_title(title)
        .with_decorations(false)
        .run()
}
