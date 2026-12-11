//! Host-delivered files opened by the operating system.
//!
//! The shell exposes metadata and an opaque handle to application reducers.
//! File contents remain behind a one-shot operation capability so native URI
//! and security-scope details never enter application state.

use crate::action::{Action, ActionId};
use crate::capability::{CapabilityType, OperationCapability};
use crate::DataStreamId;
use serde::{Deserialize, Serialize};

/// Opaque, process-local capability for a file supplied by the operating system.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct IncomingFileHandle(pub u64);

/// Metadata for a file delivered to the application by the host operating system.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct IncomingFile {
    /// Opaque capability used to open the granted file stream.
    pub handle: IncomingFileHandle,
    /// Display name supplied by the host.
    pub name: String,
    /// MIME media type when the host can identify it.
    pub content_type: Option<String>,
    /// Total byte length when the host can determine it up front.
    pub byte_len: Option<u64>,
    /// Whether this file caused the current process to launch.
    pub cold_start: bool,
}

/// Action dispatched when the operating system opens a file in the application.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct IncomingFileReceived {
    pub file: IncomingFile,
}

impl Action for IncomingFileReceived {
    fn static_id() -> ActionId {
        lazy_static::lazy_static! {
            static ref ID: ActionId = ActionId::from_name("fission_core::IncomingFileReceived");
        }
        *ID
    }
}

/// Requests the contents of an OS-delivered file as a one-shot stream.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpenIncomingFileRequest {
    pub file: IncomingFileHandle,
    /// Preferred size of stream chunks. Hosts may clamp or ignore this hint.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preferred_chunk_bytes: Option<u32>,
}

/// Result of opening an OS-delivered file.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpenIncomingFileResult {
    pub stream: DataStreamId,
    pub byte_len: Option<u64>,
}

/// Error returned when an incoming-file capability is unavailable or consumed.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpenIncomingFileError {
    pub code: String,
    pub message: String,
}

impl OpenIncomingFileError {
    pub fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
        }
    }
}

/// Typed operation capability for reading a file delivered by the OS.
pub struct OpenIncomingFileCapability;

impl OperationCapability for OpenIncomingFileCapability {
    type Request = OpenIncomingFileRequest;
    type Ok = OpenIncomingFileResult;
    type Err = OpenIncomingFileError;
}

pub const OPEN_INCOMING_FILE: CapabilityType<OpenIncomingFileCapability> =
    CapabilityType::new("fission.fs.open_incoming_file");

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn incoming_file_delivery_keeps_metadata_and_opaque_handle() {
        let received = IncomingFileReceived {
            file: IncomingFile {
                handle: IncomingFileHandle(12),
                name: "document.pdf".into(),
                content_type: Some("application/pdf".into()),
                byte_len: Some(4096),
                cold_start: true,
            },
        };

        let encoded = serde_json::to_vec(&received).unwrap();
        assert_eq!(
            serde_json::from_slice::<IncomingFileReceived>(&encoded).unwrap(),
            received
        );
        let value: serde_json::Value = serde_json::from_slice(&encoded).unwrap();
        assert!(value["file"].get("uri").is_none());
        assert!(value["file"].get("path").is_none());
    }

    #[test]
    fn open_request_round_trips_only_the_capability_handle() {
        let request = OpenIncomingFileRequest {
            file: IncomingFileHandle(23),
            preferred_chunk_bytes: Some(8192),
        };
        let encoded = serde_json::to_vec(&request).unwrap();
        assert_eq!(
            serde_json::from_slice::<OpenIncomingFileRequest>(&encoded).unwrap(),
            request
        );
    }
}
