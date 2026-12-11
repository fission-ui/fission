#[cfg(any(all(unix, not(target_os = "macos")), windows))]
use base64::Engine as _;
use fission_core::{
    Bytes, CapabilityCtx, FileSystemError, FileSystemLocation, FissionDataStreamError,
    FissionDataStreamErrorKind, ForgetPersistentFileRequest, ForgetSaveFileRequest,
    OpenPersistentFileRequest, OpenPersistentFileResult, PersistentFileOperationError,
    PersistentFileReference, PersistentFileReferenceError, PersistentFileReferenceState,
    PickOpenFilesError, PickOpenFilesRequest, PickOpenFilesResult,
    PickOpenFilesWithReferencesResult, PickSaveFileRequest, PickSaveFileResult, PickedFile,
    PickedFileWithReference, ReadPickedFileRequest, ReadPickedFileResult, RestoreSaveFileRequest,
    RestoreSaveFileResult, SaveFileDestination, WritableFilePermissionRequest,
    WritableFilePermissionResult, WritePickedFileRequest, WritePickedFileResult,
    FORGET_PERSISTENT_FILE, FORGET_SAVE_FILE, OPEN_PERSISTENT_FILE, PICK_OPEN_FILES,
    PICK_OPEN_FILES_WITH_REFERENCES, PICK_SAVE_FILE, READ_PICKED_FILE, RESTORE_SAVE_FILE,
    WRITABLE_FILE_PERMISSION, WRITE_PICKED_FILE,
};
use fission_shell::async_host::AsyncRegistry;
use futures_core::Stream;
use std::fs::File;
#[cfg(any(all(unix, not(target_os = "macos")), windows))]
use std::fs::OpenOptions;
use std::io::Read;
#[cfg(any(all(unix, not(target_os = "macos")), windows))]
use std::io::Write;
use std::path::{Path, PathBuf};
use std::pin::Pin;
#[cfg(any(all(unix, not(target_os = "macos")), windows))]
use std::sync::atomic::{AtomicU64, Ordering};
use std::task::{Context, Poll};

const DEFAULT_FILE_STREAM_CHUNK_SIZE: usize = 256 * 1024;
const MAX_FILE_STREAM_CHUNK_SIZE: usize = 16 * 1024 * 1024;

pub fn register_file_picker_capability(async_registry: &mut AsyncRegistry) {
    async_registry.register_operation_capability(
        PICK_OPEN_FILES,
        |request: PickOpenFilesRequest, ctx: CapabilityCtx| async move {
            let files = pick_open_files(request, false, &ctx)?;
            Ok(PickOpenFilesResult {
                files: files.into_iter().map(|selected| selected.file).collect(),
            })
        },
    );
    async_registry.register_operation_capability(
        PICK_OPEN_FILES_WITH_REFERENCES,
        |request: PickOpenFilesRequest, ctx: CapabilityCtx| async move {
            let files = pick_open_files(request, true, &ctx)?;
            Ok(PickOpenFilesWithReferencesResult { files })
        },
    );
    async_registry.register_operation_capability(
        OPEN_PERSISTENT_FILE,
        |request: OpenPersistentFileRequest, ctx: CapabilityCtx| async move {
            open_persistent_file(request, &ctx)
        },
    );
    async_registry.register_operation_capability(
        FORGET_PERSISTENT_FILE,
        |request: ForgetPersistentFileRequest, _| async move { forget_persistent_file(request) },
    );
    async_registry.register_operation_capability(
        PICK_SAVE_FILE,
        |request: PickSaveFileRequest, _| async move {
            pick_save_file_with(request, show_native_save_dialog)
        },
    );
    async_registry.register_operation_capability(
        WRITE_PICKED_FILE,
        |_request: WritePickedFileRequest, _| async move {
            Err::<WritePickedFileResult, _>(FileSystemError::unsupported("write_picked_file"))
        },
    );
    async_registry.register_operation_capability(
        READ_PICKED_FILE,
        |_request: ReadPickedFileRequest, _| async move {
            Err::<ReadPickedFileResult, _>(FileSystemError::unsupported("read_picked_file"))
        },
    );
    async_registry.register_operation_capability(
        RESTORE_SAVE_FILE,
        |_request: RestoreSaveFileRequest, _| async move {
            Err::<RestoreSaveFileResult, _>(FileSystemError::unsupported("restore_save_file"))
        },
    );
    async_registry.register_operation_capability(
        FORGET_SAVE_FILE,
        |_request: ForgetSaveFileRequest, _| async move {
            Err::<(), _>(FileSystemError::unsupported("forget_save_file"))
        },
    );
    async_registry.register_operation_capability(
        WRITABLE_FILE_PERMISSION,
        |_request: WritableFilePermissionRequest, _| async move {
            Err::<WritableFilePermissionResult, _>(FileSystemError::unsupported(
                "writable_file_permission",
            ))
        },
    );
}

