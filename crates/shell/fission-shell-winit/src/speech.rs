//! Text to speech with the platform's configured speech engine.
//!
//! [`SpeechHost::speak`] reads text aloud and reports each word as it is
//! spoken ([`SpeechEvent::Word`]), so an app can highlight the word being
//! read: a common accessibility aid for people with dyslexia or low vision.
//! Word ranges are UTF-16 code-unit offsets into the request's text, the
//! units Android, iOS and macOS speech engines report.
//!
//! Android: `AndroidSpeechHost` wraps `android.speech.tts.TextToSpeech`
//! through the `rs.fission.runtime.FissionSpeech` helper. In a Fission app
//! it finds the app's context itself (`AndroidSpeechHost::new`); code
//! running in another Android component, such as an accessibility service
//! or a foreground service, passes its own context
//! (`AndroidSpeechHost::from_context`). Word events need Android 8 (API
//! 26) or later and an engine that supplies timing data. Earlier versions
//! still speak and report start and finish. Some voices require a network
//! connection; the platform controls where synthesis takes place.
//!
//! iOS: `AppleSpeechHost` wraps `AVSpeechSynthesizer`, with word events
//! from its delegate. It drives the synthesizer on the main thread, so the
//! app's main run loop must be running (it is in a Fission app), and plays
//! through the app's audio session.
//!
//! Other platforms report [`SpeechError::unsupported`] for now.
//!
//! In a Fission app, own the host in an asynchronous service. Issue commands
//! from reducer effects; have the listener enqueue each event with the app’s
//! request ID without blocking the native main thread. In the service, await
//! [`ServiceCtx::emit`](fission_core::ServiceCtx::emit) for each queued event
//! in order. Bind `.on_event(...)` to a reducer that ignores stale IDs. Never
//! retain a `BuildCtxHandle` or `ViewHandle` in the listener, mutate app state
//! in a callback, or start speaking while constructing widgets.

pub use fission_core::platform_speech::{
    SpeechError, SpeechEvent, SpeechRequest, SpeechUtteranceId,
};

#[cfg(target_os = "android")]
mod android;
#[cfg(any(target_os = "android", target_os = "ios", test))]
mod events;
#[cfg(target_os = "android")]
pub use android::AndroidSpeechHost;
#[cfg(target_os = "ios")]
mod apple;
#[cfg(target_os = "ios")]
pub use apple::AppleSpeechHost;

/// Receives one utterance's events. Keep callbacks short: both native hosts
/// deliver events on their main queue. A listener may request another utterance.
pub type SpeechListener = Box<dyn Fn(SpeechEvent) + Send + Sync + 'static>;

/// A text-to-speech provider. Native hosts share one engine per process;
/// speaking or stopping on one handle affects the other handles too.
pub trait SpeechHost: Send + Sync + 'static {
    /// Speaks `request`, replacing anything being spoken (which then
    /// reports [`SpeechEvent::Stopped`]), and sends its progress to
    /// `listener`. An immediate error does not register a listener.
    /// A successful call schedules speech; engine errors arrive as `Failed`.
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

#[cfg(test)]
mod tests {
    use super::events::{android_event, deliver, effective_rate, register};
    use super::*;
    use std::sync::mpsc;

    #[test]
    fn helper_events_map_to_speech_events() {
        assert_eq!(android_event(0, -1, -1, None), Some(SpeechEvent::Started));
        assert_eq!(
            android_event(1, 4, 9, None),
            Some(SpeechEvent::Word { start: 4, end: 9 })
        );
        assert_eq!(
            android_event(1, 9, 4, None),
            None,
            "a backwards range is dropped"
        );
        assert_eq!(android_event(2, -1, -1, None), Some(SpeechEvent::Finished));
        assert_eq!(android_event(3, -1, -1, None), Some(SpeechEvent::Stopped));
        assert_eq!(
            android_event(4, -1, -1, Some("no engine".into())),
            Some(SpeechEvent::Failed("no engine".into()))
        );
        assert_eq!(android_event(9, 0, 0, None), None);
        assert_eq!(android_event(1, -1, 0, None), None);
        assert_eq!(android_event(1, 4, 4, None), None);
    }

    #[test]
    fn a_listener_hears_its_utterance_until_the_last_event() {
        let (tx, rx) = mpsc::channel();
        let id = register("hello you", Box::new(move |e| tx.send(e).unwrap())).unwrap();
        deliver(id, SpeechEvent::Started);
        deliver(id, SpeechEvent::Word { start: 0, end: 5 });
        deliver(id, SpeechEvent::Finished);
        deliver(id, SpeechEvent::Word { start: 6, end: 9 });
        let got: Vec<_> = rx.try_iter().collect();
        assert_eq!(
            got,
            vec![
                SpeechEvent::Started,
                SpeechEvent::Word { start: 0, end: 5 },
                SpeechEvent::Finished
            ]
        );
        assert_eq!(rx.try_recv(), Err(mpsc::TryRecvError::Disconnected));
    }

    #[test]
    fn engines_use_a_finite_positive_rate() {
        for rate in [0.0, -0.5, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            assert_eq!(effective_rate(rate), 1.0);
        }
        assert_eq!(effective_rate(0.75), 0.75);
    }

    #[test]
    fn platforms_without_an_engine_say_so() {
        let host = UnsupportedSpeechHost;
        assert_eq!(host.stop().unwrap_err().code, "unsupported");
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
