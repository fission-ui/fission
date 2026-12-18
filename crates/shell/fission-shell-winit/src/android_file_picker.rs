use crate::android_capabilities::{app_class, AndroidHostContext};
use fission_core::{
    Bytes, CapabilityCtx, FileSystemError, FissionDataStreamError, FissionDataStreamErrorKind,
    ForgetPersistentFileRequest, OpenPersistentFileRequest, OpenPersistentFileResult,
    PersistentFileOperationError, PersistentFileReference, PersistentFileReferenceError,
    PersistentFileReferenceState, PickOpenFilesError, PickOpenFilesRequest, PickOpenFilesResult,
    PickSaveFileRequest, PickSaveFileResult, PickedFile, ReleaseWritableFileRequest,
    SaveFileDestination, WritableFileHandle, WritableFileHandleId, WritePickedFileRequest,
    WritePickedFileResult, FORGET_PERSISTENT_FILE, OPEN_PERSISTENT_FILE, PICK_OPEN_FILES,
    PICK_SAVE_FILE, RELEASE_WRITABLE_FILE, WRITE_PICKED_FILE,
};
use fission_shell::async_host::AsyncRegistry;
use futures_core::Stream;
use jni::objects::{JClass, JObject, JObjectArray, JString, JValue};
use jni::sys::{jint, jlong};
use jni::JNIEnv;
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::future::Future;
use std::io::Read;
use std::os::fd::FromRawFd;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::task::{Context, Poll, Waker};

#[path = "native_document_write.rs"]
mod document_write;

const JAVA_HELPER: &str = "rs.fission.runtime.FissionAndroidCapabilities";
const FILE_STREAM_CHUNK_SIZE: usize = 64 * 1024;

#[derive(Clone, Debug)]
struct PickedDocument {
    uri: String,
    name: String,
    content_type: Option<String>,
    byte_len: Option<u64>,
    persistent_reference_error: Option<String>,
    persistent_reference_is_new: bool,
}

struct PickState {
    result: Mutex<Option<Result<Vec<PickedDocument>, FileSystemError>>>,
    waker: Mutex<Option<Waker>>,
}

struct PickFuture(Arc<PickState>);

impl Future for PickFuture {
    type Output = Result<Vec<PickedDocument>, FileSystemError>;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        if let Some(result) = self.0.result.lock().unwrap().take() {
            return Poll::Ready(result);
        }
        *self.0.waker.lock().unwrap() = Some(cx.waker().clone());
        self.0
            .result
            .lock()
            .unwrap()
            .take()
            .map_or(Poll::Pending, Poll::Ready)
    }
}

fn pending_picks() -> &'static Mutex<HashMap<u64, Arc<PickState>>> {
    static PICKS: OnceLock<Mutex<HashMap<u64, Arc<PickState>>>> = OnceLock::new();
    PICKS.get_or_init(Default::default)
}

fn saved_documents() -> &'static Mutex<HashMap<WritableFileHandleId, String>> {
    static FILES: OnceLock<Mutex<HashMap<WritableFileHandleId, String>>> = OnceLock::new();
    FILES.get_or_init(Default::default)
}

fn forgotten_persistent_documents() -> &'static Mutex<HashSet<String>> {
    static DOCUMENTS: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    DOCUMENTS.get_or_init(Default::default)
}

fn next_pick_id() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

fn next_file_id() -> WritableFileHandleId {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    WritableFileHandleId(NEXT.fetch_add(1, Ordering::Relaxed))
}

