//! Reducers for choosing an order, working through its checklist and preparing a local report.

use super::*;

#[fission_reducer(SelectOrder)]
pub fn on_select_order(
    state: &mut FieldInspectorState,
    order_id: String,
    ctx: &mut ReducerContext<FieldInspectorState>,
) {
    change_order(state, order_id, ctx);
}

pub(super) fn change_order(
    state: &mut FieldInspectorState,
    order_id: String,
    ctx: &mut ReducerContext<FieldInspectorState>,
) {
    if state.orders.iter().any(|order| order.id == order_id) {
        if state.selected_order_id != order_id {
            sensors::disconnect(state, ctx);
        }
        state.reset_for_order(order_id);
    }
}

#[fission_reducer(SelectPanel)]
pub fn on_select_panel(state: &mut FieldInspectorState, panel: InspectorPanel) {
    state.panel_open = state.panel != panel || !state.panel_open;
    state.panel = panel;
}

#[fission_reducer(ShowOrders)]
pub fn show_orders(state: &mut FieldInspectorState) {
    state.orders_visible = true;
}

#[fission_reducer(StartInspection)]
pub fn on_start_inspection(
    state: &mut FieldInspectorState,
    ctx: &mut ReducerContext<FieldInspectorState>,
) {
    state.started = true;
    state.weather = AsyncSnapshot::waiting();
    state.weather_generation = state.weather_generation.saturating_add(1);
    state.log(
        "Inspection started",
        "Capability readiness checks are running",
        CapabilityState::Pending,
    );

    let ok: ActionEnvelope = CapabilitySucceeded.into();
    let err: ActionEnvelope = CapabilityFailed.into();

    ctx.effects
        .notifications()
        .settings()
        .on_ok(ok.clone())
        .on_err(err.clone());
    ctx.effects
        .geolocation()
        .permission()
        .on_ok(ok.clone())
        .on_err(err.clone());
    ctx.effects
        .geolocation()
        .request_permission(GeolocationPermissionRequest {
            precise: true,
            background: false,
        })
        .on_ok(ok.clone())
        .on_err(err.clone());
    ctx.effects
        .geolocation()
        .current_position(GeolocationPositionRequest {
            high_accuracy: true,
            timeout_ms: Some(5_000),
            maximum_age_ms: Some(60_000),
        })
        .on_ok(ok.clone())
        .on_err(err.clone());
    ctx.effects
        .camera()
        .availability()
        .on_ok(ok.clone())
        .on_err(err.clone());
    ctx.effects
        .camera()
        .request_permission(CameraPermissionRequest {
            reason: Some("Capture field evidence and scan asset labels".into()),
        })
        .on_ok(ok.clone())
        .on_err(err.clone());
    ctx.effects
        .microphone()
        .availability()
        .on_ok(ok.clone())
        .on_err(err.clone());
    ctx.effects
        .microphone()
        .request_permission(MicrophonePermissionRequest {
            reason: Some("Attach a short voice note to the field report".into()),
        })
        .on_ok(ok.clone())
        .on_err(err.clone());
    ctx.effects
        .nfc()
        .availability()
        .on_ok(ok.clone())
        .on_err(err.clone());
    ctx.effects
        .biometrics()
        .availability()
        .on_ok(ok.clone())
        .on_err(err.clone());
    ctx.effects
        .passkeys()
        .availability()
        .on_ok(ok.clone())
        .on_err(err.clone());
    ctx.effects
        .bluetooth()
        .availability()
        .on_ok(ok.clone())
        .on_err(err.clone());
    ctx.effects
        .wifi()
        .availability()
        .on_ok(ok.clone())
        .on_err(err.clone());
    ctx.effects
        .volume()
        .get_level(VolumeStream::Media)
        .on_ok(ok)
        .on_err(err);
}

#[fission_reducer(CopyReportSummary)]
pub fn on_copy_report_summary(
    state: &mut FieldInspectorState,
    ctx: &mut ReducerContext<FieldInspectorState>,
) {
    state.panel = InspectorPanel::Review;
    if state.copying {
        return;
    }
    state.copying = true;
    state.copy_generation = state.copy_generation.wrapping_add(1);
    state.copied_summary = None;
    let summary = state.report_summary();
    let result = ctx.effects.bind(
        ReportCopied((state.copy_generation, summary.clone())),
        reduce_with!(on_report_copied),
    );
    ctx.effects
        .clipboard()
        .write_text(ClipboardWriteTextRequest { text: summary })
        .on_ok(result.clone())
        .on_err(result);
}

#[fission_reducer(ReportCopied)]
fn on_report_copied(
    state: &mut FieldInspectorState,
    copy: (u64, String),
    ctx: &mut ReducerContext<FieldInspectorState>,
) {
    let (generation, summary) = copy;
    if generation != state.copy_generation || !state.copying {
        return;
    }
    state.copying = false;
    if ctx.input.capability_ok(WRITE_CLIPBOARD_TEXT).is_some() {
        state.copied_summary = Some(summary);
        state.log(
            "Clipboard",
            "Report summary copied",
            CapabilityState::Complete,
        );
    } else {
        state.log(
            "Clipboard",
            "Could not copy the report",
            CapabilityState::Error,
        );
    }
}

