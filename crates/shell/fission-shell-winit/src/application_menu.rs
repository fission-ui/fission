use anyhow::{Context, Result};
use fission_core::{Action, ActionEnvelope, Env};
use tray_icon::menu::{
    accelerator::{Key, KeyAccelerator, Modifiers},
    Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu,
};

const ABOUT_ID: &str = "application-menu.about";
const QUIT_ID: &str = "application-menu.quit";

/// Actions dispatched by the optional native application menu.
#[derive(Clone, Debug)]
pub struct ApplicationMenuConfig {
    about_action: ActionEnvelope,
    quit_action: ActionEnvelope,
}

impl ApplicationMenuConfig {
    /// Creates a native menu that routes About and Quit to application reducers.
    pub fn new<A, Q>(about_action: A, quit_action: Q) -> Self
    where
        A: Action,
        Q: Action,
    {
        Self {
            about_action: about_action.into(),
            quit_action: quit_action.into(),
        }
    }

    fn action_for_id(&self, id: &str) -> Option<&ActionEnvelope> {
        match id {
            ABOUT_ID => Some(&self.about_action),
            QUIT_ID => Some(&self.quit_action),
            _ => None,
        }
    }
}

pub(crate) struct ActiveApplicationMenu {
    _menu: Menu,
    config: ApplicationMenuConfig,
}

impl ActiveApplicationMenu {
    pub(crate) fn build(config: ApplicationMenuConfig, title: &str, env: &Env) -> Result<Self> {
        let about_item = MenuItem::with_id(ABOUT_ID, env.tr("About"), true, None);
        let separator = PredefinedMenuItem::separator();
        let quit_item = MenuItem::with_id(QUIT_ID, env.tr("Quit"), true, None);
        quit_item
            .set_key_accelerator(Some(KeyAccelerator::new(
                Some(Modifiers::SUPER),
                Key::Character("q".into()),
            )))
            .context("failed to configure the Quit shortcut")?;
        let application_menu =
            Submenu::with_items(title, true, &[&about_item, &separator, &quit_item])
                .context("failed to create the application menu")?;
        let menu = Menu::with_items(&[&application_menu])
            .context("failed to create the application menu bar")?;
        menu.init_for_nsapp();
        Ok(Self {
            _menu: menu,
            config,
        })
    }

    pub(crate) fn action_for_event(&self, event: &MenuEvent) -> Option<ActionEnvelope> {
        self.config.action_for_id(event.id.as_ref()).cloned()
    }
}

#[cfg(test)]
mod tests {
    use super::{ApplicationMenuConfig, ABOUT_ID, QUIT_ID};
    use fission_core::action::{Redo, Undo};
    use fission_core::ActionEnvelope;

    #[test]
    fn menu_entries_resolve_to_their_configured_actions() {
        let config = ApplicationMenuConfig::new(Undo, Redo);

        assert_eq!(
            config.action_for_id(ABOUT_ID),
            Some(&ActionEnvelope::from(Undo))
        );
        assert_eq!(
            config.action_for_id(QUIT_ID),
            Some(&ActionEnvelope::from(Redo))
        );
        assert_eq!(config.action_for_id("application-menu.unknown"), None);
    }
}
