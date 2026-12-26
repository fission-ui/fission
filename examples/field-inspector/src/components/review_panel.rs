use super::activity_log::ActivityLog;
use super::ui::{ActionButton, BodyText, SoftPanel};
use crate::model::{
    on_copy_report_summary, on_finish_report, on_schedule_reminder, CopyReportSummary,
    FieldInspectorState, FinishReport, ScheduleReminder,
};
use fission::prelude::*;

fission_component! {
    pub ReviewPanel<FieldInspectorState> {}
    view(_panel, state, cx) {
        let copy = with_reducer!(cx.build, CopyReportSummary, on_copy_report_summary);
        let reminder = with_reducer!(cx.build, ScheduleReminder, on_schedule_reminder);
        let finish = with_reducer!(cx.build, FinishReport, on_finish_report);
        let tokens = &cx.view.env().theme.tokens;
        let done = state.completed_checklist.contains("report");
        let summary = state.report_summary();
        let copied = state.copied_summary.as_ref() == Some(&summary);
    } => Container(
        Column(
            gap: tokens.spacing.m,
            children: [
                Text(cx.view.tr("inspection.local")).color(tokens.colors.text_secondary),
                SoftPanel(BodyText(summary)),
                Row(
                    gap: tokens.spacing.s,
                    wrap: ir_op::FlexWrap::Wrap,
                    children: [
                        if state.copying {
                            Spinner(
                                id: WidgetId::explicit("report.copy.pending"),
                                label: None,
                                color: None,
                                motion: SpinnerMotion::Default,
                            )
                        } else {
                            ActionButton(
                                "field-inspector.review.copy".to_string(),
                                cx.view.tr(if copied {
                                    "inspection.copied"
                                } else {
                                    "inspection.copy"
                                }),
                                copy,
                                ButtonVariant::SecondaryGray,
                            )
                        }
                        if !done {
                            ActionButton(
                                "field-inspector.review.reminder".to_string(),
                                cx.view.tr("inspection.reminder"),
                                reminder,
                                ButtonVariant::SecondaryColor,
                            )
                        },
                    ],
                ),
                if done {
                    Text(cx.view.tr("inspection.finished")).color(tokens.colors.primary)
                } else if state.can_finish() {
                    ActionButton(
                        "field-inspector.review.finish".to_string(),
                        cx.view.tr("inspection.finish"),
                        finish,
                        ButtonVariant::Primary,
                    )
                } else {
                    Text(cx.view.tr("inspection.remaining")).color(tokens.colors.text_secondary)
                }
                ActivityLog(),
            ],
        ),
    )
        .padding_all(tokens.spacing.m)
}
