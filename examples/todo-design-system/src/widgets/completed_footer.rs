use crate::state::TodoState;
use fission::prelude::*;

fission_component! {
    pub(super) CompletedFooter<TodoState>
    view(_footer, state, cx) {
        let tokens = &cx.view.env().theme.tokens;
    } => Row(
        children: [
            Button(
                key: "clear-completed",
                variant: ButtonVariant::Ghost,
                child: Text(cx.view.tr("todo.clear_completed")).color(tokens.colors.text_muted),
                on_press: reduce { state.clear_completed(); },
            )
                .semantics_identifier("todo.clear_completed"),
        ],
    )
}
