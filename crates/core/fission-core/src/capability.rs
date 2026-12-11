use crate::data_stream::{
    BoxFissionDataStream, DataStreamId, DataStreamRegistry, FissionDataStreamError,
};
use serde::{Deserialize, Serialize};
use std::marker::PhantomData;

/// Context passed to an operation capability provider.
#[derive(Clone, Debug)]
pub struct CapabilityCtx {
    /// Request id that identifies the corresponding effect envelope.
    pub req_id: u64,
    data_streams: DataStreamRegistry,
}

impl CapabilityCtx {
    #[doc(hidden)]
    pub fn new_runtime(req_id: u64, data_streams: DataStreamRegistry) -> Self {
        Self {
            req_id,
            data_streams,
        }
    }

    /// Registers a host-owned data stream and returns the handle that can be
    /// passed back through a capability result.
    pub fn register_data_stream(&self, stream: BoxFissionDataStream) -> DataStreamId {
        self.data_streams.register(stream)
    }

    /// Opens a runtime-owned data stream for capability implementations that
    /// need to consume stream handles supplied by app code. The stream's
    /// registry entry is released when the returned stream is dropped.
    pub fn open_data_stream(
        &self,
        id: DataStreamId,
    ) -> Result<BoxFissionDataStream, FissionDataStreamError> {
        self.data_streams.open(id)
    }

    /// Releases a previously registered stream that will not be opened.
    pub fn release_data_stream(&self, id: DataStreamId) -> bool {
        self.data_streams.release(id)
    }
}

/// Trait for one-shot host capabilities.
///
/// Capability payload types are fully typed and serialized by the host layer.
/// Callers pass a `CapabilityType<C>` marker plus a typed `C::Request`.
pub trait OperationCapability: Send + 'static {
    type Request: Serialize + for<'de> Deserialize<'de> + Send + 'static;
    type Ok: Serialize + for<'de> Deserialize<'de> + Send + 'static;
    type Err: Serialize + for<'de> Deserialize<'de> + Send + 'static;
}

/// A typed capability identity.
#[derive(Copy, Clone)]
pub struct CapabilityType<C: OperationCapability> {
    /// Capability name used by the shell registry and host providers.
    pub name: &'static str,
    _marker: PhantomData<fn() -> C>,
}

impl<C: OperationCapability> CapabilityType<C> {
    pub const fn new(name: &'static str) -> Self {
        Self {
            name,
            _marker: PhantomData,
        }
    }
}

impl<C: OperationCapability> std::fmt::Debug for CapabilityType<C> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CapabilityType")
            .field("name", &self.name)
            .finish()
    }
}

impl<C: OperationCapability> PartialEq for CapabilityType<C> {
    fn eq(&self, other: &Self) -> bool {
        self.name == other.name
    }
}

impl<C: OperationCapability> Eq for CapabilityType<C> {}

impl<C: OperationCapability> std::hash::Hash for CapabilityType<C> {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.name.hash(state);
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct OperationCapabilityInvocation {
    pub capability_name: String,
    pub request: Vec<u8>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum CapabilityInvocationPayload {
    Operation(OperationCapabilityInvocation),
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct OpenUrlRequest {
    pub url: String,
    pub in_app: bool,
}

pub struct OpenUrlCapability;

impl OperationCapability for OpenUrlCapability {
    type Request = OpenUrlRequest;
    type Ok = ();
    type Err = String;
}

pub const OPEN_URL: CapabilityType<OpenUrlCapability> = CapabilityType::new("fission.ui.open_url");

/// Generic request for opening one or more local/user-granted files.
///
/// The contract is intentionally portable:
/// - no raw local paths are exposed,
/// - the shell chooses the native picker UI,
/// - and selected files are returned as stream handles plus metadata.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct PickOpenFilesRequest {
    pub allow_multiple: bool,
    pub mime_types: Vec<String>,
    pub extensions: Vec<String>,
    /// Preferred number of bytes yielded by each selected-file stream item.
    ///
    /// This is a performance hint rather than a stream contract. Providers may
    /// return smaller chunks when required by the host. When omitted, the
    /// provider chooses an appropriate default. A value of zero is treated as
    /// omitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preferred_chunk_bytes: Option<u32>,
}

/// A user-granted file returned from a picker capability.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct PickedFile {
    /// User-facing file name supplied by the host.
    pub name: String,
    /// MIME type when the host can identify it.
    pub content_type: Option<String>,
    /// Total byte length when the host can determine it up front.
    pub byte_len: Option<u64>,
    /// Runtime-owned stream containing the selected file contents.
    pub stream: DataStreamId,
}

/// A selected file and the outcome of retaining a reference for later sessions.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct PickedFileWithReference {
    /// The selected file's metadata and immediately usable stream.
    pub file: PickedFile,
    /// The outcome of asking the host to retain a reopenable grant.
    pub persistent_reference: PersistentFileReferenceState,
}

