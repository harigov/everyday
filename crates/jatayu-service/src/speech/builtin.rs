//! The recogniser and voices that came with this device: Apple's on macOS
//! and iOS, Android's.
//!
//! They are the system's, reached through Swift or Kotlin, and this crate
//! knows nothing of any system. So the app that runs on one brings them: it
//! implements [`BuiltinSpeech`] for its platform and hands it over once, as
//! it starts ([`set`]). What is here turns that into the two shapes every
//! engine in [`crate::speech`] has -- a [`Transcriber`] and a
//! [`Synthesiser`] -- so that voice mode, dictation, meetings and Listen use
//! the device's as they use any other, and answers for a device that has
//! none.
//!
//! One per process, rather than per service: it is the device's, not a
//! vault's. A vault never names it either -- [`TranscriberConfig::Builtin`]
//! is only ever a device's own choice ([`DeviceSpeech`]).
//!
//! [`TranscriberConfig::Builtin`]: jatayu_core::speech::TranscriberConfig::Builtin
//! [`DeviceSpeech`]: jatayu_core::speech::DeviceSpeech

use std::sync::{Arc, RwLock};

use serde::{Deserialize, Serialize};

use crate::error::{CommandError, CommandResult, codes};
use crate::speech::script;
use crate::speech::synth::{Speech, Synthesiser};
use crate::speech::transcribe::{BoxFuture, Hints, Limits, RawSegment, SpeechChunk, Transcriber};

/// What this device's own engines can do, and the two of them.
///
/// Both take everything at once and answer when done, as every engine here
/// does: a recogniser that streams is fed the whole stretch and waited for.
pub trait BuiltinSpeech: Send + Sync {
    /// Whether it can hear here and now, and if not, why not in words a
    /// person can act on ("needs macOS 26").
    fn hearing(&self) -> Availability;

    /// Whether it can speak here and now.
    fn speaking(&self) -> Availability;

    /// The voices to choose from, the one the device speaks with first.
    fn voices(&self) -> BoxFuture<'_, CommandResult<Vec<BuiltinVoice>>>;

    /// Get ready to hear `language`: have the system fetch what it needs for
    /// it, when it has not. Asked when the device's recogniser is chosen, so
    /// that the first thing said to it does not wait for a download.
    fn prepare<'a>(&'a self, language: Option<&'a str>) -> BoxFuture<'a, CommandResult<()>>;

    /// What was said in `samples`, 16 kHz mono, in `language` (a BCP-47
    /// tag) or the device's own when `None`. `expect` is words likely to come
    /// up -- names mostly -- for a recogniser that can be told.
    ///
    /// Language models a recogniser needs are fetched by the system, which may
    /// make the first call for a language slow.
    fn hear<'a>(
        &'a self,
        samples: &'a [i16],
        language: Option<&'a str>,
        expect: &'a [String],
    ) -> BoxFuture<'a, CommandResult<Vec<BuiltinSegment>>>;

    /// `text` in `voice` ([`BuiltinVoice::id`]), or the device's own voice
    /// when `None` or gone, at `speed` times its own pace.
    fn say<'a>(
        &'a self,
        text: &'a str,
        voice: Option<&'a str>,
        speed: f32,
    ) -> BoxFuture<'a, CommandResult<Speech>>;
}

/// Whether one of the device's engines can be used, for the settings page
/// and for the refusal when it cannot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Availability {
    pub available: bool,
    /// Why not, when not: a sentence without a full stop.
    pub reason: Option<String>,
}

impl Availability {
    pub fn yes() -> Self {
        Self { available: true, reason: None }
    }

    pub fn no(reason: impl Into<String>) -> Self {
        Self { available: false, reason: Some(reason.into()) }
    }
}

/// A voice the device has.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BuiltinVoice {
    /// The system's own name for it, as [`SynthesiserConfig::Builtin`] keeps.
    ///
    /// [`SynthesiserConfig::Builtin`]: jatayu_core::speech::SynthesiserConfig::Builtin
    pub id: String,
    /// What a person calls it: "Ava".
    pub name: String,
    /// A BCP-47 tag: `en-US`.
    pub language: String,
    /// A natural-sounding voice, as the system grades its own ("Enhanced",
    /// "Premium"), rather than the plain one every device has.
    pub natural: bool,
}

