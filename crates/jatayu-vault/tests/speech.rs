//! The speech model over a real SQLite backend: a platform setting kept and
//! keyed beside the language models.

mod support;
use support::vault;

use jatayu_core::llm::{ModelSettings, ModelSlot, ModelTier};
use jatayu_core::meeting::{LocalModel, TranscriberConfig};
use jatayu_core::speech::{GOOGLE_ENDPOINT, SpeechConfig};

fn google() -> TranscriberConfig {
    TranscriberConfig::Google { model: "gemini-2.5-flash".into() }
}

fn openai() -> TranscriberConfig {
    TranscriberConfig::OpenAi { model: "gpt-4o-transcribe".into() }
}

fn choose(vault: &jatayu_core::Vault, speech: Option<TranscriberConfig>) {
    let mut models = vault.model_settings().unwrap();
    models.speech = speech.map(SpeechConfig::new);
    vault.save_model_settings(&models).unwrap();
}

/// A key belongs to the speech model's endpoint the way a tier's belongs to
/// its own: kept while the speech card points there, forgotten on the save
/// that points it away, and not found again when pointed back.
#[test]
fn a_speech_key_is_kept_while_speech_points_at_its_endpoint() {
    let dir = tempfile::tempdir().unwrap();
    let vault = vault(dir.path());
    choose(&vault, Some(google()));
    vault.set_model_key(ModelSlot::Speech, "g-key").unwrap();

    // Saving the models again keeps it: Google is pointed at by speech
    // alone, and that counts.
    vault.save_model_settings(&vault.model_settings().unwrap()).unwrap();
    assert_eq!(vault.speech_access().unwrap().key.as_deref(), Some("g-key"));

    choose(&vault, None);
    assert!(!vault.model_settings_and_keyed().unwrap().1.contains(&GOOGLE_ENDPOINT.to_string()));

    choose(&vault, Some(google()));
    let err = vault.speech_access().unwrap_err().to_string();
    assert!(err.contains("API key") && err.contains("speech"), "{err}");
}

/// The speech card's key commands: filed under its endpoint, which at
/// OpenAI is the assistant's too, and refused where there is nowhere to
/// file one.
#[test]
fn the_speech_card_sets_and_clears_its_endpoints_key() {
    let dir = tempfile::tempdir().unwrap();
    let vault = vault(dir.path());

    let err = vault.set_model_key(ModelSlot::Speech, "k").unwrap_err().to_string();
    assert!(err.contains("no speech model"), "{err}");

    choose(&vault, Some(TranscriberConfig::Local { model: LocalModel::WhisperTurbo }));
    let err = vault.set_model_key(ModelSlot::Speech, "k").unwrap_err().to_string();
    assert!(err.contains("needs no key"), "{err}");
    assert_eq!(vault.speech_access().unwrap().key, None, "and is usable without one");

    choose(&vault, Some(openai()));
    vault.set_model_key(ModelSlot::Speech, "sk-shared").unwrap();
    assert_eq!(vault.model_access(ModelTier::Medium).unwrap().key.as_deref(), Some("sk-shared"));

    vault.clear_model_key(ModelSlot::Speech).unwrap();
    assert!(vault.speech_access().is_err());
    assert!(vault.model_access(ModelTier::Medium).is_err(), "one endpoint, one key");
}

