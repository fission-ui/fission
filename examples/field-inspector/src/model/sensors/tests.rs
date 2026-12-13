use super::*;
use fission::core::{CapabilityInvocationPayload, Effect, Runtime};

fn inspector() -> anyhow::Result<Runtime> {
    let mut runtime = Runtime::default();
    runtime.add_app_state(Box::new(FieldInspectorState::default()))?;
    let mut registry = fission::core::registry::ActionRegistry::new();
    registry.register(reduce_with!(on_scan_sensors));
    registry.register(reduce_with!(on_check_network));
    registry.register(reduce_with!(on_connect_sensor));
    registry.register(reduce_with!(on_read_sensor));
    registry.register(reduce_with!(on_select_order));
    runtime.absorb_registry(registry);
    Ok(runtime)
}

fn state(runtime: &Runtime) -> &FieldInspectorState {
    runtime.get_app_state().unwrap()
}

fn operation(runtime: &Runtime, name: &str) -> Option<usize> {
    runtime.pending_effects.iter().position(|effect| {
        matches!(
            &effect.effect, Effect::Capability(CapabilityInvocationPayload::Operation(op))
                if op.capability_name == name
        )
    })
}

fn request<T: serde::de::DeserializeOwned>(runtime: &Runtime, name: &str) -> T {
    let index = operation(runtime, name).unwrap_or_else(|| panic!("missing {name}"));
    let Effect::Capability(CapabilityInvocationPayload::Operation(op)) =
        &runtime.pending_effects[index].effect
    else {
        unreachable!()
    };
    serde_json::from_slice(&op.request).unwrap()
}

// Deliver the action actually bound to the capability. Fabricating a reducer
// call here would miss requests wired to the wrong generation or handler.
fn reply(runtime: &mut Runtime, name: &str, value: impl Serialize) -> anyhow::Result<()> {
    let index = operation(runtime, name).unwrap_or_else(|| panic!("missing {name}"));
    let effect = runtime.pending_effects.remove(index);
    runtime.dispatch_with_input(
        effect.on_ok.unwrap(),
        WidgetId::explicit("sensors"),
        &ActionInput::CapabilityOk {
            capability: name.into(),
            req_id: effect.req_id,
            payload: serde_json::to_vec(&value)?,
        },
    )?;
    Ok(())
}

#[test]
fn scans_require_permission_and_wifi_is_optional() -> anyhow::Result<()> {
    let mut runtime = inspector()?;
    let widget = WidgetId::explicit("sensors");
    runtime.dispatch(ScanSensors.into(), widget)?;
    assert!(operation(&runtime, SCAN_BLUETOOTH_DEVICES.name).is_none());
    assert!(operation(&runtime, REQUEST_WIFI_PERMISSION.name).is_none());
    reply(
        &mut runtime,
        REQUEST_BLUETOOTH_PERMISSION.name,
        BluetoothPermission::Denied,
    )?;
    assert_eq!(state(&runtime).sensor_status, SensorStatus::BluetoothDenied);
    assert!(operation(&runtime, SCAN_BLUETOOTH_DEVICES.name).is_none());

    runtime.dispatch(CheckNetwork.into(), widget)?;
    assert!(operation(&runtime, SCAN_WIFI_NETWORKS.name).is_none());
    reply(
        &mut runtime,
        REQUEST_WIFI_PERMISSION.name,
        WifiPermission::Granted,
    )?;
    reply(
        &mut runtime,
        SCAN_WIFI_NETWORKS.name,
        WifiScanResult::default(),
    )?;
    assert_eq!(state(&runtime).sensor_status, SensorStatus::NoNetworks);
    Ok(())
}

