use fission::prelude::*;
use store_sqlite::{environment, AppState, PrepareDatabase, Projects};

fn main() -> anyhow::Result<()> {
    let env = environment();
    let title = env.tr("projects.title");
    DesktopApp::<AppState, _>::new(Projects)
        .with_title(title)
        .with_fonts(store_sqlite::FONTS)
        .with_env(env)
        .with_startup_action(PrepareDatabase)
        .run()
}
