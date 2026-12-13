//! Portable text-to-speech messages. Platform engines, native handles and
//! callbacks stay in the shell, outside reducer state.

use serde::{Deserialize, Serialize};

/// What to say and how.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SpeechRequest {
    /// The nonempty text to speak.
    pub text: String,
    /// Speaking rate: 1.0 is the voice's normal rate, 0.5 half, 2.0 double.
    /// Native hosts use the normal rate for nonpositive or nonfinite values.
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

/// Progress of one utterance. Word timing depends on the platform and voice.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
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
    /// Stopped early by a stop request or a replacement utterance.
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
}

/// Identifies an utterance within this process. Not a persistent identifier.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SpeechUtteranceId(pub u64);

/// Why speech could not start or stop.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speech_messages_round_trip_without_carrying_a_native_handle_or_repeating_text() {
        let request = SpeechRequest::new("😀 café\0中文")
            .with_rate(0.75)
            .with_voice("v")
            .with_language("fr-FR");
        let encoded = serde_json::to_vec(&request).unwrap();
        assert_eq!(
            serde_json::from_slice::<SpeechRequest>(&encoded).unwrap(),
            request
        );

        let id = SpeechUtteranceId(42);
        let word = SpeechEvent::Word { start: 3, end: 7 };
        let encoded = serde_json::to_value((id, &word)).unwrap();
        assert_eq!(
            encoded,
            serde_json::json!([42, {"Word":{"start":3,"end":7}}])
        );
        assert_eq!(
            serde_json::from_value::<(SpeechUtteranceId, SpeechEvent)>(encoded).unwrap(),
            (id, word)
        );
        let error = SpeechError::unsupported("speak");
        let encoded = serde_json::to_vec(&error).unwrap();
        assert_eq!(
            serde_json::from_slice::<SpeechError>(&encoded).unwrap(),
            error
        );
    }

    #[test]
    fn only_finished_stopped_and_failed_end_an_utterance() {
        assert!(!SpeechEvent::Started.is_last());
        assert!(!SpeechEvent::Word { start: 1, end: 3 }.is_last());
        assert!(SpeechEvent::Finished.is_last());
        assert!(SpeechEvent::Stopped.is_last());
        assert!(SpeechEvent::Failed("engine unavailable".into()).is_last());
    }
}
