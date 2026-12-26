use super::panel_tabs::Section;
use super::priority_badge::PriorityBadge;
use crate::model::{FieldInspectorState, InspectorPanel};
use fission::op::{AlignItems, FlexWrap};
use fission::prelude::*;

fission_component! {
    pub(super) Inspection<FieldInspectorState> {
        compact: bool,
    }

    view(page, state, cx) {
        let tokens = &cx.view.env().theme.tokens;
        let ty = &tokens.typography;
        let order = state.selected_order();
        let (done, total) = state.checklist_progress();
        let summary = cx
            .view
            .tr("inspection.progress")
            .replace("{done}", &done.to_string())
            .replace("{total}", &total.to_string());
        let panels = [
            InspectorPanel::Verify,
            InspectorPanel::Evidence,
            InspectorPanel::Sensors,
            InspectorPanel::Review,
            InspectorPanel::Security,
            InspectorPanel::Overview,
        ];
    } => Scroll(
        id: WidgetId::explicit(&format!("field-inspector.detail.{}", order.id)),
        flex_grow: 1.0,
        child: Column(
            align_items: AlignItems::Center,
            children: [
                Container(
                    Column(
                        gap: tokens.spacing.m,
                        children: [
                            Row(
                                gap: tokens.spacing.m,
                                align_items: AlignItems::Center,
                                children: [
                                    Text(order.id)
                                        .weight(ty.font_weight_bold)
                                        .size(ty.body_large_size),
                                    PriorityBadge(order.priority),
                                ],
                            ),
                            Text(order.title)
                                .size(if page.compact {
                                    ty.heading2_size
                                } else {
                                    ty.heading1_size
                                })
                                .weight(ty.font_weight_bold),
                            Row(
                                gap: tokens.spacing.m,
                                wrap: FlexWrap::Wrap,
                                children: [
                                    Row(
                                        gap: tokens.spacing.xs,
                                        align_items: AlignItems::Center,
                                        children: [
                                            Icon::svg(material::communication::location_on::outlined()).size(ty.body_large_size),
                                            Text(order.site),
                                        ],
                                    ),
                                    Row(
                                        gap: tokens.spacing.xs,
                                        align_items: AlignItems::Center,
                                        children: [
                                            Icon::svg(material::action::calendar_today::outlined()).size(ty.body_large_size),
                                            Text(order.due),
                                        ],
                                    ),
                                ],
                            ),
                            Column(
                                gap: tokens.spacing.xs,
                                children: [
                                    Text(summary.clone()).weight(ty.font_weight_bold),
                                    ProgressBar(
                                        value: done as f32 / total.max(1) as f32,
                                        label: summary,
                                    ),
                                ],
                            ),
                            Column(
                                gap: tokens.spacing.s,
                                children: [
                                    for panel in panels {
                                        Section(panel, key: panel.label())
                                    },
                                ],
                            ),
                        ],
                    ),
                )
                    .width_length(Length::percent(100.0))
                    .max_width(780.0)
                    .padding_all(if page.compact {
                        tokens.spacing.m
                    } else {
                        tokens.spacing.xl
                    }),
            ],
        ),
    )
}
