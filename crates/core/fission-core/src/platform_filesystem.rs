//! Cross-platform file-system access.
//!
//! Operations can address a path in the host's filesystem namespace or a path
//! resolved from an opaque directory handle. Directory handles are required by
//! hosts such as browsers and document providers that do not expose global OS
//! paths; they are not a framework sandbox for native applications.

use crate::capability::{CapabilityType, OperationCapability};
use crate::DataStreamId;
use serde::{Deserialize, Serialize};
use std::fmt;
use std::path::PathBuf;

/// Runtime-owned identity for a directory selected by the user.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct DirectoryHandleId(pub u64);

/// Access requested for a directory grant.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum FileSystemAccessMode {
    /// Read directory entries and file contents.
    #[default]
    Read,
    /// Read and modify entries beneath the selected directory.
    ReadWrite,
}

/// Current host-reported permission for a file or directory handle.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum FileSystemPermission {
    Granted,
    Prompt,
    Denied,
    #[default]
    Unknown,
}

/// A directory grant owned by the active shell.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DirectoryHandle {
    pub id: DirectoryHandleId,
    /// Display name supplied by the host. This is not a path.
    pub name: String,
    pub access: FileSystemAccessMode,
    pub permission: FileSystemPermission,
}

/// A filesystem path interpreted by the active host provider.
///
/// Fission does not normalize, sandbox, or authorize this value. Native hosts
/// pass it to the operating system using the application's actual process
/// permissions. Handle-backed providers interpret it in their own namespace
/// and report a typed error when that namespace cannot represent the path.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct FileSystemPath(String);

impl FileSystemPath {
    pub fn root() -> Self {
        Self::default()
    }

    pub fn new(path: impl Into<String>) -> Self {
        Self(path.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn is_root(&self) -> bool {
        self.0.is_empty()
    }

    /// Returns a child path using the compiling target's path semantics.
    pub fn join(&self, child: impl AsRef<str>) -> Self {
        let mut path = PathBuf::from(&self.0);
        path.push(child.as_ref());
        Self(path.to_string_lossy().into_owned())
    }
}

impl AsRef<str> for FileSystemPath {
    fn as_ref(&self) -> &str {
        self.as_str()
    }
}

impl fmt::Display for FileSystemPath {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

impl From<String> for FileSystemPath {
    fn from(value: String) -> Self {
        Self::new(value)
    }
}

impl From<&str> for FileSystemPath {
    fn from(value: &str) -> Self {
        Self::new(value)
    }
}

/// A file-system address.
///
/// `Path` uses the active host's filesystem namespace. `Directory` resolves a
/// provider path from an opaque handle returned by a picker or restoration
/// operation. The latter is the portable option for browser and document-tree
/// providers, while both forms are available to native providers.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FileSystemLocation {
    Path(FileSystemPath),
    Directory {
        directory: DirectoryHandleId,
        path: FileSystemPath,
    },
}

impl FileSystemLocation {
    pub fn path(path: impl Into<String>) -> Self {
        Self::Path(FileSystemPath::new(path))
    }

    pub fn directory(directory: DirectoryHandleId, path: impl Into<String>) -> Self {
        Self::Directory {
            directory,
            path: FileSystemPath::new(path),
        }
    }

    pub fn directory_root(directory: DirectoryHandleId) -> Self {
        Self::Directory {
            directory,
            path: FileSystemPath::root(),
        }
    }

    pub fn file_system_path(&self) -> &FileSystemPath {
        match self {
            Self::Path(path) | Self::Directory { path, .. } => path,
        }
    }

    pub fn join(&self, child: impl AsRef<str>) -> Self {
        match self {
            Self::Path(path) => Self::Path(path.join(child)),
            Self::Directory { directory, path } => Self::Directory {
                directory: *directory,
                path: path.join(child),
            },
        }
    }
}

/// Requests a user-visible directory picker.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PickDirectoryRequest {
    pub access: FileSystemAccessMode,
    /// Optional app-chosen key used to restore the grant in a future session.
    /// Browser hosts persist only the directory handle, never its contents.
    pub persistence_key: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PickDirectoryResult {
    /// `None` means the user dismissed the picker.
    pub directory: Option<DirectoryHandle>,
}

/// Opaque host-owned file selected by a Save dialog.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WritableFileHandle {
    pub id: WritableFileHandleId,
    /// Display name supplied by the host; this is not a filesystem path.
    pub name: String,
    /// Permission currently reported by the host for writing this file.
    #[serde(default)]
    pub permission: FileSystemPermission,
}

/// Runtime-owned identity for a selected writable file.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct WritableFileHandleId(pub u64);

/// Destination selected by a Save dialog.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SaveFileDestination {
    /// Native host path, writable through the ordinary filesystem operations.
    Location(FileSystemLocation),
    /// Opaque host file handle, accessed through picked-file capabilities.
    WritableFile(WritableFileHandle),
}

