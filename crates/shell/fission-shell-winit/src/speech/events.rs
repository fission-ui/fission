//! Native commands and engine callbacks are serialized by the platform main
//! queue. Calls to speak can originate on any thread, including a listener.
use super::{SpeechError, SpeechEvent, SpeechListener, SpeechUtteranceId};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

pub(super) fn effective_rate(rate: f32) -> f32 {
    if rate.is_finite() && rate > 0.0 {
        rate
    } else {
        1.0
    }
}

/// The helper's numeric event format is not part of the portable API.
#[cfg(any(target_os = "android", test))]
pub(super) fn android_event(
    kind: i32,
    start: i32,
    end: i32,
    message: Option<String>,
) -> Option<SpeechEvent> {
    Some(match kind {
        0 => SpeechEvent::Started,
        1 if start >= 0 && end > start => SpeechEvent::Word {
            start: start as usize,
            end: end as usize,
        },
        2 => SpeechEvent::Finished,
        3 => SpeechEvent::Stopped,
        4 => SpeechEvent::Failed(message.unwrap_or_else(|| "speech failed".into())),
        _ => return None,
    })
}

struct Pending {
    callback: SpeechListener,
    len: usize,
    // Invalid UTF-16 boundaries. Avoid retaining the text or rescanning it per word.
    low_surrogates: Vec<usize>,
}

impl Pending {
    fn accepts(&self, event: &SpeechEvent) -> bool {
        let SpeechEvent::Word { start, end } = event else {
            return true;
        };
        start < end
            && *end <= self.len
            && self.low_surrogates.binary_search(start).is_err()
            && self.low_surrogates.binary_search(end).is_err()
    }
}

fn listeners() -> &'static Mutex<HashMap<SpeechUtteranceId, Arc<Pending>>> {
    static LISTENERS: OnceLock<Mutex<HashMap<SpeechUtteranceId, Arc<Pending>>>> = OnceLock::new();
    LISTENERS.get_or_init(Default::default)
}

pub(super) fn register(
    text: &str,
    callback: SpeechListener,
) -> Result<SpeechUtteranceId, SpeechError> {
    if text.is_empty() {
        return Err(SpeechError::new("platform", "cannot speak empty text"));
    }
    let mut len = 0;
    let mut low_surrogates = Vec::new();
    for unit in text.encode_utf16() {
        if (0xdc00..=0xdfff).contains(&unit) {
            low_surrogates.push(len);
        }
        len += 1;
    }
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let id = SpeechUtteranceId(NEXT.fetch_add(1, Ordering::Relaxed));
    let pending = Arc::new(Pending {
        callback,
        len,
        low_surrogates,
    });
    listeners().lock().unwrap().insert(id, pending);
    Ok(id)
}

#[cfg(any(target_os = "android", test))]
pub(super) fn abandon(id: SpeechUtteranceId) {
    // Drop captures outside the lock, just as on normal completion.
    let _removed = listeners().lock().unwrap().remove(&id);
}

pub(super) fn deliver(id: SpeechUtteranceId, event: SpeechEvent) {
    let pending = {
        let mut map = listeners().lock().unwrap();
        if event.is_last() {
            map.remove(&id)
        } else {
            map.get(&id).cloned()
        }
    };
    if let Some(pending) = pending.filter(|pending| pending.accepts(&event)) {
        // Application code must not unwind through JNI or an Objective-C callback.
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
            (pending.callback)(event);
        }));
    }
}

/// AVSpeechSynthesizer reports object identity, not our utterance ID. Capture
/// the ID while the delegate argument is alive, then dispatch by ID only.
#[cfg(any(target_os = "ios", test))]
pub(super) struct ActiveUtterance(Mutex<Option<(usize, SpeechUtteranceId)>>);

#[cfg(any(target_os = "ios", test))]
impl ActiveUtterance {
    pub(super) const fn new() -> Self {
        Self(Mutex::new(None))
    }

    pub(super) fn set(&self, address: usize, id: SpeechUtteranceId) {
        *self.0.lock().unwrap() = Some((address, id));
    }

    pub(super) fn lookup(&self, address: usize) -> Option<SpeechUtteranceId> {
        self.0
            .lock()
            .unwrap()
            .filter(|(ptr, _)| *ptr == address)
            .map(|(_, id)| id)
    }

    pub(super) fn event(&self, id: SpeechUtteranceId, event: SpeechEvent) {
        {
            let mut active = self.0.lock().unwrap();
            if !active.is_some_and(|(_, current)| current == id) {
                return;
            }
            if event.is_last() {
                *active = None;
            }
        }
        deliver(id, event);
    }

