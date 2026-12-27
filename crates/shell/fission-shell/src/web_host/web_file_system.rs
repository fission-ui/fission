use crate::async_host::AsyncRegistry;
use fission_core::{
    Bytes, CreateDirectoryRequest, DirectoryHandle, DirectoryHandleId, DirectoryPermissionRequest,
    DirectoryPermissionResult, FileSystemAccessMode, FileSystemEntry, FileSystemEntryKind,
    FileSystemError, FileSystemLocation, FileSystemPath, FileSystemPermission, FileWriteSource,
    FissionDataStreamError, FissionDataStreamErrorKind, ForgetDirectoryRequest,
    ListDirectoryRequest, ListDirectoryResult, PickDirectoryRequest, PickDirectoryResult,
    ReadFileRequest, ReadFileResult, ReleaseDirectoryRequest, RemoveEntryRequest,
    RestoreDirectoryRequest, RestoreDirectoryResult, StatEntryRequest, StatEntryResult,
    WriteFileRequest, WriteFileResult, CREATE_DIRECTORY, DIRECTORY_PERMISSION, FORGET_DIRECTORY,
    LIST_DIRECTORY, PICK_DIRECTORY, READ_FILE, RELEASE_DIRECTORY, REMOVE_ENTRY, RESTORE_DIRECTORY,
    STAT_ENTRY, WRITE_FILE,
};
use js_sys::{Array, Promise, Reflect, Uint8Array};
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::{spawn_local, JsFuture};

use super::web_data_stream::{browser_data_stream, BrowserDataStreamSink};

#[wasm_bindgen(module = "/src/web_host/web_file_system.js")]
extern "C" {
    #[wasm_bindgen(catch)]
    fn fissionPickDirectory(
        mode: &str,
        persistence_key: &str,
        signal: &web_sys::AbortSignal,
    ) -> Result<Promise, JsValue>;
    #[wasm_bindgen(catch)]
    fn fissionRestoreDirectory(
        mode: &str,
        persistence_key: &str,
        signal: &web_sys::AbortSignal,
    ) -> Result<Promise, JsValue>;
    #[wasm_bindgen(catch)]
    fn fissionForgetDirectory(
        persistence_key: &str,
        signal: &web_sys::AbortSignal,
    ) -> Result<Promise, JsValue>;
    #[wasm_bindgen(catch)]
    fn fissionDirectoryPermission(
        id: u32,
        mode: &str,
        request: bool,
        signal: &web_sys::AbortSignal,
    ) -> Result<Promise, JsValue>;
    #[wasm_bindgen(catch)]
    fn fissionListDirectory(
        id: u32,
        path: &str,
        signal: &web_sys::AbortSignal,
    ) -> Result<Promise, JsValue>;
    #[wasm_bindgen(catch)]
    fn fissionStatEntry(
        id: u32,
        path: &str,
        signal: &web_sys::AbortSignal,
    ) -> Result<Promise, JsValue>;
    #[wasm_bindgen(catch)]
    fn fissionReadFile(
        id: u32,
        path: &str,
        signal: &web_sys::AbortSignal,
    ) -> Result<Promise, JsValue>;
    #[wasm_bindgen(catch)]
    fn fissionReadFileChunk(reader: &JsValue) -> Result<Promise, JsValue>;
    #[wasm_bindgen(catch)]
    fn fissionCancelFileReader(reader: &JsValue) -> Result<Promise, JsValue>;
    #[wasm_bindgen(catch)]
    fn fissionOpenFileWriter(
        id: u32,
        path: &str,
        create_parents: bool,
        overwrite: bool,
        signal: &web_sys::AbortSignal,
    ) -> Result<Promise, JsValue>;
    #[wasm_bindgen(catch)]
    fn fissionWriteFileChunk(writable: &JsValue, bytes: &Uint8Array) -> Result<Promise, JsValue>;
    #[wasm_bindgen(catch)]
    fn fissionCloseFileWriter(writable: &JsValue) -> Result<Promise, JsValue>;
    #[wasm_bindgen(catch)]
    fn fissionAbortFileWriter(writable: &JsValue) -> Result<Promise, JsValue>;
    #[wasm_bindgen(catch)]
    fn fissionCreateDirectory(
        id: u32,
        path: &str,
        recursive: bool,
        signal: &web_sys::AbortSignal,
    ) -> Result<Promise, JsValue>;
    #[wasm_bindgen(catch)]
    fn fissionRemoveEntry(
        id: u32,
        path: &str,
        recursive: bool,
        signal: &web_sys::AbortSignal,
    ) -> Result<Promise, JsValue>;
    #[wasm_bindgen(catch)]
    fn fissionReleaseDirectory(id: u32, signal: &web_sys::AbortSignal) -> Result<Promise, JsValue>;
}

