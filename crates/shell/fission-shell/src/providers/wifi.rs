use crate::async_host::AsyncRegistry;
use fission_core::{
    WifiAvailability, WifiConnectRequest, WifiConnection, WifiDisconnectRequest, WifiError,
    WifiPermission, WifiPermissionRequest, WifiScanRequest, WifiScanResult, CONNECT_WIFI_NETWORK,
    DISCONNECT_WIFI_NETWORK, GET_WIFI_AVAILABILITY, REQUEST_WIFI_PERMISSION, SCAN_WIFI_NETWORKS,
};
use std::sync::Arc;

/// Host-side Wi-Fi provider.
pub trait WifiHost: Send + Sync + 'static {
    /// Returns Wi-Fi adapter, permission, and current connection state.
    fn availability(&self) -> Result<WifiAvailability, WifiError>;
    /// Requests Wi-Fi, nearby-network, or related location permission from the host.
    fn request_permission(
        &self,
        request: WifiPermissionRequest,
    ) -> Result<WifiPermission, WifiError>;
    /// Scans for nearby Wi-Fi networks using the supplied filters.
    fn scan_networks(&self, request: WifiScanRequest) -> Result<WifiScanResult, WifiError>;
    /// Requests connection to one Wi-Fi network.
    fn connect_network(&self, request: WifiConnectRequest) -> Result<WifiConnection, WifiError>;
    /// Requests disconnection from a Wi-Fi network.
    fn disconnect_network(&self, request: WifiDisconnectRequest) -> Result<(), WifiError>;
}

#[doc(hidden)]
pub fn register_wifi_capabilities(async_registry: &mut AsyncRegistry, host: Arc<dyn WifiHost>) {
    let availability_host = host.clone();
    async_registry.register_operation_capability(GET_WIFI_AVAILABILITY, move |(), _| {
        let host = availability_host.clone();
        async move { host.availability() }
    });

    let permission_host = host.clone();
    async_registry.register_operation_capability(REQUEST_WIFI_PERMISSION, move |request, _| {
        let host = permission_host.clone();
        async move { host.request_permission(request) }
    });

    let scan_host = host.clone();
    async_registry.register_operation_capability(SCAN_WIFI_NETWORKS, move |request, _| {
        let host = scan_host.clone();
        async move { host.scan_networks(request) }
    });

    let connect_host = host.clone();
    async_registry.register_operation_capability(CONNECT_WIFI_NETWORK, move |request, _| {
        let host = connect_host.clone();
        async move { host.connect_network(request) }
    });

    async_registry.register_operation_capability(DISCONNECT_WIFI_NETWORK, move |request, _| {
        let host = host.clone();
        async move { host.disconnect_network(request) }
    });
}
