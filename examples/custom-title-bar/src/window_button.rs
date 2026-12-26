use crate::state::{control_window, AppState, ControlWindow};
use fission::prelude::*;

fission_component! {
    pub(crate) WindowButton<AppState> {
        command: WindowCommand,
        label_key: &'static str,
        identifier: &'static str,
        glyph: &'static str,
    }

    view(button, _state, cx) {
        let icon = Icon::svg(button.glyph).color(cx.view.env().theme.tokens.colors.on_primary);
        let action = cx.build.bind(
            ControlWindow(button.command.clone()),
            reduce_with!(control_window),
        );
    } => Button(
        icon_content: ButtonIconContent::new(icon, cx.view.tr(button.label_key)),
        variant: ButtonVariant::Ghost,
        on_press: action,
    )
        .semantics_identifier(button.identifier)
}