pub(crate) fn register_web_file_system_capabilities(async_registry: &mut AsyncRegistry) {
    let scope = super::BrowserAbortScope::new(async_registry);
    async_registry.register_operation_capability(
        PICK_DIRECTORY,
        move |request: PickDirectoryRequest, _| async move {
            if let Some(key) = request.persistence_key.as_deref() {
                require_key(key)?;
            }
            let value = await_promise(fissionPickDirectory(
                mode(request.access),
                request.persistence_key.as_deref().unwrap_or(""),
                &scope.signal(),
            ))
            .await
            .map_err(file_system_error)?;
            Ok(PickDirectoryResult {
                directory: directory_handle(&value, request.access)?,
            })
        },
    );
    async_registry.register_operation_capability(
        RESTORE_DIRECTORY,
        move |request: RestoreDirectoryRequest, _| async move {
            require_key(&request.persistence_key)?;
            let value = await_promise(fissionRestoreDirectory(
                mode(request.access),
                &request.persistence_key,
                &scope.signal(),
            ))
            .await
            .map_err(file_system_error)?;
            Ok(RestoreDirectoryResult {
                directory: directory_handle(&value, request.access)?,
            })
        },
    );
    async_registry.register_operation_capability(
        FORGET_DIRECTORY,
        move |request: ForgetDirectoryRequest, _| async move {
            require_key(&request.persistence_key)?;
            await_promise(fissionForgetDirectory(
                &request.persistence_key,
                &scope.signal(),
            ))
            .await
            .map_err(file_system_error)?;
            Ok(())
        },
    );
    async_registry.register_operation_capability(
        DIRECTORY_PERMISSION,
        move |request: DirectoryPermissionRequest, _| async move {
            let value = await_promise(fissionDirectoryPermission(
                directory_id(request.directory)?,
                mode(request.access),
                request.request,
                &scope.signal(),
            ))
            .await
            .map_err(file_system_error)?;
            Ok(DirectoryPermissionResult {
                permission: permission_value(value.as_string().as_deref()),
            })
        },
    );
    async_registry.register_operation_capability(
        LIST_DIRECTORY,
        move |request: ListDirectoryRequest, _| async move {
            let (directory, path) = directory_location(&request.location)?;
            let value = await_promise(fissionListDirectory(
                directory,
                path.as_str(),
                &scope.signal(),
            ))
            .await
            .map_err(file_system_error)?;
            let values = value.dyn_into::<Array>().map_err(|_| {
                FileSystemError::new(
                    "invalid_result",
                    "browser directory listing was not an array",
                )
            })?;
            Ok(ListDirectoryResult {
                entries: values
                    .iter()
                    .map(|value| entry(&value, directory))
                    .collect::<Result<Vec<_>, _>>()?,
            })
        },
    );
    async_registry.register_operation_capability(
        STAT_ENTRY,
        move |request: StatEntryRequest, _| async move {
            let (directory, path) = directory_location(&request.location)?;
            let value = await_promise(fissionStatEntry(directory, path.as_str(), &scope.signal()))
                .await
                .map_err(file_system_error)?;
            Ok(StatEntryResult {
                entry: entry(&value, directory)?,
            })
        },
    );
    async_registry.register_operation_capability(
        READ_FILE,
        move |request: ReadFileRequest, ctx| async move {
            let (directory, path) = directory_location(&request.location)?;
            let value = await_promise(fissionReadFile(directory, path.as_str(), &scope.signal()))
                .await
                .map_err(file_system_error)?;
            let reader = prop(&value, "reader").ok_or_else(|| {
                FileSystemError::new("invalid_result", "browser file read returned no stream")
            })?;
            let byte_len = u64_prop(&value, "byteLen");
            let (stream, sink) = browser_data_stream();
            spawn_local(pump_file_reader(reader, sink));
            Ok(ReadFileResult {
                stream: ctx.register_data_stream(Box::pin(stream)),
                byte_len,
                modified_millis: u64_prop(&value, "modifiedMillis"),
            })
        },
    );
    async_registry.register_operation_capability(
        WRITE_FILE,
        move |request: WriteFileRequest, ctx| async move {
            let (directory, path) = directory_location(&request.location)?;
            let mut source_stream = match &request.source {
                FileWriteSource::Bytes(_) => None,
                FileWriteSource::Stream(id) => {
                    Some(ctx.open_data_stream(*id).map_err(|error| {
                        FileSystemError::new("stream_open_failed", error.to_string())
                    })?)
                }
            };
            let writable = await_promise(fissionOpenFileWriter(
                directory,
                path.as_str(),
                request.create_parents,
                request.overwrite,
                &scope.signal(),
            ))
            .await
            .map_err(file_system_error)?;
            let result = async {
                let mut byte_len = 0_u64;
                match request.source {
                    FileWriteSource::Bytes(bytes) => {
                        write_browser_chunk(&writable, &bytes).await?;
                        byte_len = bytes.len() as u64;
                    }
                    FileWriteSource::Stream(_) => {
                        let stream = source_stream.as_mut().expect("stream was opened above");
                        while let Some(chunk) =
                            std::future::poll_fn(|cx| stream.as_mut().poll_next(cx)).await
                        {
                            let chunk = chunk.map_err(|error| {
                                FileSystemError::new("stream_read_failed", error.to_string())
                            })?;
                            write_browser_chunk(&writable, &chunk).await?;
                            byte_len = byte_len.saturating_add(chunk.len() as u64);
                        }
                    }
                }
                await_promise(fissionCloseFileWriter(&writable))
                    .await
                    .map_err(file_system_error)?;
                Ok::<u64, FileSystemError>(byte_len)
            }
            .await;
            match result {
                Ok(byte_len) => Ok(WriteFileResult { byte_len }),
                Err(error) => {
                    let _ = await_promise(fissionAbortFileWriter(&writable)).await;
                    Err(error)
                }
            }
        },
    );
    async_registry.register_operation_capability(
        CREATE_DIRECTORY,
        move |request: CreateDirectoryRequest, _| async move {
            let (directory, path) = directory_location(&request.location)?;
            await_promise(fissionCreateDirectory(
                directory,
                path.as_str(),
                request.recursive,
                &scope.signal(),
            ))
            .await
            .map_err(file_system_error)?;
            Ok(())
        },
    );
    async_registry.register_operation_capability(
        REMOVE_ENTRY,
        move |request: RemoveEntryRequest, _| async move {
            let (directory, path) = directory_location(&request.location)?;
            await_promise(fissionRemoveEntry(
                directory,
                path.as_str(),
                request.recursive,
                &scope.signal(),
            ))
            .await
            .map_err(file_system_error)?;
            Ok(())
        },
    );
    async_registry.register_operation_capability(
        RELEASE_DIRECTORY,
        move |request: ReleaseDirectoryRequest, _| async move {
            await_promise(fissionReleaseDirectory(
                directory_id(request.directory)?,
                &scope.signal(),
            ))
            .await
            .map_err(file_system_error)?;
            Ok(())
        },
    );
}

