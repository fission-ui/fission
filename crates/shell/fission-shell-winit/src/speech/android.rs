use super::events::{abandon, android_event, deliver, effective_rate, register};
use super::{SpeechError, SpeechHost, SpeechListener, SpeechRequest, SpeechUtteranceId};
use crate::android_capabilities::app_class;
use jni::objects::{GlobalRef, JClass, JObject, JString, JValue};
use jni::sys::{jint, jlong};
use jni::{JNIEnv, JavaVM};
use std::sync::Arc;

const HELPER: &str = "rs.fission.runtime.FissionSpeech";

/// Android's text to speech.
#[derive(Clone)]
pub struct AndroidSpeechHost {
    vm: Arc<JavaVM>,
    context: GlobalRef,
    helper: GlobalRef,
}

impl AndroidSpeechHost {
    /// Use the app's initialized NDK context during the Fission activity's lifetime.
    /// Services and receivers should use [`Self::from_context`] instead.
    pub fn new() -> Result<Self, SpeechError> {
        let missing = || {
            SpeechError::new(
                "engine_unavailable",
                "no Android context: call from_context",
            )
        };
        let ctx = std::panic::catch_unwind(ndk_context::android_context).map_err(|_| missing())?;
        if ctx.vm().is_null() || ctx.context().is_null() {
            return Err(missing());
        }
        // SAFETY: An initialized NDK context supplies the activity and its VM.
        // Borrow them only while acquiring our own application global reference.
        let vm = unsafe { JavaVM::from_raw(ctx.vm().cast()) }.map_err(platform)?;
        let mut env = vm.attach_current_thread().map_err(platform)?;
        let context = unsafe { JObject::from_raw(ctx.context().cast()) };
        Self::from_context(&mut env, &context)
    }

    /// Use a context from another component, such as a service or broadcast
    /// receiver. The host retains the application, not the component.
    pub fn from_context(env: &mut JNIEnv<'_>, context: &JObject<'_>) -> Result<Self, SpeechError> {
        let vm = env.get_java_vm().map_err(platform)?;
        let (context, helper) = env
            .with_local_frame(16, |env| -> jni::errors::Result<_> {
                // FindClass on an attached Rust thread only sees the system loader.
                let class = app_class(env, context, HELPER)?;
                let app = env
                    .call_method(
                        context,
                        "getApplicationContext",
                        "()Landroid/content/Context;",
                        &[],
                    )?
                    .l()?;
                if app.is_null() {
                    return Err(jni::errors::Error::NullPtr("Android application context"));
                }
                Ok((env.new_global_ref(app)?, env.new_global_ref(class)?))
            })
            .map_err(|error| {
                let _ = env.exception_clear();
                SpeechError::new(
                    "engine_unavailable",
                    format!("cannot initialize {HELPER}: {error}"),
                )
            })?;
        Ok(Self {
            vm: Arc::new(vm),
            context,
            helper,
        })
    }

    fn call(
        &self,
        f: impl FnOnce(&mut JNIEnv<'_>, &JClass<'_>, &JObject<'_>) -> jni::errors::Result<()>,
    ) -> Result<(), SpeechError> {
        let mut env = self.vm.attach_current_thread().map_err(platform)?;
        let class: &JClass<'_> = self.helper.as_obj().into();
        // An already attached thread may live for the lifetime of the app.
        env.with_local_frame(16, |env| f(env, class, self.context.as_obj()))
            .map_err(|error| {
                let _ = env.exception_clear();
                platform(error)
            })
    }
}

fn platform(error: impl std::fmt::Display) -> SpeechError {
    SpeechError::new("platform", error.to_string())
}

impl SpeechHost for AndroidSpeechHost {
    fn speak(
        &self,
        request: SpeechRequest,
        listener: SpeechListener,
    ) -> Result<SpeechUtteranceId, SpeechError> {
        let id = register(&request.text, listener)?;
        let result = self.call(|env, class, context| {
            let text = env.new_string(&request.text)?;
            let voice = env.new_string(request.voice.as_deref().unwrap_or(""))?;
            let language = env.new_string(request.language.as_deref().unwrap_or(""))?;
            env.call_static_method(
                class,
                "speak",
                "(Landroid/content/Context;JLjava/lang/String;FLjava/lang/String;Ljava/lang/String;)V",
                &[
                    JValue::Object(context),
                    JValue::Long(id.0 as jlong),
                    JValue::Object(&text),
                    JValue::Float(effective_rate(request.rate)),
                    JValue::Object(&voice),
                    JValue::Object(&language),
                ],
            )?;
            Ok(())
        });
        if let Err(error) = result {
            abandon(id);
            return Err(error);
        }
        Ok(id)
    }

    fn stop(&self) -> Result<(), SpeechError> {
        self.call(|env, class, _| {
            env.call_static_method(class, "stop", "()V", &[])
                .map(|_| ())
        })
    }
}

/// The helper's progress callback (`FissionSpeech.nativeSpeechEvent`).
#[no_mangle]
pub extern "system" fn Java_rs_fission_runtime_FissionSpeech_nativeSpeechEvent(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    id: jlong,
    kind: jint,
    start: jint,
    end: jint,
    message: JString<'_>,
) {
    let message = if message.is_null() {
        None
    } else {
        match env.get_string(&message) {
            Ok(value) => Some(value.into()),
            Err(_) => {
                let _ = env.exception_clear();
                None
            }
        }
    };
    if let Some(event) = android_event(kind, start, end, message) {
        deliver(SpeechUtteranceId(id as u64), event);
    }
}
