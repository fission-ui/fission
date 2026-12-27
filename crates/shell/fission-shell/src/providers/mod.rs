//! Portable host contracts shared by interactive shells and browser islands.
//! Concrete platform integrations and test providers stay in the target shell.

mod barcode;
mod camera;
mod microphone;

pub use barcode::BarcodeScannerHost;
pub use camera::CameraHost;
pub use microphone::MicrophoneHost;

#[doc(hidden)]
pub use barcode::register_barcode_scanner_capabilities;
#[doc(hidden)]
pub use camera::register_camera_capabilities;
#[doc(hidden)]
pub use microphone::register_microphone_capabilities;
