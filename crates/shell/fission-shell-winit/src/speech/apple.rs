use super::events::{deliver, effective_rate, register, ActiveUtterance};
use super::{
    SpeechError, SpeechEvent, SpeechHost, SpeechListener, SpeechRequest, SpeechUtteranceId,
};
use objc::declare::ClassDecl;
use objc::runtime::{Class, Object, Protocol, Sel, BOOL, YES};
use objc::{class, msg_send, sel, sel_impl, Encode, Encoding};
use std::sync::OnceLock;

#[link(name = "AVFoundation", kind = "framework")]
extern "C" {}

/// Foundation's `NSRange`.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
struct NSRange {
    location: usize,
    length: usize,
}

// SAFETY: NSRange is two consecutive NSUInteger values on both supported widths.
unsafe impl Encode for NSRange {
    fn encode() -> Encoding {
        let code = if cfg!(target_pointer_width = "64") {
            "{_NSRange=QQ}"
        } else {
            "{_NSRange=II}"
        };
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
            return Err(SpeechError::new(
                "engine_unavailable",
                "AVSpeechSynthesizer is missing",
            ));
        }
        Ok(Self)
    }
}

static CURRENT: ActiveUtterance = ActiveUtterance::new();

fn event(utterance: *mut Object, event: SpeechEvent) {
    if let Some(id) = CURRENT.lookup(utterance as usize) {
        dispatch::Queue::main().exec_async(move || CURRENT.event(id, event));
    }
}

extern "C" fn did_start(_: &Object, _: Sel, _: *mut Object, utterance: *mut Object) {
    event(utterance, SpeechEvent::Started);
}

extern "C" fn will_speak(
    _: &Object,
    _: Sel,
    _: *mut Object,
    range: NSRange,
    utterance: *mut Object,
) {
    if let Some(end) = range.location.checked_add(range.length) {
        event(
            utterance,
            SpeechEvent::Word {
                start: range.location,
                end,
            },
        );
    }
}

extern "C" fn did_finish(_: &Object, _: Sel, _: *mut Object, utterance: *mut Object) {
    event(utterance, SpeechEvent::Finished);
}

extern "C" fn did_cancel(_: &Object, _: Sel, _: *mut Object, utterance: *mut Object) {
    event(utterance, SpeechEvent::Stopped);
}

/// The delegate class, declared once.
fn delegate_class() -> Option<&'static Class> {
    static CLASS: OnceLock<Option<&'static Class>> = OnceLock::new();
    *CLASS.get_or_init(|| {
        let mut decl = ClassDecl::new("FissionSpeechDelegate", class!(NSObject))?;
        if let Some(p) = Protocol::get("AVSpeechSynthesizerDelegate") {
            decl.add_protocol(p);
        }
        // SAFETY: The method signatures match AVSpeechSynthesizerDelegate.
        unsafe {
            decl.add_method(
                sel!(speechSynthesizer:didStartSpeechUtterance:),
                did_start as extern "C" fn(&Object, Sel, *mut Object, *mut Object),
            );
            decl.add_method(
                sel!(speechSynthesizer:willSpeakRangeOfSpeechString:utterance:),
                will_speak as extern "C" fn(&Object, Sel, *mut Object, NSRange, *mut Object),
            );
            decl.add_method(
                sel!(speechSynthesizer:didFinishSpeechUtterance:),
                did_finish as extern "C" fn(&Object, Sel, *mut Object, *mut Object),
            );
            decl.add_method(
                sel!(speechSynthesizer:didCancelSpeechUtterance:),
                did_cancel as extern "C" fn(&Object, Sel, *mut Object, *mut Object),
            );
        }
        Some(decl.register())
    })
}

/// Main queue only. AVSpeechSynthesizer holds its delegate weakly, so retain
/// the same +1 references for the process lifetime, not one per utterance.
unsafe fn synthesizer() -> *mut Object {
    static SYNTH: OnceLock<usize> = OnceLock::new();
    *SYNTH.get_or_init(|| unsafe {
        let Some(class) = delegate_class() else {
            return 0;
        };
        let synth: *mut Object = msg_send![class!(AVSpeechSynthesizer), new];
        if synth.is_null() {
            return 0;
        }
        let delegate: *mut Object = msg_send![class, new];
        if delegate.is_null() {
            let _: () = msg_send![synth, release];
            return 0;
        }
        let _: () = msg_send![synth, setDelegate: delegate];
        let supported: BOOL =
            msg_send![synth, respondsToSelector: sel!(setUsesApplicationAudioSession:)];
        if supported == YES {
            let _: () = msg_send![synth, setUsesApplicationAudioSession: YES];
        }
        synth as usize
    }) as *mut Object
}

unsafe fn stop_current(synth: *mut Object) {
    let _: BOOL = unsafe { msg_send![synth, stopSpeakingAtBoundary: 0isize] };
    CURRENT.stop();
}

unsafe fn ns_string(text: &str) -> *mut Object {
    let units: Vec<_> = text.encode_utf16().collect();
    // SAFETY: NSString copies the supplied code units (including embedded NULs).
    unsafe { msg_send![class!(NSString), stringWithCharacters: units.as_ptr() length: units.len()] }
}

impl SpeechHost for AppleSpeechHost {
    fn speak(
        &self,
        request: SpeechRequest,
        listener: SpeechListener,
    ) -> Result<SpeechUtteranceId, SpeechError> {
        let id = register(&request.text, listener)?;
        // Always enqueue, including from the main thread: a listener may
        // call speak or stop while an earlier command is still executing.
        dispatch::Queue::main().exec_async(move || unsafe {
            let synth = synthesizer();
            if synth.is_null() {
                deliver(id, SpeechEvent::Failed("speech engine unavailable".into()));
                return;
            }
            stop_current(synth);
            let text = ns_string(&request.text);
            let utterance: *mut Object =
                msg_send![class!(AVSpeechUtterance), speechUtteranceWithString: text];
            if utterance.is_null() {
                deliver(id, SpeechEvent::Failed("could not create utterance".into()));
                return;
            }
            // AVSpeechUtteranceDefaultSpeechRate is 0.5 on a 0-1 scale.
            let rate = (0.5 * effective_rate(request.rate)).clamp(0.0, 1.0);
            let _: () = msg_send![utterance, setRate: rate];
            let voice: *mut Object = match (&request.voice, &request.language) {
                (Some(v), _) => {
                    msg_send![class!(AVSpeechSynthesisVoice), voiceWithIdentifier: ns_string(v)]
                }
                (None, Some(l)) => {
                    msg_send![class!(AVSpeechSynthesisVoice), voiceWithLanguage: ns_string(l)]
                }
                (None, None) => std::ptr::null_mut(),
            };
            if !voice.is_null() {
                let _: () = msg_send![utterance, setVoice: voice];
            }
            CURRENT.set(utterance as usize, id);
            let _: () = msg_send![synth, speakUtterance: utterance];
        });
        Ok(id)
    }

    fn stop(&self) -> Result<(), SpeechError> {
        dispatch::Queue::main().exec_async(|| unsafe {
            let synth = synthesizer();
            if !synth.is_null() {
                stop_current(synth);
            }
        });
        Ok(())
    }
}
