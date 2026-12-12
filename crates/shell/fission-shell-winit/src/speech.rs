//! Text to speech with the platform's own voices, on the device.
//!
//! [`SpeechHost::speak`] reads text aloud and reports each word as it is
//! spoken ([`SpeechEvent::Word`]), so an app can highlight the word being
//! read: a common accessibility aid for people with dyslexia or low vision.
//! Word ranges are UTF-16 code-unit offsets into the request's text, the
//! units Android, iOS and macOS speech engines report.
//!
//! Android: [`AndroidSpeechHost`] wraps `android.speech.tts.TextToSpeech`
//! through the `rs.fission.runtime.FissionSpeech` helper. In a Fission app
//! it finds the app's context itself ([`AndroidSpeechHost::new`]); code
//! running in another Android component, such as an accessibility service
//! or a foreground service, passes its own context
//! ([`AndroidSpeechHost::from_context`]). Word events need Android 8 (API
//! 26) or later; earlier versions still speak and report start and finish.
//!
//! iOS: [`AppleSpeechHost`] wraps `AVSpeechSynthesizer`, with word events
//! from its delegate. It drives the synthesizer on the main thread, so the
//! app's main run loop must be running (it is in a Fission app), and plays
//! through the app's audio session. macOS can share it later.
//!
//! Other platforms report [`SpeechError::unsupported`] for now.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

/// What to say and how.
#[derive(Clone, Debug, PartialEq)]
pub struct SpeechRequest {
    /// The text to speak.
    pub text: String,
    /// Speaking rate: 1.0 is the voice's normal rate, 0.5 half, 2.0 double.
    pub rate: f32,
    /// A platform voice identifier, or `None` for the user's default voice.
    pub voice: Option<String>,
    /// A BCP 47 language tag such as `en-GB`, or `None` for the default.
    pub language: Option<String>,
}

impl SpeechRequest {
    /// Speak `text` at the normal rate in the default voice.
    pub fn new(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            rate: 1.0,
            voice: None,
            language: None,
        }
    }

    /// Sets the speaking rate (1.0 is normal).
    pub fn with_rate(mut self, rate: f32) -> Self {
        self.rate = rate;
        self
    }

    /// Sets the voice.
    pub fn with_voice(mut self, voice: impl Into<String>) -> Self {
        self.voice = Some(voice.into());
        self
    }

    /// Sets the language.
    pub fn with_language(mut self, language: impl Into<String>) -> Self {
        self.language = Some(language.into());
        self
    }
}

/// Progress of one utterance, delivered to its listener on a platform
/// thread.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SpeechEvent {
    /// Speech started.
    Started,
    /// The engine is about to speak this range of the text (UTF-16 offsets,
    /// end exclusive).
    Word {
        /// First UTF-16 code unit of the word.
        start: usize,
        /// One past its last UTF-16 code unit.
        end: usize,
    },
    /// Every word was spoken.
    Finished,
    /// Stopped early: [`SpeechHost::stop`], or another utterance replaced it.
    Stopped,
    /// The engine failed; the message is the platform's.
    Failed(String),
}

impl SpeechEvent {
    /// Whether no more events follow for this utterance.
    pub fn is_last(&self) -> bool {
        matches!(
            self,
            SpeechEvent::Finished | SpeechEvent::Stopped | SpeechEvent::Failed(_)
        )
    }

    /// Builds an event from the Android helper's numeric form.
    #[cfg_attr(not(target_os = "android"), allow(dead_code))] // used by the Android engine and tests
    pub(crate) fn from_parts(
        kind: i32,
        start: i32,
        end: i32,
        message: Option<String>,
    ) -> Option<Self> {
        Some(match kind {
            0 => SpeechEvent::Started,
            1 if start >= 0 && end >= start => SpeechEvent::Word {
                start: start as usize,
                end: end as usize,
            },
            2 => SpeechEvent::Finished,
            3 => SpeechEvent::Stopped,
            4 => SpeechEvent::Failed(message.unwrap_or_else(|| "speech failed".into())),
            _ => return None,
        })
    }
}

/// Receives one utterance's events.
pub type SpeechListener = Box<dyn Fn(SpeechEvent) + Send + Sync + 'static>;

