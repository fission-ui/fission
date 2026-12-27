use fission_core::{
    GeolocationError, GeolocationPermission, GeolocationPermissionRequest, GeolocationPosition,
    GeolocationPositionRequest,
};
pub(crate) use fission_shell::providers::register_geolocation_capabilities;
pub use fission_shell::providers::GeolocationHost;

#[derive(Debug, Default)]
pub struct UnsupportedGeolocationHost;

impl GeolocationHost for UnsupportedGeolocationHost {
    fn permission(&self) -> Result<GeolocationPermission, GeolocationError> {
        Ok(GeolocationPermission::Unsupported)
    }

    fn request_permission(
        &self,
        _request: GeolocationPermissionRequest,
    ) -> Result<GeolocationPermission, GeolocationError> {
        Ok(GeolocationPermission::Unsupported)
    }

    fn current_position(
        &self,
        _request: GeolocationPositionRequest,
    ) -> Result<GeolocationPosition, GeolocationError> {
        Err(GeolocationError::unsupported("current_position"))
    }
}

#[derive(Debug, Clone)]
pub struct MemoryGeolocationHost {
    position: GeolocationPosition,
}

impl MemoryGeolocationHost {
    pub fn new(position: GeolocationPosition) -> Self {
        Self { position }
    }
}

impl Default for MemoryGeolocationHost {
    fn default() -> Self {
        Self {
            position: GeolocationPosition {
                latitude: 51.5074,
                longitude: -0.1278,
                altitude_meters: None,
                accuracy_meters: 10.0,
                altitude_accuracy_meters: None,
                heading_degrees: None,
                speed_mps: None,
                timestamp_unix_ms: 1_774_000_000_000,
            },
        }
    }
}

impl GeolocationHost for MemoryGeolocationHost {
    fn permission(&self) -> Result<GeolocationPermission, GeolocationError> {
        Ok(GeolocationPermission::Granted)
    }

    fn request_permission(
        &self,
        _request: GeolocationPermissionRequest,
    ) -> Result<GeolocationPermission, GeolocationError> {
        Ok(GeolocationPermission::Granted)
    }

    fn current_position(
        &self,
        _request: GeolocationPositionRequest,
    ) -> Result<GeolocationPosition, GeolocationError> {
        Ok(self.position.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unsupported_host_reports_unsupported() {
        let host = UnsupportedGeolocationHost;
        assert_eq!(
            host.permission().unwrap(),
            GeolocationPermission::Unsupported
        );
        assert!(host
            .current_position(GeolocationPositionRequest::default())
            .is_err());
    }

    #[test]
    fn memory_host_returns_position() {
        let host = MemoryGeolocationHost::default();
        assert_eq!(host.permission().unwrap(), GeolocationPermission::Granted);
        assert_eq!(
            host.current_position(GeolocationPositionRequest::default())
                .unwrap()
                .latitude,
            51.5074
        );
    }
}