/// A serializable, opaque reference issued by a host after a user-selected
/// file can be reopened in a later runtime session.
///
/// Its serialized contents are host-specific. Consumers should store and
/// compare the value as a whole; they must not treat it as a path, URI, or
/// runtime stream ID.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(transparent)]
pub struct PersistentFileReference(String);

impl PersistentFileReference {
    /// Constructs a host token. This is intended for shell implementations;
    /// consumers should retain values returned by the persistent picker instead.
    #[doc(hidden)]
    pub fn from_host_token(token: impl Into<String>) -> Self {
        Self(token.into())
    }

    /// Returns the opaque serialized token for host-side decoding.
    #[doc(hidden)]
    pub fn host_token(&self) -> &str {
        &self.0
    }
}

/// Why a requested persistent reference could not be retained.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct PersistentFileReferenceError {
    pub code: String,
    pub message: String,
}

impl PersistentFileReferenceError {
    pub fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
        }
    }
}

/// Result of asking the host to retain a selected file for future reopening.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum PersistentFileReferenceState {
    /// The picker request did not ask for durable retention.
    #[default]
    NotRequested,
    /// The host retained a reference that can be reopened under its normal
    /// permission model.
    Available { reference: PersistentFileReference },
    /// The file was selected and opened, but durable retention was unavailable.
    Unavailable { error: PersistentFileReferenceError },
}

/// Opens a file using an opaque reference returned by an earlier file picker.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct OpenPersistentFileRequest {
    pub reference: PersistentFileReference,
    /// Preferred number of bytes yielded by each stream item. Zero is treated
    /// as omitted; providers may clamp or ignore this hint.
    pub preferred_chunk_bytes: Option<u32>,
}

/// Reopened file metadata and a fresh runtime-owned stream.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct OpenPersistentFileResult {
    pub name: String,
    pub content_type: Option<String>,
    pub byte_len: Option<u64>,
    pub stream: DataStreamId,
}

/// Requests the host to forget a previously issued persistent reference.
///
/// The host invalidates this reference; callers should also discard their saved
/// copies. A platform-wide grant can outlive the reference when the operating
/// system shares permission with other open files or app capabilities.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct ForgetPersistentFileRequest {
    pub reference: PersistentFileReference,
}

/// Typed error returned for stale, malformed, denied, or unavailable references.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct PersistentFileOperationError {
    pub code: String,
    pub message: String,
}

impl PersistentFileOperationError {
    pub fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
        }
    }
}

/// Result payload for a file picker operation.
///
/// User cancellation is represented as an empty `files` list. Host and I/O
/// failures use [`PickOpenFilesError`] so callers can distinguish them from a
/// dismissed picker.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct PickOpenFilesResult {
    pub files: Vec<PickedFile>,
}

/// The selected files and their retention outcomes. A cancelled picker returns
/// an empty list. Unavailable references do not prevent immediate file access.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct PickOpenFilesWithReferencesResult {
    pub files: Vec<PickedFileWithReference>,
}

/// Error returned by a file picker capability.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct PickOpenFilesError {
    pub code: String,
    pub message: String,
}

impl PickOpenFilesError {
    /// Creates a portable file-picker error payload.
    pub fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
        }
    }

    /// Creates a portable unsupported-operation error.
    pub fn unsupported(operation: impl Into<String>) -> Self {
        let operation = operation.into();
        Self::new(
            "unsupported",
            format!("file picker operation `{operation}` is not supported by this host"),
        )
    }
}

pub struct PickOpenFilesCapability;

