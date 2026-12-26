use crate::state::AppState;
use crate::window_button::WindowButton;
use fission::prelude::*;

fission_component! {
    pub(crate) WindowButtons<AppState>
    view(_buttons, _state, cx) {
        let (command, key, icon) = if cx.view.env().window.maximized == Some(true) {
            (
                WindowCommand::Restore,
                "window.restore",
                material::image::filter_none::regular(),
            )
        } else {
            (
                WindowCommand::Maximize,
                "window.maximize",
                material::image::crop_square::regular(),
            )
        };
    } => Row(
        flex_shrink: 0.0_f32,
        children: [
            WindowButton(
                WindowCommand::Minimize,
                "window.minimize",
                "window.minimize",
                material::content::remove::regular(),
            ),
            WindowButton(command, key, "window.maximize", icon),
            WindowButton(
                WindowCommand::Close,
                "window.close",
                "window.close",
                material::navigation::close::regular(),
            ),
        ],
    )
}
