use crate::state::TodoState;
use fission::prelude::*;

fission_component! {
    /// One task. The whole label toggles it, and keys survive removal.
    pub(super) TodoRow<TodoState> {
        id: usize,
        title: String,
        done: bool,
    } |row, _state, cx| {
        let tokens = &cx.view.env().theme.tokens;
    } =>
        Container(
            Checkbox(
                key: row.id,
                handler: "toggle",
                semantics_identifier: format!("todo.item.{}", row.id),
                checked: row.done,
                on_toggle: |row, state, _cx| state.toggle(row.id),
                label: row.title.clone(),
            ),
        )
        .width_length(Length::percent(100.0))
        .align_child(fission::op::BoxAlignment::Start)
        .padding([0.0, 0.0, tokens.spacing.m, tokens.spacing.m])
        .border_bottom(tokens.colors.divider, 1.0)
}