fn show_native_save_dialog(
    request: &PickSaveFileRequest,
) -> Result<Option<PathBuf>, FileSystemError> {
    let mut dialog = rfd::FileDialog::new();
    if !request.suggested_name.trim().is_empty() {
        dialog = dialog.set_file_name(request.suggested_name.trim());
    }
    let extensions = normalized_extensions(&request.extensions, &request.mime_types);
    if !extensions.is_empty() {
        dialog = dialog.add_filter("Allowed files", &extensions);
    }
    Ok(dialog.save_file())
}

fn pick_save_file_with(
    request: PickSaveFileRequest,
    select_destination: impl FnOnce(&PickSaveFileRequest) -> Result<Option<PathBuf>, FileSystemError>,
) -> Result<PickSaveFileResult, FileSystemError> {
    let destination = select_destination(&request)?.map(|path| {
        SaveFileDestination::Location(FileSystemLocation::path(
            path.to_string_lossy().into_owned(),
        ))
    });
    Ok(PickSaveFileResult { destination })
}

fn pick_open_files(
    request: PickOpenFilesRequest,
    retain_reference: bool,
    ctx: &CapabilityCtx,
) -> Result<Vec<PickedFileWithReference>, PickOpenFilesError> {
    let chunk_size = request
        .preferred_chunk_bytes
        .filter(|bytes| *bytes > 0)
        .map(|bytes| bytes as usize)
        .unwrap_or(DEFAULT_FILE_STREAM_CHUNK_SIZE);
    let chunk_size = chunk_size.min(MAX_FILE_STREAM_CHUNK_SIZE);
    let mut dialog = rfd::FileDialog::new();
    let extensions = normalized_extensions(&request.extensions, &request.mime_types);
    if !extensions.is_empty() {
        dialog = dialog.add_filter("Allowed files", &extensions);
    }

    let paths = if request.allow_multiple {
        dialog.pick_files().unwrap_or_default()
    } else {
        dialog.pick_file().into_iter().collect()
    };

    let mut files = Vec::with_capacity(paths.len());
    for path in paths {
        match picked_file_from_path(path, chunk_size, retain_reference, ctx) {
            Ok(file) => files.push(file),
            Err(error) => {
                for file in files {
                    ctx.release_data_stream(file.file.stream);
                    if let PersistentFileReferenceState::Available { reference } =
                        file.persistent_reference
                    {
                        let _ = forget_persistent_file(ForgetPersistentFileRequest { reference });
                    }
                }
                return Err(error);
            }
        }
    }
    Ok(files)
}

fn picked_file_from_path(
    path: PathBuf,
    chunk_size: usize,
    retain_reference: bool,
    ctx: &CapabilityCtx,
) -> Result<PickedFileWithReference, PickOpenFilesError> {
    let metadata = std::fs::metadata(&path).map_err(|error| {
        PickOpenFilesError::new(
            "metadata_failed",
            format!(
                "failed to inspect selected file `{}`: {error}",
                path.display()
            ),
        )
    })?;
    if !metadata.is_file() {
        return Err(PickOpenFilesError::new(
            "not_a_file",
            format!("selected path `{}` is not a regular file", path.display()),
        ));
    }

    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("selected-file")
        .to_string();
    let content_type = content_type_for_path(&path).map(str::to_string);
    let persistent_reference = if retain_reference {
        match persistent_reference_for_path(&path) {
            Ok(reference) => PersistentFileReferenceState::Available { reference },
            Err(error) => PersistentFileReferenceState::Unavailable {
                error: PersistentFileReferenceError::new(error.code, error.message),
            },
        }
    } else {
        PersistentFileReferenceState::NotRequested
    };
    let stream = ctx.register_data_stream(Box::pin(FileDataStream::new(path, chunk_size)));

    Ok(PickedFileWithReference {
        file: PickedFile {
            name,
            content_type,
            byte_len: Some(metadata.len()),
            stream,
        },
        persistent_reference,
    })
}

