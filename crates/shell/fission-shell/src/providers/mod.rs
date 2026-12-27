//! Portable host contracts shared by interactive shells and browser islands.
//! Concrete platform integrations and test providers stay in the target shell.

mod barcode;
mod bluetooth;
mod camera;
mod geolocation;
mod haptics;
mod microphone;
mod nfc;
mod volume;
mod wifi;

pub use barcode::BarcodeScannerHost;
pub use bluetooth::BluetoothHost;
pub use camera::CameraHost;
pub use geolocation::GeolocationHost;
pub use haptics::HapticHost;
pub use microphone::MicrophoneHost;
pub use nfc::NfcHost;
pub use volume::VolumeHost;
pub use wifi::WifiHost;

#[doc(hidden)]
pub use barcode::register_barcode_scanner_capabilities;
#[doc(hidden)]
pub use bluetooth::register_bluetooth_capabilities;
#[doc(hidden)]
pub use camera::register_camera_capabilities;
#[doc(hidden)]
pub use geolocation::register_geolocation_capabilities;
#[doc(hidden)]
pub use haptics::register_haptic_capabilities;
#[doc(hidden)]
pub use microphone::register_microphone_capabilities;
#[doc(hidden)]
pub use nfc::register_nfc_capabilities;
#[doc(hidden)]
pub use volume::register_volume_capabilities;
#[doc(hidden)]
pub use wifi::register_wifi_capabilities;
