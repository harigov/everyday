//! From one stretch of speech to its words.
//!
//! The configured speech model, the one meeting notes use, handed one finished
//! utterance at a time: whatever a detector has cut from a stream, a spoken
//! command, a dictated sentence, a turn in a conversation. Two differences from
//! transcribing a recording:
//!
//! - **The detector has already cut it.** A recogniser on this computer is
//!   called directly rather than through `LocalTranscriber`, which runs voice
//!   detection over its chunk again and, over an utterance as short as "yes",
//!   can decide there was nothing in it.
//! - **The words to expect come from the listener.** A recording's are its
//!   invite's; an utterance's are whatever it is listened to for -- the
//!   assistant's names, the day's people ([`super::expect`]). What a
//!   recogniser writes over near-silence ("Thank you.", "[Music]"), and those
//!   words read back, still go through [`hallucination::clean_line`], since a
//!   breath or a chair creaking is what ends up here as often as speech.
//! - **What it was told is never handed on as what was said.** Qwen3-ASR,
//!   given a clip it could not make out, has written its whole prompt --
//!   "Sam talks to Jatayu. Coming up: Dentist." -- in the place of the
//!   words, over audio loud enough to pass for speech, and the conversation
//!   showed it as the person's turn. A recogniser that read its prompt and
//!   wrote it back over clear sound ([`Expected::read_back_in`]) hears the
//!   utterance again told nothing ([`Heard::Again`]). Over near-silence the
//!   faint-audio rule above stands: a line that is the prompt and nothing
//!   else goes, and the rest of what was written stays.
//!
//! Utterances heard in a stream are handed here by [`super::live`], one at a
//! time and in order; this module does not care where they came from.

use super::expect::ExpectedWords;
use super::pcm;
use super::transcribe::BoxFuture;
use crate::error::CommandResult;
#[cfg(not(feature = "speech"))]
use crate::error::{CommandError, codes};
use crate::speech::transcribe::{Hints, RawSegment, SpeechChunk, Transcriber, is_faint};
use jatayu_core::meeting::hallucination;
use jatayu_core::speech::words::Expected;
use jatayu_core::speech::{SpeechAccess, TranscriberConfig};
use std::sync::Arc;

/// Shorter than this, in milliseconds, is a click, not words: nobody is asked.
const MIN_UTTERANCE_MS: u64 = 200;

/// What was said in one utterance, and how sure the recogniser was of it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct HeardWords {
    /// The words, as [`UtteranceTranscriber::hear`] gives them. Empty when
    /// nothing was said.
    pub text: String,
    /// How sure the recogniser was of `text`, as a probability from 0 to 1,
    /// when it says: Parakeet on this computer, and a Whisper-compatible
    /// server that sends its `avg_logprob`. `None` is not known -- every other
    /// recogniser, and no words -- and never means "unsure". Each recogniser
    /// has its own scale.
    pub confidence: Option<f32>,
}

/// Turns one finished utterance into text. Empty when nothing was said.
pub trait UtteranceTranscriber: Send + Sync {
    fn hear<'a>(&'a self, samples: &'a [i16]) -> BoxFuture<'a, CommandResult<String>>;

    /// [`Self::hear`], with how sure the recogniser was of the words: for a
    /// caller that weighs them before passing them on (a spoken turn, see
    /// `Turn::spoken_confidence`). The words are the ones `hear` gives.
    ///
    /// By default `hear`'s words with no figure, so that a transcriber that
    /// cannot say -- and every test fake -- needs nothing more: not knowing is
    /// not being unsure.
    fn hear_scored<'a>(&'a self, samples: &'a [i16]) -> BoxFuture<'a, CommandResult<HeardWords>> {
        Box::pin(async move {
            let text = self.hear(samples).await?;
            Ok(HeardWords { text, confidence: None })
        })
    }

    /// Start getting ready to hear, in the background, for a caller that is
    /// about to listen: the words to expect are gathered, and a recogniser on
    /// this computer starts loading, which takes seconds. Must be called on a
    /// Tokio runtime.
    fn warm(&self) {}
}