#[no_mangle]
pub extern "system" fn Java_rs_fission_runtime_FissionAndroidCapabilities_nativeFilePickerResult(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    request_id: jlong,
    uris: JObjectArray<'_>,
    names: JObjectArray<'_>,
    mime_types: JObjectArray<'_>,
    sizes: JObjectArray<'_>,
    persistent_reference_errors: JObjectArray<'_>,
    error_code: JString<'_>,
    error_message: JString<'_>,
) {
    let Some(state) = pending_picks().lock().unwrap().remove(&(request_id as u64)) else {
        return;
    };

    let result = if !error_code.is_null() {
        let code = jstring(&mut env, &error_code).unwrap_or_else(|_| "picker_failed".into());
        let message = jstring(&mut env, &error_message)
            .unwrap_or_else(|_| "Android file picker failed".into());
        Err(FileSystemError::new(code, message))
    } else {
        parse_documents(
            &mut env,
            &uris,
            &names,
            &mime_types,
            &sizes,
            &persistent_reference_errors,
        )
    };
    *state.result.lock().unwrap() = Some(result);
    if let Some(waker) = state.waker.lock().unwrap().take() {
        waker.wake();
    };
}

fn parse_documents(
    env: &mut JNIEnv<'_>,
    uris: &JObjectArray<'_>,
    names: &JObjectArray<'_>,
    mime_types: &JObjectArray<'_>,
    sizes: &JObjectArray<'_>,
    persistent_reference_errors: &JObjectArray<'_>,
) -> Result<Vec<PickedDocument>, FileSystemError> {
    let count = env
        .get_array_length(uris)
        .map_err(|error| picker_error(error.to_string()))?;
    for values in [names, mime_types, sizes, persistent_reference_errors] {
        if env
            .get_array_length(values)
            .map_err(|error| picker_error(error.to_string()))?
            != count
        {
            return Err(picker_error("Android returned mismatched file metadata"));
        }
    }

    let mut documents = Vec::with_capacity(count as usize);
    for index in 0..count {
        let uri = array_string(env, uris, index)?
            .filter(|value| !value.is_empty())
            .ok_or_else(|| picker_error("Android returned a selected file without a URI"))?;
        let name = array_string(env, names, index)?
            .filter(|value| !value.is_empty())
            .unwrap_or_else(|| "selected-file".into());
        let content_type = array_string(env, mime_types, index)?.filter(|value| !value.is_empty());
        let byte_len = array_string(env, sizes, index)?.and_then(|value| value.parse::<u64>().ok());
        let retention_status = array_string(env, persistent_reference_errors, index)?
            .filter(|value| !value.is_empty());
        let persistent_reference_is_new = retention_status.as_deref() == Some("retained_new");
        let persistent_reference_error = retention_status
            .filter(|value| value != "retained_new" && value != "retained_existing");
        documents.push(PickedDocument {
            uri,
            name,
            content_type,
            byte_len,
            persistent_reference_error,
            persistent_reference_is_new,
        });
    }
    Ok(documents)
}

fn array_string(
    env: &mut JNIEnv<'_>,
    values: &JObjectArray<'_>,
    index: jint,
) -> Result<Option<String>, FileSystemError> {
    let value = env
        .get_object_array_element(values, index)
        .map_err(|error| picker_error(error.to_string()))?;
    if value.is_null() {
        Ok(None)
    } else {
        jstring(env, &JString::from(value)).map(Some)
    }
}

fn jstring(env: &mut JNIEnv<'_>, value: &JString<'_>) -> Result<String, FileSystemError> {
    env.get_string(value)
        .map(|value| value.to_string_lossy().into_owned())
        .map_err(|error| picker_error(error.to_string()))
}

fn picker_error(message: impl Into<String>) -> FileSystemError {
    FileSystemError::new("picker_failed", message)
}