/// Identifies one utterance.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SpeechUtteranceId(pub u64);

/// Why speech could not start or stop.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpeechError {
    /// A stable code: `unsupported`, `engine_unavailable` or `platform`.
    pub code: String,
    /// What went wrong, for logs.
    pub message: String,
}

impl SpeechError {
    /// An error with a code and a message.
    pub fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
        }
    }

    /// The platform has no speech engine for `what`.
    pub fn unsupported(what: &str) -> Self {
        Self::new(
            "unsupported",
            format!("speech {what} is not supported on this platform"),
        )
    }
}

impl std::fmt::Display for SpeechError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for SpeechError {}

/// A text-to-speech provider.
pub trait SpeechHost: Send + Sync + 'static {
    /// Speaks `request`, replacing anything being spoken (which then
    /// reports [`SpeechEvent::Stopped`]), and sends its progress to
    /// `listener`.
    fn speak(
        &self,
        request: SpeechRequest,
        listener: SpeechListener,
    ) -> Result<SpeechUtteranceId, SpeechError>;
    /// Stops speaking.
    fn stop(&self) -> Result<(), SpeechError>;
}

/// The host for platforms without a speech engine yet.
#[derive(Debug, Default)]
pub struct UnsupportedSpeechHost;

impl SpeechHost for UnsupportedSpeechHost {
    fn speak(
        &self,
        _request: SpeechRequest,
        _listener: SpeechListener,
    ) -> Result<SpeechUtteranceId, SpeechError> {
        Err(SpeechError::unsupported("speak"))
    }

    fn stop(&self) -> Result<(), SpeechError> {
        Err(SpeechError::unsupported("stop"))
    }
}

/// Utterances waiting for events, by id.
#[cfg_attr(not(any(target_os = "android", target_os = "ios")), allow(dead_code))] // used by the engines and tests
fn listeners() -> &'static Mutex<HashMap<u64, Arc<SpeechListener>>> {
    static LISTENERS: OnceLock<Mutex<HashMap<u64, Arc<SpeechListener>>>> = OnceLock::new();
    LISTENERS.get_or_init(Default::default)
}

#[cfg_attr(not(any(target_os = "android", target_os = "ios")), allow(dead_code))] // used by the engines and tests
fn next_utterance() -> SpeechUtteranceId {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    SpeechUtteranceId(NEXT.fetch_add(1, Ordering::Relaxed))
}

/// Hands an event to its utterance's listener, forgetting the utterance
/// after its last event.
#[cfg_attr(not(any(target_os = "android", target_os = "ios")), allow(dead_code))] // used by the engines and tests
pub(crate) fn deliver(id: u64, event: SpeechEvent) {
    let listener = {
        let mut map = listeners().lock().unwrap();
        if event.is_last() {
            map.remove(&id)
        } else {
            map.get(&id).cloned()
        }
    };
    if let Some(listener) = listener {
        listener(event);
    }
}

#[cfg(target_os = "android")]
pub use android::AndroidSpeechHost;

#[cfg(target_os = "ios")]
pub use apple::AppleSpeechHost;

#[cfg(target_os = "ios")]
mod apple {
    use super::*;
    use objc::declare::ClassDecl;
    use objc::runtime::{Class, Object, Protocol, Sel, BOOL, NO};
    use objc::{class, msg_send, sel, sel_impl, Encode, Encoding};
    use std::ffi::CString;

    #[link(name = "AVFoundation", kind = "framework")]
    extern "C" {}

    /// Foundation's `NSRange`.
    #[repr(C)]
    #[derive(Clone, Copy, Debug)]
    struct NSRange {
        location: usize,
        length: usize,
    }

    unsafe impl Encode for NSRange {
        fn encode() -> Encoding {
            let code = if cfg!(target_pointer_width = "64") { "{_NSRange=QQ}" } else { "{_NSRange=II}" };
            unsafe { Encoding::from_str(code) }
        }
    }

    /// Apple's text to speech (`AVSpeechSynthesizer`).
    #[derive(Clone, Debug, Default)]
    pub struct AppleSpeechHost;