fn open_persistent_file(
    request: OpenPersistentFileRequest,
    ctx: &CapabilityCtx,
) -> Result<OpenPersistentFileResult, PersistentFileOperationError> {
    let path = path_from_persistent_reference(&request.reference)?;
    let resolved = path.canonicalize().map_err(|error| {
        PersistentFileOperationError::new(
            io_error_code(&error),
            format!("the referenced file could not be resolved: {error}"),
        )
    })?;
    if resolved != path {
        return Err(PersistentFileOperationError::new(
            "stale_reference",
            "the referenced file no longer resolves to its selected location",
        ));
    }
    let metadata = std::fs::symlink_metadata(&path).map_err(|error| {
        PersistentFileOperationError::new(
            io_error_code(&error),
            format!("the referenced file could not be inspected: {error}"),
        )
    })?;
    if !metadata.is_file() {
        return Err(PersistentFileOperationError::new(
            "stale_reference",
            "the reference no longer identifies a regular file",
        ));
    }
    let file = File::open(&path).map_err(|error| {
        PersistentFileOperationError::new(
            io_error_code(&error),
            format!("the referenced file could not be opened: {error}"),
        )
    })?;
    let metadata = file.metadata().map_err(|error| {
        PersistentFileOperationError::new(
            io_error_code(&error),
            format!("the opened file could not be inspected: {error}"),
        )
    })?;
    if !metadata.is_file() {
        return Err(PersistentFileOperationError::new(
            "stale_reference",
            "the opened file is no longer a regular file",
        ));
    }
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("selected-file")
        .to_string();
    let content_type = content_type_for_path(&path).map(str::to_string);
    let chunk_size = request
        .preferred_chunk_bytes
        .filter(|bytes| *bytes > 0)
        .map(|bytes| bytes as usize)
        .unwrap_or(DEFAULT_FILE_STREAM_CHUNK_SIZE)
        .min(MAX_FILE_STREAM_CHUNK_SIZE);
    let stream =
        ctx.register_data_stream(Box::pin(FileDataStream::with_file(path, chunk_size, file)));
    Ok(OpenPersistentFileResult {
        name,
        content_type,
        byte_len: Some(metadata.len()),
        stream,
    })
}

#[cfg(any(all(unix, not(target_os = "macos")), windows))]
fn forget_persistent_file(
    request: ForgetPersistentFileRequest,
) -> Result<(), PersistentFileOperationError> {
    let root = native_file_reference_root()?;
    forget_persistent_file_at(&request.reference, &root)
}

#[cfg(any(all(unix, not(target_os = "macos")), windows))]
fn forget_persistent_file_at(
    reference: &PersistentFileReference,
    root: &Path,
) -> Result<(), PersistentFileOperationError> {
    let record_path = native_reference_record_path_at(reference, root)?;
    match std::fs::remove_file(&record_path) {
        Ok(()) => Ok(()),
        // Forget is idempotent. Removing the host record never deletes the
        // selected file or changes the operating system's file permissions.
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(PersistentFileOperationError::new(
            io_error_code(&error),
            format!("the persistent file reference could not be forgotten: {error}"),
        )),
    }
}

#[cfg(not(any(all(unix, not(target_os = "macos")), windows)))]
fn forget_persistent_file(
    request: ForgetPersistentFileRequest,
) -> Result<(), PersistentFileOperationError> {
    let _ = path_from_persistent_reference(&request.reference)?;
    Ok(())
}

fn io_error_code(error: &std::io::Error) -> &'static str {
    match error.kind() {
        std::io::ErrorKind::NotFound => "stale_reference",
        std::io::ErrorKind::PermissionDenied => "permission_denied",
        _ => "open_failed",
    }
}

#[cfg(any(all(unix, not(target_os = "macos")), windows))]
const NATIVE_FILE_REFERENCE_VERSION: &[u8] = b"fission-native-file-reference-v1\0";

#[cfg(any(all(unix, not(target_os = "macos")), windows))]
const MAX_NATIVE_FILE_REFERENCE_BYTES: usize = 256 * 1024;

#[cfg(any(all(unix, not(target_os = "macos")), windows))]
static NEXT_NATIVE_FILE_REFERENCE_TEMP_ID: AtomicU64 = AtomicU64::new(1);

#[cfg(any(all(unix, not(target_os = "macos")), windows))]
fn persistent_reference_for_path(
    path: &Path,
) -> Result<PersistentFileReference, PersistentFileOperationError> {
    let root = native_file_reference_root()?;
    persistent_reference_for_path_at(path, &root)
}