    pub(super) fn stop(&self) {
        // didCancel is not sent for an utterance that has not started yet.
        let previous = self.0.lock().unwrap().take();
        if let Some((_, id)) = previous {
            deliver(id, SpeechEvent::Stopped);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::{channel, Receiver, TryRecvError};

    fn listen(text: &str) -> (SpeechUtteranceId, Receiver<SpeechEvent>) {
        let (tx, rx) = channel();
        let id = register(text, Box::new(move |event| tx.send(event).unwrap())).unwrap();
        (id, rx)
    }

    #[test]
    fn word_offsets_are_utf16_boundaries_not_utf8_bytes_or_scalars() {
        let (id, rx) = listen("a😀é\0中");
        // The emoji spans code units 1..3 and the text has six units.
        for (start, end) in [(1, 2), (2, 4), (0, 7), (0, usize::MAX), (3, 3), (4, 3)] {
            deliver(id, SpeechEvent::Word { start, end });
        }
        assert_eq!(rx.try_recv(), Err(TryRecvError::Empty));
        for (start, end) in [(1, 3), (3, 4), (5, 6)] {
            let word = SpeechEvent::Word { start, end };
            deliver(id, word.clone());
            assert_eq!(rx.try_recv(), Ok(word));
        }
        deliver(id, SpeechEvent::Finished);
        assert_eq!(rx.try_recv(), Ok(SpeechEvent::Finished));
        assert_eq!(rx.try_recv(), Err(TryRecvError::Disconnected));
    }

    #[test]
    fn replacing_an_utterance_cannot_mix_word_highlights_or_completions() {
        let active = ActiveUtterance::new();
        let (old, first) = listen("go 😀go");
        active.set(1, old);
        active.event(old, SpeechEvent::Started);
        active.event(old, SpeechEvent::Word { start: 0, end: 2 });
        active.stop();
        let (new, second) = listen("go 😀go");
        active.set(2, new);
        active.event(new, SpeechEvent::Started);
        for id in [old, new] {
            for (start, end) in [(0, 2), (3, 7)] {
                active.event(id, SpeechEvent::Word { start, end });
            }
            active.event(id, SpeechEvent::Finished);
        }
        active.event(new, SpeechEvent::Stopped);
        assert_eq!(
            first.try_iter().collect::<Vec<_>>(),
            [
                SpeechEvent::Started,
                SpeechEvent::Word { start: 0, end: 2 },
                SpeechEvent::Stopped
            ]
        );
        assert_eq!(
            second.try_iter().collect::<Vec<_>>(),
            [
                SpeechEvent::Started,
                SpeechEvent::Word { start: 0, end: 2 },
                SpeechEvent::Word { start: 3, end: 7 },
                SpeechEvent::Finished
            ]
        );
        assert_eq!(first.try_recv(), Err(TryRecvError::Disconnected));
        assert_eq!(second.try_recv(), Err(TryRecvError::Disconnected));
    }

    #[test]
    fn stop_before_start_releases_listener_even_without_a_delegate_callback() {
        let active = ActiveUtterance::new();
        let (first, original) = listen("first");
        active.set(42, first);
        let queued = active.lookup(42).unwrap();
        active.stop();
        assert_eq!(original.try_recv(), Ok(SpeechEvent::Stopped));
        assert_eq!(original.try_recv(), Err(TryRecvError::Disconnected));
        assert_eq!(active.lookup(42), None);

        // A late delegate event cannot finish a replacement, even at a reused address.
        let (second, replacement) = listen("next");
        active.set(42, second);
        active.event(queued, SpeechEvent::Finished);
        assert_eq!(active.lookup(42), Some(second));
        assert_eq!(replacement.try_recv(), Err(TryRecvError::Empty));
        active.event(second, SpeechEvent::Started);
        active.event(second, SpeechEvent::Finished);
        active.stop();
        assert_eq!(replacement.try_recv(), Ok(SpeechEvent::Started));
        assert_eq!(replacement.try_recv(), Ok(SpeechEvent::Finished));
        assert_eq!(replacement.try_recv(), Err(TryRecvError::Disconnected));
    }

    #[test]
    fn rejection_and_engine_failure_release_only_their_own_listener() {
        assert!(register("", Box::new(|_| panic!("empty request was delivered"))).is_err());
        let (first, original) = listen("first");
        let (second, replacement) = listen("next");
        abandon(first);
        deliver(first, SpeechEvent::Started);
        assert_eq!(original.try_recv(), Err(TryRecvError::Disconnected));
        let failure = SpeechEvent::Failed("no engine".into());
        deliver(second, failure.clone());
        deliver(second, SpeechEvent::Finished);
        assert_eq!(replacement.try_recv(), Ok(failure));
        assert_eq!(replacement.try_recv(), Err(TryRecvError::Disconnected));
    }

    #[test]
    fn a_terminal_callback_can_reenter_speech() {
        let (tx, rx) = channel();
        let first = register("first", Box::new(move |_| tx.send(listen("next")).unwrap())).unwrap();
        deliver(first, SpeechEvent::Stopped);
        let (next, events) = rx.try_recv().unwrap();
        deliver(next, SpeechEvent::Finished);
        assert_eq!(events.try_recv(), Ok(SpeechEvent::Finished));
    }
}
