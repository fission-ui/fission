use crate::components::device_list::DeviceList;
use crate::components::section_header::SectionHeader;
use crate::components::ui::{ActionButton, BodyText, PanelCard};
use crate::model::{
    on_check_network, on_read_sensor, on_scan_sensors, CheckNetwork, FieldInspectorState,
    ReadSensor, ScanSensors, SensorStatus,
};
use fission::prelude::*;

fission_component! {
    pub SensorsPanel<FieldInspectorState> {}
    view(_panel, state, cx) {
        let spacing = &cx.view.env().theme.tokens.spacing;
        let message = match state.sensor_status {
            SensorStatus::Idle => None,
            SensorStatus::BluetoothDenied => Some("bluetooth_denied"),
            SensorStatus::WifiDenied => Some("wifi_denied"),
            SensorStatus::NoDevices => Some("no_devices"),
            SensorStatus::NoNetworks => Some("no_network"),
            SensorStatus::Unavailable => Some("unavailable"),
            SensorStatus::InvalidReading => Some("invalid"),
            _ => Some("waiting"),
        };
    } => PanelCard(
        Column(
            gap: spacing.m,
            children: [
                SectionHeader(
                    cx.view.tr("inspection.sensors.title"),
                    cx.view.tr("inspection.sensors.help"),
                ),
                if state.sensor_status.pending() {
                    Spinner(
                        id: WidgetId::explicit("sensors.pending"),
                        label: None,
                        color: None,
                        motion: SpinnerMotion::Default,
                    )
                } else {
                    Row(
                        gap: spacing.s,
                        wrap: ir_op::FlexWrap::Wrap,
                        children: [
                            if state.bluetooth_connection.is_some() {
                                ActionButton(
                                    "field-inspector.sensors.read".to_string(),
                                    cx.view.tr("inspection.sensors.read"),
                                    with_reducer!(cx.build, ReadSensor, on_read_sensor),
                                    ButtonVariant::Primary,
                                )
                            }
                            ActionButton(
                                "field-inspector.sensors.scan".to_string(),
                                cx.view.tr("inspection.sensors.scan"),
                                with_reducer!(cx.build, ScanSensors, on_scan_sensors),
                                if state.bluetooth_connection.is_some() {
                                    ButtonVariant::SecondaryColor
                                } else {
                                    ButtonVariant::Primary
                                },
                            ),
                            ActionButton(
                                "field-inspector.sensors.network".to_string(),
                                cx.view.tr("inspection.sensors.network"),
                                with_reducer!(cx.build, CheckNetwork, on_check_network),
                                ButtonVariant::SecondaryGray,
                            ),
                        ],
                    )
                }
                if let Some(key) = message {
                    BodyText(cx.view.tr(&format!("inspection.sensors.{key}")))
                }
                if let Some(reading) = &state.sensor_reading {
                    BodyText(format!("{}: {reading}", cx.view.tr("inspection.sensors.reading")))
                }
                DeviceList(),
            ],
        ),
    )
}
