//! Built-in browser capability providers, independent of the window and renderer.

mod file_download;
mod web_data_stream;

#[cfg(target_arch = "wasm32")]
mod lifetime;
#[cfg(target_arch = "wasm32")]
pub use lifetime::BrowserAbortScope;

#[cfg(target_arch = "wasm32")]
mod web_capabilities;
#[cfg(target_arch = "wasm32")]
mod web_file_download;
#[cfg(target_arch = "wasm32")]
mod web_file_picker;
#[cfg(target_arch = "wasm32")]
pub use web_file_picker::take_dropped_files;
#[cfg(all(target_arch = "wasm32", feature = "web-filesystem"))]
mod web_file_system;
#[cfg(target_arch = "wasm32")]
mod web_print;

#[cfg(target_arch = "wasm32")]
use crate::async_host::AsyncRegistry;

/// Installs the browser defaults. Hosts should call this before registering
/// app-specific providers so those providers can override the defaults.
#[cfg(target_arch = "wasm32")]
pub fn register_browser_capabilities(registry: &mut AsyncRegistry, filesystem: bool) {
    registry.register_operation_capability(fission_core::OPEN_URL, |request, _| async move {
        open_url(&request.url, request.in_app)
    });
    web_file_download::register_web_download_file_capability(registry);
    web_capabilities::register_web_operation_capabilities(registry);
    web_file_picker::register_web_file_picker(registry);
    web_print::register_web_print_capability(registry);
    #[cfg(feature = "web-filesystem")]
    if filesystem {
        web_file_system::register_web_file_system_capabilities(registry);
    }
    #[cfg(not(feature = "web-filesystem"))]
    let _ = filesystem;
}

#[cfg(target_arch = "wasm32")]
fn open_url(url: &str, in_app: bool) -> Result<(), String> {
    let window = web_sys::window().ok_or_else(|| "browser window is not available".to_string())?;
    if in_app {
        window.location().set_href(url).map_err(js_error_to_string)
    } else {
        window
            .open_with_url_and_target(url, "_blank")
            .map_err(js_error_to_string)?
            .ok_or_else(|| format!("browser blocked opening url `{url}`"))?;
        Ok(())
    }
}

#[cfg(target_arch = "wasm32")]
fn js_error_to_string(error: wasm_bindgen::JsValue) -> String {
    error
        .as_string()
        .unwrap_or_else(|| format!("JavaScript error: {error:?}"))
}

#[cfg(all(test, target_arch = "wasm32"))]
mod tests {
    use super::*;
    use fission_core::{
        DOWNLOAD_FILE, GET_BLUETOOTH_AVAILABILITY, GET_CAMERA_AVAILABILITY, GET_CURRENT_POSITION,
        GET_MICROPHONE_AVAILABILITY, GET_NFC_AVAILABILITY, GET_NOTIFICATION_SETTINGS,
        GET_PASSKEY_AVAILABILITY, HAPTIC_SELECTION, OPEN_URL, PICK_DIRECTORY, PICK_OPEN_FILES,
        PRINT_PDF, READ_CLIPBOARD_CONTENT, SCAN_BARCODE, WRITE_CLIPBOARD_TEXT,
    };
    use wasm_bindgen_test::wasm_bindgen_test;

    #[wasm_bindgen_test]
    fn shared_defaults_include_browser_providers_and_gate_filesystem() {
        let mut registry = AsyncRegistry::new();
        register_browser_capabilities(&mut registry, false);
        assert!(registry.has_operation_capability(OPEN_URL));
        assert!(registry.has_operation_capability(PRINT_PDF));
        assert!(registry.has_operation_capability(DOWNLOAD_FILE));
        assert!(registry.has_operation_capability(PICK_OPEN_FILES));
        assert!(registry.has_operation_capability(WRITE_CLIPBOARD_TEXT));
        assert!(registry.has_operation_capability(READ_CLIPBOARD_CONTENT));
        assert!(registry.has_operation_capability(GET_CURRENT_POSITION));
        assert!(registry.has_operation_capability(GET_NOTIFICATION_SETTINGS));
        assert!(registry.has_operation_capability(GET_CAMERA_AVAILABILITY));
        assert!(registry.has_operation_capability(GET_MICROPHONE_AVAILABILITY));
        assert!(registry.has_operation_capability(SCAN_BARCODE));
        assert!(registry.has_operation_capability(GET_NFC_AVAILABILITY));
        assert!(registry.has_operation_capability(GET_BLUETOOTH_AVAILABILITY));
        assert!(registry.has_operation_capability(GET_PASSKEY_AVAILABILITY));
        assert!(registry.has_operation_capability(HAPTIC_SELECTION));
        assert!(!registry.has_operation_capability(PICK_DIRECTORY));

        register_browser_capabilities(&mut registry, true);
        assert_eq!(
            registry.has_operation_capability(PICK_DIRECTORY),
            cfg!(feature = "web-filesystem")
        );
    }
}
