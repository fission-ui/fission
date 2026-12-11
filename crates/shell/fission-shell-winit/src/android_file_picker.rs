use crate::android_capabilities::{app_class, AndroidHostContext};
use fission_core::{
    Bytes, CapabilityCtx, FileSystemError, FissionDataStreamError, FissionDataStreamErrorKind,
    ForgetPersistentFileRequest, OpenPersistentFileRequest, OpenPersistentFileResult,
    PersistentFileOperationError, PersistentFileReference, PersistentFileReferenceError,
    PersistentFileReferenceState, PickOpenFilesError, PickOpenFilesRequest, PickOpenFilesResult,
    PickOpenFilesWithReferencesResult, PickSaveFileRequest, PickSaveFileResult, PickedFile,
    PickedFileWithReference, ReleaseWritableFileRequest, SaveFileDestination, WritableFileHandle,
    WritableFileHandleId, WritePickedFileRequest, WritePickedFileResult, FORGET_PERSISTENT_FILE,
    OPEN_PERSISTENT_FILE, PICK_OPEN_FILES, PICK_OPEN_FILES_WITH_REFERENCES, PICK_SAVE_FILE,
    RELEASE_WRITABLE_FILE, WRITE_PICKED_FILE,
};
use fission_shell::async_host::AsyncRegistry;
use futures_core::Stream;
use jni::objects::{JClass, JObject, JObjectArray, JString, JValue};
use jni::sys::{jint, jlong};
use jni::JNIEnv;
use std::collections::HashMap;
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
        let persistent_reference_error = array_string(env, persistent_reference_errors, index)?
            .filter(|value| !value.is_empty());
        documents.push(PickedDocument {
            uri,
            name,
            content_type,
            byte_len,
            persistent_reference_error,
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
                let files = pick_open_files(&host, request, false, &ctx).await?;
                Ok(PickOpenFilesResult {
                    files: files.into_iter().map(|selected| selected.file).collect(),
                })
            }
        },
    );
    let host = context.clone();
    async_registry.register_operation_capability(
        PICK_OPEN_FILES_WITH_REFERENCES,
        move |request: PickOpenFilesRequest, ctx: CapabilityCtx| {
            let host = host.clone();
            async move {
                let files = pick_open_files(&host, request, true, &ctx).await?;
                Ok(PickOpenFilesWithReferencesResult { files })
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

async fn pick_open_files(
    host: &AndroidHostContext,
    request: PickOpenFilesRequest,
    retain_reference: bool,
    ctx: &CapabilityCtx,
) -> Result<Vec<PickedFileWithReference>, PickOpenFilesError> {
    let mime_types = picker_mime_types(&request.mime_types, &request.extensions);
    let documents = open_picker(
        host,
        false,
        request.allow_multiple,
        retain_reference,
        "",
        &mime_types,
    )
    .map_err(|error| PickOpenFilesError::new(error.code, error.message))?
    .await
    .map_err(|error| PickOpenFilesError::new(error.code, error.message))?;

    // No registration or durable grants until the entire selection is readable.
    let opened = documents
        .into_iter()
        .map(|document| {
            let fd = open_picked_file(host, &document.uri, false)
                .map_err(|error| PickOpenFilesError::new(error.code, error.message))?;
            Ok((document, unsafe { File::from_raw_fd(fd) }))
        })
        .collect::<Result<Vec<_>, PickOpenFilesError>>()?;
    Ok(opened
        .into_iter()
        .map(|(document, opened)| {
            let persistent_reference = if let Some(message) = document.persistent_reference_error {
                PersistentFileReferenceState::Unavailable {
                    error: PersistentFileReferenceError::new("permission_denied", message),
                }
            } else if retain_reference {
                match remember_persistent_document(host, &document.uri) {
                    Ok(reference) => PersistentFileReferenceState::Available { reference },
                    Err(error) => PersistentFileReferenceState::Unavailable {
                        error: PersistentFileReferenceError::new(error.code, error.message),
                    },
                }
            } else {
                PersistentFileReferenceState::NotRequested
            };
            let stream = ctx.register_data_stream(Box::pin(AndroidFileStream {
                file: opened,
                finished: false,
            }));
            PickedFileWithReference {
                file: PickedFile {
                    name: document.name,
                    content_type: document.content_type,
                    byte_len: document.byte_len,
                    stream,
                },
                persistent_reference,
            }
        })
        .collect())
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

const ANDROID_REFERENCE_PREFIX: &str = "android-document:v1:";

fn remember_persistent_document(
    context: &AndroidHostContext,
    uri: &str,
) -> Result<PersistentFileReference, PersistentFileOperationError> {
    let Some(id) = android_reference_string(context, "persistOpenFileReference", uri)
        .map_err(persistent_android_error)?
    else {
        return Err(PersistentFileOperationError::new(
            "reference_unavailable",
            "Android could not retain a persistent reference for the selected file",
        ));
    };
    if !valid_android_reference_id(&id) {
        return Err(invalid_android_reference());
    }
    Ok(PersistentFileReference::from_host_token(format!(
        "{ANDROID_REFERENCE_PREFIX}{id}"
    )))
}

fn android_reference_id(
    reference: &PersistentFileReference,
) -> Result<&str, PersistentFileOperationError> {
    reference
        .host_token()
        .strip_prefix(ANDROID_REFERENCE_PREFIX)
        .filter(|id| valid_android_reference_id(id))
        .ok_or_else(invalid_android_reference)
}

fn valid_android_reference_id(value: &str) -> bool {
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

fn invalid_android_reference() -> PersistentFileOperationError {
    PersistentFileOperationError::new(
        "invalid_reference",
        "the persistent file reference is malformed or belongs to another host",
    )
}

fn android_reference_string(
    context: &AndroidHostContext,
    method: &str,
    argument: &str,
) -> Result<Option<String>, String> {
    context.with_env(|env, activity| {
        let helper = app_class(env, activity, JAVA_HELPER)?;
        let argument = JObject::from(env.new_string(argument)?);
        let result = env
            .call_static_method(
                helper,
                method,
                "(Landroid/app/Activity;Ljava/lang/String;)Ljava/lang/String;",
                &[JValue::Object(activity), JValue::Object(&argument)],
            )?
            .l()?;
        if result.is_null() {
            return Ok(None);
        }
        let string = JString::from(result);
        let string = env.get_string(&string)?.to_string_lossy().into_owned();
        Ok(Some(string))
    })
}

fn open_persistent_file(
    context: &AndroidHostContext,
    request: OpenPersistentFileRequest,
    ctx: &CapabilityCtx,
) -> Result<OpenPersistentFileResult, PersistentFileOperationError> {
    let id = android_reference_id(&request.reference)?;
    let Some(uri) = android_reference_string(context, "resolveOpenFileReference", id)
        .map_err(persistent_android_error)?
    else {
        return Err(PersistentFileOperationError::new(
            "stale_reference",
            "the Android file reference or its read permission is no longer available",
        ));
    };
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
    let id = android_reference_id(&request.reference)?;
    let removed = context
        .with_env(|env, activity| {
            let helper = app_class(env, activity, JAVA_HELPER)?;
            let id = JObject::from(env.new_string(id)?);
            env.call_static_method(
                helper,
                "forgetOpenFileReference",
                "(Landroid/app/Activity;Ljava/lang/String;)Z",
                &[JValue::Object(activity), JValue::Object(&id)],
            )?
            .z()
        })
        .map_err(persistent_android_error)?;
    if !removed {
        return Err(PersistentFileOperationError::new(
            "reference_unavailable",
            "Android could not remove the stored file reference",
        ));
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn android_file_reference_accepts_id_format_not_a_document_uri() {
        let id = "00000000-0000-4000-8000-000000000000";
        let token =
            PersistentFileReference::from_host_token(format!("{ANDROID_REFERENCE_PREFIX}{id}"));
        assert_eq!(android_reference_id(&token).unwrap(), id);
        for token in [
            "android-document:v1:content://example/document/1",
            "android-document:v1:636f6e74656e743a2f2f6578616d706c652f646f63756d656e742f31",
            "web-file:v1:00000000-0000-4000-8000-000000000000",
        ] {
            let token = PersistentFileReference::from_host_token(token);
            assert_eq!(
                android_reference_id(&token).unwrap_err().code,
                "invalid_reference"
            );
        }
    }
}
