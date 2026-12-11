//! The speech recogniser and voices that macOS and iOS come with.
//!
//! The recogniser is the one macOS 26 and iOS 26 brought (`SpeechAnalyzer`),
//! which runs on the device and is reached from Swift alone; the voices are
//! `AVSpeechSynthesizer`'s, the system's own and any the person downloaded in
//! its settings. Both through the Swift package in `swift/`, which exports a
//! few C functions (`swift/Sources/Exports.swift`).
//!
//! Nothing leaves the device, and nothing is played or recorded here: audio
//! comes in and goes out as samples. The main thread has to be running its
//! run loop -- an app's is -- for [`say`] to answer.
//!
//! Empty on every other system, but for the reading of what Swift answers,
//! which is tested everywhere.

#[cfg(any(target_os = "macos", target_os = "ios"))]
mod swift;
#[cfg(any(target_os = "macos", target_os = "ios"))]
pub use swift::{hear, prepare, say, status, voices};

use serde::Deserialize;

/// Whether the recogniser or the voices can be used here and now.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Availability {
    pub available: bool,
    /// Why not, as a phrase without a full stop: "needs macOS 26".
    #[serde(default)]
    pub reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Status {
    pub hearing: Availability,
    pub speaking: Availability,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Voice {
    /// The system's name for it, to hand back to [`say`].
    pub id: String,
    pub name: String,
    /// BCP-47: "en-GB".
    pub language: String,
    /// One of the better ones ("Enhanced", "Premium").
    pub natural: bool,
}

/// A stretch of what was heard: times from the start of the audio.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Segment {
    pub start_ms: u64,
    pub end_ms: u64,
    pub text: String,
}

/// What was said: mono.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Said {
    pub samples: Vec<i16>,
    pub sample_rate: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    /// This device cannot do it at all: a system too old, a language Apple's
    /// recogniser does not know.
    #[error("{0}")]
    Unsupported(String),
    #[error("{0}")]
    Failed(String),
}

pub type Result<T> = std::result::Result<T, Error>;

/// The JSON every call answers with.
#[derive(Deserialize)]
#[serde(untagged)]
enum Answer<T> {
    Ok {
        ok: T,
    },
    Failed {
        failed: String,
        #[serde(default)]
        unsupported: bool,
    },
}

/// What Swift answered, read.
#[cfg_attr(not(any(target_os = "macos", target_os = "ios", test)), allow(dead_code))]
fn read<T: serde::de::DeserializeOwned>(json: &str) -> Result<T> {
    match serde_json::from_str(json) {
        Ok(Answer::Ok { ok }) => Ok(ok),
        Ok(Answer::Failed { failed, unsupported: true }) => Err(Error::Unsupported(failed)),
        Ok(Answer::Failed { failed, unsupported: false }) => Err(Error::Failed(failed)),
        Err(e) => Err(Error::Failed(format!("the system's speech answered oddly: {e}"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_is_what_was_asked_for_or_why_not() {
        let status: Status = read(
            r#"{"ok":{"hearing":{"available":false,"reason":"needs macOS 26"},"speaking":{"available":true}}}"#,
        )
        .unwrap();
        assert_eq!(status.hearing.reason.as_deref(), Some("needs macOS 26"));
        assert!(status.speaking.available);
        let heard: Vec<Segment> =
            read(r#"{"ok":[{"startMs":120,"endMs":900,"text":"hello"}]}"#).unwrap();
        assert_eq!(heard, [Segment { start_ms: 120, end_ms: 900, text: "hello".into() }]);
        assert_eq!(
            read::<Vec<Voice>>(r#"{"failed":"needs iOS 26","unsupported":true}"#).unwrap_err(),
            Error::Unsupported("needs iOS 26".into())
        );
        assert_eq!(
            read::<Vec<Voice>>(r#"{"failed":"it stopped"}"#).unwrap_err(),
            Error::Failed("it stopped".into())
        );
        assert!(matches!(read::<Vec<Voice>>("not json"), Err(Error::Failed(_))));
    }
}
