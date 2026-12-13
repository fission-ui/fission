//! The inspector's demo BLE protocol uses a private service per asset and
//! one UTF-8 characteristic: "<asset id>,<temperature in Celsius>".

use super::*;

const TEMPERATURE_CHARACTERISTIC: &str = "bd4f9d27-c24f-47b6-a83f-bc37f13ef52a";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SensorStatus {
    Idle,
    Scanning,
    CheckingNetwork,
    Connecting(String),
    Reading,
    NoDevices,
    NoNetworks,
    BluetoothDenied,
    WifiDenied,
    Unavailable,
    InvalidReading,
}

impl SensorStatus {
    pub fn pending(&self) -> bool {
        matches!(
            self,
            Self::Scanning | Self::CheckingNetwork | Self::Connecting(_) | Self::Reading
        )
    }
}

impl FieldInspectorState {
    fn begin_sensor_request(&mut self, status: SensorStatus) -> u64 {
        self.sensor_generation = self.sensor_generation.wrapping_add(1);
        self.sensor_status = status;
        self.sensor_generation
    }

    fn clear_reading(&mut self) {
        self.sensor_reading = None;
        self.completed_checklist.remove("sensors");
        self.completed_checklist.remove("report");
    }
}

pub(super) fn disconnect(
    state: &mut FieldInspectorState,
    ctx: &mut ReducerContext<FieldInspectorState>,
) {
    if let Some(connection) = state.bluetooth_connection.take() {
        ctx.effects
            .bluetooth()
            .disconnect_device(BluetoothDisconnectRequest {
                connection_id: connection.connection_id,
            });
    }
}

#[fission_reducer(ScanSensors)]
pub fn on_scan_sensors(
    state: &mut FieldInspectorState,
    ctx: &mut ReducerContext<FieldInspectorState>,
) {
    if state.sensor_status.pending() {
        return;
    }
    disconnect(state, ctx);
    state.bluetooth_devices.clear();
    let id = state.begin_sensor_request(SensorStatus::Scanning);
    let next = ctx
        .effects
        .bind(ScanAllowed(id), reduce_with!(on_scan_allowed));
    ctx.effects
        .bluetooth()
        .request_permission(BluetoothPermissionRequest {
            reason: Some("Find the sensor for this inspection".into()),
        })
        .on_ok(next.clone())
        .on_err(next);
}

#[fission_reducer(CheckNetwork)]
pub fn on_check_network(
    state: &mut FieldInspectorState,
    ctx: &mut ReducerContext<FieldInspectorState>,
) {
    if state.sensor_status.pending() {
        return;
    }
    state.wifi_networks.clear();
    let id = state.begin_sensor_request(SensorStatus::CheckingNetwork);
    let next = ctx
        .effects
        .bind(ScanAllowed(id), reduce_with!(on_scan_allowed));
    ctx.effects
        .wifi()
        .request_permission(WifiPermissionRequest {
            reason: Some("Confirm the technician is on a site network".into()),
        })
        .on_ok(next.clone())
        .on_err(next);
}

#[fission_reducer(ScanAllowed)]
fn on_scan_allowed(
    state: &mut FieldInspectorState,
    id: u64,
    ctx: &mut ReducerContext<FieldInspectorState>,
) {
    if id != state.sensor_generation {
        return;
    }
    let next = ctx
        .effects
        .bind(SensorFinished(id), reduce_with!(on_sensor_finished));
    match state.sensor_status {
        SensorStatus::Scanning => match ctx.input.capability_ok(REQUEST_BLUETOOTH_PERMISSION) {
            Some(BluetoothPermission::Granted) => {
                ctx.effects
                    .bluetooth()
                    .scan_devices(BluetoothScanRequest {
                        service_uuids: vec![state
                            .selected_order()
                            .asset
                            .sensor_service_uuid
                            .into()],
                        timeout_ms: Some(3_000),
                        include_paired: true,
                        allow_duplicates: false,
                    })
                    .on_ok(next.clone())
                    .on_err(next);
            }
            Some(_) => state.sensor_status = SensorStatus::BluetoothDenied,
            None => state.sensor_status = SensorStatus::Unavailable,
        },
        SensorStatus::CheckingNetwork => match ctx.input.capability_ok(REQUEST_WIFI_PERMISSION) {
            Some(WifiPermission::Granted) => {
                ctx.effects
                    .wifi()
                    .scan_networks(WifiScanRequest {
                        ssid_prefix: None,
                        include_hidden: false,
                        timeout_ms: Some(3_000),
                    })
                    .on_ok(next.clone())
                    .on_err(next);
            }
            Some(_) => state.sensor_status = SensorStatus::WifiDenied,
            None => state.sensor_status = SensorStatus::Unavailable,
        },
        _ => {}
    }
}