async fn write_browser_chunk(writable: &JsValue, bytes: &[u8]) -> Result<(), FileSystemError> {
    await_promise(fissionWriteFileChunk(writable, &Uint8Array::from(bytes)))
        .await
        .map_err(file_system_error)?;
    Ok(())
}

async fn pump_file_reader(reader: JsValue, sink: BrowserDataStreamSink) {
    loop {
        let result = match await_promise(fissionReadFileChunk(&reader)).await {
            Ok(result) => result,
            Err(error) => {
                let error = file_system_error(error);
                let _ = sink
                    .push(Err(FissionDataStreamError::new(
                        FissionDataStreamErrorKind::Io,
                        error.message,
                    )))
                    .await;
                break;
            }
        };
        if prop(&result, "done")
            .and_then(|value| value.as_bool())
            .unwrap_or(false)
        {
            break;
        }
        let Some(bytes) =
            prop(&result, "value").and_then(|value| value.dyn_into::<Uint8Array>().ok())
        else {
            let _ = sink
                .push(Err(FissionDataStreamError::new(
                    FissionDataStreamErrorKind::Other,
                    "browser file stream returned an invalid chunk",
                )))
                .await;
            break;
        };
        if !sink.push(Ok(Bytes::from(bytes.to_vec()))).await {
            let _ = await_promise(fissionCancelFileReader(&reader)).await;
            return;
        }
    }
    sink.finish();
}

fn mode(access: FileSystemAccessMode) -> &'static str {
    match access {
        FileSystemAccessMode::Read => "read",
        FileSystemAccessMode::ReadWrite => "readwrite",
    }
}