/// The configured speech model, as a [`UtteranceTranscriber`] told to expect
/// `words`.
///
/// Fails when the choice cannot be built into one: a remote model without its
/// key, or a recogniser on this computer in a build without local speech.
pub fn build(
    access: SpeechAccess,
    words: Arc<ExpectedWords>,
) -> CommandResult<Arc<dyn UtteranceTranscriber>> {
    let language = access.config.language.clone();
    let local = match &access.config.transcriber {
        TranscriberConfig::Local { model } => Some(*model),
        _ => None,
    };
    match local {
        Some(model) => local_utterances(model, language, words),
        None => {
            if access.config.transcriber == TranscriberConfig::Builtin {
                let transcriber = crate::speech::builtin::transcriber()?;
                return Ok(told_words(transcriber, language, words));
            }
            // Through the builder that counts a shared model's use against
            // the person it is for.
            let transcriber = crate::speech::transcribe::build_transcriber_for(access)?;
            Ok(Arc::new(WholeUtterances {
                transcriber: Arc::from(transcriber),
                language,
                words,
                reads_prompt: true,
            }))
        }
    }
}

/// `transcriber`, a device's own ([`crate::speech::builtin`]), as a
/// [`UtteranceTranscriber`] told to expect `words` -- as words to listen for
/// rather than a prompt it could write back.
pub(crate) fn told_words(
    transcriber: Box<dyn Transcriber>,
    language: Option<String>,
    words: Arc<ExpectedWords>,
) -> Arc<dyn UtteranceTranscriber> {
    Arc::new(WholeUtterances {
        transcriber: Arc::from(transcriber),
        language,
        words,
        reads_prompt: false,
    })
}

#[cfg(feature = "speech")]
fn local_utterances(
    model: jatayu_core::speech::LocalModel,
    language: Option<String>,
    words: Arc<ExpectedWords>,
) -> CommandResult<Arc<dyn UtteranceTranscriber>> {
    Ok(Arc::new(LocalUtterances { model, language, words, warming: std::sync::Mutex::new(None) }))
}

#[cfg(not(feature = "speech"))]
fn local_utterances(
    _model: jatayu_core::speech::LocalModel,
    _language: Option<String>,
    _words: Arc<ExpectedWords>,
) -> CommandResult<Arc<dyn UtteranceTranscriber>> {
    Err(CommandError::new(codes::UNSUPPORTED, "this build does not include local speech"))
}

/// Whether `samples` is too short to ask anybody about.
fn too_short(samples: &[i16]) -> bool {
    pcm::duration_ms(samples.len()) < MIN_UTTERANCE_MS
}

/// Whether the turn held almost no clearly loud sound. The noise floor is the
/// turn's own: its quietest tenth, which holds the pause the detector waited
/// out at the end.
fn faint(samples: &[i16]) -> bool {
    is_faint(samples, hallucination::noise_floor(samples))
}

