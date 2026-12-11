//! What this device hears and speaks with, when not what the vault chose:
//! its own recogniser and voices, or a model the vault can use that suits
//! this device better. Settings → Models → Speech and Voice.
//!
//! A setting of this device's, beside the microphone's and the wake word's in
//! the config directory (`speech.json`), and never in the vault, which every
//! device opens. Two ways it is put to use:
//!
//! - a vault in this process is told it (`Service::set_device_speech`), and
//!   everything that hears or speaks here goes by it: meetings, dictation,
//!   voice mode, Listen;
//! - a vault on another computer is told with each session this device opens
//!   there (`jatayu_server::engine`), and asks this device to hear or say
//!   what its own engines were chosen for.
//!
//! The engines themselves are the system's: Apple's on a Mac and an iPhone
//! (`apple`), Android's on a phone (`android`), and none elsewhere. The app
//! brings them to the service once, as it starts
//! ([`jatayu_service::speech::builtin`]).

// The system's own engines, picked once.
#[cfg(any(target_os = "macos", target_os = "ios"))]
mod apple;
#[cfg(any(target_os = "macos", target_os = "ios"))]
use apple as platform;
#[cfg(target_os = "android")]
mod android;
#[cfg(target_os = "android")]
use android as platform;
#[cfg(not(any(target_os = "macos", target_os = "ios", target_os = "android")))]
mod none;
#[cfg(not(any(target_os = "macos", target_os = "ios", target_os = "android")))]
use none as platform;

use std::sync::Mutex;

use jatayu_core::speech::{DeviceSpeech, SynthesiserConfig, TranscriberConfig};
use jatayu_service::ctx::Ctx;
use jatayu_service::domains::voice::builtin_sample;
use jatayu_service::error::{CommandError, CommandResult, codes};
use jatayu_service::speech::builtin::{self, Availability, BuiltinVoice};
use serde::Serialize;
use tauri::{AppHandle, Manager};

use crate::state::AppState;

const FILE: &str = "speech.json";

/// The choice as last read or saved: read once, then kept, since every
/// session opened on another computer asks for it.
static CHOICE: Mutex<Option<DeviceSpeech>> = Mutex::new(None);

/// What was chosen here. A file that no longer makes sense is no choice.
pub fn choice() -> DeviceSpeech {
    let mut kept = CHOICE.lock().unwrap_or_else(|e| e.into_inner());
    kept.get_or_insert_with(|| {
        let saved: DeviceSpeech = crate::machine_config::load(FILE);
        if saved.validate().is_ok() { saved } else { DeviceSpeech::default() }
    })
    .clone()
}

/// Bring this device's engines to the service and tell it what was chosen
/// here, at start-up. After the config directory is known.
pub fn install(app: &AppHandle) {
    if let Some(engines) = platform::engines(app) {
        builtin::set(engines);
    }
    tell_service(app, choice());
}

/// Tell the service in this process, whichever vault the window is looking
/// at: it keeps the choice for the next vault opened here too.
fn tell_service(app: &AppHandle, choice: DeviceSpeech) {
    prepare(&choice);
    app.state::<AppState>().service().set_device_speech(choice);
}

/// Have the system fetch what its recogniser needs, when it was chosen, so
/// that the first thing said does not wait for a download. In the background:
/// one that fails is tried again by whatever hears next, which says why.
fn prepare(choice: &DeviceSpeech) {
    let Some(speech) = choice.speech.clone() else { return };
    if speech.transcriber != TranscriberConfig::Builtin {
        return;
    }
    let Some(engines) = builtin::engines() else { return };
    tauri::async_runtime::spawn(async move {
        if let Err(e) = engines.prepare(speech.language.as_deref()).await {
            tracing::info!(error = %e.message, "device speech: the recogniser is not ready");
        }
    });
}

// ---- commands ----------------------------------------------------------------

/// What Settings draws. Mirrors `DeviceSpeechView` in `ui/src/lib/types.ts`.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceSpeechView {
    choice: DeviceSpeech,
    /// What a person calls this device: "Mac", "iPhone", "phone", "computer".
    device: &'static str,
    /// This system has engines of its own at all, whether or not they can be
    /// used right now.
    own_speech: bool,
    hearing: Availability,
    speaking: Availability,
    /// This device's own voices, its usual one first.
    voices: Vec<BuiltinVoice>,
    /// The vault is on another computer.
    remote: bool,
}