    impl AppleSpeechHost {
        /// The host; the synthesizer is made on first use, on the main thread.
        pub fn new() -> Result<Self, SpeechError> {
            if Class::get("AVSpeechSynthesizer").is_none() {
                return Err(SpeechError::new("engine_unavailable", "AVSpeechSynthesizer is missing"));
            }
            Ok(Self)
        }
    }

    /// Utterances being spoken: the utterance object's address, to its id.
    fn spoken() -> &'static Mutex<HashMap<usize, u64>> {
        static SPOKEN: OnceLock<Mutex<HashMap<usize, u64>>> = OnceLock::new();
        SPOKEN.get_or_init(Default::default)
    }

    fn event(utterance: *mut Object, event: SpeechEvent) {
        let id = {
            let mut map = spoken().lock().unwrap();
            if event.is_last() {
                map.remove(&(utterance as usize))
            } else {
                map.get(&(utterance as usize)).copied()
            }
        };
        if let Some(id) = id {
            deliver(id, event);
        }
    }

    extern "C" fn did_start(_: &Object, _: Sel, _: *mut Object, utterance: *mut Object) {
        event(utterance, SpeechEvent::Started);
    }

    extern "C" fn will_speak(_: &Object, _: Sel, _: *mut Object, range: NSRange, utterance: *mut Object) {
        event(utterance, SpeechEvent::Word { start: range.location, end: range.location + range.length });
    }

    extern "C" fn did_finish(_: &Object, _: Sel, _: *mut Object, utterance: *mut Object) {
        event(utterance, SpeechEvent::Finished);
    }

    extern "C" fn did_cancel(_: &Object, _: Sel, _: *mut Object, utterance: *mut Object) {
        event(utterance, SpeechEvent::Stopped);
    }

    /// The delegate class, declared once.
    fn delegate_class() -> &'static Class {
        static CLASS: OnceLock<usize> = OnceLock::new();
        let ptr = *CLASS.get_or_init(|| {
            let mut decl = ClassDecl::new("FissionSpeechDelegate", class!(NSObject)).expect("FissionSpeechDelegate declared once");
            if let Some(p) = Protocol::get("AVSpeechSynthesizerDelegate") {
                decl.add_protocol(p);
            }
            unsafe {
                decl.add_method(sel!(speechSynthesizer:didStartSpeechUtterance:), did_start as extern "C" fn(&Object, Sel, *mut Object, *mut Object));
                decl.add_method(sel!(speechSynthesizer:willSpeakRangeOfSpeechString:utterance:), will_speak as extern "C" fn(&Object, Sel, *mut Object, NSRange, *mut Object));
                decl.add_method(sel!(speechSynthesizer:didFinishSpeechUtterance:), did_finish as extern "C" fn(&Object, Sel, *mut Object, *mut Object));
                decl.add_method(sel!(speechSynthesizer:didCancelSpeechUtterance:), did_cancel as extern "C" fn(&Object, Sel, *mut Object, *mut Object));
            }
            decl.register() as *const Class as usize
        });
        unsafe { &*(ptr as *const Class) }
    }

    /// The one synthesizer, with its delegate (both kept for the process's
    /// life). Main thread only.
    unsafe fn synthesizer() -> *mut Object {
        static SYNTH: OnceLock<usize> = OnceLock::new();
        *SYNTH.get_or_init(|| unsafe {
            let synth: *mut Object = msg_send![class!(AVSpeechSynthesizer), new];
            let delegate: *mut Object = msg_send![delegate_class(), new];
            let _: () = msg_send![synth, setDelegate: delegate];
            synth as usize
        }) as *mut Object
    }

    /// Runs `f` on the main thread: now if this is it, else soon.
    fn on_main(f: impl FnOnce() + Send + 'static) {
        let main: BOOL = unsafe { msg_send![class!(NSThread), isMainThread] };
        if main != NO {
            f();
        } else {
            dispatch::Queue::main().exec_async(f);
        }
    }

    unsafe fn ns_string(text: &str) -> *mut Object {
        let c = CString::new(text.replace('\0', " ")).unwrap_or_default();
        unsafe { msg_send![class!(NSString), stringWithUTF8String: c.as_ptr()] }
    }

    impl SpeechHost for AppleSpeechHost {
        fn speak(
            &self,
            request: SpeechRequest,
            listener: SpeechListener,
        ) -> Result<SpeechUtteranceId, SpeechError> {
            let id = next_utterance();
            listeners().lock().unwrap().insert(id.0, Arc::new(listener));
            on_main(move || unsafe {
                let synth = synthesizer();
                // The utterance being spoken reports Stopped.
                let _: BOOL = msg_send![synth, stopSpeakingAtBoundary: 0isize];
                let utterance: *mut Object = msg_send![class!(AVSpeechUtterance), speechUtteranceWithString: ns_string(&request.text)];
                // AVSpeechUtteranceDefaultSpeechRate is 0.5 on a 0-1 scale.
                let rate = (0.5 * request.rate).clamp(0.0, 1.0);
                let _: () = msg_send![utterance, setRate: rate];
                let voice: *mut Object = match (&request.voice, &request.language) {
                    (Some(v), _) => msg_send![class!(AVSpeechSynthesisVoice), voiceWithIdentifier: ns_string(v)],
                    (None, Some(l)) => msg_send![class!(AVSpeechSynthesisVoice), voiceWithLanguage: ns_string(l)],
                    (None, None) => std::ptr::null_mut(),
                };
                if !voice.is_null() {
                    let _: () = msg_send![utterance, setVoice: voice];
                }
                spoken().lock().unwrap().insert(utterance as usize, id.0);
                let _: () = msg_send![synth, speakUtterance: utterance];
            });
            Ok(id)
        }

        fn stop(&self) -> Result<(), SpeechError> {
            on_main(|| unsafe {
                let _: BOOL = msg_send![synthesizer(), stopSpeakingAtBoundary: 0isize];
            });
            Ok(())
        }
    }
}

