use crate::async_host::AsyncRegistry;
use fission_core::{
    PasskeyAuthenticationRequest, PasskeyAuthenticationResult, PasskeyAvailability, PasskeyError,
    PasskeyRegistrationRequest, PasskeyRegistrationResult, AUTHENTICATE_PASSKEY,
    CANCEL_PASSKEY_OPERATION, GET_PASSKEY_AVAILABILITY, REGISTER_PASSKEY,
};
use std::sync::Arc;

/// Host-side passkey/WebAuthn provider used by shell capability registration.
pub trait PasskeyHost: Send + Sync + 'static {
    /// Returns passkey support for the current host, origin, and credential backend.
    fn availability(&self) -> Result<PasskeyAvailability, PasskeyError>;
    /// Starts passkey registration and returns WebAuthn registration data.
    ///
    /// `request` contains the relying-party identity, user handle, challenge,
    /// requested algorithms, and authenticator preferences. The returned payload
    /// must be sent to the relying-party server for verification before the app
    /// treats the passkey as enrolled.
    fn register(
        &self,
        request: PasskeyRegistrationRequest,
    ) -> Result<PasskeyRegistrationResult, PasskeyError>;
    /// Starts passkey authentication and returns WebAuthn assertion data.
    ///
    /// `request.challenge` must originate from the server. The returned assertion
    /// proves nothing until the server verifies the challenge, signature,
    /// authenticator data, and credential id against the account.
    fn authenticate(
        &self,
        request: PasskeyAuthenticationRequest,
    ) -> Result<PasskeyAuthenticationResult, PasskeyError>;
    /// Cancels an active passkey prompt where the host allows cancellation.
    fn cancel(&self) -> Result<(), PasskeyError>;
}

#[doc(hidden)]
pub fn register_passkey_capabilities(
    async_registry: &mut AsyncRegistry,
    host: Arc<dyn PasskeyHost>,
) {
    let availability_host = host.clone();
    async_registry.register_operation_capability(GET_PASSKEY_AVAILABILITY, move |(), _| {
        let host = availability_host.clone();
        async move { host.availability() }
    });

    let register_host = host.clone();
    async_registry.register_operation_capability(REGISTER_PASSKEY, move |request, _| {
        let host = register_host.clone();
        async move { host.register(request) }
    });

    let authenticate_host = host.clone();
    async_registry.register_operation_capability(AUTHENTICATE_PASSKEY, move |request, _| {
        let host = authenticate_host.clone();
        async move { host.authenticate(request) }
    });

    async_registry.register_operation_capability(CANCEL_PASSKEY_OPERATION, move |(), _| {
        let host = host.clone();
        async move { host.cancel() }
    });
}