fn directory_id(id: DirectoryHandleId) -> Result<u32, FileSystemError> {
    u32::try_from(id.0).map_err(|_| {
        FileSystemError::new(
            "invalid_handle",
            "the directory handle is invalid for this host",
        )
    })
}

fn directory_location(
    location: &FileSystemLocation,
) -> Result<(u32, &FileSystemPath), FileSystemError> {
    match location {
        FileSystemLocation::Directory { directory, path } => Ok((directory_id(*directory)?, path)),
        FileSystemLocation::Path(_) => Err(FileSystemError::new(
            "unsupported_path_namespace",
            "this browser exposes files through directory handles, not host paths",
        )),
    }
}

fn require_key(key: &str) -> Result<(), FileSystemError> {
    if key.trim().is_empty() {
        Err(FileSystemError::new(
            "invalid_persistence_key",
            "directory persistence keys cannot be empty",
        ))
    } else {
        Ok(())
    }
}

fn directory_handle(
    value: &JsValue,
    access: FileSystemAccessMode,
) -> Result<Option<DirectoryHandle>, FileSystemError> {
    if value.is_null() || value.is_undefined() {
        return Ok(None);
    }
    let id = f64_prop(value, "id")
        .filter(|id| id.is_finite() && *id > 0.0 && *id <= u32::MAX as f64)
        .ok_or_else(|| {
            FileSystemError::new(
                "invalid_result",
                "browser returned an invalid directory handle",
            )
        })?;
    Ok(Some(DirectoryHandle {
        id: DirectoryHandleId(id as u64),
        name: string_prop(value, "name").unwrap_or_else(|| "selected-folder".into()),
        access,
        permission: permission_value(string_prop(value, "permission").as_deref()),
    }))
}

fn permission_value(permission: Option<&str>) -> FileSystemPermission {
    match permission {
        Some("granted") => FileSystemPermission::Granted,
        Some("prompt") => FileSystemPermission::Prompt,
        Some("denied") => FileSystemPermission::Denied,
        _ => FileSystemPermission::Unknown,
    }
}

fn entry(value: &JsValue, directory: u32) -> Result<FileSystemEntry, FileSystemError> {
    let path = string_prop(value, "path")
        .ok_or_else(|| FileSystemError::new("invalid_result", "browser entry omitted its path"))?;
    let kind = match string_prop(value, "kind").as_deref() {
        Some("file") => FileSystemEntryKind::File,
        Some("directory") => FileSystemEntryKind::Directory,
        _ => FileSystemEntryKind::Other,
    };
    Ok(FileSystemEntry {
        name: string_prop(value, "name").unwrap_or_default(),
        location: FileSystemLocation::directory(DirectoryHandleId(u64::from(directory)), path),
        kind,
        byte_len: u64_prop(value, "byteLen"),
        modified_millis: u64_prop(value, "modifiedMillis"),
    })
}

async fn await_promise(result: Result<Promise, JsValue>) -> Result<JsValue, JsValue> {
    JsFuture::from(result?).await
}

fn prop(value: &JsValue, name: &str) -> Option<JsValue> {
    Reflect::get(value, &JsValue::from_str(name))
        .ok()
        .filter(|value| !value.is_null() && !value.is_undefined())
}

fn string_prop(value: &JsValue, name: &str) -> Option<String> {
    prop(value, name).and_then(|value| value.as_string())
}

fn f64_prop(value: &JsValue, name: &str) -> Option<f64> {
    prop(value, name).and_then(|value| value.as_f64())
}

fn u64_prop(value: &JsValue, name: &str) -> Option<u64> {
    f64_prop(value, name)
        .filter(|value| value.is_finite() && *value >= 0.0)
        .map(|value| value.min(u64::MAX as f64) as u64)
}

fn file_system_error(value: JsValue) -> FileSystemError {
    let raw_code = string_prop(&value, "name")
        .unwrap_or_else(|| "host_error".into())
        .to_ascii_lowercase();
    let message = string_prop(&value, "message")
        .or_else(|| value.as_string())
        .unwrap_or_else(|| format!("{value:?}"));
    let code = match raw_code.as_str() {
        "notallowederror" | "nomodificationallowederror" => "permission_denied",
        "notfounderror" => "not_found",
        "typemismatcherror" => "wrong_entry_type",
        "invalidstateerror" => "invalid_handle",
        "securityerror" => "unavailable_in_context",
        "aborterror" => "cancelled",
        "quotaexceedederror" => "quota_exceeded",
        other => other,
    };
    FileSystemError::new(code, message)
}