#[cfg(any(all(unix, not(target_os = "macos")), windows))]
fn persistent_reference_for_path_at(
    path: &Path,
    root: &Path,
) -> Result<PersistentFileReference, PersistentFileOperationError> {
    if !path.is_absolute() {
        return Err(PersistentFileOperationError::new(
            "reference_unavailable",
            "the selected file did not have an absolute host location",
        ));
    }
    let path = path.canonicalize().map_err(reference_storage_error)?;
    let path_bytes = native_path_bytes(&path);
    if path_bytes.is_empty() || path_bytes.len() > MAX_NATIVE_FILE_REFERENCE_BYTES {
        return Err(PersistentFileOperationError::new(
            "reference_unavailable",
            "the selected file location is too large to retain",
        ));
    }
    let identifier = random_reference_uuid()?;
    create_private_directory(root).map_err(reference_storage_error)?;
    restrict_private_directory(root).map_err(reference_storage_error)?;

    let record_path = root.join(format!("{identifier}.ref"));
    let temporary_path = root.join(format!(
        ".{identifier}.tmp-{}-{}",
        std::process::id(),
        NEXT_NATIVE_FILE_REFERENCE_TEMP_ID.fetch_add(1, Ordering::Relaxed)
    ));
    let write_result = (|| {
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options
            .open(&temporary_path)
            .map_err(reference_storage_error)?;
        file.write_all(NATIVE_FILE_REFERENCE_VERSION)
            .and_then(|_| file.write_all(&(path_bytes.len() as u32).to_le_bytes()))
            .and_then(|_| file.write_all(&path_bytes))
            .and_then(|_| file.sync_all())
            .map_err(reference_storage_error)?;
        drop(file);
        std::fs::rename(&temporary_path, &record_path).map_err(reference_storage_error)
    })();
    if let Err(error) = write_result {
        let _ = std::fs::remove_file(&temporary_path);
        return Err(error);
    }

    Ok(PersistentFileReference::from_host_token(format!(
        "{}:{identifier}",
        native_reference_prefix()
    )))
}

#[cfg(any(all(unix, not(target_os = "macos")), windows))]
fn path_from_persistent_reference(
    reference: &PersistentFileReference,
) -> Result<PathBuf, PersistentFileOperationError> {
    let root = native_file_reference_root()?;
    path_from_persistent_reference_at(reference, &root)
}

#[cfg(any(all(unix, not(target_os = "macos")), windows))]
fn path_from_persistent_reference_at(
    reference: &PersistentFileReference,
    root: &Path,
) -> Result<PathBuf, PersistentFileOperationError> {
    let record_path = native_reference_record_path_at(reference, root)?;
    let metadata = std::fs::symlink_metadata(&record_path).map_err(|error| {
        PersistentFileOperationError::new(
            io_error_code(&error),
            format!("the persistent file reference could not be inspected: {error}"),
        )
    })?;
    if !metadata.is_file() {
        return Err(invalid_reference());
    }
    let mut file = File::open(&record_path).map_err(|error| {
        PersistentFileOperationError::new(
            io_error_code(&error),
            format!("the persistent file reference could not be reopened: {error}"),
        )
    })?;
    let mut bytes = Vec::new();
    Read::by_ref(&mut file)
        .take((MAX_NATIVE_FILE_REFERENCE_BYTES + NATIVE_FILE_REFERENCE_VERSION.len() + 5) as u64)
        .read_to_end(&mut bytes)
        .map_err(|error| {
            PersistentFileOperationError::new(
                io_error_code(&error),
                format!("the persistent file reference could not be read: {error}"),
            )
        })?;
    let Some(record) = bytes.strip_prefix(NATIVE_FILE_REFERENCE_VERSION) else {
        return Err(invalid_reference());
    };
    if record.len() < 4 {
        return Err(invalid_reference());
    }
    let path_len = u32::from_le_bytes([record[0], record[1], record[2], record[3]]) as usize;
    let path_bytes = &record[4..];
    if path_len == 0 || path_len > MAX_NATIVE_FILE_REFERENCE_BYTES || path_bytes.len() != path_len {
        return Err(invalid_reference());
    }
    let path = path_from_native_bytes(path_bytes)?;
    if !path.is_absolute() {
        return Err(invalid_reference());
    }
    Ok(path)
}

