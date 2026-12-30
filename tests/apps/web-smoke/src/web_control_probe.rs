//! Additional scroll targets for browser accessibility tests.
use super::CounterState;
use fission::prelude::*;
use std::sync::Arc;

#[fission_reducer(SetReportPeriod)]
fn set_report_period(state: &mut CounterState, index: usize) {
    state.report_period = index;
}

#[fission_reducer(SetSlider, no_eq)]
fn set_slider(state: &mut CounterState, value: f32) {
    state.slider_value = value;
}

#[fission_reducer(SetDialogOpen)]
fn set_dialog_open(state: &mut CounterState, open: bool) {
    state.dialog_open = open;
}

fission_component! {
    pub(super) WebControlProbe<CounterState>
    view(_controls, state, cx) {
        let period = with_reducer!(cx.build, SetReportPeriod(0), set_report_period);
        let download: Widget = Link::hyperlink(
            "Download report",
            Hyperlink::new("data:text/plain,report").download("Report.txt"),
        )
        .into();
        let link: Widget = Link::to("Read the guide", "/guide").into();
        let close = with_reducer!(cx.build, SetDialogOpen(false), set_dialog_open);
    } => Column(
        gap: cx.view.env().theme.tokens.spacing.m,
        children: [
            Slider(
                id: WidgetId::explicit("web-smoke.slider"),
                semantics_identifier: "web-smoke.slider".to_string(),
                label: Some("Smoke test slider".into()),
                value: state.slider_value,
                min: 0.0_f32,
                max: 100.0_f32,
                on_change: with_reducer!(cx.build, SetSlider(0.0), set_slider),
            ),
            Text(format!("Slider value: {:.0}", state.slider_value)),
            Checkbox(label: Some("Read only choice".into()), checked: true, disabled: true,),
            SegmentedControl(
                options: vec!["Daily".into(), "Weekly".into()],
                selected_index: state.report_period,
                on_change: Arc::new(move |index| period.with_action(&SetReportPeriod(index))),
            ),
            Button(
                child: Text("Review settings"),
                on_press: with_reducer!(cx.build, SetDialogOpen(true), set_dialog_open),
            )
                .semantics_identifier("web-smoke.review"),
            if state.dialog_open {
                Modal(
                    id: WidgetId::explicit("web-smoke.dialog"),
                    title: "Review settings",
                    content: ModalDescription::new("Check your selection."),
                    is_open: true,
                    on_dismiss: close.clone(),
                    close_semantics_identifier: Some("web-smoke.dialog.close".into()),
                    actions: vec![ModalAction {
                        label: "Done".into(),
                        on_press: Some(close.clone()),
                        is_primary: true,
                        semantics_identifier: Some("web-smoke.dialog.done".into()),
                    }],
                    motion: None,
                )
            },
            download,
            link,
        ],
    )
}
