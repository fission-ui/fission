//! A todo list styled entirely by a design system generated at build time.
//!
//! `build.rs` compiles a Design System Package into `TodoDesignSystem`. The
//! widgets read colours, spacing, type and component styles from the theme that
//! type produces, and every label from the translation files in `i18n/`.

use fission::prelude::*;

include!(concat!(env!("OUT_DIR"), "/todo_design_system.rs"));

mod state;
mod translations;
mod widgets;

pub use state::TodoState;
pub use translations::translation_bundles;
pub use widgets::TodoApp;

pub fn configure_env(state: &TodoState, env: &mut Env) {
    env.theme = TodoDesignSystem::theme(state.theme_mode);
    env.window.title = WindowTitle::plain(env.tr("todo.window_title"));
}

#[cfg(not(any(target_arch = "wasm32", target_os = "android", target_os = "ios")))]
pub fn run_desktop() -> anyhow::Result<()> {
    let mut env = Env::default();
    for bundle in translation_bundles() {
        env.i18n.add_bundle(bundle);
    }
    DesktopApp::<TodoState, _>::new(TodoApp)
        .with_env(env)
        .with_design_system::<TodoDesignSystem>(DesignMode::Light)
        .with_sync_env(configure_env)
        .run()
}

#[cfg(test)]
mod tests {
    use super::*;
    use fission_test::{TestDriver, TestHarness};

    #[test]
    fn completion_and_clear_follow_the_same_task_in_both_languages() -> anyhow::Result<()> {
        for (locale, title, first, after) in [
            ("en-US", "My tasks", "Pick up coffee", "2 of 4 complete"),
            ("es-ES", "Mis tareas", "Comprar café", "2 de 4 completadas"),
        ] {
            let mut harness = TestHarness::new(TodoState::default()).with_root_widget(TodoApp);
            harness.env.theme = TodoDesignSystem::theme(DesignMode::Light);
            harness.env.locale = fission::i18n::Locale::from(locale);
            for bundle in translation_bundles() {
                harness.env.i18n.add_bundle(bundle);
            }
            let mut app = TestDriver::new(harness);
            app.set_viewport(390.0, 800.0);
            app.pump()?;
            assert!(app.find_text(title).is_some());
            app.tap_text(first)?;
            assert!(app.find_text(after).is_some());
            let clear = app
                .find_semantics_identifier("todo.clear_completed")
                .unwrap()
                .bounds;
            app.tap_point(
                clear.x() + clear.width() / 2.0,
                clear.y() + clear.height() / 2.0,
            )?;
            assert!(app.find_text(first).is_none());
            assert!(app
                .find_semantics_identifier("todo.clear_completed")
                .is_none());
            assert!(app.find_semantics_identifier("todo.item.3").is_some());
        }
        Ok(())
    }
}