/// What was said, from what a recogniser told to expect `prompt` returned for
/// it: every line that survives [`RawSegment::cleaned`], in order, as one line
/// of words. Empty when nothing did.
///
/// The prompt is cleaned against only when the recogniser read it
/// (`read_prompt`) and the audio was faint: a read-back is what a recogniser
/// writes over near-silence. An utterance the detector heard clearly is
/// somebody talking, and its words stay even when they are the prompt's --
/// "Cancel the design review with Acme" while that review is coming up, or
/// "Karla: start a timer" with the assistant's name in front like a label. A
/// recogniser that was only told words to boost (Parakeet) cannot read
/// anything back at all.
fn words(segments: &[RawSegment], prompt: &str, read_prompt: bool, quiet: bool) -> String {
    let lines: Vec<String> =
        kept(segments, prompt, read_prompt, quiet).map(|(_, line)| line).collect();
    lines.join(" ").split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Each of `segments` that survives [`RawSegment::cleaned`], with the line it
/// became, in order. The prompt is cleaned against as [`words`] says.
fn kept<'a>(
    segments: &'a [RawSegment],
    prompt: &'a str,
    read_prompt: bool,
    quiet: bool,
) -> impl Iterator<Item = (&'a RawSegment, String)> + 'a {
    let prompt = if read_prompt && quiet { prompt } else { "" };
    segments.iter().filter_map(move |segment| Some((segment, segment.cleaned(prompt, quiet)?)))
}

/// How sure a server was of what [`words`] keeps of `segments`, from 0 to 1:
/// each kept segment's `avg_logprob` (Whisper's own figure, which a
/// Whisper-compatible server sends with `verbose_json`) made a probability,
/// weighted by how long the segment is. A segment that was dropped -- a
/// noise tag, a line made up over silence -- says nothing about the words
/// that stayed, and nor does one without the figure. `None` when no kept
/// segment has it: Gemini, the `gpt-4o` models, and nothing heard.
fn sureness(segments: &[RawSegment], prompt: &str, read_prompt: bool, quiet: bool) -> Option<f32> {
    let mut weighted = 0.0_f64;
    let mut total = 0.0_f64;
    for (segment, _) in kept(segments, prompt, read_prompt, quiet) {
        let Some(logprob) = segment.avg_logprob.filter(|l| !l.is_nan()) else { continue };
        // A segment without a length (a server that sent no times) still
        // counts, as the shortest there could be.
        let weight = segment.end_ms.saturating_sub(segment.start_ms).max(1) as f64;
        weighted += weight * f64::from(logprob).exp().clamp(0.0, 1.0);
        total += weight;
    }
    if total <= 0.0 {
        return None;
    }
    Some((weighted / total) as f32)
}

/// What to do with what a recogniser that read its prompt wrote for an
/// utterance. See this module's doc.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Heard {
    /// Kept, and cleaned as usual.
    Words,
    /// The prompt read back over clear sound: hear it again told nothing,
    /// and keep that -- or, should that fail, what was first written.
    Again,
}

/// What to do with `text`, written for audio that was `quiet` or not by a
/// recogniser told to expect `expected`. Over near-silence a read-back is
/// [`words`]' to clean: heard again told nothing, a breath is as likely to
/// come back as something made up.
fn judge(text: &str, expected: &Expected, quiet: bool) -> Heard {
    if !quiet && expected.read_back_in(text) { Heard::Again } else { Heard::Words }
}

/// The words `words` says to expect now, read off the runtime.
async fn expecting(words: &Arc<ExpectedWords>) -> CommandResult<Arc<Expected>> {
    let words = words.clone();
    crate::service::blocking(move || Ok(words.current())).await
}

/// Start gathering the words to expect in the background, so the first
/// utterance does not wait on the vault for them.
fn gather_early(words: &Arc<ExpectedWords>) {
    let words = words.clone();
    tokio::task::spawn_blocking(move || drop(words.current()));
}

/// A recogniser that is handed an utterance whole and answers with what was
/// said: a service somewhere -- OpenAI's, Google's or a compatible server's --
/// or the one this device came with.
struct WholeUtterances {
    transcriber: Arc<dyn Transcriber>,
    language: Option<String>,
    words: Arc<ExpectedWords>,
    /// Whether it is sent the prompt, as a service is, and so might write it
    /// back. One only told words to listen for cannot.
    reads_prompt: bool,
}

impl WholeUtterances {
    async fn hear_whole(&self, samples: &[i16]) -> CommandResult<HeardWords> {
        if too_short(samples) {
            return Ok(HeardWords::default());
        }
        let expected = expecting(&self.words).await?;
        let quiet = faint(samples);
        let chunk = SpeechChunk { samples: samples.to_vec(), offset_ms: 0, scope: 0 };
        let mut hints = Hints::new(self.language.clone(), (*expected).clone());
        let mut segments = self.transcriber.transcribe(&chunk, &hints).await?;
        segments.sort_by_key(|segment| segment.start_ms);
        // A server reads the prompt it is sent, and can write it back.
        let written: Vec<&str> = segments.iter().map(|segment| segment.text.as_str()).collect();
        if self.reads_prompt && judge(&written.join(" "), &expected, quiet) == Heard::Again {
            let told_nothing = Hints::new(self.language.clone(), Expected::default());
            match self.transcriber.transcribe(&chunk, &told_nothing).await {
                Ok(mut again) => {
                    again.sort_by_key(|segment| segment.start_ms);
                    segments = again;
                    hints = told_nothing;
                }
                Err(e) => {
                    tracing::debug!(error = %e.message, "an utterance was not heard again");
                }
            }
        }
        let text = words(&segments, &hints.prompt, self.reads_prompt, quiet);
        let confidence = if text.is_empty() {
            None
        } else {
            sureness(&segments, &hints.prompt, self.reads_prompt, quiet)
        };
        Ok(HeardWords { text, confidence })
    }
}

