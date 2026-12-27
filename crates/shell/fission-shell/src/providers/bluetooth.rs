use crate::async_host::AsyncRegistry;
use fission_core::{
    BluetoothAdvertiseReceipt, BluetoothAdvertiseRequest, BluetoothAvailability,
    BluetoothConnectRequest, BluetoothConnection, BluetoothDisconnectRequest, BluetoothError,
    BluetoothPermission, BluetoothPermissionRequest, BluetoothReadRequest, BluetoothReadResult,
    BluetoothScanRequest, BluetoothScanResult, BluetoothStopAdvertiseRequest,
    BluetoothWriteRequest, CONNECT_BLUETOOTH_DEVICE, DISCONNECT_BLUETOOTH_DEVICE,
    GET_BLUETOOTH_AVAILABILITY, READ_BLUETOOTH_CHARACTERISTIC, REQUEST_BLUETOOTH_PERMISSION,
    SCAN_BLUETOOTH_DEVICES, START_BLUETOOTH_ADVERTISING, STOP_BLUETOOTH_ADVERTISING,
    WRITE_BLUETOOTH_CHARACTERISTIC,
};
use std::sync::Arc;

/// Host-side Bluetooth provider.
pub trait BluetoothHost: Send + Sync + 'static {
    /// Returns adapter, permission, and Bluetooth mode availability.
    fn availability(&self) -> Result<BluetoothAvailability, BluetoothError>;
    /// Requests Bluetooth or nearby-device permission from the host.
    fn request_permission(
        &self,
        request: BluetoothPermissionRequest,
    ) -> Result<BluetoothPermission, BluetoothError>;
    /// Scans for Bluetooth devices matching the supplied filters.
    fn scan_devices(
        &self,
        request: BluetoothScanRequest,
    ) -> Result<BluetoothScanResult, BluetoothError>;
    /// Connects to a Bluetooth device and returns a connection handle.
    fn connect_device(
        &self,
        request: BluetoothConnectRequest,
    ) -> Result<BluetoothConnection, BluetoothError>;
    /// Disconnects a previously opened Bluetooth connection.
    fn disconnect_device(&self, request: BluetoothDisconnectRequest) -> Result<(), BluetoothError>;
    /// Reads bytes from a characteristic on an active connection.
    fn read_characteristic(
        &self,
        request: BluetoothReadRequest,
    ) -> Result<BluetoothReadResult, BluetoothError>;
    /// Writes bytes to a characteristic on an active connection.
    fn write_characteristic(&self, request: BluetoothWriteRequest) -> Result<(), BluetoothError>;
    /// Starts Bluetooth advertising where the platform permits it.
    fn start_advertising(
        &self,
        request: BluetoothAdvertiseRequest,
    ) -> Result<BluetoothAdvertiseReceipt, BluetoothError>;
    /// Stops a previously started Bluetooth advertisement.
    fn stop_advertising(
        &self,
        request: BluetoothStopAdvertiseRequest,
    ) -> Result<(), BluetoothError>;
}

#[doc(hidden)]
pub fn register_bluetooth_capabilities(
    async_registry: &mut AsyncRegistry,
    host: Arc<dyn BluetoothHost>,
) {
    let availability_host = host.clone();
    async_registry.register_operation_capability(GET_BLUETOOTH_AVAILABILITY, move |(), _| {
        let host = availability_host.clone();
        async move { host.availability() }
    });

    let permission_host = host.clone();
    async_registry.register_operation_capability(
        REQUEST_BLUETOOTH_PERMISSION,
        move |request, _| {
            let host = permission_host.clone();
            async move { host.request_permission(request) }
        },
    );

    let scan_host = host.clone();
    async_registry.register_operation_capability(SCAN_BLUETOOTH_DEVICES, move |request, _| {
        let host = scan_host.clone();
        async move { host.scan_devices(request) }
    });

    let connect_host = host.clone();
    async_registry.register_operation_capability(CONNECT_BLUETOOTH_DEVICE, move |request, _| {
        let host = connect_host.clone();
        async move { host.connect_device(request) }
    });

    let disconnect_host = host.clone();
    async_registry.register_operation_capability(DISCONNECT_BLUETOOTH_DEVICE, move |request, _| {
        let host = disconnect_host.clone();
        async move { host.disconnect_device(request) }
    });

    let read_host = host.clone();
    async_registry.register_operation_capability(
        READ_BLUETOOTH_CHARACTERISTIC,
        move |request, _| {
            let host = read_host.clone();
            async move { host.read_characteristic(request) }
        },
    );

    let write_host = host.clone();
    async_registry.register_operation_capability(
        WRITE_BLUETOOTH_CHARACTERISTIC,
        move |request, _| {
            let host = write_host.clone();
            async move { host.write_characteristic(request) }
        },
    );

    let advertise_host = host.clone();
    async_registry.register_operation_capability(START_BLUETOOTH_ADVERTISING, move |request, _| {
        let host = advertise_host.clone();
        async move { host.start_advertising(request) }
    });

    async_registry.register_operation_capability(STOP_BLUETOOTH_ADVERTISING, move |request, _| {
        let host = host.clone();
        async move { host.stop_advertising(request) }
    });
}
