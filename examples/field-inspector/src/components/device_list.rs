use crate::components::bluetooth_device_row::BluetoothDeviceRow;
use crate::components::wifi_network_row::WifiNetworkRow;
use crate::model::FieldInspectorState;
use fission::prelude::*;
fission_component! {
    pub DeviceList<FieldInspectorState> {}
    view(_list, state, cx) {} => Column(
        gap: cx.view.env().theme.tokens.spacing.s,
        children: [
            for device in state.bluetooth_devices.iter().cloned() {
                BluetoothDeviceRow(device.clone(), key: device.id.clone())
            }
            for network in state.wifi_networks.iter().cloned() {
                WifiNetworkRow(
                    network.clone(),
                    key: network
                        .bssid
                        .clone()
                        .unwrap_or_else(|| network.ssid.clone()),
                )
            },
        ],
    )
}
