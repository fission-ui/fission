//! Explicit provider overrides for both widget and controller islands.
use super::{BrowserIslandApp, GlobalState, Widget};
use fission_shell::providers;
use std::sync::Arc;

#[cfg(feature = "store")]
impl<S: GlobalState, W: Clone + Into<Widget>> BrowserIslandApp<S, W> {
    /// Replace the key/value store for this island without replacing its SQL handler.
    pub fn with_store_provider<P>(self, provider: P) -> Self
    where
        P: fission_core::StoreProvider + Send + Sync,
    {
        self.with_async(|registry| {
            fission_shell::store_host::register_store_provider(registry, Arc::new(provider));
        })
    }

    /// Use the same application provider for key/value and SQL operations.
    #[cfg(feature = "store-sql")]
    pub fn with_sql_store_provider<P>(self, provider: P) -> Self
    where
        P: fission_core::SqlStoreProvider + Send + Sync,
    {
        self.with_async(|registry| {
            fission_shell::store_host::register_sql_store_provider(registry, Arc::new(provider));
        })
    }
}

macro_rules! host_builder {
    ($method:ident, $host:ident, $register:ident) => {
        #[doc = concat!("Override this island's ", stringify!($host), " using the same provider as the Web shell.")]
        pub fn $method<H: providers::$host>(self, host: H) -> Self {
            self.with_async(|registry| providers::$register(registry, Arc::new(host)))
        }
    };
}

impl<S: GlobalState, W: Clone + Into<Widget>> BrowserIslandApp<S, W> {
    host_builder!(
        with_barcode_scanner_host,
        BarcodeScannerHost,
        register_barcode_scanner_capabilities
    );
    host_builder!(
        with_biometric_host,
        BiometricHost,
        register_biometric_capabilities
    );
    host_builder!(
        with_bluetooth_host,
        BluetoothHost,
        register_bluetooth_capabilities
    );
    host_builder!(with_camera_host, CameraHost, register_camera_capabilities);
    host_builder!(
        with_clipboard_host,
        ClipboardHost,
        register_clipboard_capabilities
    );
    host_builder!(
        with_geolocation_host,
        GeolocationHost,
        register_geolocation_capabilities
    );
    host_builder!(with_haptic_host, HapticHost, register_haptic_capabilities);
    host_builder!(
        with_microphone_host,
        MicrophoneHost,
        register_microphone_capabilities
    );
    host_builder!(with_nfc_host, NfcHost, register_nfc_capabilities);
    host_builder!(
        with_notification_host,
        NotificationHost,
        register_notification_capabilities
    );
    host_builder!(
        with_passkey_host,
        PasskeyHost,
        register_passkey_capabilities
    );
    host_builder!(with_volume_host, VolumeHost, register_volume_capabilities);
    host_builder!(with_wifi_host, WifiHost, register_wifi_capabilities);
}