impl UtteranceTranscriber for WholeUtterances {
    fn hear<'a>(&'a self, samples: &'a [i16]) -> BoxFuture<'a, CommandResult<String>> {
        Box::pin(async move { Ok(self.hear_whole(samples).await?.text) })
    }

    fn hear_scored<'a>(&'a self, samples: &'a [i16]) -> BoxFuture<'a, CommandResult<HeardWords>> {
        Box::pin(async move { self.hear_whole(samples).await })
    }

    fn warm(&self) {
        gather_early(&self.words);
    }
}

/// A recogniser on this computer: Parakeet or Whisper through sherpa-onnx, or
/// Qwen through llama.cpp.
#[cfg(feature = "speech")]
struct LocalUtterances {
    model: jatayu_core::speech::LocalModel,
    language: Option<String>,
    words: Arc<ExpectedWords>,
    /// The load [`UtteranceTranscriber::warm`] started, until the first
    /// utterance takes it. That utterance waits for this load rather than
    /// asking for its own: a load that failed is not remembered, so asking
    /// again would spend the seconds a second time before saying so.
    warming: std::sync::Mutex<Option<Warming>>,
}

#[cfg(feature = "speech")]
type Warming = tokio::task::JoinHandle<CommandResult<Arc<crate::speech::local::Recogniser>>>;

#[cfg(feature = "speech")]
impl LocalUtterances {
    async fn hear_local(&self, samples: &[i16]) -> CommandResult<HeardWords> {
        if too_short(samples) {
            return Ok(HeardWords::default());
        }
        // Loading takes seconds the first time, and recognising is real work:
        // neither belongs on the runtime.
        let warming = self.warming.lock().unwrap_or_else(|e| e.into_inner()).take();
        let recogniser = match warming {
            Some(load) => match load.await {
                Ok(loaded) => loaded?,
                // It panicked: try once more, and report what that says.
                Err(_) => crate::speech::local::recogniser_async(self.model).await?,
            },
            None => crate::speech::local::recogniser_async(self.model).await?,
        };
        let language = self.language.clone();
        let heard = samples.to_vec();
        let expecting = self.words.clone();
        let quiet = faint(samples);
        let reads_prompt = self.model.reads_prompt();
        let (written, prompt) = crate::service::blocking(move || {
            let expected = expecting.current();
            let written =
                recogniser.transcribe_utterance(&heard, language.as_deref(), &expected)?;
            // Parakeet was told words to boost, and cannot write a prompt back.
            if !reads_prompt {
                return Ok((written, expected.prompt.clone()));
            }
            if judge(&written.text, &expected, quiet) == Heard::Again {
                let told_nothing = Expected::default();
                match recogniser.transcribe_utterance(&heard, language.as_deref(), &told_nothing) {
                    Ok(again) => return Ok((again, String::new())),
                    Err(e) => {
                        tracing::debug!(error = %e.message, "an utterance was not heard again");
                    }
                }
            }
            Ok((written, expected.prompt.clone()))
        })
        .await?;
        // The recogniser's own figure goes beside the words, never into
        // `avg_logprob`, which is Whisper's and read with `no_speech_prob`
        // by the cleaning (`hallucination::clean_line`).
        let segment = RawSegment {
            start_ms: 0,
            end_ms: 0,
            text: written.text,
            speaker_hint: None,
            no_speech_prob: None,
            avg_logprob: None,
        };
        let text = words(&[segment], &prompt, reads_prompt, quiet);
        let confidence = if text.is_empty() { None } else { written.confidence };
        Ok(HeardWords { text, confidence })
    }
}

