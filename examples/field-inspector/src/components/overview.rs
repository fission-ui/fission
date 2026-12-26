use super::capability_overview::CapabilityOverview;
use super::ui::SmallButton;
use super::weather_card::WeatherCard;
use crate::api::WEATHER_JOB;
use crate::model::{on_adjust_alert_volume, AdjustAlertVolume};
use crate::model::{
    on_start_inspection, on_weather_failed, on_weather_loaded, FieldInspectorState,
    StartInspection, WeatherFailed, WeatherLoaded,
};
use fission::core::{JobResource, ResourceKey};
use fission::prelude::*;

fission_component! {
    pub(super) OverviewPanel<FieldInspectorState>
    view(_panel, state, cx) {
        let tokens = &cx.view.env().theme.tokens;
        let order = state.selected_order();
        if state.started {
            let request = state.weather_request();
            let ok = cx.build.bind(WeatherLoaded, reduce!(on_weather_loaded));
            let err = cx.build.bind(WeatherFailed, reduce!(on_weather_failed));
            cx.build.with_resources(|resources| {
                resources.job(
                    JobResource::new(
                        ResourceKey::new("field-inspector.weather"),
                        WEATHER_JOB,
                        request.clone(),
                    )
                    .deps(request)
                    .on_ok(ok)
                    .on_err(err),
                );
            });
        }
    } => Container(
        Column(
            gap: tokens.spacing.m,
            children: [
                Text(order.address).weight(tokens.typography.font_weight_bold),
                Text(order.summary),
                Text(cx.view.tr("inspection.consent")).color(tokens.colors.text_secondary),
                Button(
                    child: Text(cx.view.tr(if state.started {
                        "inspection.refresh"
                    } else {
                        "inspection.checks"
                    })),
                    on_press: with_reducer!(cx.build, StartInspection, on_start_inspection),
                )
                    .semantics_identifier("field-inspector.action.start"),
                if state.started {
                    WeatherCard(state.weather.clone())
                }
                if state.started && state.volume_level.is_some() {
                    Row(
                        gap: tokens.spacing.s,
                        wrap: ir_op::FlexWrap::Wrap,
                        children: [
                            SmallButton(
                                "field-inspector.device.volume-down".to_string(),
                                cx.view.tr("inspection.volume_down"),
                                with_reducer!(
                                    cx.build,
                                    AdjustAlertVolume(VolumeAdjustDirection::Down),
                                    on_adjust_alert_volume
                                ),
                                ButtonVariant::Ghost,
                            ),
                            SmallButton(
                                "field-inspector.device.volume-up".to_string(),
                                cx.view.tr("inspection.volume_up"),
                                with_reducer!(
                                    cx.build,
                                    AdjustAlertVolume(VolumeAdjustDirection::Up),
                                    on_adjust_alert_volume
                                ),
                                ButtonVariant::Ghost,
                            ),
                        ],
                    )
                }
                if state.started {
                    SemanticsRegion::new(CapabilityOverview::new())
                        .identifier("field-inspector.capability-readiness")
                        .label(cx.view.tr("inspection.ready"))
                },
            ],
        ),
    )
        .padding_all(tokens.spacing.m)
}
