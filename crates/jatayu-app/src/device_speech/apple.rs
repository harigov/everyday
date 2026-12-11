//! Apple's recogniser and voices, through the `jatayu-apple-speech` crate:
//! recognition from macOS 26 and iOS 26, and the voices of any.

use std::sync::Arc;

use jatayu_apple_speech as apple;
use jatayu_service::error::{CommandError, CommandResult, codes};
use jatayu_service::speech::builtin::{Availability, BuiltinSegment, BuiltinSpeech, BuiltinVoice};
use jatayu_service::speech::synth::Speech;
use jatayu_service::speech::tempo;
use jatayu_service::speech::transcribe::BoxFuture;
use tauri::AppHandle;

pub const DEVICE: &str = if cfg!(target_os = "ios") { "iPhone" } else { "Mac" };

pub fn engines(_app: &AppHandle) -> Option<Arc<dyn BuiltinSpeech>> {
    Some(Arc::new(Apple))
}

struct Apple;

impl BuiltinSpeech for Apple {
    fn hearing(&self) -> Availability {
        availability(apple::status().hearing)
    }

    fn speaking(&self) -> Availability {
        availability(apple::status().speaking)
    }

    fn voices(&self) -> BoxFuture<'_, CommandResult<Vec<BuiltinVoice>>> {
        Box::pin(async {
            let voices = apple::voices().await.map_err(failed)?;
            Ok(voices
                .into_iter()
                .map(|v| BuiltinVoice {
                    id: v.id,
                    name: v.name,
                    language: v.language,
                    natural: v.natural,
                })
                .collect())
        })
    }

    fn prepare<'a>(&'a self, language: Option<&'a str>) -> BoxFuture<'a, CommandResult<()>> {
        Box::pin(async move { apple::prepare(language).await.map_err(failed) })
    }

    fn hear<'a>(
        &'a self,
        samples: &'a [i16],
        language: Option<&'a str>,
        expect: &'a [String],
    ) -> BoxFuture<'a, CommandResult<Vec<BuiltinSegment>>> {
        Box::pin(async move {
            let heard = apple::hear(samples, language, expect).await.map_err(failed)?;
            Ok(heard
                .into_iter()
                .map(|s| BuiltinSegment { start_ms: s.start_ms, end_ms: s.end_ms, text: s.text })
                .collect())
        })
    }

    /// The speed is ours to make: the system's own rate is a scale without
    /// units that each voice reads its own way.
    fn say<'a>(
        &'a self,
        text: &'a str,
        voice: Option<&'a str>,
        speed: f32,
    ) -> BoxFuture<'a, CommandResult<Speech>> {
        Box::pin(async move {
            let said = apple::say(text, voice).await.map_err(failed)?;
            if speed == 1.0 {
                return Ok(Speech { samples: said.samples, sample_rate: said.sample_rate });
            }
            let samples: Vec<f32> = said.samples.iter().map(|s| f32::from(*s) / 32768.0).collect();
            let samples = tempo::stretch(&samples, said.sample_rate, speed.clamp(0.5, 2.0))
                .into_iter()
                .map(|s| (s * 32767.0).clamp(-32768.0, 32767.0) as i16)
                .collect();
            Ok(Speech { samples, sample_rate: said.sample_rate })
        })
    }
}

fn availability(of: apple::Availability) -> Availability {
    Availability { available: of.available, reason: of.reason }
}

fn failed(error: apple::Error) -> CommandError {
    match error {
        apple::Error::Unsupported(message) => CommandError::new(codes::UNSUPPORTED, message),
        apple::Error::Failed(message) => CommandError::new(codes::IO, message),
    }
}
