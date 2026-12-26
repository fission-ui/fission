use crate::components::protected_notes::ProtectedNotes;
use crate::components::section_header::SectionHeader;
use crate::components::ui::{
    ActionButton, Metric, PanelCard, ResponsiveGrid, DEFAULT_ITEM_MIN_WIDTH,
};
use crate::model::{
    on_authenticate_passkey, on_register_passkey, on_secure_unlock, AuthenticatePasskey,
    FieldInspectorState, RegisterPasskey, SecureUnlock,
};
use fission::prelude::*;
fission_component! {
    pub SecurityPanel<FieldInspectorState> {}
    view(_panel, state, cx) {
        let unlock = with_reducer!(cx.build, SecureUnlock, on_secure_unlock);
        let register = with_reducer!(cx.build, RegisterPasskey, on_register_passkey);
        let authenticate = with_reducer!(cx.build, AuthenticatePasskey, on_authenticate_passkey);
        let spacing = &cx.view.env().theme.tokens.spacing;
    } => PanelCard(
        Column(
            gap: spacing.m,
            children: [
                SectionHeader(
                    cx.view.tr("inspection.security.title"),
                    cx.view.tr("inspection.security.help"),
                ),
                Row(
                    gap: spacing.s,
                    wrap: ir_op::FlexWrap::Wrap,
                    children: [
                        ActionButton(
                            "field-inspector.security.biometric".to_string(),
                            cx.view.tr("inspection.security.unlock"),
                            unlock,
                            ButtonVariant::Primary,
                        ),
                        ActionButton(
                            "field-inspector.security.passkey-register".to_string(),
                            cx.view.tr("inspection.security.register"),
                            register,
                            ButtonVariant::SecondaryColor,
                        ),
                        ActionButton(
                            "field-inspector.security.passkey-authenticate".to_string(),
                            cx.view.tr("inspection.security.authenticate"),
                            authenticate,
                            ButtonVariant::SecondaryGray,
                        ),
                    ],
                ),
                ResponsiveGrid(
                    [
                        Metric(
                            cx.view.tr("inspection.security.notes"),
                            if state.sensitive_unlocked {
                                cx.view.tr("inspection.security.unlocked")
                            } else {
                                cx.view.tr("inspection.security.locked")
                            },
                            key: "security.protected-notes",
                        ),
                        Metric(
                            cx.view.tr("inspection.security.account"),
                            if state.passkey_verified {
                                cx.view.tr("inspection.security.verified")
                            } else {
                                cx.view.tr("inspection.status.pending")
                            },
                            key: "security.account-proof",
                        ),
                    ],
                    DEFAULT_ITEM_MIN_WIDTH,
                ),
                ProtectedNotes(),
            ],
        ),
    )
}
