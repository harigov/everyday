//! Android's recogniser and voices, through the `jatayu-phone` plugin's
//! Kotlin (`Speech.kt`): recognition on the phone itself from Android 13, and
//! whichever speech engine the phone has.

use std::sync::{Arc, RwLock};
use std::time::Duration;

use jatayu_phone::PhoneExt;
use jatayu_service::error::CommandResult;
use jatayu_service::speech::builtin::{Availability, BuiltinSegment, BuiltinSpeech, BuiltinVoice};
use jatayu_service::speech::synth::Speech;
use jatayu_service::speech::transcribe::BoxFuture;
use tauri::AppHandle;

use crate::phone::native::{NATIVE_LIMIT, ask, native_error};

pub const DEVICE: &str = "phone";

/// The longest a stretch may take to hear or say: the plugin gives up by
/// itself sooner, on a limit that goes by the stretch's length.
const SPEECH_LIMIT: Duration = Duration::from_secs(6 * 60);

pub fn engines(app: &AppHandle) -> Option<Arc<dyn BuiltinSpeech>> {
    let engines = Arc::new(Android { app: app.clone(), can: RwLock::new(None) });
    let asking = engines.clone();
    tauri::async_runtime::spawn(async move { asking.look().await });
    Some(engines)
}

struct Android {
    app: AppHandle,
    /// What the phone said it can do, hearing and speaking, once it has.
    can: RwLock<Option<(Availability, Availability)>>,
}

impl Android {
    /// Ask the phone what it can do, and keep the answer: the trait asks
    /// without waiting. Asked again for a while when it does not say, since
    /// the app's own window may not be there yet as it starts.
    async fn look(&self) {
        for wait in [0, 1, 3, 10, 30] {
            tokio::time::sleep(Duration::from_secs(wait)).await;
            let status = ask(&self.app, Some(NATIVE_LIMIT), |app| async move {
                app.phone().speech_status().await
            })
            .await;
            match status {
                Ok(status) => {
                    let found = (availability(status.hearing), availability(status.speaking));
                    *self.can.write().unwrap_or_else(|e| e.into_inner()) = Some(found);
                    return;
                }
                Err(e) => {
                    tracing::warn!(error = %e, "device speech: the phone did not say what it can do");
                }
            }
        }
    }

    fn can(&self) -> (Availability, Availability) {
        let asked = self.can.read().unwrap_or_else(|e| e.into_inner()).clone();
        asked.unwrap_or_else(|| {
            let not_yet = || Availability::no("the phone has not said yet; try again in a moment");
            (not_yet(), not_yet())
        })
    }
}

fn availability(of: jatayu_phone::SpeechAvailability) -> Availability {
    Availability { available: of.available, reason: of.reason }
}

impl BuiltinSpeech for Android {
    fn hearing(&self) -> Availability {
        self.can().0
    }

    fn speaking(&self) -> Availability {
        self.can().1
    }

    fn voices(&self) -> BoxFuture<'_, CommandResult<Vec<BuiltinVoice>>> {
        Box::pin(async move {
            let voices = ask(&self.app, Some(NATIVE_LIMIT), |app| async move {
                app.phone().speech_voices().await
            })
            .await
            .map_err(native_error)?;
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
        let language = language.map(str::to_owned);
        Box::pin(async move {
            ask(&self.app, Some(NATIVE_LIMIT), move |app| async move {
                app.phone().speech_prepare(language.as_deref()).await
            })
            .await
            .map_err(native_error)
        })
    }

    fn hear<'a>(
        &'a self,
        samples: &'a [i16],
        language: Option<&'a str>,
        expect: &'a [String],
    ) -> BoxFuture<'a, CommandResult<Vec<BuiltinSegment>>> {
        let (samples, language, expect) =
            (samples.to_vec(), language.map(str::to_owned), expect.to_vec());
        Box::pin(async move {
            let heard = ask(&self.app, Some(SPEECH_LIMIT), move |app| async move {
                app.phone().speech_hear(&samples, language.as_deref(), &expect).await
            })
            .await
            .map_err(native_error)?;
            Ok(heard
                .into_iter()
                .map(|s| BuiltinSegment {
                    start_ms: s.start_ms.max(0) as u64,
                    end_ms: s.end_ms.max(0) as u64,
                    text: s.text,
                })
                .collect())
        })
    }

    fn say<'a>(
        &'a self,
        text: &'a str,
        voice: Option<&'a str>,
        speed: f32,
    ) -> BoxFuture<'a, CommandResult<Speech>> {
        let (text, voice) = (text.to_owned(), voice.map(str::to_owned));
        Box::pin(async move {
            let said = ask(&self.app, Some(SPEECH_LIMIT), move |app| async move {
                app.phone().speech_say(&text, voice.as_deref(), speed).await
            })
            .await
            .map_err(native_error)?;
            Ok(Speech { samples: said.samples, sample_rate: said.sample_rate })
        })
    }
}
