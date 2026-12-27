use crate::async_host::AsyncRegistry;
use fission_core::{
    collect_data_stream, BarcodeImageDecodeRequest, BarcodeScanRequest, BarcodeScanResults,
    BarcodeScannerError, Bytes, CANCEL_BARCODE_SCAN, DECODE_BARCODE_IMAGE, SCAN_BARCODE,
};
use std::sync::Arc;

/// Host-side barcode scanner provider.
pub trait BarcodeScannerHost: Send + Sync + 'static {
    /// Runs a live barcode scanning session and returns decoded results.
    fn scan(&self, request: BarcodeScanRequest) -> Result<BarcodeScanResults, BarcodeScannerError>;
    /// Decodes barcode results from an image stream supplied by the app.
    fn decode_image(
        &self,
        request: BarcodeImageDecodeRequest,
        image: Bytes,
    ) -> Result<BarcodeScanResults, BarcodeScannerError>;
    /// Cancels the active live barcode scanning session.
    fn cancel_scan(&self) -> Result<(), BarcodeScannerError>;
}

#[doc(hidden)]
pub fn register_barcode_scanner_capabilities(
    async_registry: &mut AsyncRegistry,
    host: Arc<dyn BarcodeScannerHost>,
) {
    let scan_host = host.clone();
    async_registry.register_operation_capability(SCAN_BARCODE, move |request, _| {
        let host = scan_host.clone();
        async move { host.scan(request) }
    });

    let decode_host = host.clone();
    async_registry.register_operation_capability(DECODE_BARCODE_IMAGE, move |request, ctx| {
        let host = decode_host.clone();
        async move {
            let stream = ctx.open_data_stream(request.stream).map_err(|error| {
                BarcodeScannerError::new("stream_open_failed", error.to_string())
            })?;
            let image = collect_data_stream(stream).await.map_err(|error| {
                BarcodeScannerError::new("stream_read_failed", error.to_string())
            })?;
            host.decode_image(request, image)
        }
    });

    async_registry.register_operation_capability(CANCEL_BARCODE_SCAN, move |(), _| {
        let host = host.clone();
        async move { host.cancel_scan() }
    });
}
