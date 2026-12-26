use crate::state::TodoState;
use fission::prelude::*;

fission_component! {
    pub(super) ThemeSwitch<TodoState>
    view(_switch, state, cx) {
        let (icon, label) = if state.theme_mode == DesignMode::Light {
            (
                material::device::dark_mode::outlined(),
                cx.view.tr("todo.theme.dark"),
            )
        } else {
            (
                material::device::light_mode::outlined(),
                cx.view.tr("todo.theme.light"),
            )
        };
    } => Button(
        variant: ButtonVariant::Ghost,
        icon_content: ButtonIconContent::new(Icon::svg(icon), label),
        key: "appearance",
        on_press: reduce {
            state.theme_mode = if state.theme_mode == DesignMode::Light {
                DesignMode::Dark
            } else {
                DesignMode::Light
            };
        },
    )
        .semantics_identifier("todo.theme")
}
