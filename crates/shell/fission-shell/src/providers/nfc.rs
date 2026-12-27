use crate::async_host::AsyncRegistry;
use fission_core::{
    NfcAvailability, NfcEmulationRequest, NfcError, NfcScanRequest, NfcSessionReceipt, NfcTag,
    NfcWriteRequest, CANCEL_NFC_SESSION, EMULATE_NFC_TAG, GET_NFC_AVAILABILITY, SCAN_NFC_TAG,
    WRITE_NFC_TAG,
};
use std::sync::Arc;

/// Host-side NFC provider used by shell capability registration.
pub trait NfcHost: Send + Sync + 'static {
    /// Returns NFC support, enabled state, and supported operation modes.
    fn availability(&self) -> Result<NfcAvailability, NfcError>;
    /// Starts a read session and returns the first matching NFC tag.
    ///
    /// `request` carries technology filters, prompt text, timeout, and record
    /// collection behavior.
    fn scan_tag(&self, request: NfcScanRequest) -> Result<NfcTag, NfcError>;
    /// Starts a write session for the supplied NFC records.
    fn write_tag(&self, request: NfcWriteRequest) -> Result<NfcSessionReceipt, NfcError>;
    /// Starts card emulation for hosts and hardware that support it.
    fn emulate_tag(&self, request: NfcEmulationRequest) -> Result<NfcSessionReceipt, NfcError>;
    /// Cancels the active NFC scan, write, or emulation session.
    fn cancel_session(&self) -> Result<(), NfcError>;
}

#[doc(hidden)]
pub fn register_nfc_capabilities(async_registry: &mut AsyncRegistry, host: Arc<dyn NfcHost>) {
    let availability_host = host.clone();
    async_registry.register_operation_capability(GET_NFC_AVAILABILITY, move |(), _| {
        let host = availability_host.clone();
        async move { host.availability() }
    });

    let scan_host = host.clone();
    async_registry.register_operation_capability(SCAN_NFC_TAG, move |request, _| {
        let host = scan_host.clone();
        async move { host.scan_tag(request) }
    });

    let write_host = host.clone();
    async_registry.register_operation_capability(WRITE_NFC_TAG, move |request, _| {
        let host = write_host.clone();
        async move { host.write_tag(request) }
    });

    let emulate_host = host.clone();
    async_registry.register_operation_capability(EMULATE_NFC_TAG, move |request, _| {
        let host = emulate_host.clone();
        async move { host.emulate_tag(request) }
    });

    async_registry.register_operation_capability(CANCEL_NFC_SESSION, move |(), _| {
        let host = host.clone();
        async move { host.cancel_session() }
    });
}
