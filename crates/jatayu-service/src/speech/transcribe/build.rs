use jatayu_core::meeting::TranscriberConfig;
use jatayu_core::speech::SpeechAccess;
use jatayu_core::usage::{Counts, Meter};

use crate::error::{CommandError, CommandResult, codes, quota_reached};
use crate::speech::transcribe::{BoxFuture, Hints, Limits, RawSegment, SpeechChunk, Transcriber};

// ============================================================================
// Building a transcriber from settings
// ============================================================================

/// `https://api.openai.com/v1`, per the plan's own words for it -- and the
/// speech model's endpoint when it is OpenAI, the address its key is filed
/// under (`TranscriberConfig::endpoint`). A test below holds the two to one
/// spelling.
pub const OPENAI_BASE_URL: &str = "https://api.openai.com/v1";

/// Build the configured transcriber. The one place `TranscriberConfig` turns
/// into a live [`Transcriber`] -- used by the meeting pipeline, by the
/// assistant's voice mode (`speech::utterance`) and by
/// `domains::transcripts::test_transcriber` alike, so none of them can
/// disagree about what "the configured transcriber" means.
///
/// `config` and `key` come from `Vault::speech_access` together, the
/// platform's speech model and the key for where it points: every caller
/// takes them from there rather than assembling them itself.
pub fn build_transcriber(
    config: &TranscriberConfig,
    key: Option<String>,
) -> CommandResult<Box<dyn Transcriber>> {
    match config {
        TranscriberConfig::OpenAi { model } => {
            Ok(Box::new(crate::speech::transcribe::openai::OpenAiTranscriber::new(
                OPENAI_BASE_URL,
                key,
                model.clone(),
            )))
        }
        TranscriberConfig::Compatible { base_url, model } => {
            Ok(Box::new(crate::speech::transcribe::openai::OpenAiTranscriber::new(
                base_url.clone(),
                key,
                model.clone(),
            )))
        }
        TranscriberConfig::Google { model } => {
            let key = key.ok_or_else(|| {
                CommandError::new(codes::UNSUPPORTED, "a Google transcriber needs a key")
            })?;
            Ok(Box::new(crate::speech::transcribe::gemini::GeminiTranscriber::new(
                key,
                model.clone(),
            )))
        }
        TranscriberConfig::Local { model } => build_local_transcriber(*model),
        TranscriberConfig::Builtin => crate::speech::builtin::transcriber(),
    }
}

/// The transcriber `access` says to use -- what every caller that holds a
/// [`SpeechAccess`] builds from, which is all of them.
///
/// [`build_transcriber`] with one thing added: when the speech model is the
/// server's, shared by several people, the audio it hears is counted against
/// whoever it is for, and refused once their month's share is used up. With
/// no meter -- a personal install, a speech model of the person's own, one
/// on this computer -- this is [`build_transcriber`] and nothing else.
pub fn build_transcriber_for(access: SpeechAccess) -> CommandResult<Box<dyn Transcriber>> {
    let inner = build_transcriber(&access.config.transcriber, access.key)?;
    Ok(match access.meter {
        Some(meter) => Box::new(MeteredTranscriber { inner, meter }),
        None => inner,
    })
}

/// A transcriber that asks the meter before each request and counts the
/// audio it was given after.
struct MeteredTranscriber {
    inner: Box<dyn Transcriber>,
    meter: Meter,
}

impl Transcriber for MeteredTranscriber {
    fn limits(&self) -> Limits {
        self.inner.limits()
    }

    fn diarises(&self) -> bool {
        self.inner.diarises()
    }

    fn transcribe<'a>(
        &'a self,
        chunk: &'a SpeechChunk,
        hints: &'a Hints,
    ) -> BoxFuture<'a, CommandResult<Vec<RawSegment>>> {
        Box::pin(async move {
            self.meter.admit(false).map_err(quota_reached)?;
            let answer = self.inner.transcribe(chunk, hints).await;
            // Counted whether it worked or not: the provider heard the audio
            // either way, and an answer that failed halfway still took the
            // request.
            self.meter.record(&Counts {
                requests: 1,
                audio_ms: chunk.duration_ms(),
                ..Counts::default()
            });
            answer
        })
    }
}

#[cfg(feature = "speech")]
fn build_local_transcriber(
    model: jatayu_core::meeting::LocalModel,
) -> CommandResult<Box<dyn Transcriber>> {
    Ok(Box::new(crate::speech::transcribe::local::LocalTranscriber::new(model)))
}

#[cfg(not(feature = "speech"))]
fn build_local_transcriber(
    _model: jatayu_core::meeting::LocalModel,
) -> CommandResult<Box<dyn Transcriber>> {
    Err(CommandError::new(codes::UNSUPPORTED, "this build does not include local speech"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A key is filed under the speech model's endpoint and sent to the
    /// address the transcriber is built with. If the two were spelt apart, a
    /// key could be stored for one host and sent to another -- or, as
    /// likely, stored where the request never looks.
    #[test]
    fn audio_goes_where_the_speech_models_key_is_filed() {
        let openai = TranscriberConfig::OpenAi { model: "gpt-4o-transcribe".into() };
        assert_eq!(openai.endpoint(), Some(OPENAI_BASE_URL));
        let google = TranscriberConfig::Google { model: "gemini-2.5-flash".into() };
        assert_eq!(google.endpoint(), Some(crate::speech::transcribe::gemini::DEFAULT_BASE_URL));
    }
}
