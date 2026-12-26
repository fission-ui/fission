use crate::api::{ApiError, WeatherSummary};
use crate::components::ui::{
    BodyText, Metric, PanelCard, ResponsiveGrid, StatusPill, TitleScale, TitleText,
};
use crate::model::{CapabilityState, FieldInspectorState};
use fission::prelude::*;
fission_component! {
    pub WeatherCard<FieldInspectorState> {
        snapshot: AsyncSnapshot<WeatherSummary, ApiError>,
    }

    view(card, _state, cx) {
        let tokens = &cx.view.env().theme.tokens;
    } => PanelCard(
        Column(
            gap: tokens.spacing.s,
            children: [
                Row(
                    gap: tokens.spacing.s,
                    children: [
                        TitleText(cx.view.tr("inspection.weather.site"), TitleScale::Section),
                        Spacer(flex_grow: 1.0),
                        StatusPill(
                            if card.snapshot.has_data() {
                                cx.view.tr("inspection.weather.live")
                            } else {
                                cx.view.tr("inspection.status.pending")
                            },
                            if card.snapshot.has_data() {
                                CapabilityState::Ready
                            } else {
                                CapabilityState::Pending
                            },
                        ),
                    ],
                ),
                if let Some(weather) = card.snapshot.data() {
                    ResponsiveGrid(
                        [
                            Metric(
                                cx.view.tr("inspection.weather.summary"),
                                weather.label.clone(),
                                key: "weather_card.summary",
                            ),
                            Metric(
                                cx.view.tr("inspection.weather.temperature"),
                                format!("{:.1} °C", weather.temperature_c),
                                key: "weather_card.temperature",
                            ),
                            Metric(
                                cx.view.tr("inspection.weather.wind"),
                                format!("{:.0} km/h", weather.wind_speed_kph),
                                key: "weather_card.wind",
                            ),
                        ],
                        crate::components::ui::DEFAULT_ITEM_MIN_WIDTH,
                    )
                } else if card.snapshot.has_error() {
                    BodyText(cx.view.tr("inspection.weather.error"))
                } else {
                    Row(
                        gap: tokens.spacing.s,
                        children: [
                            CircularProgress(),
                            BodyText(cx.view.tr("inspection.weather.loading")),
                        ],
                    )
                },
            ],
        ),
    )
}
