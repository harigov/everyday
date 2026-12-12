//! The phone's own recogniser and voices (Android only).

use serde::{Deserialize, Serialize};
use serde_json::Value;
use tauri::Runtime;

use crate::{Error, NO_ARGS, Phone, Result};

/// Whether one half of speech works on this phone.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpeechAvailability {
    pub available: bool,
    /// Why not, as a short phrase without a full stop ("needs Android 13");
    /// none when it is available.
    #[serde(default)]
    pub reason: Option<String>,
}

/// What [`Phone::speech_status`] found.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpeechStatus {
    /// Recognising speech on the phone itself.
    pub hearing: SpeechAvailability,
    /// Speaking with a voice installed on the phone.
    pub speaking: SpeechAvailability,
}

/// One voice the phone can speak with without a network.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpeechVoice {
    /// What to pass back to [`Phone::speech_say`].
    pub id: String,
    /// Something a person can read ("English (United States) 2").
    pub name: String,
    /// BCP-47 ("en-US").
    pub language: String,
    /// The engine rates it as a high-quality voice.
    pub natural: bool,
}

/// One stretch of what was heard. Android gives no times: the stretch's
/// length is divided among the segments by how much each says, so they are
/// in order and fill it, but are only roughly where the words were.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpeechSegment {
    pub start_ms: i64,
    pub end_ms: i64,
    pub text: String,
}

/// What [`Phone::speech_say`] spoke: 16-bit mono samples at the engine's own
/// rate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpokenSamples {
    pub samples: Vec<i16>,
    pub sample_rate: u32,
}

#[derive(Deserialize)]
struct VoicesAnswer {
    #[serde(default)]
    voices: Vec<SpeechVoice>,
}

#[derive(Deserialize)]
struct HeardAnswer {
    #[serde(default)]
    segments: Vec<SpeechSegment>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SaidAnswer {
    pcm: String,
    sample_rate: u32,
}

/// 16-bit samples as base64 of their little-endian bytes, which is how audio
/// crosses to the native side.
fn samples_to_base64(samples: &[i16]) -> String {
    use base64::Engine as _;
    let mut bytes = Vec::with_capacity(samples.len() * 2);
    for sample in samples {
        bytes.extend_from_slice(&sample.to_le_bytes());
    }
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

/// The inverse of [`samples_to_base64`]; an odd number of bytes is not
/// 16-bit audio.
fn samples_from_base64(text: &str) -> Result<Vec<i16>> {
    use base64::Engine as _;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(text)
        .map_err(|e| Error::Native(format!("the phone's audio was not base64: {e}")))?;
    if bytes.len() % 2 != 0 {
        return Err(Error::Native("the phone's audio was not whole 16-bit samples".to_string()));
    }
    Ok(bytes.as_chunks::<2>().0.iter().map(|pair| i16::from_le_bytes(*pair)).collect())
}

impl<R: Runtime> Phone<R> {
    /// Whether the phone can recognise speech and speak on its own, each with
    /// a reason when it cannot. Android only: iPhones use the
    /// `jatayu-apple-speech` crate, so anywhere else this answers
    /// [`Error::Unsupported`].
    pub async fn speech_status(&self) -> Result<SpeechStatus> {
        self.run_android("speechStatus", NO_ARGS).await
    }

    /// The voices that speak without a network, the engine's default first.
    /// Android only (see [`Phone::speech_status`]).
    pub async fn speech_voices(&self) -> Result<Vec<SpeechVoice>> {
        let answer: VoicesAnswer = self.run_android("speechVoices", NO_ARGS).await?;
        Ok(answer.voices)
    }

    /// Fetch the on-device recogniser's language pack for `language` (the
    /// phone's own language when none) if it is missing. Answers once it is
    /// there or the download has started; says in words when the language
    /// cannot be recognised on the phone. Android only.
    pub async fn speech_prepare(&self, language: Option<&str>) -> Result<()> {
        let _: Value =
            self.run_android("speechPrepare", serde_json::json!({ "language": language })).await?;
        Ok(())
    }

    /// Recognise `samples` (16 kHz, mono, at most five minutes) on the phone,
    /// leaning towards the words in `expect`. Nothing said is an empty list,
    /// not an error. Android only.
    pub async fn speech_hear(
        &self,
        samples: &[i16],
        language: Option<&str>,
        expect: &[String],
    ) -> Result<Vec<SpeechSegment>> {
        let args = serde_json::json!({
            "pcm": samples_to_base64(samples),
            "language": language,
            "expect": expect,
        });
        let answer: HeardAnswer = self.run_android("speechHear", args).await?;
        Ok(answer.segments)
    }

    /// Speak `text` with `voice` (the engine's default when none, or when it
    /// is gone) at `speed` (1.0 is normal) and hand back the audio instead of
    /// playing it. Android only.
    pub async fn speech_say(
        &self,
        text: &str,
        voice: Option<&str>,
        speed: f32,
    ) -> Result<SpokenSamples> {
        let args = serde_json::json!({ "text": text, "voice": voice, "speed": speed });
        let answer: SaidAnswer = self.run_android("speechSay", args).await?;
        Ok(SpokenSamples {
            samples: samples_from_base64(&answer.pcm)?,
            sample_rate: answer.sample_rate,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn samples_survive_the_round_trip() {
        let samples = vec![0, 1, -1, i16::MAX, i16::MIN, 12_345, -23_456];
        assert_eq!(samples_from_base64(&samples_to_base64(&samples)).unwrap(), samples);
        assert!(samples_from_base64(&samples_to_base64(&[])).unwrap().is_empty());
    }

    #[test]
    fn samples_are_little_endian() {
        // 0x0102 then -2 (0xFFFE): bytes 02 01 FE FF.
        assert_eq!(samples_to_base64(&[0x0102, -2]), "AgH+/w==");
    }

    #[test]
    fn odd_or_broken_audio_is_refused() {
        assert!(matches!(samples_from_base64("AQID"), Err(Error::Native(_))));
        assert!(matches!(samples_from_base64("not base64!"), Err(Error::Native(_))));
    }

    #[test]
    fn answers_read_the_shapes_the_phone_sends() {
        let status: SpeechStatus = serde_json::from_str(
            r#"{"hearing":{"available":false,"reason":"needs Android 13"},"speaking":{"available":true,"reason":null}}"#,
        )
        .unwrap();
        assert!(!status.hearing.available);
        assert_eq!(status.hearing.reason.as_deref(), Some("needs Android 13"));
        assert!(status.speaking.available && status.speaking.reason.is_none());
        let heard: HeardAnswer =
            serde_json::from_str(r#"{"segments":[{"startMs":0,"endMs":900,"text":"hello"}]}"#)
                .unwrap();
        assert_eq!(heard.segments[0].end_ms, 900);
    }
}