#[cfg(any(all(unix, not(target_os = "macos")), windows))]
fn native_reference_record_path_at(
    reference: &PersistentFileReference,
    root: &Path,
) -> Result<PathBuf, PersistentFileOperationError> {
    let Some(identifier) = reference
        .host_token()
        .strip_prefix(native_reference_prefix())
        .and_then(|suffix| suffix.strip_prefix(':'))
    else {
        return Err(invalid_reference());
    };
    if !valid_reference_uuid(identifier) {
        return Err(invalid_reference());
    }
    Ok(root.join(format!("{identifier}.ref")))
}

#[cfg(any(all(unix, not(target_os = "macos")), windows))]
fn native_reference_prefix() -> &'static str {
    #[cfg(windows)]
    {
        "native-windows-file:v1"
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        "native-unix-file:v1"
    }
}

#[cfg(any(all(unix, not(target_os = "macos")), windows))]
fn random_reference_uuid() -> Result<String, PersistentFileOperationError> {
    let mut bytes = [0; 16];
    getrandom::fill(&mut bytes).map_err(|error| {
        PersistentFileOperationError::new(
            "reference_unavailable",
            format!("the host could not generate a secure file reference: {error}"),
        )
    })?;
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;

    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut identifier = String::with_capacity(36);
    for (index, byte) in bytes.into_iter().enumerate() {
        if [4, 6, 8, 10].contains(&index) {
            identifier.push('-');
        }
        identifier.push(HEX[(byte >> 4) as usize] as char);
        identifier.push(HEX[(byte & 0x0f) as usize] as char);
    }
    Ok(identifier)
}

#[cfg(any(all(unix, not(target_os = "macos")), windows))]
fn valid_reference_uuid(value: &str) -> bool {
    let bytes = value.as_bytes();
    bytes.len() == 36
        && bytes.iter().enumerate().all(|(index, byte)| {
            if [8, 13, 18, 23].contains(&index) {
                *byte == b'-'
            } else {
                byte.is_ascii_digit() || (b'a'..=b'f').contains(byte)
            }
        })
        && bytes[14] == b'4'
        && (b'8'..=b'b').contains(&bytes[19])
}

#[cfg(any(all(unix, not(target_os = "macos")), windows))]
fn native_file_reference_root() -> Result<PathBuf, PersistentFileOperationError> {
    let data_root = native_application_data_directory().ok_or_else(|| {
        PersistentFileOperationError::new(
            "reference_unavailable",
            "the operating system did not expose a per-user application-data directory",
        )
    })?;
    let executable = std::env::current_exe()
        .and_then(|path| path.canonicalize())
        .map_err(reference_storage_error)?;
    Ok(native_file_reference_root_for_executable(
        data_root,
        &executable,
    ))
}

#[cfg(any(all(unix, not(target_os = "macos")), windows))]
fn native_file_reference_root_for_executable(data_root: PathBuf, executable: &Path) -> PathBuf {
    let mut root = data_root.join("fission").join("open-file-references");
    // Installation identity is stable across in-place updates. Do not use a
    // mutable window title or a user-wide directory shared by other binaries.
    let identity =
        base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(native_path_bytes(executable));
    for chunk in identity.as_bytes().chunks(120) {
        root.push(std::str::from_utf8(chunk).expect("base64 is ASCII"));
    }
    root.join("~v1")
}

#[cfg(windows)]
fn native_application_data_directory() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .or_else(|| std::env::var_os("APPDATA"))
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
}

#[cfg(all(unix, not(target_os = "macos")))]
fn native_application_data_directory() -> Option<PathBuf> {
    std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| {
            std::env::var_os("HOME")
                .map(PathBuf::from)
                .filter(|home| home.is_absolute())
                .map(|home| home.join(".local/share"))
        })
}

#[cfg(all(unix, not(target_os = "macos")))]
fn native_path_bytes(path: &Path) -> Vec<u8> {
    use std::os::unix::ffi::OsStrExt;
    path.as_os_str().as_bytes().to_vec()
}

#[cfg(windows)]
fn native_path_bytes(path: &Path) -> Vec<u8> {
    use std::os::windows::ffi::OsStrExt;
    path.as_os_str()
        .encode_wide()
        .flat_map(u16::to_le_bytes)
        .collect()
}

#[cfg(all(unix, not(target_os = "macos")))]
fn path_from_native_bytes(bytes: &[u8]) -> Result<PathBuf, PersistentFileOperationError> {
    use std::os::unix::ffi::OsStringExt;
    Ok(PathBuf::from(std::ffi::OsString::from_vec(bytes.to_vec())))
}

