use crate::android_capabilities::{app_class, AndroidHostContext};
use crate::incoming_files::{deliver_native_file, IncomingFileReadStream};
use fission_core::{BoxFissionDataStream, OpenIncomingFileError};
use jni::objects::{JClass, JString};
use jni::sys::{jboolean, jint, jlong};
use jni::JNIEnv;
use std::fs::File;
use std::os::fd::FromRawFd;
use winit::platform::android::activity::AndroidApp;

const ACTIVITY_CLASS: &str = "rs.fission.runtime.FissionActivity";

pub(crate) fn mark_runtime_ready(app: &AndroidApp) {
    let context = match AndroidHostContext::from_app(app) {
        Ok(context) => context,
        Err(error) => {
            eprintln!("fission-shell-winit: Android incoming-file host is unavailable: {error}");
            return;
        }
    };
    if let Err(error) = context.with_env(|env, activity| {
        let activity_class = app_class(env, activity, ACTIVITY_CLASS)?;
        env.call_static_method(activity_class, "fissionMarkNativeBridgeReady", "()V", &[])?;
        Ok(())
    }) {
        eprintln!(
            "fission-shell-winit: could not activate Android incoming-file delivery: {error}"
        );
    }
}

#[no_mangle]
pub extern "system" fn Java_rs_fission_runtime_FissionActivity_nativeIncomingFile(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    fd: jint,
    name: JString<'_>,
    content_type: JString<'_>,
    byte_len: jlong,
    cold_start: jboolean,
) {
    if fd < 0 {
        return;
    }

    // SAFETY: the Java host transfers ownership of this detached file descriptor
    // to the native callback and does not close it after the call.
    let file = unsafe { File::from_raw_fd(fd) };
    let name = jstring(&mut env, name).unwrap_or_else(|_| "opened-file".into());
    let content_type = jstring(&mut env, content_type)
        .ok()
        .filter(|value| !value.is_empty());
    let stream: BoxFissionDataStream = Box::pin(IncomingFileReadStream::new(file));
    if let Err(error) = deliver_native_file(
        name,
        content_type,
        (byte_len >= 0).then_some(byte_len as u64),
        cold_start != 0,
        stream,
    ) {
        eprintln!(
            "fission-shell-winit: incoming Android file was rejected ({}): {}",
            error.code, error.message
        );
    }
}

fn jstring(env: &mut JNIEnv<'_>, value: JString<'_>) -> Result<String, OpenIncomingFileError> {
    if value.is_null() {
        return Ok(String::new());
    }
    env.get_string(&value)
        .map(|value| value.to_string_lossy().into_owned())
        .map_err(|error| OpenIncomingFileError::new("metadata_unavailable", error.to_string()))
}