/// Requests a native file-save dialog.
///
/// Hosts that cannot expose a writable file destination should return an
/// `unsupported` filesystem error rather than substituting an application
/// managed path. `suggested_name` should be a file name, including its desired
/// extension when one is known.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PickSaveFileRequest {
    pub suggested_name: String,
    /// File extensions shown by the host filter. Extensions may include a
    /// leading dot; hosts normalize that detail for their native dialog.
    pub extensions: Vec<String>,
    /// MIME types that can be translated into a native extension filter.
    pub mime_types: Vec<String>,
    /// Optional browser-only key used to restore this writable file handle in a
    /// later Web runtime. Web hosts persist the handle in IndexedDB, not its
    /// contents. Other hosts may ignore this browser-specific key.
    pub persistence_key: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PickSaveFileResult {
    /// `None` means the user dismissed the save dialog.
    pub destination: Option<SaveFileDestination>,
}

/// Requests a previously selected browser save-file handle by its app-chosen key.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RestoreSaveFileRequest {
    /// The same app-chosen key supplied to `PickSaveFileRequest`.
    pub persistence_key: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RestoreSaveFileResult {
    /// `None` means no persisted handle exists for the key.
    pub file: Option<WritableFileHandle>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForgetSaveFileRequest {
    /// The key previously used to persist the selected file handle.
    pub persistence_key: String,
}

/// Releases a writable file handle selected or restored by `pick_save_file`.
///
/// This only releases the runtime's in-memory reference to the handle. The
/// operation is idempotent and does not delete the file or remove a separately
/// persisted save-file key. In-flight operations retain their own references.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReleaseWritableFileRequest {
    /// The ID returned in `WritableFileHandle::id` by a picker or restore call.
    pub file: WritableFileHandleId,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WritableFilePermissionRequest {
    pub file: WritableFileHandle,
    /// When true, the host may display a permission prompt. Use only after a
    /// user action; passive status checks should leave this false.
    pub request: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WritableFilePermissionResult {
    pub permission: FileSystemPermission,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RestoreDirectoryRequest {
    pub persistence_key: String,
    pub access: FileSystemAccessMode,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RestoreDirectoryResult {
    /// `None` means no persisted grant exists for the key.
    pub directory: Option<DirectoryHandle>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForgetDirectoryRequest {
    pub persistence_key: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DirectoryPermissionRequest {
    pub directory: DirectoryHandleId,
    pub access: FileSystemAccessMode,
    /// When true, the host may display a permission prompt. Keep this false for
    /// passive status checks that are not initiated by a user gesture.
    pub request: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DirectoryPermissionResult {
    pub permission: FileSystemPermission,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum FileSystemEntryKind {
    File,
    Directory,
    #[default]
    Other,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileSystemEntry {
    pub name: String,
    pub location: FileSystemLocation,
    pub kind: FileSystemEntryKind,
    pub byte_len: Option<u64>,
    /// Milliseconds since the Unix epoch when the host exposes it.
    pub modified_millis: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListDirectoryRequest {
    pub location: FileSystemLocation,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListDirectoryResult {
    pub entries: Vec<FileSystemEntry>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StatEntryRequest {
    pub location: FileSystemLocation,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StatEntryResult {
    pub entry: FileSystemEntry,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReadFileRequest {
    pub location: FileSystemLocation,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReadFileResult {
    pub stream: DataStreamId,
    pub byte_len: Option<u64>,
    pub modified_millis: Option<u64>,
}

/// Opens a writable file selected by `pick_save_file` for reading.
///
/// The selected file remains an opaque host handle. Providers perform the
/// read through that handle and keep any required authorization (such as a
/// macOS security scope) active for the lifetime of the returned stream.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReadPickedFileRequest {
    pub file: WritableFileHandle,
    /// Preferred stream chunk size. Hosts may clamp or ignore this value.
    pub preferred_chunk_bytes: Option<u32>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReadPickedFileResult {
    pub stream: DataStreamId,
    pub byte_len: Option<u64>,
}

/// Source bytes for a file write or download.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum FileWriteSource {
    /// Convenient for small generated values such as preferences or documents.
    Bytes(Vec<u8>),
    /// A single-consumer runtime stream, suitable for large or host-produced data.
    Stream(DataStreamId),
}

impl Default for FileWriteSource {
    fn default() -> Self {
        Self::Bytes(Vec::new())
    }
}

/// Request to download generated bytes as a named file.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DownloadFileRequest {
    /// Suggested file name for the downloaded bytes.
    pub filename: String,
    /// MIME media type for the downloaded bytes.
    pub content_type: String,
    /// Bytes or a single-consumer stream containing the file contents.
    pub source: FileWriteSource,
}

/// Result of handing file contents to the host download mechanism.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DownloadFileResult {
    /// Number of bytes handed to the host download mechanism.
    pub byte_len: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WriteFileRequest {
    pub location: FileSystemLocation,
    pub source: FileWriteSource,
    /// Create missing parent directories in the addressed provider.
    pub create_parents: bool,
    /// Replace an existing regular file. The safe default is `false`.
    pub overwrite: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WriteFileResult {
    pub byte_len: u64,
}

/// Writes data to a writable file handle returned by `pick_save_file`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WritePickedFileRequest {
    pub file: WritableFileHandle,
    pub source: FileWriteSource,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WritePickedFileResult {
    pub byte_len: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreateDirectoryRequest {
    pub location: FileSystemLocation,
    pub recursive: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoveEntryRequest {
    pub location: FileSystemLocation,
    pub recursive: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReleaseDirectoryRequest {
    pub directory: DirectoryHandleId,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileSystemError {
    pub code: String,
    pub message: String,
}

impl FileSystemError {
    pub fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
        }
    }

    pub fn unsupported(operation: impl Into<String>) -> Self {
        Self::new(
            "unsupported",
            format!(
                "filesystem operation `{}` is not supported by this host",
                operation.into()
            ),
        )
    }
}

macro_rules! filesystem_capability {
    ($type:ident, $request:ty, $ok:ty, $constant:ident, $name:literal) => {
        pub struct $type;
        impl OperationCapability for $type {
            type Request = $request;
            type Ok = $ok;
            type Err = FileSystemError;
        }
        pub const $constant: CapabilityType<$type> = CapabilityType::new($name);
    };
}

filesystem_capability!(
    PickDirectoryCapability,
    PickDirectoryRequest,
    PickDirectoryResult,
    PICK_DIRECTORY,
    "fission.fs.pick_directory"
);
filesystem_capability!(
    PickSaveFileCapability,
    PickSaveFileRequest,
    PickSaveFileResult,
    PICK_SAVE_FILE,
    "fission.fs.pick_save_file"
);
filesystem_capability!(
    RestoreSaveFileCapability,
    RestoreSaveFileRequest,
    RestoreSaveFileResult,
    RESTORE_SAVE_FILE,
    "fission.fs.restore_save_file"
);
filesystem_capability!(
    ForgetSaveFileCapability,
    ForgetSaveFileRequest,
    (),
    FORGET_SAVE_FILE,
    "fission.fs.forget_save_file"
);
filesystem_capability!(
    ReleaseWritableFileCapability,
    ReleaseWritableFileRequest,
    (),
    RELEASE_WRITABLE_FILE,
    "fission.fs.release_writable_file"
);
filesystem_capability!(
    WritableFilePermissionCapability,
    WritableFilePermissionRequest,
    WritableFilePermissionResult,
    WRITABLE_FILE_PERMISSION,
    "fission.fs.writable_file_permission"
);
filesystem_capability!(
    RestoreDirectoryCapability,
    RestoreDirectoryRequest,
    RestoreDirectoryResult,
    RESTORE_DIRECTORY,
    "fission.fs.restore_directory"
);
filesystem_capability!(
    ForgetDirectoryCapability,
    ForgetDirectoryRequest,
    (),
    FORGET_DIRECTORY,
    "fission.fs.forget_directory"
);
filesystem_capability!(
    DirectoryPermissionCapability,
    DirectoryPermissionRequest,
    DirectoryPermissionResult,
    DIRECTORY_PERMISSION,
    "fission.fs.directory_permission"
);
filesystem_capability!(
    ListDirectoryCapability,
    ListDirectoryRequest,
    ListDirectoryResult,
    LIST_DIRECTORY,
    "fission.fs.list_directory"
);
filesystem_capability!(
    StatEntryCapability,
    StatEntryRequest,
    StatEntryResult,
    STAT_ENTRY,
    "fission.fs.stat_entry"
);
filesystem_capability!(
    ReadFileCapability,
    ReadFileRequest,
    ReadFileResult,
    READ_FILE,
    "fission.fs.read_file"
);
filesystem_capability!(
    ReadPickedFileCapability,
    ReadPickedFileRequest,
    ReadPickedFileResult,
    READ_PICKED_FILE,
    "fission.fs.read_picked_file"
);
filesystem_capability!(
    WriteFileCapability,
    WriteFileRequest,
    WriteFileResult,
    WRITE_FILE,
    "fission.fs.write_file"
);
filesystem_capability!(
    WritePickedFileCapability,
    WritePickedFileRequest,
    WritePickedFileResult,
    WRITE_PICKED_FILE,
    "fission.fs.write_picked_file"
);
filesystem_capability!(
    DownloadFileCapability,
    DownloadFileRequest,
    DownloadFileResult,
    DOWNLOAD_FILE,
    "fission.fs.download_file"
);
filesystem_capability!(
    CreateDirectoryCapability,
    CreateDirectoryRequest,
    (),
    CREATE_DIRECTORY,
    "fission.fs.create_directory"
);
filesystem_capability!(
    RemoveEntryCapability,
    RemoveEntryRequest,
    (),
    REMOVE_ENTRY,
    "fission.fs.remove_entry"
);
filesystem_capability!(
    ReleaseDirectoryCapability,
    ReleaseDirectoryRequest,
    (),
    RELEASE_DIRECTORY,
    "fission.fs.release_directory"
);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_preserve_provider_input_without_framework_validation() {
        for path in [
            "/etc",
            "../secret",
            "folder/../secret",
            "folder\\secret",
            "C:/secret",
            "C:secret",
            "folder//file",
            "folder/",
        ] {
            assert_eq!(FileSystemPath::new(path).as_str(), path);
        }
        assert_eq!(FileSystemPath::new(""), FileSystemPath::root());
        assert_eq!(
            FileSystemPath::new("folder").join("file.txt").as_str(),
            "folder/file.txt"
        );
    }

    #[test]
    fn paths_round_trip_without_reinterpretation() {
        assert_eq!(
            serde_json::from_str::<FileSystemPath>(r#""../secret""#).unwrap(),
            FileSystemPath::new("../secret")
        );
    }

    #[test]
    fn save_file_request_and_cancellation_round_trip() {
        let request = PickSaveFileRequest {
            suggested_name: "report.pdf".into(),
            extensions: vec!["pdf".into()],
            mime_types: vec!["application/pdf".into()],
            persistence_key: None,
        };
        let bytes = serde_json::to_vec(&request).unwrap();
        assert_eq!(
            serde_json::from_slice::<PickSaveFileRequest>(&bytes).unwrap(),
            request
        );

        let legacy = serde_json::from_str::<PickSaveFileRequest>("{}").unwrap();
        assert_eq!(legacy, PickSaveFileRequest::default());

        let result = PickSaveFileResult { destination: None };
        let bytes = serde_json::to_vec(&result).unwrap();
        assert_eq!(
            serde_json::from_slice::<PickSaveFileResult>(&bytes).unwrap(),
            result
        );

        let result = PickSaveFileResult {
            destination: Some(SaveFileDestination::WritableFile(WritableFileHandle {
                id: WritableFileHandleId(7),
                name: "report.pdf".into(),
                permission: FileSystemPermission::Granted,
            })),
        };
        let bytes = serde_json::to_vec(&result).unwrap();
        assert_eq!(
            serde_json::from_slice::<PickSaveFileResult>(&bytes).unwrap(),
            result
        );

        let legacy_handle = serde_json::json!({
            "id": 7,
            "name": "legacy-report.pdf"
        });
        let restored: WritableFileHandle = serde_json::from_value(legacy_handle).unwrap();
        assert_eq!(restored.permission, FileSystemPermission::Unknown);
    }

    #[test]
    fn picked_file_read_contract_keeps_destination_opaque() {
        let request = ReadPickedFileRequest {
            file: WritableFileHandle {
                id: WritableFileHandleId(9),
                name: "workspace.sqlite".into(),
                permission: FileSystemPermission::Granted,
            },
            preferred_chunk_bytes: Some(4096),
        };

        let encoded = serde_json::to_string(&request).unwrap();
        let value: serde_json::Value = serde_json::from_str(&encoded).unwrap();
        assert_eq!(value["file"]["name"], "workspace.sqlite");
        assert!(value["file"].get("path").is_none());
        assert_eq!(
            serde_json::from_value::<ReadPickedFileRequest>(value).unwrap(),
            request
        );
    }

    #[test]
    fn download_file_request_round_trips_metadata_and_stream_handle() {
        let request = DownloadFileRequest {
            filename: "report.docx".into(),
            content_type: "application/vnd.openxmlformats-officedocument.wordprocessingml.document"
                .into(),
            source: FileWriteSource::Stream(DataStreamId(42)),
        };

        let encoded = serde_json::to_vec(&request).unwrap();
        assert_eq!(
            serde_json::from_slice::<DownloadFileRequest>(&encoded).unwrap(),
            request
        );
    }
}
