use crate::components::capability_grid::CapabilityGrid;
use crate::components::ui::{MutedText, PanelCard, StatusPill, TitleScale, TitleText};
use crate::model::{CapabilityState, FieldInspectorState};
use fission::prelude::*;
fission_component! {
    pub CapabilityOverview<FieldInspectorState> {}
    view(_overview, state, cx) {
        let lines = state.capability_lines();
        let complete = lines
            .iter()
            .filter(|line| {
                matches!(
                    line.state,
                    CapabilityState::Complete | CapabilityState::Ready
                )
            })
            .count();
        let gap = cx.view.env().theme.tokens.spacing.s;
    } => PanelCard(
        Column(
            gap: gap,
            children: [
                Row(
                    gap: gap,
                    children: [
                        Column(
                            gap: cx.view.env().theme.tokens.spacing.xs,
                            flex_grow: 1.0,
                            children: [
                                TitleText(cx.view.tr("inspection.ready"), TitleScale::Section),
                                MutedText(cx
                                    .view
                                    .tr("inspection.status.count")
                                    .replace("{done}", &complete.to_string())
                                    .replace("{total}", &lines.len().to_string())),
                            ],
                        ),
                        StatusPill(
                            if state.started {
                                cx.view.tr("inspection.status.live")
                            } else {
                                cx.view.tr("inspection.status.idle")
                            },
                            if state.started {
                                CapabilityState::Ready
                            } else {
                                CapabilityState::Idle
                            },
                        ),
                    ],
                ),
                CapabilityGrid(lines),
            ],
        ),
    )
}