#[cfg(windows)]
fn path_from_native_bytes(bytes: &[u8]) -> Result<PathBuf, PersistentFileOperationError> {
    use std::os::windows::ffi::OsStringExt;
    if bytes.len() % 2 != 0 {
        return Err(invalid_reference());
    }
    let units = bytes
        .chunks_exact(2)
        .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
        .collect::<Vec<_>>();
    Ok(PathBuf::from(std::ffi::OsString::from_wide(&units)))
}

#[cfg(any(all(unix, not(target_os = "macos")), windows))]
fn create_private_directory(path: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        let mut builder = std::fs::DirBuilder::new();
        builder.recursive(true).mode(0o700).create(path)?;
    }
    #[cfg(windows)]
    std::fs::create_dir_all(path)?;
    Ok(())
}

#[cfg(any(all(unix, not(target_os = "macos")), windows))]
fn restrict_private_directory(path: &Path) -> std::io::Result<()> {
    if !std::fs::symlink_metadata(path)?.is_dir() {
        return Err(std::io::Error::other(
            "the file reference store is not a real directory",
        ));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))?;
    }
    #[cfg(windows)]
    let _ = path;
    Ok(())
}

#[cfg(any(all(unix, not(target_os = "macos")), windows))]
fn reference_storage_error(error: std::io::Error) -> PersistentFileOperationError {
    let code = if error.kind() == std::io::ErrorKind::PermissionDenied {
        "permission_denied"
    } else {
        "reference_unavailable"
    };
    PersistentFileOperationError::new(
        code,
        format!("the host could not retain the selected file reference: {error}"),
    )
}

#[cfg(any(all(unix, not(target_os = "macos")), windows))]
fn invalid_reference() -> PersistentFileOperationError {
    PersistentFileOperationError::new(
        "invalid_reference",
        "the persistent file reference is malformed or belongs to another host",
    )
}

#[cfg(target_os = "macos")]
fn persistent_reference_for_path(
    _path: &Path,
) -> Result<PersistentFileReference, PersistentFileOperationError> {
    Err(PersistentFileOperationError::new(
        "unsupported",
        "macOS references must retain the picker security scope",
    ))
}

#[cfg(target_os = "macos")]
fn path_from_persistent_reference(
    _reference: &PersistentFileReference,
) -> Result<PathBuf, PersistentFileOperationError> {
    Err(PersistentFileOperationError::new(
        "unsupported",
        "macOS references must be reopened through their security-scoped bookmark",
    ))
}

#[cfg(not(any(unix, windows)))]
fn persistent_reference_for_path(
    _path: &Path,
) -> Result<PersistentFileReference, PersistentFileOperationError> {
    Err(PersistentFileOperationError::new(
        "unsupported",
        "this native host cannot retain a portable file reference",
    ))
}

#[cfg(not(any(unix, windows)))]
fn path_from_persistent_reference(
    _reference: &PersistentFileReference,
) -> Result<PathBuf, PersistentFileOperationError> {
    Err(PersistentFileOperationError::new(
        "unsupported",
        "this native host cannot reopen persistent file references",
    ))
}

pub(crate) fn normalized_extensions(extensions: &[String], mime_types: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for extension in extensions {
        let extension = extension.trim().trim_start_matches('.');
        if !extension.is_empty() {
            out.push(extension.to_string());
        }
    }
    for mime_type in mime_types {
        out.extend(extensions_for_mime_type(mime_type).map(str::to_string));
    }
    out.sort();
    out.dedup();
    out
}

fn extensions_for_mime_type(mime_type: &str) -> impl Iterator<Item = &'static str> {
    match mime_type {
        "image/*" => ["png", "jpg", "jpeg", "gif", "webp", "bmp", "svg"].as_slice(),
        "audio/*" => ["mp3", "wav", "ogg", "flac", "m4a"].as_slice(),
        "video/*" => ["mp4", "mov", "webm", "mkv"].as_slice(),
        "text/*" => ["txt", "md", "csv", "json", "yaml", "yml", "toml"].as_slice(),
        "application/pdf" => ["pdf"].as_slice(),
        "application/json" => ["json"].as_slice(),
        "text/plain" => ["txt"].as_slice(),
        "text/csv" => ["csv"].as_slice(),
        "text/markdown" => ["md"].as_slice(),
        _ => [].as_slice(),
    }
    .iter()
    .copied()
}

