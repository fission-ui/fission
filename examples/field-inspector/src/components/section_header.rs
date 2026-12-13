use crate::components::ui::{MutedText, TitleScale, TitleText};
use crate::model::FieldInspectorState;
use fission::prelude::*;

fission_component! {
    pub SectionHeader<FieldInspectorState> { title: String, body: String }
    view(header, _state, cx) {} =>
        Column(
            gap: cx.view.env().theme.tokens.spacing.xs,
            children: [
                TitleText(header.title.clone(), TitleScale::Section),
                MutedText(header.body.clone()),
            ],
        )
}
