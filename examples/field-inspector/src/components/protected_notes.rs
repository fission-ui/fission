use crate::components::ui::{BodyText, SoftPanel};
use crate::model::FieldInspectorState;
use fission::prelude::*;
fission_component! {
    pub ProtectedNotes<FieldInspectorState> {}
    view(_notes, state, cx) {
        let tokens = &cx.view.env().theme.tokens;
        let typography = &tokens.typography;
    } =>
        if state.sensitive_unlocked {
            SoftPanel(
                Column(
                    gap: tokens.spacing.s,
                    children: [
                        Text(cx.view.tr("inspection.security.note")).size(typography.body_large_size).weight(typography.font_weight_bold),
                        BodyText(cx.view.tr("inspection.security.instructions")),
                    ],
                ),
            )
        } else {
            SoftPanel(BodyText(cx.view.tr("inspection.security.hidden")))
        }
}
