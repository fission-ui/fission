//! Portable host contracts shared by interactive shells and browser islands.
//! Concrete platform integrations and test providers stay in the target shell.

mod barcode;
mod camera;
mod geolocation;
mod haptics;
mod microphone;
mod volume;

pub use barcode::BarcodeScannerHost;
pub use camera::CameraHost;
pub use geolocation::GeolocationHost;
pub use haptics::HapticHost;
pub use microphone::MicrophoneHost;
pub use volume::VolumeHost;

#[doc(hidden)]
pub use barcode::register_barcode_scanner_capabilities;
#[doc(hidden)]
pub use camera::register_camera_capabilities;
#[doc(hidden)]
pub use geolocation::register_geolocation_capabilities;
#[doc(hidden)]
pub use haptics::register_haptic_capabilities;
#[doc(hidden)]
pub use microphone::register_microphone_capabilities;
#[doc(hidden)]
pub use volume::register_volume_capabilities;
