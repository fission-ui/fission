use crate::async_host::AsyncRegistry;
use fission_core::{
    collect_data_stream, CapabilityCtx, FileWriteSource, PrintError, PrintOutcome, PrintPdfRequest,
    PrintPdfResult, PRINT_PDF,
};
use js_sys::{Promise, Reflect, Uint8Array};
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::JsFuture;

#[wasm_bindgen(module = "/src/web_host/web_print.js")]
extern "C" {
    #[wasm_bindgen(catch, js_name = fissionOpenPrintWindow)]
    fn open_print_window(signal: &web_sys::AbortSignal) -> Result<JsValue, JsValue>;

    #[wasm_bindgen(catch, js_name = fissionClosePrintWindow)]
    fn close_print_window(popup: &JsValue) -> Result<(), JsValue>;

    #[wasm_bindgen(catch, js_name = fissionShowPdfPrintWindow)]
    fn show_pdf_print_window(
        popup: &JsValue,
        bytes: &Uint8Array,
        title: &str,
    ) -> Result<Promise, JsValue>;
}

pub(crate) fn register_web_print_capability(async_registry: &mut AsyncRegistry) {
    let scope = super::BrowserAbortScope::new(async_registry);
    async_registry.register_operation_capability_with_sync_preflight(
        PRINT_PDF,
        move |request: &PrintPdfRequest| {
            request.validate()?;
            validate_browser_print_options(request)?;

            // This preflight runs synchronously from the user's activation
            // event. Browser popup policy can block `window.open` after the
            // operation has been scheduled onto the async executor.
            open_print_window(&scope.signal()).map_err(js_error)
        },
        |request: PrintPdfRequest, popup, ctx: CapabilityCtx| async move {
            let bytes = match request.pdf {
                FileWriteSource::Bytes(bytes) => bytes,
                FileWriteSource::Stream(id) => {
                    let stream = match ctx.open_data_stream(id) {
                        Ok(stream) => stream,
                        Err(error) => {
                            let _ = close_print_window(&popup);
                            return Err(PrintError::new("stream_open_failed", error.to_string()));
                        }
                    };
                    match collect_data_stream(stream).await {
                        Ok(bytes) => bytes.to_vec(),
                        Err(error) => {
                            let _ = close_print_window(&popup);
                            return Err(PrintError::new("stream_read_failed", error.to_string()));
                        }
                    }
                }
            };
            if let Err(error) = validate_pdf(&bytes) {
                let _ = close_print_window(&popup);
                return Err(error);
            }

            let bytes = Uint8Array::from(bytes.as_slice());
            let title = request.job_name.unwrap_or_else(|| "Print PDF".into());
            let promise = show_pdf_print_window(&popup, &bytes, &title).map_err(js_error)?;
            let outcome = JsFuture::from(promise).await.map_err(js_error)?;
            match outcome.as_string().as_deref() {
                Some("Presented") => Ok(PrintPdfResult {
                    outcome: PrintOutcome::Presented,
                    job_id: None,
                }),
                Some("Cancelled") => Ok(PrintPdfResult {
                    outcome: PrintOutcome::Cancelled,
                    job_id: None,
                }),
                _ => Err(PrintError::new(
                    "invalid_host_response",
                    "the browser returned an unknown PDF print outcome",
                )),
            }
        },
    );
}

fn validate_browser_print_options(request: &PrintPdfRequest) -> Result<(), PrintError> {
    if request.copies != 1 || !request.page_ranges.is_empty() {
        return Err(PrintError::unsupported(
            "browser print page and copy overrides (use the browser print dialog)",
        ));
    }
    Ok(())
}

fn validate_pdf(pdf: &[u8]) -> Result<(), PrintError> {
    if !pdf.starts_with(b"%PDF-") {
        return Err(PrintError::new(
            "invalid_pdf",
            "the print capability requires a PDF document beginning with `%PDF-`",
        ));
    }
    Ok(())
}

fn js_error(value: JsValue) -> PrintError {
    let name = Reflect::get(&value, &JsValue::from_str("name"))
        .ok()
        .and_then(|value| value.as_string());
    let message = Reflect::get(&value, &JsValue::from_str("message"))
        .ok()
        .and_then(|value| value.as_string())
        .or_else(|| value.as_string())
        .unwrap_or_else(|| "browser PDF printing failed".into());
    let code = match name.as_deref() {
        Some("popup_blocked") => "popup_blocked",
        Some("unsupported") => "unsupported",
        Some("print_load_failed") => "print_load_failed",
        Some("print_load_timeout") => "print_load_timeout",
        Some("NotAllowedError") => "permission_denied",
        _ => "print_failed",
    };
    PrintError::new(code, message)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn web_print_rejects_copy_and_page_overrides_it_cannot_apply() {
        let error = validate_browser_print_options(&PrintPdfRequest {
            copies: 2,
            ..Default::default()
        })
        .unwrap_err();
        assert_eq!(error.code, "unsupported");
    }
}