/// A stretch of speech the device's recogniser heard: times in milliseconds
/// from the start of the audio it was given.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BuiltinSegment {
    pub start_ms: u64,
    pub end_ms: u64,
    pub text: String,
}

static ENGINES: RwLock<Option<Arc<dyn BuiltinSpeech>>> = RwLock::new(None);

/// This device's engines, handed over by the app as it starts.
pub fn set(engines: Arc<dyn BuiltinSpeech>) {
    *ENGINES.write().unwrap_or_else(|e| e.into_inner()) = Some(engines);
}

/// This device's engines, when the app brought any.
pub fn engines() -> Option<Arc<dyn BuiltinSpeech>> {
    ENGINES.read().unwrap_or_else(|e| e.into_inner()).clone()
}

/// What to say when there are no engines at all: a Linux or Windows
/// computer, or a server.
const NONE_HERE: &str = "this device has no speech recognition or voices of its own";

/// Whether this device can hear and speak with its own engines.
pub fn availability() -> (Availability, Availability) {
    match engines() {
        Some(e) => (e.hearing(), e.speaking()),
        None => (Availability::no(NONE_HERE), Availability::no(NONE_HERE)),
    }
}

/// `engines` for `hearing` (or speaking), or why they cannot be used.
fn usable(
    engines: Option<Arc<dyn BuiltinSpeech>>,
    hearing: bool,
) -> CommandResult<Arc<dyn BuiltinSpeech>> {
    let Some(engines) = engines else {
        return Err(CommandError::new(codes::UNSUPPORTED, NONE_HERE));
    };
    let can = if hearing { engines.hearing() } else { engines.speaking() };
    if can.available {
        Ok(engines)
    } else {
        let why = can.reason.unwrap_or_else(|| "it is not available".into());
        Err(CommandError::new(codes::UNSUPPORTED, format!("this device's own speech: {why}")))
    }
}

/// This device's recogniser, as a [`Transcriber`].
pub(crate) fn transcriber() -> CommandResult<Box<dyn Transcriber>> {
    transcriber_of(engines())
}

/// [`transcriber`], for a device's `engines`: this one's, or those of one
/// connected from elsewhere ([`ClientSpeech`](super::access::ClientSpeech)).
pub(crate) fn transcriber_of(
    engines: Option<Arc<dyn BuiltinSpeech>>,
) -> CommandResult<Box<dyn Transcriber>> {
    Ok(Box::new(BuiltinTranscriber { engines: usable(engines, true)? }))
}

struct BuiltinTranscriber {
    engines: Arc<dyn BuiltinSpeech>,
}

impl Transcriber for BuiltinTranscriber {
    /// Nothing is uploaded, so only time bounds a request: pieces short
    /// enough that a meeting's notes show progress, and long enough that few
    /// words are cut at a join.
    fn limits(&self) -> Limits {
        Limits { max_bytes: usize::MAX, max_seconds: 5 * 60 }
    }

    /// None of the systems' recognisers tells speakers apart.
    fn diarises(&self) -> bool {
        false
    }

    fn transcribe<'a>(
        &'a self,
        chunk: &'a SpeechChunk,
        hints: &'a Hints,
    ) -> BoxFuture<'a, CommandResult<Vec<RawSegment>>> {
        Box::pin(async move {
            let heard = self
                .engines
                .hear(&chunk.samples, hints.language.as_deref(), &hints.boosted)
                .await?;
            Ok(heard
                .into_iter()
                .filter(|s| !s.text.trim().is_empty())
                .map(|s| RawSegment {
                    start_ms: s.start_ms,
                    end_ms: s.end_ms.max(s.start_ms),
                    text: s.text,
                    speaker_hint: None,
                    no_speech_prob: None,
                    avg_logprob: None,
                })
                .collect())
        })
    }
}

/// One of this device's voices, as a [`Synthesiser`].
pub(crate) fn synthesiser(
    voice: Option<String>,
    speed: f32,
) -> CommandResult<Arc<dyn Synthesiser>> {
    synthesiser_of(engines(), voice, speed)
}