fn connect(runtime: &mut Runtime) -> anyhow::Result<BluetoothConnection> {
    let widget = WidgetId::explicit("sensors");
    runtime.dispatch(ScanSensors.into(), widget)?;
    reply(
        runtime,
        REQUEST_BLUETOOTH_PERMISSION.name,
        BluetoothPermission::Granted,
    )?;
    let scan: BluetoothScanRequest = request(runtime, SCAN_BLUETOOTH_DEVICES.name);
    assert_eq!(
        scan.service_uuids,
        [state(runtime).selected_order().asset.sensor_service_uuid]
    );
    let selected = BluetoothDevice {
        id: "selected".into(),
        ..Default::default()
    };
    reply(
        runtime,
        SCAN_BLUETOOTH_DEVICES.name,
        BluetoothScanResult {
            devices: vec![
                BluetoothDevice {
                    id: "other".into(),
                    ..Default::default()
                },
                selected.clone(),
            ],
        },
    )?;
    runtime.dispatch(ConnectSensor(selected.id.clone()).into(), widget)?;
    let connection: BluetoothConnectRequest = request(runtime, CONNECT_BLUETOOTH_DEVICE.name);
    assert_eq!(connection.device_id, selected.id);
    assert_eq!(connection.service_uuids, scan.service_uuids);
    Ok(BluetoothConnection {
        connection_id: "chosen".into(),
        device: selected,
    })
}

#[test]
fn only_a_valid_reading_from_the_selected_asset_counts() -> anyhow::Result<()> {
    let mut runtime = inspector()?;
    let connection = connect(&mut runtime)?;
    reply(&mut runtime, CONNECT_BLUETOOTH_DEVICE.name, &connection)?;
    let widget = WidgetId::explicit("sensors");
    for invalid in [
        b"fission".as_slice(),
        b"OTHER,1.3",
        b"\xff",
        b"CMP-7A-2219,NaN",
        b"CMP-7A-2219,inf",
    ] {
        runtime.dispatch(ReadSensor.into(), widget)?;
        let read: BluetoothReadRequest = request(&runtime, READ_BLUETOOTH_CHARACTERISTIC.name);
        assert_eq!(read.connection_id, connection.connection_id);
        assert_eq!(
            read.service_uuid,
            state(&runtime).selected_order().asset.sensor_service_uuid
        );
        reply(
            &mut runtime,
            READ_BLUETOOTH_CHARACTERISTIC.name,
            BluetoothReadResult {
                value: invalid.to_vec(),
            },
        )?;
        assert_eq!(state(&runtime).sensor_status, SensorStatus::InvalidReading);
        assert!(!state(&runtime).completed_checklist.contains("sensors"));
    }
    runtime.dispatch(ReadSensor.into(), widget)?;
    let valid = BluetoothReadResult {
        value: b"CMP-7A-2219,3.8".to_vec(),
    };
    reply(&mut runtime, READ_BLUETOOTH_CHARACTERISTIC.name, &valid)?;
    assert_eq!(state(&runtime).sensor_reading.as_deref(), Some("3.8 °C"));
    assert!(state(&runtime).completed_checklist.contains("sensors"));

    runtime.dispatch(ReadSensor.into(), widget)?;
    runtime.dispatch(SelectOrder("WO-1052".into()).into(), widget)?;
    let close: BluetoothDisconnectRequest = request(&runtime, DISCONNECT_BLUETOOTH_DEVICE.name);
    assert_eq!(close.connection_id, connection.connection_id);
    reply(&mut runtime, READ_BLUETOOTH_CHARACTERISTIC.name, &valid)?;
    assert!(state(&runtime).sensor_reading.is_none());
    assert_eq!(state(&runtime).sensor_status, SensorStatus::Idle);
    assert!(!state(&runtime).completed_checklist.contains("sensors"));
    Ok(())
}

#[test]
fn a_connection_that_completes_after_switching_orders_is_released() -> anyhow::Result<()> {
    let mut runtime = inspector()?;
    let connection = connect(&mut runtime)?;
    runtime.dispatch(
        SelectOrder("WO-1052".into()).into(),
        WidgetId::explicit("sensors"),
    )?;
    reply(&mut runtime, CONNECT_BLUETOOTH_DEVICE.name, &connection)?;
    assert!(state(&runtime).bluetooth_connection.is_none());
    let close: BluetoothDisconnectRequest = request(&runtime, DISCONNECT_BLUETOOTH_DEVICE.name);
    assert_eq!(close.connection_id, connection.connection_id);
    Ok(())
}
