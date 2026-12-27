use crate::async_host::AsyncRegistry;
use fission_core::{
    GeolocationError, GeolocationPermission, GeolocationPermissionRequest, GeolocationPosition,
    GeolocationPositionRequest, GET_CURRENT_POSITION, GET_GEOLOCATION_PERMISSION,
    REQUEST_GEOLOCATION_PERMISSION,
};
use std::sync::Arc;

/// Host-side geolocation provider used by shell capability registration.
pub trait GeolocationHost: Send + Sync + 'static {
    /// Returns the current location permission state without showing a prompt.
    fn permission(&self) -> Result<GeolocationPermission, GeolocationError>;
    /// Requests location permission with precision and background preferences.
    fn request_permission(
        &self,
        request: GeolocationPermissionRequest,
    ) -> Result<GeolocationPermission, GeolocationError>;
    /// Returns the current position according to accuracy, timeout, and cache rules.
    fn current_position(
        &self,
        request: GeolocationPositionRequest,
    ) -> Result<GeolocationPosition, GeolocationError>;
}

#[doc(hidden)]
pub fn register_geolocation_capabilities(
    async_registry: &mut AsyncRegistry,
    host: Arc<dyn GeolocationHost>,
) {
    let permission_host = host.clone();
    async_registry.register_operation_capability(GET_GEOLOCATION_PERMISSION, move |(), _| {
        let host = permission_host.clone();
        async move { host.permission() }
    });

    let request_host = host.clone();
    async_registry.register_operation_capability(
        REQUEST_GEOLOCATION_PERMISSION,
        move |request, _| {
            let host = request_host.clone();
            async move { host.request_permission(request) }
        },
    );

    async_registry.register_operation_capability(GET_CURRENT_POSITION, move |request, _| {
        let host = host.clone();
        async move { host.current_position(request) }
    });
}