pub(crate) fn content_type_for_path(path: &Path) -> Option<&'static str> {
    match path
        .extension()
        .and_then(|extension| extension.to_str())
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("png") => Some("image/png"),
        Some("jpg") | Some("jpeg") => Some("image/jpeg"),
        Some("gif") => Some("image/gif"),
        Some("webp") => Some("image/webp"),
        Some("bmp") => Some("image/bmp"),
        Some("svg") => Some("image/svg+xml"),
        Some("pdf") => Some("application/pdf"),
        Some("json") => Some("application/json"),
        Some("txt") => Some("text/plain"),
        Some("csv") => Some("text/csv"),
        Some("md") => Some("text/markdown"),
        Some("yaml") | Some("yml") => Some("application/yaml"),
        Some("toml") => Some("application/toml"),
        Some("mp3") => Some("audio/mpeg"),
        Some("wav") => Some("audio/wav"),
        Some("ogg") => Some("audio/ogg"),
        Some("flac") => Some("audio/flac"),
        Some("m4a") => Some("audio/mp4"),
        Some("mp4") => Some("video/mp4"),
        Some("mov") => Some("video/quicktime"),
        Some("webm") => Some("video/webm"),
        _ => None,
    }
}

struct FileDataStream {
    path: PathBuf,
    chunk_size: usize,
    file: Option<File>,
    done: bool,
}

impl FileDataStream {
    fn new(path: PathBuf, chunk_size: usize) -> Self {
        Self {
            path,
            chunk_size,
            file: None,
            done: false,
        }
    }

    fn with_file(path: PathBuf, chunk_size: usize, file: File) -> Self {
        Self {
            path,
            chunk_size,
            file: Some(file),
            done: false,
        }
    }
}

impl Stream for FileDataStream {
    type Item = Result<Bytes, FissionDataStreamError>;

