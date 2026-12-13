use crate::state::TodoState;
use fission::op::AlignItems;
use fission::prelude::*;

/// Below this width the add button moves under the input and spans the column.
const STACKED_MAX_WIDTH: f32 = 340.0;

fission_component! {
    /// The input and button that add a task. Pressing Enter adds it too.
    pub(super) TodoComposer<TodoState>
    view(_composer, _state, cx) {
        let tokens = &cx.view.env().theme.tokens;
        let stacked = cx.view.viewport_size().width < STACKED_MAX_WIDTH;
    } =>
        if stacked {
            Column(
                gap: tokens.spacing.s,
                children: [ComposerInput(), ComposerAddButton(stacked)],
            )
        } else {
            Row(
                gap: tokens.spacing.s,
                align_items: AlignItems::End,
                children: [
                    Container(ComposerInput()).flex_grow(1.0),
                    ComposerAddButton(stacked),
                ],
            )
        }
}

fission_component! {
    ComposerInput<TodoState> |_input, state, cx| {} =>
        TextInput(
            size: fission::theme::ComponentSize::Xl,
            key: "draft",
            semantics_identifier: "todo.composer.input".to_string(),
            placeholder: Some(cx.view.tr("todo.composer.placeholder").into()),
            bind: state.draft,
            on_submit: reduce { state.add_draft(); },
        )
}

fission_component! {
    ComposerAddButton<TodoState> { stacked: bool } |button, state, cx| {} =>
        Button(
            size: fission::theme::ComponentSize::Xl,
            height: 48.0,
            width_length: button.stacked.then_some(Length::percent(100.0)),
            key: "add",
            variant: ButtonVariant::Primary,
            child: Text(cx.view.tr("todo.composer.add")),
            on_press: reduce { state.add_draft(); },
            disabled: state.draft.trim().is_empty(),
        ).semantics_identifier("todo.composer.add")
}