async fn view(app: &AppHandle) -> DeviceSpeechView {
    let engines = builtin::engines();
    let (hearing, speaking) = builtin::availability();
    let voices = match &engines {
        Some(engines) if speaking.available => engines.voices().await.unwrap_or_else(|e| {
            tracing::warn!(error = %e.message, "device speech: no list of voices");
            Vec::new()
        }),
        _ => Vec::new(),
    };
    DeviceSpeechView {
        choice: choice(),
        device: platform::DEVICE,
        own_speech: engines.is_some(),
        hearing,
        speaking,
        voices,
        remote: app.state::<AppState>().session().as_session().is_remote(),
    }
}

#[tauri::command]
pub async fn device_speech(app: AppHandle) -> CommandResult<DeviceSpeechView> {
    Ok(view(&app).await)
}

/// Choose what this device hears and speaks with. Goes for the next thing
/// heard or said; a conversation already open keeps what it began with.
#[tauri::command]
pub async fn set_device_speech(
    app: AppHandle,
    choice: DeviceSpeech,
) -> CommandResult<DeviceSpeechView> {
    check(&choice, builtin::availability())?;
    crate::machine_config::save(FILE, &choice).map_err(|e| CommandError::new(codes::IO, e))?;
    *CHOICE.lock().unwrap_or_else(|e| e.into_inner()) = Some(choice.clone());
    tell_service(&app, choice);
    // The wake word listens with the recogniser it opened with.
    #[cfg(desktop)]
    crate::wake::relisten(&app);
    Ok(view(&app).await)
}

/// Refuse a choice this device could not use: one that makes no sense, or
/// engines of its own that it does not have or cannot run yet.
fn check(
    choice: &DeviceSpeech,
    (hearing, speaking): (Availability, Availability),
) -> CommandResult<()> {
    choice.validate()?;
    let hears = matches!(&choice.speech, Some(s) if s.transcriber == TranscriberConfig::Builtin);
    let speaks = matches!(
        &choice.voice,
        Some(v) if matches!(v.synthesiser, SynthesiserConfig::Builtin { .. })
    );
    for (wanted, can) in [(hears, hearing), (speaks, speaking)] {
        if wanted && !can.available {
            let why = can.reason.unwrap_or_else(|| "it is not available".into());
            return Err(CommandError::new(
                codes::UNSUPPORTED,
                format!("This device's own speech cannot be used: {why}."),
            ));
        }
    }
    Ok(())
}

/// A few seconds in the voice chosen here: one of this device's own by id
/// (its usual one when `None`), said by the device; any other, by the
/// computer holding the vault, as it would be.
#[tauri::command]
pub async fn say_on_device(
    app: AppHandle,
    voice: Option<String>,
    speed: f32,
) -> CommandResult<serde_json::Value> {
    if let Some(mut chosen) = choice().voice
        && !matches!(chosen.synthesiser, SynthesiserConfig::Builtin { .. })
    {
        chosen.speed = speed;
        let session = app.state::<AppState>().session().as_session();
        return session
            .call(Ctx::local(), "voice_sample", serde_json::json!({ "voice": chosen }))
            .await;
    }
    let sample = builtin_sample(voice, speed).await?;
    serde_json::to_value(sample).map_err(|e| CommandError::new(codes::INTERNAL, e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use jatayu_core::speech::{SpeechConfig, VoiceConfig};

    fn builtin_both() -> DeviceSpeech {
        DeviceSpeech {
            speech: Some(SpeechConfig { transcriber: TranscriberConfig::Builtin, language: None }),
            voice: Some(VoiceConfig::new(SynthesiserConfig::Builtin { voice: None })),
        }
    }

    #[test]
    fn its_own_engines_are_chosen_only_where_they_can_be_used() {
        let yes = Availability::yes;
        assert!(check(&builtin_both(), (yes(), yes())).is_ok());
        let refused =
            check(&builtin_both(), (Availability::no("needs macOS 26"), yes())).unwrap_err();
        assert!(refused.message.contains("needs macOS 26"), "{}", refused.message);
        // Speaking is asked about separately, and only when it was chosen.
        let voice_only = DeviceSpeech { speech: None, ..builtin_both() };
        assert!(check(&voice_only, (Availability::no("needs macOS 26"), yes())).is_ok());
        assert!(check(&DeviceSpeech::default(), builtin::availability()).is_ok());
    }

    #[test]
    fn the_file_is_the_choice_and_an_empty_one_is_none() {
        let none: DeviceSpeech = serde_json::from_str("{}").unwrap();
        assert_eq!(none, DeviceSpeech::default());
        let text = serde_json::to_string(&builtin_both()).unwrap();
        assert_eq!(serde_json::from_str::<DeviceSpeech>(&text).unwrap(), builtin_both());
    }
}