#[fission_reducer(ConnectSensor)]
pub fn on_connect_sensor(
    state: &mut FieldInspectorState,
    device_id: String,
    ctx: &mut ReducerContext<FieldInspectorState>,
) {
    if state.sensor_status.pending() || !state.bluetooth_devices.iter().any(|d| d.id == device_id) {
        return;
    }
    disconnect(state, ctx);
    state.clear_reading();
    let id = state.begin_sensor_request(SensorStatus::Connecting(device_id.clone()));
    let next = ctx
        .effects
        .bind(SensorFinished(id), reduce_with!(on_sensor_finished));
    ctx.effects
        .bluetooth()
        .connect_device(BluetoothConnectRequest {
            device_id,
            service_uuids: vec![state.selected_order().asset.sensor_service_uuid.into()],
        })
        .on_ok(next.clone())
        .on_err(next);
}

#[fission_reducer(ReadSensor)]
pub fn on_read_sensor(
    state: &mut FieldInspectorState,
    ctx: &mut ReducerContext<FieldInspectorState>,
) {
    let Some(connection) = &state.bluetooth_connection else {
        return;
    };
    if state.sensor_status.pending() {
        return;
    }
    let request = BluetoothReadRequest {
        connection_id: connection.connection_id.clone(),
        service_uuid: state.selected_order().asset.sensor_service_uuid.into(),
        characteristic_uuid: TEMPERATURE_CHARACTERISTIC.into(),
    };
    state.clear_reading();
    let id = state.begin_sensor_request(SensorStatus::Reading);
    let next = ctx
        .effects
        .bind(SensorFinished(id), reduce_with!(on_sensor_finished));
    ctx.effects
        .bluetooth()
        .read_characteristic(request)
        .on_ok(next.clone())
        .on_err(next);
}

#[fission_reducer(SensorFinished)]
fn on_sensor_finished(
    state: &mut FieldInspectorState,
    id: u64,
    ctx: &mut ReducerContext<FieldInspectorState>,
) {
    if let Some(connection) = ctx.input.capability_ok(CONNECT_BLUETOOTH_DEVICE) {
        if id == state.sensor_generation
            && matches!(&state.sensor_status, SensorStatus::Connecting(device) if *device == connection.device.id)
        {
            state.bluetooth_connection = Some(connection);
            state.sensor_status = SensorStatus::Idle;
        } else {
            // A bridge can finish connecting after the technician changes
            // orders. Never leave that connection open or adopt it silently.
            if !state
                .bluetooth_connection
                .as_ref()
                .is_some_and(|active| active.connection_id == connection.connection_id)
            {
                ctx.effects
                    .bluetooth()
                    .disconnect_device(BluetoothDisconnectRequest {
                        connection_id: connection.connection_id,
                    });
            }
            if id == state.sensor_generation {
                state.sensor_status = SensorStatus::Unavailable;
            }
        }
        return;
    }
    if id != state.sensor_generation || !state.sensor_status.pending() {
        return;
    }

    state.sensor_status = match state.sensor_status {
        SensorStatus::Scanning => {
            let Some(scan) = ctx.input.capability_ok(SCAN_BLUETOOTH_DEVICES) else {
                state.sensor_status = SensorStatus::Unavailable;
                return;
            };
            state.bluetooth_devices = scan.devices;
            if state.bluetooth_devices.is_empty() {
                SensorStatus::NoDevices
            } else {
                SensorStatus::Idle
            }
        }
        SensorStatus::CheckingNetwork => {
            let Some(scan) = ctx.input.capability_ok(SCAN_WIFI_NETWORKS) else {
                state.sensor_status = SensorStatus::Unavailable;
                return;
            };
            state.wifi_networks = scan.networks;
            if state.wifi_networks.is_empty() {
                SensorStatus::NoNetworks
            } else {
                SensorStatus::Idle
            }
        }
        SensorStatus::Reading => {
            let Some(read) = ctx.input.capability_ok(READ_BLUETOOTH_CHARACTERISTIC) else {
                state.sensor_status = SensorStatus::Unavailable;
                return;
            };
            if let Some(temperature) =
                temperature_for_asset(&read.value, state.selected_order().asset.id)
            {
                state.sensor_reading = Some(format!("{temperature:.1} °C"));
                state.complete_check("sensors");
                state.log("Sensor", "Temperature recorded", CapabilityState::Complete);
                SensorStatus::Idle
            } else {
                SensorStatus::InvalidReading
            }
        }
        _ => SensorStatus::Unavailable,
    };
}

fn temperature_for_asset(value: &[u8], asset: &str) -> Option<f32> {
    let (source, raw) = std::str::from_utf8(value).ok()?.trim().split_once(',')?;
    let temperature = raw.parse::<f32>().ok()?;
    (source == asset && temperature.is_finite()).then_some(temperature)
}

#[cfg(test)]
mod tests;
