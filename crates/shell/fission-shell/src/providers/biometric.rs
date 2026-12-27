use crate::async_host::AsyncRegistry;
use fission_core::{
    BiometricAuthenticateRequest, BiometricAuthenticateResult, BiometricAvailability,
    BiometricError, AUTHENTICATE_BIOMETRIC, CANCEL_BIOMETRIC_AUTHENTICATION,
    GET_BIOMETRIC_AVAILABILITY,
};
use std::sync::Arc;

/// Host-side biometric provider used by shell capability registration.
pub trait BiometricHost: Send + Sync + 'static {
    /// Returns local biometric support, enrollment, strength, and modality state.
    fn availability(&self) -> Result<BiometricAvailability, BiometricError>;
    /// Prompts the host to verify the current local user.
    ///
    /// `request` provides the prompt reason, optional titles, fallback behavior,
    /// and required strength. The result reports whether verification succeeded.
    fn authenticate(
        &self,
        request: BiometricAuthenticateRequest,
    ) -> Result<BiometricAuthenticateResult, BiometricError>;
    /// Cancels an active biometric prompt when the platform permits it.
    fn cancel_authentication(&self) -> Result<(), BiometricError>;
}

#[doc(hidden)]
pub fn register_biometric_capabilities(
    async_registry: &mut AsyncRegistry,
    host: Arc<dyn BiometricHost>,
) {
    let availability_host = host.clone();
    async_registry.register_operation_capability(GET_BIOMETRIC_AVAILABILITY, move |(), _| {
        let host = availability_host.clone();
        async move { host.availability() }
    });

    let authenticate_host = host.clone();
    async_registry.register_operation_capability(AUTHENTICATE_BIOMETRIC, move |request, _| {
        let host = authenticate_host.clone();
        async move { host.authenticate(request) }
    });

    async_registry.register_operation_capability(CANCEL_BIOMETRIC_AUTHENTICATION, move |(), _| {
        let host = host.clone();
        async move { host.cancel_authentication() }
    });
}
