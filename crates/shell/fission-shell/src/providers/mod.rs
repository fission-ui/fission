//! Portable host contracts shared by interactive shells and browser islands.
//! Concrete platform integrations and test providers stay in the target shell.

mod barcode;
mod biometric;
mod bluetooth;
mod camera;
mod clipboard;
mod geolocation;
mod haptics;
mod microphone;
mod nfc;
mod notifications;
mod passkey;
mod volume;
mod wifi;

pub use barcode::BarcodeScannerHost;
pub use biometric::BiometricHost;
pub use bluetooth::BluetoothHost;
pub use camera::CameraHost;
pub use clipboard::{ClipboardHost, ClipboardHostItem};
pub use geolocation::GeolocationHost;
pub use haptics::HapticHost;
pub use microphone::MicrophoneHost;
pub use nfc::NfcHost;
pub use notifications::NotificationHost;
pub use passkey::PasskeyHost;
pub use volume::VolumeHost;
pub use wifi::WifiHost;

#[doc(hidden)]
pub use barcode::register_barcode_scanner_capabilities;
#[doc(hidden)]
pub use biometric::register_biometric_capabilities;
#[doc(hidden)]
pub use bluetooth::register_bluetooth_capabilities;
#[doc(hidden)]
pub use camera::register_camera_capabilities;
#[doc(hidden)]
pub use clipboard::register_clipboard_capabilities;
#[doc(hidden)]
pub use geolocation::register_geolocation_capabilities;
#[doc(hidden)]
pub use haptics::register_haptic_capabilities;
#[doc(hidden)]
pub use microphone::register_microphone_capabilities;
#[doc(hidden)]
pub use nfc::register_nfc_capabilities;
#[doc(hidden)]
pub use notifications::register_notification_capabilities;
#[doc(hidden)]
pub use passkey::register_passkey_capabilities;
#[doc(hidden)]
pub use volume::register_volume_capabilities;
#[doc(hidden)]
pub use wifi::register_wifi_capabilities;