    fn poll_next(mut self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        if self.done {
            return Poll::Ready(None);
        }

        if self.file.is_none() {
            match File::open(&self.path) {
                Ok(file) => self.file = Some(file),
                Err(error) => {
                    self.done = true;
                    return Poll::Ready(Some(Err(FissionDataStreamError::new(
                        FissionDataStreamErrorKind::Io,
                        format!(
                            "failed to open selected file `{}`: {error}",
                            self.path.display()
                        ),
                    ))));
                }
            }
        }

        let mut buffer = vec![0; self.chunk_size];
        let file = self.file.as_mut().expect("file was opened above");
        match file.read(&mut buffer) {
            Ok(0) => {
                self.done = true;
                Poll::Ready(None)
            }
            Ok(read) => {
                buffer.truncate(read);
                Poll::Ready(Some(Ok(Bytes::from(buffer))))
            }
            Err(error) => {
                self.done = true;
                Poll::Ready(Some(Err(FissionDataStreamError::new(
                    FissionDataStreamErrorKind::Io,
                    format!(
                        "failed to read selected file `{}`: {error}",
                        self.path.display()
                    ),
                ))))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::task::{Wake, Waker};

    struct NoopWaker;

    impl Wake for NoopWaker {
        fn wake(self: Arc<Self>) {}
    }

    #[test]
    fn save_picker_returns_selected_path_and_passes_request_to_provider() {
        let request = PickSaveFileRequest {
            suggested_name: "report.pdf".into(),
            extensions: vec!["pdf".into()],
            ..Default::default()
        };
        let result = pick_save_file_with(request, |request| {
            assert_eq!(request.suggested_name, "report.pdf");
            assert_eq!(request.extensions, ["pdf"]);
            Ok(Some(PathBuf::from("/tmp/report.pdf")))
        })
        .unwrap();

        assert_eq!(
            result.destination,
            Some(SaveFileDestination::Location(FileSystemLocation::path(
                "/tmp/report.pdf",
            )))
        );
    }

    #[test]
    fn save_picker_represents_cancellation_as_no_destination() {
        let result = pick_save_file_with(PickSaveFileRequest::default(), |_| Ok(None)).unwrap();
        assert_eq!(result.destination, None);
    }

    #[test]
    fn save_picker_preserves_typed_unsupported_provider_errors() {
        let error = pick_save_file_with(PickSaveFileRequest::default(), |_| {
            Err(FileSystemError::unsupported("pick_save_file"))
        })
        .unwrap_err();

        assert_eq!(error.code, "unsupported");
        assert!(error.message.contains("pick_save_file"));
    }

    #[test]
    fn save_picker_filters_normalize_extensions_and_mime_types() {
        assert_eq!(
            normalized_extensions(
                &[".pdf".into(), " md ".into(), "".into()],
                &["text/csv".into(), "application/pdf".into()],
            ),
            vec!["csv", "md", "pdf"]
        );
    }

    #[test]
    fn file_data_stream_reads_selected_file_in_chunks() {
        let path = std::env::temp_dir().join(format!("fission-file-stream-{}", std::process::id()));
        std::fs::write(&path, b"hello streamed file").unwrap();

        let mut stream = Box::pin(FileDataStream::new(path.clone(), 4));
        let waker = Waker::from(Arc::new(NoopWaker));
        let mut context = Context::from_waker(&waker);
        let mut chunks = Vec::new();
        loop {
            match stream.as_mut().poll_next(&mut context) {
                Poll::Ready(Some(Ok(chunk))) => chunks.push(chunk),
                Poll::Ready(Some(Err(error))) => panic!("file stream failed: {error:?}"),
                Poll::Ready(None) => break,
                Poll::Pending => panic!("native file reads complete synchronously"),
            }
        }

        let _ = std::fs::remove_file(path);
        assert_eq!(
            chunks.iter().map(Bytes::len).collect::<Vec<_>>(),
            [4, 4, 4, 4, 3]
        );
        assert_eq!(
            chunks
                .iter()
                .flat_map(|chunk| chunk.iter().copied())
                .collect::<Vec<_>>(),
            b"hello streamed file",
            "chunking must preserve file contents"
        );
    }

    #[cfg(any(all(unix, not(target_os = "macos")), windows))]
    #[test]
    fn persistent_file_reference_reopens_and_forgets_only_its_record() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../target/native-file-reference-tests")
            .join(random_reference_uuid().unwrap());
        std::fs::create_dir_all(&root).unwrap();
        let selected = root.join("selected.bin");
        std::fs::write(&selected, b"persisted selection").unwrap();

        let reference = persistent_reference_for_path_at(&selected, &root).unwrap();
        let record = native_reference_record_path_at(&reference, &root).unwrap();
        assert!(record.is_file());

        let reopened = path_from_persistent_reference_at(&reference, &root).unwrap();
        assert_eq!(reopened, selected.canonicalize().unwrap());
        assert_eq!(std::fs::read(&reopened).unwrap(), b"persisted selection");

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(&root).unwrap().permissions().mode() & 0o777,
                0o700
            );
            assert_eq!(
                std::fs::metadata(&record).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }

        forget_persistent_file_at(&reference, &root).unwrap();
        assert!(!record.exists());
        assert_eq!(
            path_from_persistent_reference_at(&reference, &root)
                .unwrap_err()
                .code,
            "stale_reference"
        );
        // Forget is idempotent and never removes the selected document.
        forget_persistent_file_at(&reference, &root).unwrap();
        assert_eq!(std::fs::read(&selected).unwrap(), b"persisted selection");

        std::fs::remove_dir_all(root).unwrap();
    }

    #[cfg(any(all(unix, not(target_os = "macos")), windows))]
    #[test]
    fn persistent_file_reference_rejects_malformed_and_foreign_tokens() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../target/native-file-reference-tests")
            .join(random_reference_uuid().unwrap());
        std::fs::create_dir_all(&root).unwrap();

        let traversal = format!("{}:../../outside", native_reference_prefix());
        let foreign_host = if cfg!(windows) {
            "native-unix-file:v1:00000000-0000-4000-8000-000000000000"
        } else {
            "native-windows-file:v1:00000000-0000-4000-8000-000000000000"
        };
        for token in [
            traversal,
            foreign_host.into(),
            "unknown-host:v1:00000000-0000-4000-8000-000000000000".into(),
        ] {
            let reference = PersistentFileReference::from_host_token(token);
            assert_eq!(
                path_from_persistent_reference_at(&reference, &root)
                    .unwrap_err()
                    .code,
                "invalid_reference"
            );
        }

        std::fs::remove_dir_all(root).unwrap();
    }

    #[cfg(any(all(unix, not(target_os = "macos")), windows))]
    #[test]
    fn persistent_file_references_are_isolated_by_executable_installation() {
        let root = PathBuf::from("app data");
        assert_ne!(
            native_file_reference_root_for_executable(root.clone(), Path::new("app-one/talker")),
            native_file_reference_root_for_executable(root, Path::new("app-two/talker")),
        );
    }
}