#[fission_reducer(ScheduleReminder)]
pub fn on_schedule_reminder(
    state: &mut FieldInspectorState,
    ctx: &mut ReducerContext<FieldInspectorState>,
) {
    state.panel = InspectorPanel::Review;
    let order = state.selected_order();
    let ok: ActionEnvelope = CapabilitySucceeded.into();
    let err: ActionEnvelope = CapabilityFailed.into();
    ctx.effects
        .notifications()
        .schedule(NotificationRequest {
            id: NotificationId::new(format!("{}-reminder", order.id)),
            title: format!("Inspection reminder: {}", order.id),
            body: format!("Finish {} before {}", order.asset.name, order.due),
            subtitle: Some(order.site.into()),
            badge: Some(1),
            sound: NotificationSound::Default,
            deep_link: Some(format!("field-inspector://work-orders/{}", order.id)),
            actions: vec![NotificationActionButton {
                id: "open".into(),
                title: "Open job".into(),
                foreground: true,
                ..Default::default()
            }],
            schedule: NotificationSchedule::AfterMillis(30_000),
        })
        .on_ok(ok.clone())
        .on_err(err.clone());
    ctx.effects
        .notifications()
        .set_badge_count(SetBadgeCountRequest { count: Some(1) })
        .on_ok(ok)
        .on_err(err);
}

#[fission_reducer(AdjustAlertVolume)]
pub fn on_adjust_alert_volume(
    state: &mut FieldInspectorState,
    direction: VolumeAdjustDirection,
    ctx: &mut ReducerContext<FieldInspectorState>,
) {
    state.panel = InspectorPanel::Overview;
    let ok: ActionEnvelope = CapabilitySucceeded.into();
    let err: ActionEnvelope = CapabilityFailed.into();
    ctx.effects
        .volume()
        .adjust_level(VolumeAdjustRequest {
            stream: VolumeStream::Media,
            direction,
            step: 8,
        })
        .on_ok(ok)
        .on_err(err);
}

#[fission_reducer(FinishReport)]
pub fn on_finish_report(
    state: &mut FieldInspectorState,
    ctx: &mut ReducerContext<FieldInspectorState>,
) {
    state.panel = InspectorPanel::Review;
    if !state.can_finish() || state.completed_checklist.contains("report") {
        return;
    }
    state.complete_check("report");
    let order = state.selected_order();
    let ok: ActionEnvelope = CapabilitySucceeded.into();
    let err: ActionEnvelope = CapabilityFailed.into();
    ctx.effects
        .notifications()
        .show(NotificationRequest {
            id: NotificationId::new(format!("{}-ready", order.id)),
            title: "Inspection ready for review".into(),
            body: format!("{} is ready for review", order.asset.id),
            subtitle: Some(order.site.into()),
            badge: Some(0),
            sound: NotificationSound::Default,
            deep_link: Some(format!("field-inspector://work-orders/{}/report", order.id)),
            actions: Vec::new(),
            schedule: NotificationSchedule::Immediate,
        })
        .on_ok(ok.clone())
        .on_err(err.clone());
    ctx.effects
        .haptics()
        .notification(HapticNotificationRequest {
            kind: HapticNotificationKind::Success,
        })
        .on_ok(ok)
        .on_err(err);
}

#[cfg(test)]
mod tests {
    use super::*;
    use fission::core::{registry::ActionRegistry, Runtime};

    fn report_runtime() -> anyhow::Result<Runtime> {
        let mut runtime = Runtime::default();
        runtime.add_app_state(Box::new(FieldInspectorState::default()))?;
        let mut registry = ActionRegistry::new();
        registry.register(reduce_with!(on_report_copied));
        registry.register(reduce_with!(on_finish_report));
        runtime.absorb_registry(registry);
        Ok(runtime)
    }

    #[test]
    fn copied_draft_is_not_a_completed_inspection_and_late_replies_are_ignored(
    ) -> anyhow::Result<()> {
        let mut runtime = report_runtime()?;
        let widget = WidgetId::explicit("inspection.copy");
        let ok = ActionInput::CapabilityOk {
            capability: WRITE_CLIPBOARD_TEXT.name.into(),
            req_id: 1,
            payload: serde_json::to_vec(&())?,
        };
        let state = runtime.get_app_state_mut::<FieldInspectorState>().unwrap();
        state.copying = true;
        let copy = (state.copy_generation, state.report_summary());
        runtime.dispatch_with_input(ReportCopied(copy.clone()).into(), widget, &ok)?;
        let state = runtime.get_app_state_mut::<FieldInspectorState>().unwrap();
        assert_eq!(state.copied_summary, Some(copy.1.clone()));
        assert!(!state.copying);
        assert_eq!(state.checklist_progress(), (0, 5));
        state.reset_for_order("WO-1052".into());
        state.copying = true;
        runtime.dispatch_with_input(ReportCopied(copy).into(), widget, &ok)?;
        let state = runtime.get_app_state::<FieldInspectorState>().unwrap();
        assert!(state.copying);
        assert!(state.copied_summary.is_none());
        Ok(())
    }

    #[test]
    fn a_local_report_requires_all_four_site_checks() -> anyhow::Result<()> {
        let mut runtime = report_runtime()?;
        let widget = WidgetId::explicit("inspection.finish");
        runtime.dispatch(FinishReport.into(), widget)?;
        let state = runtime.get_app_state_mut::<FieldInspectorState>().unwrap();
        assert_eq!(state.checklist_progress(), (0, 5));
        for check in ["identity", "evidence", "voice", "sensors"] {
            state.complete_check(check);
        }
        runtime.dispatch(FinishReport.into(), widget)?;
        let state = runtime.get_app_state::<FieldInspectorState>().unwrap();
        assert_eq!(state.checklist_progress(), (5, 5));
        Ok(())
    }
}
