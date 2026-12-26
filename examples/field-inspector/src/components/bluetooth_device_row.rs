use crate::components::ui::{ActionButton, MutedText, SoftPanel, StatusPill};
use crate::model::{on_connect_sensor, CapabilityState, ConnectSensor, FieldInspectorState};
use fission::prelude::*;

fission_component! {
    pub BluetoothDeviceRow<FieldInspectorState> {
        device: BluetoothDevice,
    }

    view(row, state, cx) {
        let tokens = &cx.view.env().theme.tokens;
        let typography = &tokens.typography;
        let paired = cx.view.tr(if row.device.paired {
            "inspection.net.paired"
        } else {
            "inspection.net.not_paired"
        });
        let detail = row
            .device
            .rssi
            .map(|signal| format!("{paired} · {signal} dBm"))
            .unwrap_or(paired);
        let connected = state
            .bluetooth_connection
            .as_ref()
            .is_some_and(|connection| connection.device.id == row.device.id);
        let id = format!("field-inspector.sensors.connect.{}", row.device.id);
    } => SoftPanel(
        Column(
            gap: tokens.spacing.s,
            children: [
                Text(row
                    .device
                    .name
                    .clone()
                    .unwrap_or_else(|| row.device.id.clone()))
                    .size(typography.label_large_size)
                    .weight(typography.font_weight_bold),
                MutedText(detail),
                if connected {
                    StatusPill(cx.view.tr("inspection.sensors.connected"), CapabilityState::Ready)
                } else if !state.sensor_status.pending() {
                    ActionButton(
                        id,
                        cx.view.tr("inspection.sensors.connect"),
                        with_reducer!(
                            cx.build,
                            ConnectSensor(row.device.id.clone()),
                            on_connect_sensor
                        ),
                        ButtonVariant::SecondaryColor,
                    )
                },
            ],
        ),
    )
}