fn open_picker(
    context: &AndroidHostContext,
    save: bool,
    allow_multiple: bool,
    retain_reference: bool,
    suggested_name: &str,
    mime_types: &[String],
) -> Result<PickFuture, FileSystemError> {
    let request_id = next_pick_id();
    let state = Arc::new(PickState {
        result: Mutex::new(None),
        waker: Mutex::new(None),
    });
    pending_picks()
        .lock()
        .unwrap()
        .insert(request_id, state.clone());

    let result = context.with_env(|env, activity| {
        let helper = app_class(env, activity, JAVA_HELPER)?;
        let class = env.find_class("java/lang/String")?;
        let values = env.new_object_array(mime_types.len() as jint, class, JObject::null())?;
        for (index, mime_type) in mime_types.iter().enumerate() {
            let value = env.new_string(mime_type)?;
            env.set_object_array_element(&values, index as jint, value)?;
        }
        let types = JObject::from(values);
        let name = JObject::from(env.new_string(suggested_name)?);
        env.call_static_method(
            helper,
            "beginPickFile",
            "(Landroid/app/Activity;JZZZLjava/lang/String;[Ljava/lang/String;)V",
            &[
                JValue::Object(activity),
                JValue::Long(request_id as jlong),
                JValue::Bool(save as u8),
                JValue::Bool(allow_multiple as u8),
                JValue::Bool(retain_reference as u8),
                JValue::Object(&name),
                JValue::Object(&types),
            ],
        )?;
        Ok(())
    });

    if let Err(error) = result {
        pending_picks().lock().unwrap().remove(&request_id);
        return Err(picker_error(error));
    }
    Ok(PickFuture(state))
}

pub(crate) fn register_android_file_picker_capabilities(
    async_registry: &mut AsyncRegistry,
    context: AndroidHostContext,
) {
    let host = context.clone();
    async_registry.register_operation_capability(
        PICK_OPEN_FILES,
        move |request: PickOpenFilesRequest, ctx: CapabilityCtx| {
            let host = host.clone();
            async move {
                let mime_types = picker_mime_types(&request.mime_types, &request.extensions);
                let documents = open_picker(
                    &host,
                    false,
                    request.allow_multiple,
                    request.retain_reference,
                    "",
                    &mime_types,
                )
                    .map_err(|error| PickOpenFilesError::new(error.code, error.message))?
                    .await
                    .map_err(|error| PickOpenFilesError::new(error.code, error.message))?;
                let documents_for_cleanup = documents.clone();
                let mut files = Vec::with_capacity(documents.len());
                for document in documents {
                    let fd = match open_picked_file(&host, &document.uri, false) {
                        Ok(fd) => fd,
                        Err(error) => {
                            for file in &files {
                                ctx.release_data_stream(file.stream);
                            }
                            let mut message = error.message;
                            if request.retain_reference {
                                for selected in &documents_for_cleanup {
                                    if selected.persistent_reference_is_new {
                                        if let Err(cleanup_error) =
                                            release_android_persisted_grant(&host, &selected.uri)
                                        {
                                            message.push_str(
                                                "; a newly retained read permission could not be released: ",
                                            );
                                            message.push_str(&cleanup_error.message);
                                        }
                                    }
                                }
                            }
                            return Err(PickOpenFilesError::new(error.code, message));
                        }
                    };
                    let file = unsafe { File::from_raw_fd(fd) };
                    files.push(PickedFile {
                        name: document.name,
                        content_type: document.content_type,
                        byte_len: document.byte_len,
                        stream: ctx.register_data_stream(Box::pin(AndroidFileStream {
                            file,
                            finished: false,
                        })),
                        persistent_reference: if request.retain_reference {
                            match document.persistent_reference_error {
                                Some(error) => {
                                    let (code, message) =
                                        if let Some(message) = error.strip_prefix("permission_denied:") {
                                            ("permission_denied", message)
                                        } else if let Some(message) =
                                            error.strip_prefix("unsupported:")
                                        {
                                            ("unsupported", message)
                                        } else if let Some(message) =
                                            error.strip_prefix("reference_unavailable:")
                                        {
                                            ("reference_unavailable", message)
                                        } else {
                                            ("reference_unavailable", error.as_str())
                                        };
                                    PersistentFileReferenceState::Unavailable {
                                        error: PersistentFileReferenceError::new(code, message),
                                    }
                                }
                                None => PersistentFileReferenceState::Available {
                                    reference: android_reference(&document.uri),
                                },
                            }
                        } else {
                            PersistentFileReferenceState::NotRequested
                        },
                    });
                }
                Ok(PickOpenFilesResult { files })
            }
        },
    );

    let host = context.clone();
    async_registry.register_operation_capability(
        OPEN_PERSISTENT_FILE,
        move |request: OpenPersistentFileRequest, ctx: CapabilityCtx| {
            let host = host.clone();
            async move { open_persistent_file(&host, request, &ctx) }
        },
    );

    let host = context.clone();
    async_registry.register_operation_capability(
        FORGET_PERSISTENT_FILE,
        move |request: ForgetPersistentFileRequest, _| {
            let host = host.clone();
            async move { forget_persistent_file(&host, request) }
        },
    );

    let host = context.clone();
    async_registry.register_operation_capability_if_absent(
        PICK_SAVE_FILE,
        move |request: PickSaveFileRequest, _| {
            let host = host.clone();
            async move {
                let mime_types = picker_mime_types(&request.mime_types, &request.extensions);
                let documents = open_picker(
                    &host,
                    true,
                    false,
                    false,
                    &request.suggested_name,
                    &mime_types,
                )?
                .await?;
                let Some(document) = documents.into_iter().next() else {
                    return Ok(PickSaveFileResult { destination: None });
                };
                let id = next_file_id();
                saved_documents().lock().unwrap().insert(id, document.uri);
                Ok(PickSaveFileResult {
                    destination: Some(SaveFileDestination::WritableFile(WritableFileHandle {
                        id,
                        name: document.name,
                        permission: fission_core::FileSystemPermission::Unknown,
                    })),
                })
            }
        },
    );

    async_registry.register_operation_capability_if_absent(
        WRITE_PICKED_FILE,
        move |request: WritePickedFileRequest, ctx| {
            let host = context.clone();
            async move {
                let uri = saved_documents()
                    .lock()
                    .unwrap()
                    .get(&request.file.id)
                    .cloned()
                    .ok_or_else(|| {
                        FileSystemError::new(
                            "invalid_handle",
                            "the Android save destination is no longer active",
                        )
                    })?;
                // A stream is one-shot. Claim it before opening the destination
                // with Android's truncating `wt` mode, so an expired stream
                // cannot erase the user's previous document.
                let byte_len = document_write::write_source(request.source, &ctx, || {
                    let fd = open_picked_file(&host, &uri, true)?;
                    Ok(unsafe { File::from_raw_fd(fd) })
                })
                .await?;
                Ok(WritePickedFileResult { byte_len })
            }
        },
    );

    async_registry.register_operation_capability_if_absent(
        RELEASE_WRITABLE_FILE,
        |request: ReleaseWritableFileRequest, _| async move {
            saved_documents().lock().unwrap().remove(&request.file);
            Ok(())
        },
    );
}