/// [`synthesiser`], for a device's `engines`, as [`transcriber_of`].
pub(crate) fn synthesiser_of(
    engines: Option<Arc<dyn BuiltinSpeech>>,
    voice: Option<String>,
    speed: f32,
) -> CommandResult<Arc<dyn Synthesiser>> {
    Ok(Arc::new(BuiltinSynthesiser { engines: usable(engines, false)?, voice, speed }))
}

struct BuiltinSynthesiser {
    engines: Arc<dyn BuiltinSpeech>,
    voice: Option<String>,
    speed: f32,
}

impl Synthesiser for BuiltinSynthesiser {
    fn synthesise<'a>(&'a self, text: &'a str) -> BoxFuture<'a, CommandResult<Speech>> {
        // These read what they are given as it is written, so a word marked with
        // how it is said is handed over as its respelling.
        Box::pin(async move {
            let text = script::as_read(text);
            self.engines.say(&text, self.voice.as_deref(), self.speed).await
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Hears nothing but what it was told to, and says `text` as that many
    /// samples.
    struct Fake {
        hearing: Availability,
    }

    impl BuiltinSpeech for Fake {
        fn hearing(&self) -> Availability {
            self.hearing.clone()
        }
        fn speaking(&self) -> Availability {
            Availability::yes()
        }
        fn voices(&self) -> BoxFuture<'_, CommandResult<Vec<BuiltinVoice>>> {
            Box::pin(async { Ok(Vec::new()) })
        }
        fn prepare<'a>(&'a self, _language: Option<&'a str>) -> BoxFuture<'a, CommandResult<()>> {
            Box::pin(async { Ok(()) })
        }
        fn hear<'a>(
            &'a self,
            samples: &'a [i16],
            language: Option<&'a str>,
            expect: &'a [String],
        ) -> BoxFuture<'a, CommandResult<Vec<BuiltinSegment>>> {
            let words =
                format!("{} {} {}", samples.len(), language.unwrap_or("-"), expect.join(","));
            Box::pin(async move {
                Ok(vec![
                    BuiltinSegment { start_ms: 0, end_ms: 900, text: words },
                    BuiltinSegment { start_ms: 900, end_ms: 900, text: "  ".into() },
                ])
            })
        }
        fn say<'a>(
            &'a self,
            text: &'a str,
            voice: Option<&'a str>,
            speed: f32,
        ) -> BoxFuture<'a, CommandResult<Speech>> {
            assert_eq!((voice, speed), (Some("ava"), 1.5));
            let samples = vec![0; text.len()];
            Box::pin(async move { Ok(Speech { samples, sample_rate: 22_050 }) })
        }
    }

    /// One test, because the engines are one per process: what the device
    /// hears and says comes through the two shapes, and a device that cannot
    /// hear says why.
    #[tokio::test]
    async fn the_devices_engines_answer_as_any_other_and_say_why_when_they_cannot() {
        assert_eq!(transcriber().err().unwrap().code, codes::UNSUPPORTED, "none brought yet");

        set(Arc::new(Fake { hearing: Availability::yes() }));
        let heard = transcriber()
            .unwrap()
            .transcribe(
                &SpeechChunk { samples: vec![0; 160], offset_ms: 0, scope: 0 },
                &Hints {
                    language: Some("en-GB".into()),
                    prompt: "ignored".into(),
                    boosted: vec!["Siobhan".into()],
                },
            )
            .await
            .unwrap();
        assert_eq!(heard.len(), 1, "an empty stretch is nothing said");
        assert_eq!(heard[0].text, "160 en-GB Siobhan");
        let said = synthesiser(Some("ava".into()), 1.5).unwrap().synthesise("hello").await;
        assert_eq!(said.unwrap().samples.len(), 5);

        set(Arc::new(Fake { hearing: Availability::no("needs macOS 26") }));
        let refused = transcriber().err().unwrap();
        assert!(refused.message.contains("needs macOS 26"), "{}", refused.message);
        assert!(synthesiser(None, 1.0).is_ok(), "speaking is asked separately");
    }
}