#[cfg(target_os = "android")]
mod android {
    use super::*;
    use jni::objects::{GlobalRef, JClass, JObject, JString, JValue};
    use jni::sys::{jint, jlong};
    use jni::{JNIEnv, JavaVM};

    const HELPER: &str = "rs/fission/runtime/FissionSpeech";

    /// Android's text to speech.
    #[derive(Clone)]
    pub struct AndroidSpeechHost {
        vm: Arc<JavaVM>,
        context: GlobalRef,
        helper: GlobalRef,
    }

    impl AndroidSpeechHost {
        /// The host for a Fission app, using the app's own context.
        pub fn new() -> Result<Self, SpeechError> {
            let ctx = ndk_context::android_context();
            if ctx.vm().is_null() || ctx.context().is_null() {
                return Err(SpeechError::new(
                    "engine_unavailable",
                    "no Android context: call from_context",
                ));
            }
            let vm = unsafe { JavaVM::from_raw(ctx.vm().cast()) }.map_err(platform)?;
            let mut env = vm.attach_current_thread().map_err(platform)?;
            let context = unsafe { JObject::from_raw(ctx.context().cast()) };
            Self::build(&mut env, &context)
        }

        /// The host for code running in another Android component (a
        /// service, a broadcast receiver), using that component's context.
        /// The helper class is looked up here, so call it on a thread that
        /// can see the app's classes (the component's own JNI call).
        pub fn from_context(
            env: &mut JNIEnv<'_>,
            context: &JObject<'_>,
        ) -> Result<Self, SpeechError> {
            Self::build(env, context)
        }

        fn build(env: &mut JNIEnv<'_>, context: &JObject<'_>) -> Result<Self, SpeechError> {
            let vm = env.get_java_vm().map_err(platform)?;
            let context = env.new_global_ref(context).map_err(platform)?;
            let class = env.find_class(HELPER).map_err(|e| {
                let _ = env.exception_clear();
                SpeechError::new(
                    "engine_unavailable",
                    format!("{HELPER} is missing from the app: {e}"),
                )
            })?;
            let helper = env.new_global_ref(class).map_err(platform)?;
            Ok(Self {
                vm: Arc::new(vm),
                context,
                helper,
            })
        }

