use fission_core::{
    WifiAvailability, WifiConnectRequest, WifiConnection, WifiDisconnectRequest, WifiError,
    WifiNetwork, WifiPermission, WifiPermissionRequest, WifiScanRequest, WifiScanResult,
    WifiSecurity,
};
pub(crate) use fission_shell::providers::register_wifi_capabilities;
pub use fission_shell::providers::WifiHost;

#[derive(Debug, Default)]
pub struct UnsupportedWifiHost;

impl WifiHost for UnsupportedWifiHost {
    fn availability(&self) -> Result<WifiAvailability, WifiError> {
        Ok(WifiAvailability {
            permission: WifiPermission::Denied,
            enabled: false,
            connected_network: None,
        })
    }

    fn request_permission(
        &self,
        _request: WifiPermissionRequest,
    ) -> Result<WifiPermission, WifiError> {
        Err(WifiError::unsupported("request_permission"))
    }

    fn scan_networks(&self, _request: WifiScanRequest) -> Result<WifiScanResult, WifiError> {
        Err(WifiError::unsupported("scan_networks"))
    }

    fn connect_network(&self, _request: WifiConnectRequest) -> Result<WifiConnection, WifiError> {
        Err(WifiError::unsupported("connect_network"))
    }

    fn disconnect_network(&self, _request: WifiDisconnectRequest) -> Result<(), WifiError> {
        Err(WifiError::unsupported("disconnect_network"))
    }
}

#[derive(Debug, Clone)]
pub struct MemoryWifiHost {
    availability: WifiAvailability,
    networks: Vec<WifiNetwork>,
}

impl MemoryWifiHost {
    pub fn new(availability: WifiAvailability, networks: Vec<WifiNetwork>) -> Self {
        Self {
            availability,
            networks,
        }
    }
}

impl Default for MemoryWifiHost {
    fn default() -> Self {
        let network = WifiNetwork {
            ssid: "Fission".into(),
            bssid: Some("00:11:22:33:44:55".into()),
            rssi: Some(-45),
            frequency_mhz: Some(5_200),
            security: WifiSecurity::Wpa3,
            connected: true,
        };
        Self::new(
            WifiAvailability {
                permission: WifiPermission::Granted,
                enabled: true,
                connected_network: Some(network.clone()),
            },
            vec![network],
        )
    }
}

impl WifiHost for MemoryWifiHost {
    fn availability(&self) -> Result<WifiAvailability, WifiError> {
        Ok(self.availability.clone())
    }

    fn request_permission(
        &self,
        _request: WifiPermissionRequest,
    ) -> Result<WifiPermission, WifiError> {
        Ok(self.availability.permission)
    }

    fn scan_networks(&self, _request: WifiScanRequest) -> Result<WifiScanResult, WifiError> {
        Ok(WifiScanResult {
            networks: self.networks.clone(),
        })
    }

    fn connect_network(&self, request: WifiConnectRequest) -> Result<WifiConnection, WifiError> {
        let network = self
            .networks
            .iter()
            .find(|network| network.ssid == request.ssid)
            .cloned()
            .ok_or_else(|| WifiError::new("not_found", "Wi-Fi network not found"))?;
        Ok(WifiConnection { network })
    }

    fn disconnect_network(&self, _request: WifiDisconnectRequest) -> Result<(), WifiError> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unsupported_host_reports_errors() {
        let host = UnsupportedWifiHost;
        assert!(host.scan_networks(WifiScanRequest::default()).is_err());
    }

    #[test]
    fn memory_host_scans_and_connects() {
        let host = MemoryWifiHost::default();
        let scan = host.scan_networks(WifiScanRequest::default()).unwrap();
        assert_eq!(scan.networks.len(), 1);

        let connection = host
            .connect_network(WifiConnectRequest {
                ssid: "Fission".into(),
                security: WifiSecurity::Wpa3,
                ..Default::default()
            })
            .unwrap();
        assert_eq!(connection.network.ssid, "Fission");
    }
}