fn picker_mime_types(mime_types: &[String], extensions: &[String]) -> Vec<String> {
    let mut values = mime_types
        .iter()
        .map(|value| value.trim().to_ascii_lowercase())
        .filter(|value| value.contains('/'))
        .collect::<Vec<_>>();
    for extension in extensions {
        let mime = match extension
            .trim()
            .trim_start_matches('.')
            .to_ascii_lowercase()
            .as_str()
        {
            "pdf" => Some("application/pdf"),
            "json" => Some("application/json"),
            "doc" => Some("application/msword"),
            "docx" => {
                Some("application/vnd.openxmlformats-officedocument.wordprocessingml.document")
            }
            "xls" => Some("application/vnd.ms-excel"),
            "xlsx" => Some("application/vnd.openxmlformats-officedocument.spreadsheetml.sheet"),
            "ppt" => Some("application/vnd.ms-powerpoint"),
            "pptx" => {
                Some("application/vnd.openxmlformats-officedocument.presentationml.presentation")
            }
            "odt" => Some("application/vnd.oasis.opendocument.text"),
            "ods" => Some("application/vnd.oasis.opendocument.spreadsheet"),
            "odp" => Some("application/vnd.oasis.opendocument.presentation"),
            "rtf" => Some("application/rtf"),
            "zip" => Some("application/zip"),
            "txt" | "md" | "csv" | "toml" | "yaml" | "yml" => Some("text/*"),
            "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "svg" => Some("image/*"),
            "mp3" | "wav" | "ogg" | "flac" | "m4a" => Some("audio/*"),
            "mp4" | "mov" | "webm" | "mkv" => Some("video/*"),
            _ => None,
        };
        if let Some(mime) = mime {
            values.push(mime.into());
        }
    }
    values.sort();
    values.dedup();
    values
}

fn open_picked_file(
    context: &AndroidHostContext,
    uri: &str,
    write: bool,
) -> Result<i32, FileSystemError> {
    context
        .with_env(|env, activity| {
            let helper = app_class(env, activity, JAVA_HELPER)?;
            let uri = JObject::from(env.new_string(uri)?);
            env.call_static_method(
                helper,
                if write {
                    "openPickedFileWrite"
                } else {
                    "openPickedFileRead"
                },
                "(Landroid/app/Activity;Ljava/lang/String;)I",
                &[JValue::Object(activity), JValue::Object(&uri)],
            )?
            .i()
        })
        .map_err(|message| {
            let code = if write {
                "write_failed"
            } else if message.contains("SecurityException") {
                "permission_denied"
            } else if message.contains("FileNotFoundException") {
                "stale_reference"
            } else {
                "open_failed"
            };
            FileSystemError::new(code, message)
        })
}

fn android_reference(uri: &str) -> PersistentFileReference {
    forgotten_persistent_documents().lock().unwrap().remove(uri);
    PersistentFileReference::from_host_token(format!(
        "android-document:v1:{}",
        encode_hex(uri.as_bytes())
    ))
}

fn decode_android_reference(
    reference: &PersistentFileReference,
) -> Result<String, PersistentFileOperationError> {
    let encoded = reference
        .host_token()
        .strip_prefix("android-document:v1:")
        .ok_or_else(invalid_android_reference)?;
    if encoded.is_empty() || encoded.len() % 2 != 0 || encoded.len() > 64 * 1024 {
        return Err(invalid_android_reference());
    }
    let mut bytes = Vec::with_capacity(encoded.len() / 2);
    for pair in encoded.as_bytes().chunks_exact(2) {
        let high = hex_digit(pair[0]).ok_or_else(invalid_android_reference)?;
        let low = hex_digit(pair[1]).ok_or_else(invalid_android_reference)?;
        bytes.push((high << 4) | low);
    }
    let uri = String::from_utf8(bytes).map_err(|_| invalid_android_reference())?;
    if !uri.starts_with("content://") {
        return Err(invalid_android_reference());
    }
    Ok(uri)
}

fn invalid_android_reference() -> PersistentFileOperationError {
    PersistentFileOperationError::new(
        "invalid_reference",
        "the persistent file reference is malformed or belongs to another host",
    )
}

fn encode_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut encoded = String::with_capacity(bytes.len().saturating_mul(2));
    for byte in bytes {
        encoded.push(HEX[(byte >> 4) as usize] as char);
        encoded.push(HEX[(byte & 0x0f) as usize] as char);
    }
    encoded
}

fn hex_digit(value: u8) -> Option<u8> {
    match value {
        b'0'..=b'9' => Some(value - b'0'),
        b'a'..=b'f' => Some(value - b'a' + 10),
        b'A'..=b'F' => Some(value - b'A' + 10),
        _ => None,
    }
}

fn open_persistent_file(
    context: &AndroidHostContext,
    request: OpenPersistentFileRequest,
    ctx: &CapabilityCtx,
) -> Result<OpenPersistentFileResult, PersistentFileOperationError> {
    let uri = decode_android_reference(&request.reference)?;
    if forgotten_persistent_documents()
        .lock()
        .unwrap()
        .contains(&uri)
    {
        return Err(PersistentFileOperationError::new(
            "stale_reference",
            "the Android file reference was forgotten",
        ));
    }
    let (name, content_type, byte_len) =
        document_metadata(context, &uri).map_err(|error| persistent_android_error(error))?;
    let fd = open_picked_file(context, &uri, false)
        .map_err(|error| persistent_android_error(error.message))?;
    let file = unsafe { File::from_raw_fd(fd) };
    Ok(OpenPersistentFileResult {
        name,
        content_type,
        byte_len,
        stream: ctx.register_data_stream(Box::pin(AndroidFileStream {
            file,
            finished: false,
        })),
    })
}

fn document_metadata(
    context: &AndroidHostContext,
    uri: &str,
) -> Result<(String, Option<String>, Option<u64>), String> {
    context.with_env(|env, activity| {
        let helper = app_class(env, activity, JAVA_HELPER)?;
        let uri = JObject::from(env.new_string(uri)?);
        let result = env
            .call_static_method(
                helper,
                "metadataForUri",
                "(Landroid/app/Activity;Ljava/lang/String;)[Ljava/lang/String;",
                &[JValue::Object(activity), JValue::Object(&uri)],
            )?
            .l()?;
        let values = JObjectArray::from(result);
        let name = array_string(env, &values, 1)
            .ok()
            .flatten()
            .filter(|value| !value.is_empty())
            .unwrap_or_else(|| "selected-file".into());
        let content_type = array_string(env, &values, 2)
            .ok()
            .flatten()
            .filter(|value| !value.is_empty());
        let byte_len = array_string(env, &values, 3)
            .ok()
            .flatten()
            .and_then(|value| value.parse::<u64>().ok());
        Ok((name, content_type, byte_len))
    })
}

fn persistent_android_error(message: String) -> PersistentFileOperationError {
    let code = if message.contains("SecurityException") {
        "permission_denied"
    } else if message.contains("FileNotFoundException") {
        "stale_reference"
    } else {
        "open_failed"
    };
    PersistentFileOperationError::new(code, message)
}

fn forget_persistent_file(
    context: &AndroidHostContext,
    request: ForgetPersistentFileRequest,
) -> Result<(), PersistentFileOperationError> {
    let uri = decode_android_reference(&request.reference)?;
    release_android_persisted_grant(context, &uri)?;
    forgotten_persistent_documents().lock().unwrap().insert(uri);
    Ok(())
}

fn release_android_persisted_grant(
    context: &AndroidHostContext,
    uri: &str,
) -> Result<(), PersistentFileOperationError> {
    context
        .with_env(|env, activity| {
            let helper = app_class(env, activity, JAVA_HELPER)?;
            let uri = JObject::from(env.new_string(&uri)?);
            env.call_static_method(
                helper,
                "forgetPersistentDocument",
                "(Landroid/app/Activity;Ljava/lang/String;)V",
                &[JValue::Object(activity), JValue::Object(&uri)],
            )?;
            Ok(())
        })
        .map_err(persistent_android_error)?;
    Ok(())
}

struct AndroidFileStream {
    file: File,
    finished: bool,
}

impl Stream for AndroidFileStream {
    type Item = Result<Bytes, FissionDataStreamError>;

    fn poll_next(mut self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        if self.finished {
            return Poll::Ready(None);
        }
        let mut chunk = vec![0; FILE_STREAM_CHUNK_SIZE];
        match self.file.read(&mut chunk) {
            Ok(0) => {
                self.finished = true;
                Poll::Ready(None)
            }
            Ok(read) => {
                chunk.truncate(read);
                Poll::Ready(Some(Ok(Bytes::from(chunk))))
            }
            Err(error) => {
                self.finished = true;
                Poll::Ready(Some(Err(FissionDataStreamError::new(
                    FissionDataStreamErrorKind::Io,
                    error.to_string(),
                ))))
            }
        }
    }
}