#[cfg(feature = "speech")]
impl UtteranceTranscriber for LocalUtterances {
    fn hear<'a>(&'a self, samples: &'a [i16]) -> BoxFuture<'a, CommandResult<String>> {
        Box::pin(async move { Ok(self.hear_local(samples).await?.text) })
    }

    fn hear_scored<'a>(&'a self, samples: &'a [i16]) -> BoxFuture<'a, CommandResult<HeardWords>> {
        Box::pin(async move { self.hear_local(samples).await })
    }

    fn warm(&self) {
        gather_early(&self.words);
        let mut warming = self.warming.lock().unwrap_or_else(|e| e.into_inner());
        if warming.is_none() {
            *warming = Some(tokio::spawn(crate::speech::local::recogniser_async(self.model)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::speech::transcribe::Limits;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn segment(text: &str, start_ms: u64) -> RawSegment {
        RawSegment {
            start_ms,
            end_ms: start_ms + 500,
            text: text.into(),
            speaker_hint: None,
            no_speech_prob: None,
            avg_logprob: None,
        }
    }

    /// A tone loud enough to be clear speech, `ms` long.
    fn loud(ms: usize) -> Vec<i16> {
        (0..ms * 16).map(|i| if (i / 20) % 2 == 0 { 8_000 } else { -8_000 }).collect()
    }

    fn silent(ms: usize) -> Vec<i16> {
        vec![0; ms * 16]
    }

    /// Says what it was told to, and what it was asked: `told_nothing`, when
    /// there is one, for a request with no prompt.
    struct Scripted {
        segments: Vec<RawSegment>,
        told_nothing: Option<Vec<RawSegment>>,
        calls: AtomicUsize,
        asked: Mutex<Vec<(usize, Hints)>>,
    }

    impl Scripted {
        fn new(segments: Vec<RawSegment>) -> Arc<Self> {
            Arc::new(Self {
                segments,
                told_nothing: None,
                calls: AtomicUsize::new(0),
                asked: Mutex::new(Vec::new()),
            })
        }

        /// Writes `with_prompt` when it is given a prompt, and `without`
        /// when it is not.
        fn reading(with_prompt: &str, without: &str) -> Arc<Self> {
            Arc::new(Self {
                segments: vec![segment(with_prompt, 0)],
                told_nothing: Some(vec![segment(without, 0)]),
                calls: AtomicUsize::new(0),
                asked: Mutex::new(Vec::new()),
            })
        }
    }

    impl Transcriber for Scripted {
        fn limits(&self) -> Limits {
            Limits { max_bytes: usize::MAX, max_seconds: u32::MAX }
        }

        fn diarises(&self) -> bool {
            false
        }

        fn transcribe<'a>(
            &'a self,
            chunk: &'a SpeechChunk,
            hints: &'a Hints,
        ) -> BoxFuture<'a, CommandResult<Vec<RawSegment>>> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            self.asked.lock().unwrap().push((chunk.samples.len(), hints.clone()));
            let segments = match &self.told_nothing {
                Some(plain) if hints.prompt.is_empty() => plain.clone(),
                _ => self.segments.clone(),
            };
            Box::pin(async move { Ok(segments) })
        }
    }

    fn hearing(script: &Arc<Scripted>, language: Option<&str>) -> WholeUtterances {
        hearing_expecting(script, language, Expected::default())
    }

    fn hearing_expecting(
        script: &Arc<Scripted>,
        language: Option<&str>,
        expected: Expected,
    ) -> WholeUtterances {
        WholeUtterances {
            transcriber: script.clone(),
            language: language.map(str::to_string),
            words: ExpectedWords::fixed(expected),
            reads_prompt: true,
        }
    }

    #[tokio::test]
    async fn an_utterance_under_200_ms_is_empty_and_asks_nobody() {
        let script = Scripted::new(vec![segment("Yes", 0)]);
        let heard = hearing(&script, None).hear(&loud(150)).await.unwrap();
        assert_eq!(heard, "");
        assert_eq!(script.calls.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn words_come_back_trimmed_on_one_line() {
        let script = Scripted::new(vec![segment("  what is\n the weather ", 0)]);
        let heard = hearing(&script, None).hear(&loud(1_000)).await.unwrap();
        assert_eq!(heard, "what is the weather");
    }

    #[tokio::test]
    async fn segments_are_joined_in_order_of_time() {
        let script = Scripted::new(vec![segment("tomorrow", 900), segment("add milk", 100)]);
        let heard = hearing(&script, None).hear(&loud(1_000)).await.unwrap();
        assert_eq!(heard, "add milk tomorrow");
    }

    #[tokio::test]
    async fn the_language_is_passed_on_and_there_is_no_prompt_with_nothing_to_expect() {
        let script = Scripted::new(vec![segment("hola", 0)]);
        hearing(&script, Some("es")).hear(&loud(500)).await.unwrap();
        let asked = script.asked.lock().unwrap();
        assert_eq!(asked.len(), 1);
        assert_eq!(asked[0].0, 500 * 16);
        assert_eq!(asked[0].1.language.as_deref(), Some("es"));
        assert_eq!(asked[0].1.prompt, "");
    }

    fn karla() -> Expected {
        Expected {
            prompt: "Sam talks to Jatayu. People: Petra Shah.".into(),
            boosted: vec!["Karla".into(), "Petra Shah".into()],
        }
    }

    #[tokio::test]
    async fn the_words_to_expect_go_with_the_audio() {
        let script = Scripted::new(vec![segment("Karla, call Petra", 0)]);
        let heard = hearing_expecting(&script, None, karla()).hear(&loud(1_000)).await.unwrap();
        assert_eq!(heard, "Karla, call Petra");
        let asked = script.asked.lock().unwrap();
        assert_eq!(asked[0].1.prompt, karla().prompt);
        assert_eq!(asked[0].1.boosted, karla().boosted);
    }

    #[tokio::test]
    async fn the_words_to_expect_read_back_over_silence_are_not_words() {
        let script = Scripted::new(vec![segment("People: Petra Shah.", 0)]);
        let heard = hearing_expecting(&script, None, karla()).hear(&silent(1_000)).await.unwrap();
        assert_eq!(heard, "");
    }

    #[tokio::test]
    async fn a_stock_line_over_silence_is_not_words() {
        let script = Scripted::new(vec![segment("Thank you.", 0)]);
        let heard = hearing(&script, None).hear(&silent(1_000)).await.unwrap();
        assert_eq!(heard, "");
    }

    #[tokio::test]
    async fn the_same_line_over_real_speech_is_kept() {
        let script = Scripted::new(vec![segment("Thank you.", 0)]);
        let heard = hearing(&script, None).hear(&loud(1_000)).await.unwrap();
        assert_eq!(heard, "Thank you.");
    }

    #[tokio::test]
    async fn a_noise_tag_is_dropped_whatever_the_audio() {
        let script = Scripted::new(vec![segment("[Music]", 0), segment("play it", 500)]);
        let heard = hearing(&script, None).hear(&loud(1_000)).await.unwrap();
        assert_eq!(heard, "play it");
    }

    #[tokio::test]
    async fn nothing_heard_is_empty() {
        let script = Scripted::new(Vec::new());
        assert_eq!(hearing(&script, None).hear(&loud(1_000)).await.unwrap(), "");
    }

    #[test]
    fn silence_is_faint_and_a_loud_tone_is_not() {
        assert!(faint(&silent(1_000)));
        assert!(!faint(&loud(1_000)));
    }

    #[test]
    fn the_length_cut_is_200_ms() {
        assert!(too_short(&loud(199)));
        assert!(!too_short(&loud(200)));
        assert!(too_short(&[]));
    }

    #[test]
    fn words_over_nothing_are_empty() {
        assert_eq!(words(&[], "", true, false), "");
        assert_eq!(words(&[segment("   ", 0)], "", true, false), "");
    }

    #[tokio::test]
    async fn the_prompts_words_said_clearly_are_kept() {
        // Said out loud, the prompt's own words are somebody talking: a
        // command about the review that is coming up, the name used like a
        // label in front of a request.
        let prompt = "Sam talks to Jatayu. Coming up: Design review with Acme.";
        let expected = Expected { prompt: prompt.into(), boosted: Vec::new() };
        for said in ["Cancel design review with Acme", "Karla: start a timer"] {
            let script = Scripted::new(vec![segment(said, 0)]);
            let heard = hearing_expecting(&script, None, expected.clone())
                .hear(&loud(1_000))
                .await
                .unwrap();
            assert_eq!(heard, said);
        }
    }

    #[tokio::test]
    async fn the_prompt_written_in_place_of_what_was_said_is_heard_again_told_nothing() {
        // Nov 28: Qwen wrote its prompt for a clip it could not make out,
        // over sound loud enough to be speech, and the conversation showed
        // it as the person's turn.
        let script = Scripted::reading(
            "Sam talks to Jatayu. People: Petra Shah. How is the weather today?",
            "How is the weather today?",
        );
        let heard = hearing_expecting(&script, None, karla()).hear(&loud(1_000)).await.unwrap();
        assert_eq!(heard, "How is the weather today?");
        let asked = script.asked.lock().unwrap();
        assert_eq!(asked.len(), 2);
        assert_eq!(asked[0].1.prompt, karla().prompt);
        assert_eq!((asked[1].1.prompt.as_str(), asked[1].1.boosted.len()), ("", 0));
    }

    #[tokio::test]
    async fn over_near_silence_a_read_back_is_cleaned_as_before_and_not_heard_again() {
        // The prompt and nothing else goes.
        let script = Scripted::reading("Sam talks to Jatayu.", "Thanks.");
        let heard = hearing_expecting(&script, None, karla()).hear(&silent(1_000)).await.unwrap();
        assert_eq!(heard, "");
        assert_eq!(script.calls.load(Ordering::SeqCst), 1, "not asked again over silence");
        // With words of its own, the line stays: nothing said is thrown away
        // for the prompt's words in it.
        let said = "Sam talks to Jatayu. Remind me to call mum at five.";
        let script = Scripted::reading(said, "unused");
        let heard = hearing_expecting(&script, None, karla()).hear(&silent(1_000)).await.unwrap();
        assert_eq!(heard, said);
        assert_eq!(script.calls.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn a_read_back_is_heard_again_only_over_clear_sound() {
        let told = karla();
        assert_eq!(judge("Call Petra Shah.", &told, false), Heard::Words);
        assert_eq!(judge("Sam talks to Jatayu.", &told, false), Heard::Again);
        assert_eq!(judge("Sam talks to Jatayu.", &told, true), Heard::Words);
        assert_eq!(judge("Sam talks to Jatayu.", &Expected::default(), false), Heard::Words);
    }

    /// Writes the prompt back when told it, and fails when told nothing.
    struct FailsAgain;

    impl Transcriber for FailsAgain {
        fn limits(&self) -> Limits {
            Limits { max_bytes: usize::MAX, max_seconds: u32::MAX }
        }

        fn diarises(&self) -> bool {
            false
        }

        fn transcribe<'a>(
            &'a self,
            _chunk: &'a SpeechChunk,
            hints: &'a Hints,
        ) -> BoxFuture<'a, CommandResult<Vec<RawSegment>>> {
            let told = !hints.prompt.is_empty();
            Box::pin(async move {
                if told {
                    Ok(vec![segment("Sam talks to Jatayu. Call Petra Shah.", 0)])
                } else {
                    Err(crate::error::CommandError::new("unavailable", "429"))
                }
            })
        }
    }

    #[tokio::test]
    async fn when_hearing_it_again_fails_what_was_first_written_stands() {
        let hearing = WholeUtterances {
            transcriber: Arc::new(FailsAgain),
            language: None,
            words: ExpectedWords::fixed(karla()),
            reads_prompt: true,
        };
        let heard = hearing.hear(&loud(1_000)).await.unwrap();
        assert_eq!(heard, "Sam talks to Jatayu. Call Petra Shah.");
    }

    #[test]
    fn only_a_recogniser_that_read_the_prompt_can_read_it_back() {
        let line = [segment("People: Petra Shah.", 0)];
        let prompt = karla().prompt;
        assert_eq!(words(&line, &prompt, true, true), "", "read back over silence");
        // Parakeet was told words to boost, not this prompt: what it wrote
        // over the same quiet is its own.
        assert_eq!(words(&line, &prompt, false, true), "People: Petra Shah.");
    }

    /// A segment from `start_ms` to `end_ms` that the server was `sure` of,
    /// sent as Whisper's `avg_logprob`.
    fn sure_of(text: &str, start_ms: u64, end_ms: u64, sure: f32) -> RawSegment {
        RawSegment { end_ms, avg_logprob: Some(sure.ln()), ..segment(text, start_ms) }
    }

    fn close(a: Option<f32>, b: f32) -> bool {
        a.is_some_and(|a| (a - b).abs() < 1e-5)
    }

    #[tokio::test]
    async fn a_whisper_server_says_how_sure_it_was_by_the_length_of_each_segment() {
        let script = Scripted::new(vec![
            sure_of("tomorrow", 1_000, 1_500, 0.6),
            sure_of("add milk", 0, 1_000, 0.9),
        ]);
        let heard = hearing(&script, None).hear_scored(&loud(2_000)).await.unwrap();
        assert_eq!(heard.text, "add milk tomorrow");
        // (1000 * 0.9 + 500 * 0.6) / 1500
        assert!(close(heard.confidence, 0.8), "{:?}", heard.confidence);
        // `hear` gives the same words.
        assert_eq!(hearing(&script, None).hear(&loud(2_000)).await.unwrap(), heard.text);
    }

    #[tokio::test]
    async fn only_what_was_kept_counts_towards_how_sure_it_was() {
        let script = Scripted::new(vec![
            sure_of("[Music]", 0, 500, 0.1),
            sure_of("play it", 500, 1_000, 0.9),
        ]);
        let heard = hearing(&script, None).hear_scored(&loud(1_000)).await.unwrap();
        assert_eq!(heard.text, "play it");
        assert!(close(heard.confidence, 0.9), "{:?}", heard.confidence);
        // A segment without the figure says nothing either way.
        let script = Scripted::new(vec![segment("add", 0), sure_of("milk", 500, 1_000, 0.7)]);
        let heard = hearing(&script, None).hear_scored(&loud(1_000)).await.unwrap();
        assert!(close(heard.confidence, 0.7), "{:?}", heard.confidence);
    }

    #[tokio::test]
    async fn a_server_that_does_not_say_and_nothing_heard_are_not_known() {
        let script = Scripted::new(vec![segment("add milk", 0)]);
        let heard = hearing(&script, None).hear_scored(&loud(1_000)).await.unwrap();
        assert_eq!(heard, HeardWords { text: "add milk".into(), confidence: None });
        // Made up over silence, and dropped: no words, so no figure.
        let script = Scripted::new(vec![sure_of("Thank you.", 0, 1_000, 0.9)]);
        let heard = hearing(&script, None).hear_scored(&silent(1_000)).await.unwrap();
        assert_eq!(heard, HeardWords::default());
        // Too short to ask anybody.
        let heard = hearing(&script, None).hear_scored(&loud(150)).await.unwrap();
        assert_eq!(heard, HeardWords::default());
    }

    /// Hears the same words every time, and cannot say how sure it was.
    struct Plain;

    impl UtteranceTranscriber for Plain {
        fn hear<'a>(&'a self, _samples: &'a [i16]) -> BoxFuture<'a, CommandResult<String>> {
            Box::pin(async { Ok("call mum".to_string()) })
        }
    }

    #[tokio::test]
    async fn a_transcriber_that_cannot_say_how_sure_it_was_gives_its_words_and_no_figure() {
        let heard = Plain.hear_scored(&loud(1_000)).await.unwrap();
        assert_eq!(heard, HeardWords { text: "call mum".into(), confidence: None });
    }

    #[cfg(not(feature = "speech"))]
    #[test]
    fn a_local_recogniser_needs_the_speech_feature() {
        use jatayu_core::speech::{LocalModel, SpeechConfig};
        let access = SpeechAccess {
            config: SpeechConfig::new(TranscriberConfig::Local { model: LocalModel::ParakeetV3 }),
            key: None,
            meter: None,
        };
        let err = build(access, ExpectedWords::none()).err().expect("an error");
        assert_eq!(err.code, codes::UNSUPPORTED);
    }
}