/// A speech model is sent what a person says, so where it lives is part of
/// what an account's mail acknowledgement names. One on this computer, or at
/// an address already named, leaves every acknowledgement as it was. One at
/// a new address changes the name and clears the tick (it was for the old
/// list). Dropping it again only takes an endpoint away, so an
/// acknowledgement of the longer list moves to the shorter one.
#[test]
fn the_speech_model_changes_a_mail_acknowledgement_only_by_its_address() {
    let dir = tempfile::tempdir().unwrap();
    let vault = vault(dir.path());
    let default_name = vault.model_settings().unwrap().acknowledgement_name();
    let mut account =
        jatayu_core::Account::new(jatayu_core::account::Provider::Custom, "me@example.com");
    account.assistant_provider_acknowledged = Some(default_name.clone());
    vault.save_account(&account).unwrap();
    let acknowledged = |vault: &jatayu_core::Vault| {
        vault.account(account.id).unwrap().assistant_provider_acknowledged
    };

    // On this computer: nowhere for mail to go.
    choose(&vault, Some(TranscriberConfig::Local { model: LocalModel::WhisperTurbo }));
    assert_eq!(vault.model_settings().unwrap().acknowledgement_name(), default_name);
    assert_eq!(acknowledged(&vault).as_deref(), Some(default_name.as_str()));

    // At a new address: the name changes and the old tick no longer counts.
    choose(&vault, Some(google()));
    let with_google = vault.model_settings().unwrap().acknowledgement_name();
    assert_ne!(with_google, default_name);
    assert_eq!(acknowledged(&vault), None);

    // Ticked again for the new list, then moved to another new address.
    let mut again = vault.account(account.id).unwrap();
    again.assistant_provider_acknowledged = Some(with_google.clone());
    vault.save_account(&again).unwrap();
    choose(
        &vault,
        Some(TranscriberConfig::Compatible {
            base_url: "https://whisper.example.com/v1".into(),
            model: "whisper-1".into(),
        }),
    );
    let with_whisper = vault.model_settings().unwrap().acknowledgement_name();
    assert_ne!(with_whisper, with_google);
    assert_ne!(with_whisper, default_name);
    assert_eq!(acknowledged(&vault), None);

    // Dropped: only an endpoint went, so a tick of the longer list follows.
    let mut again = vault.account(account.id).unwrap();
    again.assistant_provider_acknowledged = Some(with_whisper);
    vault.save_account(&again).unwrap();
    choose(&vault, None);
    assert_eq!(vault.model_settings().unwrap(), ModelSettings::default());
    assert_eq!(acknowledged(&vault).as_deref(), Some(default_name.as_str()));
}

/// A device's own choice is used in place of the vault's, says nothing in the
/// vault, and reaches nowhere the vault does not already: a provider it
/// names answers only with a key the vault holds, which it holds only for a
/// place it points at itself.
#[test]
fn a_device_hears_and_speaks_with_its_own_choice_and_the_vault_keeps_its() {
    use jatayu_core::speech::{DeviceSpeech, SynthesiserConfig, VoiceConfig};

    let dir = tempfile::tempdir().unwrap();
    let vault = vault(dir.path());
    let mut models = vault.model_settings().unwrap();
    let local = TranscriberConfig::Local { model: LocalModel::ParakeetV3 };
    models.speech = Some(SpeechConfig { transcriber: local.clone(), language: Some("de".into()) });
    vault.save_model_settings(&models).unwrap();

    vault.set_device_speech(DeviceSpeech {
        speech: Some(SpeechConfig::new(TranscriberConfig::Builtin)),
        voice: Some(VoiceConfig::new(SynthesiserConfig::Builtin { voice: None })),
    });
    let heard = vault.speech_access().unwrap();
    assert_eq!(heard.config.transcriber, TranscriberConfig::Builtin);
    assert_eq!(heard.config.language.as_deref(), Some("de"), "the person still speaks German");
    assert!(vault.voice_access().is_ok(), "though the vault has no voice");
    assert_eq!(
        vault.speech_and_keyed().unwrap().0.unwrap().transcriber,
        TranscriberConfig::Builtin
    );
    assert_eq!(vault.model_settings().unwrap().speech.unwrap().transcriber, local);

    // Another device's, for one session.
    let theirs = vault.speech_access_for(Some(SpeechConfig::new(google()))).unwrap_err();
    assert!(theirs.to_string().contains("API key"), "{theirs}");

    vault.set_device_speech(DeviceSpeech::default());
    assert_eq!(vault.speech_access().unwrap().config.transcriber, local);
    assert!(vault.voice_access().is_err());

    // Not a choice for everywhere.
    models.speech = Some(SpeechConfig::new(TranscriberConfig::Builtin));
    let refused = vault.save_model_settings(&models).unwrap_err().to_string();
    assert!(refused.contains("On this device"), "{refused}");
}