        fn call<R>(
            &self,
            f: impl FnOnce(&mut JNIEnv<'_>, &JClass<'_>, &JObject<'_>) -> jni::errors::Result<R>,
        ) -> Result<R, SpeechError> {
            let mut env = self.vm.attach_current_thread().map_err(platform)?;
            let class: &JClass<'_> = self.helper.as_obj().into();
            match f(&mut env, class, self.context.as_obj()) {
                Ok(value) => Ok(value),
                Err(error) => {
                    if env.exception_check().unwrap_or(false) {
                        let _ = env.exception_describe();
                        let _ = env.exception_clear();
                    }
                    Err(platform(error))
                }
            }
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
            let id = next_utterance();
            listeners().lock().unwrap().insert(id.0, Arc::new(listener));
            let result = self.call(|env, class, context| {
                let text = env.new_string(&request.text)?;
                let voice = env.new_string(request.voice.as_deref().unwrap_or(""))?;
                let language = env.new_string(request.language.as_deref().unwrap_or(""))?;
                env.call_static_method(
                    class,
                    "speak",
                    "(Landroid/content/Context;JLjava/lang/String;FLjava/lang/String;Ljava/lang/String;)V",
                    &[JValue::Object(context), JValue::Long(id.0 as jlong), JValue::Object(&text), JValue::Float(request.rate), JValue::Object(&voice), JValue::Object(&language)],
                )?;
                Ok(())
            });
            if let Err(error) = result {
                listeners().lock().unwrap().remove(&id.0);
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
            env.get_string(&message)
                .ok()
                .map(|s| s.to_string_lossy().into_owned())
        };
        if let Some(event) = SpeechEvent::from_parts(kind, start, end, message) {
            deliver(id as u64, event);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    #[test]
    fn helper_events_map_to_speech_events() {
        assert_eq!(
            SpeechEvent::from_parts(0, -1, -1, None),
            Some(SpeechEvent::Started)
        );
        assert_eq!(
            SpeechEvent::from_parts(1, 4, 9, None),
            Some(SpeechEvent::Word { start: 4, end: 9 })
        );
        assert_eq!(
            SpeechEvent::from_parts(1, 9, 4, None),
            None,
            "a backwards range is dropped"
        );
        assert_eq!(
            SpeechEvent::from_parts(2, -1, -1, None),
            Some(SpeechEvent::Finished)
        );
        assert_eq!(
            SpeechEvent::from_parts(3, -1, -1, None),
            Some(SpeechEvent::Stopped)
        );
        assert_eq!(
            SpeechEvent::from_parts(4, -1, -1, Some("no engine".into())),
            Some(SpeechEvent::Failed("no engine".into()))
        );
        assert_eq!(SpeechEvent::from_parts(9, 0, 0, None), None);
    }

    #[test]
    fn a_listener_hears_its_utterance_until_the_last_event() {
        let (tx, rx) = mpsc::channel();
        let id = next_utterance();
        let tx = Mutex::new(tx);
        listeners().lock().unwrap().insert(
            id.0,
            Arc::new(Box::new(move |e| tx.lock().unwrap().send(e).unwrap()) as SpeechListener),
        );
        deliver(id.0, SpeechEvent::Started);
        deliver(id.0, SpeechEvent::Word { start: 0, end: 5 });
        deliver(id.0, SpeechEvent::Finished);
        deliver(id.0, SpeechEvent::Word { start: 6, end: 9 });
        let got: Vec<_> = rx.try_iter().collect();
        assert_eq!(
            got,
            vec![
                SpeechEvent::Started,
                SpeechEvent::Word { start: 0, end: 5 },
                SpeechEvent::Finished
            ]
        );
        assert!(
            !listeners().lock().unwrap().contains_key(&id.0),
            "forgotten after its last event"
        );
    }

    #[test]
    fn platforms_without_an_engine_say_so() {
        let host = UnsupportedSpeechHost;
        assert_eq!(
            host.speak(SpeechRequest::new("hi"), Box::new(|_| {}))
                .unwrap_err()
                .code,
            "unsupported"
        );
        assert_eq!(
            SpeechRequest::new("hi")
                .with_rate(0.8)
                .with_voice("v")
                .with_language("en-GB"),
            SpeechRequest {
                text: "hi".into(),
                rate: 0.8,
                voice: Some("v".into()),
                language: Some("en-GB".into())
            }
        );
    }
}
