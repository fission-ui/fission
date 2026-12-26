use crate::components::activity_log_row::ActivityLogRow;
use crate::components::ui::{BodyText, PanelCard, TitleScale, TitleText};
use crate::model::FieldInspectorState;
use fission::prelude::*;
fission_component! {
    pub ActivityLog<FieldInspectorState> {}
    view(_log, state, cx) {} => PanelCard(
        Column(
            gap: cx.view.env().theme.tokens.spacing.s,
            children: [
                TitleText(cx.view.tr("inspection.log.title"), TitleScale::Section),
                Column(
                    gap: cx.view.env().theme.tokens.spacing.s,
                    children: [
                        if state.logs.is_empty() {
                            BodyText(cx.view.tr("inspection.log.empty"))
                        }
                        for (index, log) in state.logs.iter().cloned().enumerate() {
                            ActivityLogRow(log, key: index)
                        },
                    ],
                ),
            ],
        ),
    )
}
