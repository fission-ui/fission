use fission_core::{
    BarcodeFormat, BarcodeImageDecodeRequest, BarcodePoint, BarcodeScanRequest, BarcodeScanResult,
    BarcodeScanResults, BarcodeScannerError, Bytes,
};
pub(crate) use fission_shell::providers::register_barcode_scanner_capabilities;
pub use fission_shell::providers::BarcodeScannerHost;

#[derive(Debug, Default)]
pub struct UnsupportedBarcodeScannerHost;

impl BarcodeScannerHost for UnsupportedBarcodeScannerHost {
    fn scan(
        &self,
        _request: BarcodeScanRequest,
    ) -> Result<BarcodeScanResults, BarcodeScannerError> {
        Err(BarcodeScannerError::unsupported("scan"))
    }

    fn decode_image(
        &self,
        _request: BarcodeImageDecodeRequest,
        _image: Bytes,
    ) -> Result<BarcodeScanResults, BarcodeScannerError> {
        Err(BarcodeScannerError::unsupported("decode_image"))
    }

    fn cancel_scan(&self) -> Result<(), BarcodeScannerError> {
        Err(BarcodeScannerError::unsupported("cancel_scan"))
    }
}

#[derive(Debug, Clone)]
pub struct MemoryBarcodeScannerHost {
    results: BarcodeScanResults,
}

impl MemoryBarcodeScannerHost {
    pub fn new(results: BarcodeScanResults) -> Self {
        Self { results }
    }
}

impl Default for MemoryBarcodeScannerHost {
    fn default() -> Self {
        Self {
            results: BarcodeScanResults {
                items: vec![BarcodeScanResult {
                    value: "fission://barcode/memory".into(),
                    format: BarcodeFormat::QrCode,
                    raw_bytes: b"fission://barcode/memory".to_vec(),
                    bounds: vec![
                        BarcodePoint { x: 0, y: 0 },
                        BarcodePoint { x: 64, y: 0 },
                        BarcodePoint { x: 64, y: 64 },
                        BarcodePoint { x: 0, y: 64 },
                    ],
                    symbology_identifier: None,
                }],
            },
        }
    }
}

impl BarcodeScannerHost for MemoryBarcodeScannerHost {
    fn scan(
        &self,
        _request: BarcodeScanRequest,
    ) -> Result<BarcodeScanResults, BarcodeScannerError> {
        Ok(self.results.clone())
    }

    fn decode_image(
        &self,
        _request: BarcodeImageDecodeRequest,
        _image: Bytes,
    ) -> Result<BarcodeScanResults, BarcodeScannerError> {
        Ok(self.results.clone())
    }

    fn cancel_scan(&self) -> Result<(), BarcodeScannerError> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unsupported_host_reports_errors() {
        let host = UnsupportedBarcodeScannerHost;
        assert!(host.scan(BarcodeScanRequest::default()).is_err());
        assert!(host
            .decode_image(BarcodeImageDecodeRequest::default(), Bytes::new())
            .is_err());
    }

    #[test]
    fn memory_host_scans_and_decodes() {
        let host = MemoryBarcodeScannerHost::default();
        let scan = host.scan(BarcodeScanRequest::default()).unwrap();
        let decode = host
            .decode_image(BarcodeImageDecodeRequest::default(), Bytes::new())
            .unwrap();
        assert_eq!(scan, decode);
        assert_eq!(scan.items[0].format, BarcodeFormat::QrCode);
    }
}