impl OperationCapability for PickOpenFilesCapability {
    type Request = PickOpenFilesRequest;
    type Ok = PickOpenFilesResult;
    type Err = PickOpenFilesError;
}

pub const PICK_OPEN_FILES: CapabilityType<PickOpenFilesCapability> =
    CapabilityType::new("fission.fs.pick_open");

pub struct PickOpenFilesWithReferencesCapability;

impl OperationCapability for PickOpenFilesWithReferencesCapability {
    type Request = PickOpenFilesRequest;
    type Ok = PickOpenFilesWithReferencesResult;
    type Err = PickOpenFilesError;
}

/// Opt-in open picker that also attempts to retain a durable reference to each
/// selected file. The ordinary picker never retains a reference.
pub const PICK_OPEN_FILES_WITH_REFERENCES: CapabilityType<PickOpenFilesWithReferencesCapability> =
    CapabilityType::new("fission.fs.pick_open_with_references");

pub struct OpenPersistentFileCapability;

impl OperationCapability for OpenPersistentFileCapability {
    type Request = OpenPersistentFileRequest;
    type Ok = OpenPersistentFileResult;
    type Err = PersistentFileOperationError;
}

pub const OPEN_PERSISTENT_FILE: CapabilityType<OpenPersistentFileCapability> =
    CapabilityType::new("fission.fs.open_persistent_file");

pub struct ForgetPersistentFileCapability;

impl OperationCapability for ForgetPersistentFileCapability {
    type Request = ForgetPersistentFileRequest;
    type Ok = ();
    type Err = PersistentFileOperationError;
}

pub const FORGET_PERSISTENT_FILE: CapabilityType<ForgetPersistentFileCapability> =
    CapabilityType::new("fission.fs.forget_persistent_file");

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pick_open_files_round_trips() {
        let request = PickOpenFilesRequest {
            allow_multiple: true,
            mime_types: vec!["image/png".into(), "application/pdf".into()],
            extensions: vec!["png".into(), "pdf".into()],
            preferred_chunk_bytes: Some(1024 * 1024),
        };
        let bytes = serde_json::to_vec(&request).unwrap();
        let decoded: PickOpenFilesRequest = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(decoded, request);

        let legacy: PickOpenFilesRequest =
            serde_json::from_str(r#"{"allow_multiple":false,"mime_types":[],"extensions":[]}"#)
                .unwrap();
        assert_eq!(legacy.preferred_chunk_bytes, None);

        let result = PickOpenFilesResult {
            files: vec![PickedFile {
                name: "receipt.pdf".into(),
                content_type: Some("application/pdf".into()),
                byte_len: Some(5),
                stream: DataStreamId(7),
            }],
        };
        let bytes = serde_json::to_vec(&result).unwrap();
        let decoded: PickOpenFilesResult = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(decoded, result);

        assert_eq!(
            serde_json::to_value(result).unwrap(),
            serde_json::json!({
                "files": [{"name": "receipt.pdf", "content_type": "application/pdf", "byte_len": 5, "stream": 7}]
            })
        );
        assert!(!serde_json::to_value(request)
            .unwrap()
            .as_object()
            .unwrap()
            .contains_key("retain_reference"));
    }

    #[test]
    fn persistent_picker_returns_a_separate_typed_result() {
        let result = PickOpenFilesWithReferencesResult {
            files: vec![PickedFileWithReference {
                file: PickedFile {
                    name: "receipt.pdf".into(),
                    ..Default::default()
                },
                persistent_reference: PersistentFileReferenceState::Available {
                    reference: PersistentFileReference::from_host_token("host:v1:token"),
                },
            }],
        };
        let decoded: PickOpenFilesWithReferencesResult =
            serde_json::from_slice(&serde_json::to_vec(&result).unwrap()).unwrap();
        assert_eq!(decoded, result);
        assert_ne!(PICK_OPEN_FILES_WITH_REFERENCES.name, PICK_OPEN_FILES.name);
    }

    #[test]
    fn open_url_round_trips() {
        let request = OpenUrlRequest {
            url: "https://fission.dev".into(),
            in_app: false,
        };

        let bytes = serde_json::to_vec(&request).unwrap();
        let decoded: OpenUrlRequest = serde_json::from_slice(&bytes).unwrap();

        assert_eq!(decoded, request);
    }
}
