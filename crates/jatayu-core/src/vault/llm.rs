//! The models: which ones this vault asks, where they are, and the keys that
//! reach them. See [`crate::llm`] for the shape and the reasoning.
//!
//! Application settings rather than a domain's, so they sit on the store's
//! base trait as the profile does, and the keys are one sealed map in the
//! [`SecretStore`]. Nothing here hands a key out except
//! [`Vault::model_access`], which is the one door a caller about to open a
//! socket goes through.

use std::collections::BTreeMap;

use super::Vault;
use crate::error::{Error, Result};
use crate::imagegen::{ImageAccess, ImageConfig};
use crate::llm::{
    DecisionAccess, MODEL_KEYS_OWNER_ID, MODEL_KEYS_OWNER_KIND, ModelAccess, ModelKeys,
    ModelSettings, ModelSlot, ModelSources, ModelTier, server_acknowledgement,
};
use crate::speech::{SpeechAccess, SpeechConfig, VoiceAccess, VoiceConfig};
use crate::store::JournalStore;

impl Vault {
    /// Which models this vault asks for.
    pub fn model_settings(&self) -> Result<ModelSettings> {
        self.read(|u| Ok(Models::read(u.store.as_ref())?.settings))
    }

    /// The key filed under `endpoint`, spelt as the models spell it (no
    /// trailing slash), whether or not any model points there yet: what lets
    /// the setup wizard list a provider's models with a key typed on an
    /// earlier step. Opened here and handed to the caller, who must never
    /// log or echo it.
    pub fn model_key_at(&self, endpoint: &str) -> Result<Option<String>> {
        self.read(|u| {
            let models = Models::read(u.store.as_ref())?;
            Ok(models.key_for(endpoint.trim_end_matches('/')).map(str::to_string))
        })
    }

    /// The models, and which of the endpoints they name have a key stored --
    /// what Settings → Models draws, read together so the two cannot
    /// disagree. The keys are opened to answer, inside this function, and
    /// only the endpoints leave it. The speech model's endpoint is among
    /// them, so its card can say a key is stored too.
    pub fn model_settings_and_keyed(&self) -> Result<(ModelSettings, Vec<String>)> {
        self.read(|u| {
            let models = Models::read(u.store.as_ref())?;
            let keyed = models
                .settings
                .all_endpoints()
                .into_iter()
                .filter(|e| models.key_for(e).is_some())
                .map(str::to_string)
                .collect();
            Ok((models.settings, keyed))
        })
    }

    /// Replace the models.
    ///
    /// Two things happen with the write, and belong with it rather than
    /// with whoever called: keys for endpoints no card points at any
    /// more are forgotten, so a key cannot linger out of sight and come back
    /// into use when a model is pointed back; and if the endpoints mail may
    /// go to changed, every account's mail acknowledgement is cleared, since
    /// what each person agreed to was "my mail may go to *these*" -- unless
    /// the change only took endpoints away (a decision model moved to this
    /// computer, a tier switched off). Somebody who agreed to more has
    /// agreed to less, so an acknowledgement of the old list is moved to the
    /// new one instead of being cleared out from under the mail features
    /// that rely on it. The speech, voice and image models count for both
    /// rules: what they are sent can be a person's words, so one moved to a
    /// new address clears the tick like a tier does.
    pub fn save_model_settings(&self, settings: &ModelSettings) -> Result<()> {
        self.writable()?;
        let (before, fewer) = self.write(|u| {
            let store = u.store.as_ref();
            let old = Models::read(store)?.settings;
            settings.validate_changed_from(&old)?;
            let before = old.acknowledgement_name();
            let fewer = settings.all_endpoints().iter().all(|e| old.all_endpoints().contains(e));
            store.put_model_settings(settings)?;
            let endpoints = settings.all_endpoints();
            let mut keys = read_keys(store)?;
            let had = keys.len();
            keys.retain(|endpoint, _| endpoints.contains(&endpoint.as_str()));
            if keys.len() != had {
                write_keys(store, &keys)?;
            }
            Ok((before, fewer))
        })?;
        let after = settings.acknowledgement_name();
        if before != after && self.supports_accounts() {
            for mut account in self.accounts()? {
                let Some(ack) = account.assistant_provider_acknowledged.take() else { continue };
                if fewer && ack == before {
                    account.assistant_provider_acknowledged = Some(after.clone());
                }
                self.save_account(&account)?;
            }
        }
        Ok(())
    }

    /// Store the key for the endpoint `slot` points at, replacing any key
    /// stored for it before.
    ///
    /// By card rather than by address, so that where a key goes is decided by
    /// the saved settings and not by whoever is calling: the pane saves the
    /// address first and the key second. Every other card at the same
    /// endpoint uses the same key from then on -- see [`crate::llm`].
    pub fn set_model_key(&self, slot: impl Into<ModelSlot>, key: &str) -> Result<()> {
        let slot = slot.into();
        self.writable()?;
        let key = key.trim();
        if key.is_empty() {
            return Err(Error::Invalid("an API key cannot be blank".into()));
        }
        self.write(|u| {
            let store = u.store.as_ref();
            let settings = Models::read(store)?.settings;
            let endpoint = key_endpoint(&settings, slot)?;
            let mut keys = read_keys(store)?;
            keys.insert(endpoint.to_string(), key.to_string());
            write_keys(store, &keys)
        })
    }

    /// Forget the key for the endpoint `slot` points at -- which is every
    /// card's at that endpoint, since they share it.
    pub fn clear_model_key(&self, slot: impl Into<ModelSlot>) -> Result<()> {
        let slot = slot.into();
        self.writable()?;
        self.write(|u| {
            let store = u.store.as_ref();
            let settings = Models::read(store)?.settings;
            let endpoint = key_endpoint(&settings, slot)?;
            let mut keys = read_keys(store)?;
            if keys.remove(endpoint).is_some() {
                write_keys(store, &keys)?;
            }
            Ok(())
        })
    }

    /// The model `tier`'s work runs on, with the key it needs.
    ///
    /// Deliberately the *only* way out for a model key: a caller asking for
    /// this is announcing that it is about to open a socket. Everything that
    /// merely wants to draw the settings calls [`Vault::model_settings`] and
    /// gets no key.
    ///
    /// Large resolves to Medium when it is not set, and Small to nothing --
    /// see [`ModelSettings::resolve`]. Fails rather than returning a keyless
    /// configuration when a key is needed, so "nothing happens" cannot be a
    /// state the interface has to diagnose. Which *feature* may ask is not
    /// decided here: the assistant's switch, the quick-ask policy and mail's
    /// own gate are each checked by the door that serves them -- mail's
    /// against [`ModelAccess::acknowledgement`], the snapshot this answer was
    /// read from.
    ///
    /// On a server holding several people's vaults, a tier the person has
    /// not set is answered by the server's models ([`SharedModels`]) with
    /// the server's key, and its acknowledgement says so
    /// ([`server_acknowledgement`]). Large unset follows Medium, as it
    /// always does: the server answers for it only if Medium is the
    /// server's too.
    pub fn model_access(&self, tier: ModelTier) -> Result<ModelAccess> {
        let shared = self.shared_models();
        let own = self.read(|u| {
            let models = Models::read(u.store.as_ref())?;
            if shared.is_some() && serves_tier(&models.settings, tier) {
                return Ok(None);
            }
            self.own_model_access(&models, tier).map(Some)
        })?;
        match (own, shared) {
            (Some(access), _) => Ok(access),
            (None, Some(shared)) => {
                let mut access = shared.model_access(tier)?;
                access.acknowledgement = server_acknowledgement(&access.acknowledgement);
                Ok(access)
            }
            (None, None) => Err(no_server_models()),
        }
    }

    /// [`Vault::model_access`] from this person's own settings.
    fn own_model_access(&self, models: &Models, tier: ModelTier) -> Result<ModelAccess> {
        {
            let (used, config) =
                models.settings.resolve(tier).ok_or_else(|| switched_off(tier.into()))?;
            config.validate().map_err(|e| match e {
                Error::Invalid(why) => Error::Invalid(format!(
                    "the {} model cannot be used: {why}; fix it in Settings → Models",
                    used.label().to_lowercase()
                )),
                other => other,
            })?;
            let key = models.key_for(config.endpoint()).map(str::to_string);
            if key.is_none() && config.needs_key() {
                return Err(Error::Invalid(format!(
                    "no API key is set for the {} model's endpoint ({}); add one in Settings → \
                     Models",
                    used.label().to_lowercase(),
                    config.endpoint()
                )));
            }
            Ok(ModelAccess {
                tier: used,
                config: config.clone(),
                key,
                acknowledgement: models.settings.acknowledgement_name(),
                meter: None,
            })
        }
    }

    /// The decision model, with the key it needs -- [`Vault::model_access`]
    /// for the one card that is not a tier, and on the same terms: the only
    /// way its key leaves the vault, failing rather than answering keyless
    /// when a key is needed, and carrying the acknowledgement of the same
    /// read so mail's gate checks the snapshot the request is made under.
    ///
    /// Not switched on is an error, as Small's is: mail sorting reads it as
    /// "sort on the small model instead".
    ///
    /// Unset on a server's vault, the server's decision model answers, with
    /// the server's acknowledgement.
    pub fn decision_access(&self) -> Result<DecisionAccess> {
        let shared = self.shared_models();
        let own = self.read(|u| {
            let models = Models::read(u.store.as_ref())?;
            if shared.is_some() && models.settings.decision_unset() {
                return Ok(None);
            }
            Self::own_decision_access(&models).map(Some)
        })?;
        match (own, shared) {
            (Some(access), _) => Ok(access),
            (None, Some(shared)) => {
                let mut access = shared.decision_access()?;
                access.acknowledgement = server_acknowledgement(&access.acknowledgement);
                Ok(access)
            }
            (None, None) => Err(no_server_models()),
        }
    }

    /// [`Vault::decision_access`] from this person's own settings.
    fn own_decision_access(models: &Models) -> Result<DecisionAccess> {
        {
            let config = models
                .settings
                .decision
                .as_ref()
                .ok_or_else(|| switched_off(ModelSlot::Decision))?;
            config.validate().map_err(|e| match e {
                Error::Invalid(why) => Error::Invalid(format!(
                    "the decision model cannot be used: {why}; fix it in Settings → Models"
                )),
                other => other,
            })?;
            // A model on this computer has no endpoint, so no key either.
            let endpoint = config.endpoint();
            let key = endpoint.and_then(|e| models.key_for(e)).map(str::to_string);
            if key.is_none() && config.needs_key() {
                return Err(Error::Invalid(format!(
                    "no API key is set for the decision model's endpoint ({}); add one in \
                     Settings → Models",
                    endpoint.unwrap_or_default()
                )));
            }
            Ok(DecisionAccess {
                config: config.clone(),
                key,
                acknowledgement: models.settings.acknowledgement_name(),
                meter: None,
            })
        }
    }

    /// The speech model, with the key it needs -- [`Vault::model_access`] for
    /// the card that turns speech into text, and on the same terms: the only
    /// way its key leaves the vault, so every transcriber is built from what
    /// this answers, and failing rather than answering keyless when a key is
    /// needed, so "nothing was transcribed" is never the first sign of a
    /// missing one. No acknowledgement rides along: speech carries no mail.
    ///
    /// Not switched on is an error, as Small's is.
    ///
    /// Unset on a server's vault, the server's speech model answers.
    ///
    /// A choice of this device's own ([`Vault::set_device_speech`]) comes
    /// before both.
    pub fn speech_access(&self) -> Result<SpeechAccess> {
        self.speech_access_for(self.device_speech().speech)
    }

    /// [`Vault::speech_access`] for a device that chose `device` for itself
    /// -- this one, or one connected to the vault from elsewhere -- and the
    /// vault's choice for one that chose nothing.
    ///
    /// The language is the vault's unless the device named one: a device
    /// chooses who listens, and the person speaks what they speak.
    pub fn speech_access_for(&self, device: Option<SpeechConfig>) -> Result<SpeechAccess> {
        if let Some(mut config) = device {
            return self.read(|u| {
                let models = Models::read(u.store.as_ref())?;
                if config.language.is_none() {
                    config.language =
                        models.settings.speech.as_ref().and_then(|s| s.language.clone());
                }
                let (config, key) = card_access(&models, Some(&config), ModelSlot::Speech)?;
                Ok(SpeechAccess { config, key, meter: None })
            });
        }
        let shared = self.shared_models();
        let own = self.read(|u| {
            let models = Models::read(u.store.as_ref())?;
            if shared.is_some() && models.settings.speech_unset() {
                return Ok(None);
            }
            // A recogniser on this computer has no endpoint, so no key.
            let (config, key) =
                card_access(&models, models.settings.speech.as_ref(), ModelSlot::Speech)?;
            Ok(Some(SpeechAccess { config, key, meter: None }))
        })?;
        match (own, shared) {
            (Some(access), _) => Ok(access),
            (None, Some(shared)) => shared.speech_access(),
            (None, None) => Err(no_server_models()),
        }
    }

    /// The voice, with the key it needs -- [`Vault::speech_access`] for the
    /// card that turns the assistant's words into speech, on the same terms.
    ///
    /// With the person's pronunciations, which are the assistant's settings'
    /// -- and none when this vault's backend keeps no assistant, or they
    /// cannot be read: the voice still speaks, for Listen and a call as much
    /// as for the assistant.
    ///
    /// Unset on a server's vault, the server's voice speaks -- with *this*
    /// person's pronunciations, which are theirs and not the server's.
    ///
    /// A choice of this device's own comes before both.
    pub fn voice_access(&self) -> Result<VoiceAccess> {
        self.voice_access_for(self.device_speech().voice)
    }

    /// [`Vault::voice_access`] for a device that chose `device` for itself:
    /// see [`Vault::speech_access_for`].
    pub fn voice_access_for(&self, device: Option<VoiceConfig>) -> Result<VoiceAccess> {
        let shared = self.shared_models();
        let own = self.read(|u| {
            let models = Models::read(u.store.as_ref())?;
            if let Some(voice) = &device {
                return card_access(&models, Some(voice), ModelSlot::Voice).map(Some);
            }
            if shared.is_some() && models.settings.voice_unset() {
                return Ok(None);
            }
            card_access(&models, models.settings.voice.as_ref(), ModelSlot::Voice).map(Some)
        })?;
        let served = match (&own, &shared) {
            (None, Some(shared)) => Some(shared.voice_access()?),
            _ => None,
        };
        let pronunciations = match self.supports_agent().then(|| self.agent_settings()) {
            Some(Ok(settings)) => settings.pronunciations,
            Some(Err(e)) => {
                tracing::warn!(error = %e, "could not read how words are to be said");
                Vec::new()
            }
            None => Vec::new(),
        };
        if let Some(mut access) = served {
            access.pronunciations = pronunciations;
            return Ok(access);
        }
        let (config, key) = own.ok_or_else(no_server_models)?;
        Ok(VoiceAccess { config, key, pronunciations, meter: None })
    }

    /// The picture model, with the key it needs -- [`Vault::speech_access`]
    /// for the card that makes a picture, on the same terms.
    ///
    /// Unset on a server's vault, the server's picture model answers.
    pub fn image_access(&self) -> Result<ImageAccess> {
        let shared = self.shared_models();
        let own = self.read(|u| {
            let models = Models::read(u.store.as_ref())?;
            if shared.is_some() && models.settings.image_unset() {
                return Ok(None);
            }
            let (config, key) =
                card_access(&models, models.settings.image.as_ref(), ModelSlot::Image)?;
            Ok(Some(ImageAccess { config, key, meter: None }))
        })?;
        match (own, shared) {
            (Some(access), _) => Ok(access),
            (None, Some(shared)) => shared.image_access(),
            (None, None) => Err(no_server_models()),
        }
    }

    /// Which slots the server answers for, and what the server's models are,
    /// keyless: what Settings → Models needs to say "the server's" beside a
    /// card. On a personal installation `shared` is false and nothing is
    /// listed. The person's own settings stay [`Vault::model_settings`]'s.
    pub fn model_sources(&self) -> Result<ModelSources> {
        let Some(shared) = self.shared_models() else {
            return Ok(ModelSources {
                shared: false,
                slots: Vec::new(),
                settings: None,
                acknowledgement: None,
            });
        };
        let own = self.model_settings()?;
        let server = shared.model_settings()?;
        let slots = ALL_SLOTS
            .into_iter()
            .filter(|slot| own.is_unset(*slot) && served_by(&server, *slot, &own))
            .collect();
        let acknowledgement = Some(server_acknowledgement(&server.acknowledgement_name()));
        Ok(ModelSources { shared: true, slots, settings: Some(server), acknowledgement })
    }

    /// The speech model as chosen, and whether a key is stored for where it
    /// points -- what meeting notes need to say whether they could run,
    /// without the key itself ever leaving this function. `None` when no
    /// speech model is chosen.
    ///
    /// This device's own choice when it has one ([`Vault::set_device_speech`]),
    /// since that is what would run.
    pub fn speech_and_keyed(&self) -> Result<(Option<SpeechConfig>, bool)> {
        let device = self.device_speech().speech;
        self.read(|u| {
            let models = Models::read(u.store.as_ref())?;
            let speech = device.or_else(|| models.settings.speech.clone());
            let keyed = speech
                .as_ref()
                .and_then(SpeechConfig::endpoint)
                .is_some_and(|e| models.key_for(e).is_some());
            Ok((speech, keyed))
        })
    }

    /// What this device hears and speaks with instead of the vault's choice
    /// -- none by default. Kept in memory only: the app that opened the vault
    /// here keeps it in its own settings and hands it over, so that a choice
    /// made for one device never changes another's. Asked for at every
    /// [`Vault::speech_access`] and [`Vault::voice_access`], so a change
    /// reaches whatever is built next.
    pub fn set_device_speech(&self, choice: crate::speech::DeviceSpeech) {
        *self.device_speech.write().unwrap_or_else(|e| e.into_inner()) = choice;
    }

    /// This device's own choice, as last handed over.
    pub fn device_speech(&self) -> crate::speech::DeviceSpeech {
        self.device_speech.read().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

/// Every slot, in the order the pane draws them.
const ALL_SLOTS: [ModelSlot; 7] = [
    ModelSlot::Large,
    ModelSlot::Medium,
    ModelSlot::Small,
    ModelSlot::Decision,
    ModelSlot::Speech,
    ModelSlot::Voice,
    ModelSlot::Image,
];

/// Whether the server answers for `tier`: the person has not set it. Large
/// unset follows Medium, so it is the server's only when Medium is too --
/// somebody who chose their own Medium has told Large where to run.
fn serves_tier(own: &ModelSettings, tier: ModelTier) -> bool {
    match tier {
        ModelTier::Large => own.large_unset() && own.medium_unset(),
        ModelTier::Medium => own.medium_unset(),
        ModelTier::Small => own.small_unset(),
    }
}

/// Whether the server really has something to answer for `slot` -- an unset
/// optional slot the server has not set either is nobody's, and is not drawn
/// as the server's. Large and Medium always resolve.
fn served_by(server: &ModelSettings, slot: ModelSlot, own: &ModelSettings) -> bool {
    match slot {
        ModelSlot::Large => serves_tier(own, ModelTier::Large),
        ModelSlot::Medium => true,
        ModelSlot::Small => !server.small_unset(),
        ModelSlot::Decision => !server.decision_unset(),
        ModelSlot::Speech => !server.speech_unset(),
        ModelSlot::Voice => !server.voice_unset(),
        ModelSlot::Image => !server.image_unset(),
    }
}

/// The models and their keys, as one read sees them.
struct Models {
    settings: ModelSettings,
    keys: ModelKeys,
}

impl Models {
    /// Read the models as they stand: the defaults where none were saved.
    fn read(store: &dyn JournalStore) -> Result<Models> {
        let keys = read_keys(store)?;
        let settings = store.model_settings()?.unwrap_or_default();
        Ok(Models { settings, keys })
    }

    fn key_for(&self, endpoint: &str) -> Option<&str> {
        self.keys.get(endpoint).map(String::as_str)
    }
}

/// The sealed key map, or an empty one -- including on a backend with no
/// secret store, which has nowhere a key could be.
fn read_keys(store: &dyn JournalStore) -> Result<ModelKeys> {
    let Some(secrets) = store.secrets() else { return Ok(BTreeMap::new()) };
    match secrets.get_secret(MODEL_KEYS_OWNER_KIND, MODEL_KEYS_OWNER_ID)? {
        Some(bytes) => serde_json::from_slice(&bytes)
            .map_err(|e| Error::Invalid(format!("the stored model keys could not be read: {e}"))),
        None => Ok(BTreeMap::new()),
    }
}

/// Seal the key map, or delete the row when it is empty, so a vault with no
/// keys holds no row that says it once had some.
fn write_keys(store: &dyn JournalStore, keys: &ModelKeys) -> Result<()> {
    let secrets = store.secrets().ok_or(Error::Unsupported("storing an API key"))?;
    if keys.is_empty() {
        return secrets.delete_secret(MODEL_KEYS_OWNER_KIND, MODEL_KEYS_OWNER_ID);
    }
    let bytes = serde_json::to_vec(keys)
        .map_err(|e| Error::Invalid(format!("the model keys could not be sealed: {e}")))?;
    secrets.put_secret(MODEL_KEYS_OWNER_KIND, MODEL_KEYS_OWNER_ID, &bytes)
}

/// Where a key set on `slot`'s card is filed: the endpoint it points at.
/// A decision or speech model on this computer points at none, and says so
/// rather than reading as switched off.
fn key_endpoint(settings: &ModelSettings, slot: ModelSlot) -> Result<&str> {
    if slot == ModelSlot::Decision && settings.decision.as_ref().is_some_and(|d| d.is_local()) {
        return Err(Error::Invalid("a decision model on this computer needs no key".into()));
    }
    if slot == ModelSlot::Speech
        && settings.speech.as_ref().is_some_and(|s| s.transcriber.local_model().is_some())
    {
        return Err(Error::Invalid("a speech model on this computer needs no key".into()));
    }
    if slot == ModelSlot::Voice
        && settings.voice.as_ref().is_some_and(|v| v.synthesiser.local_voice().is_some())
    {
        return Err(Error::Invalid("a voice on this computer needs no key".into()));
    }
    if slot == ModelSlot::Image
        && settings.image.as_ref().is_some_and(|image| image.generator.local_model().is_some())
    {
        return Err(Error::Invalid("an image model on this computer needs no key".into()));
    }
    settings.endpoint_of(slot).ok_or_else(|| switched_off(slot))
}

/// A card that is not one of the tiers and carries no mail: the speech
/// model, the voice and the picture model. What [`card_access`] needs of each.
trait Card: Clone {
    /// How errors name it: "the voice cannot be used".
    const WHAT: &'static str;
    fn validate(&self) -> Result<()>;
    fn endpoint(&self) -> Option<&str>;
    fn needs_key(&self) -> bool;
}

impl Card for SpeechConfig {
    const WHAT: &'static str = "the speech model";
    fn validate(&self) -> Result<()> {
        SpeechConfig::validate(self)
    }
    fn endpoint(&self) -> Option<&str> {
        SpeechConfig::endpoint(self)
    }
    fn needs_key(&self) -> bool {
        SpeechConfig::needs_key(self)
    }
}

impl Card for VoiceConfig {
    const WHAT: &'static str = "the voice";
    fn validate(&self) -> Result<()> {
        VoiceConfig::validate(self)
    }
    fn endpoint(&self) -> Option<&str> {
        VoiceConfig::endpoint(self)
    }
    fn needs_key(&self) -> bool {
        VoiceConfig::needs_key(self)
    }
}

impl Card for ImageConfig {
    const WHAT: &'static str = "the image model";
    fn validate(&self) -> Result<()> {
        ImageConfig::validate(self)
    }
    fn endpoint(&self) -> Option<&str> {
        ImageConfig::endpoint(self)
    }
    fn needs_key(&self) -> bool {
        ImageConfig::needs_key(self)
    }
}

/// `card` as saved, and the key filed for where it points: switched off is
/// an error, a card that does not validate is one, and so is one that needs
/// a key and has none -- so a missing key is never first noticed as nothing
/// happening.
fn card_access<C: Card>(
    models: &Models,
    card: Option<&C>,
    slot: ModelSlot,
) -> Result<(C, Option<String>)> {
    let config = card.ok_or_else(|| switched_off(slot))?;
    config.validate().map_err(|e| match e {
        Error::Invalid(why) => Error::Invalid(format!(
            "{} cannot be used: {why}; fix it in Settings → Models",
            C::WHAT
        )),
        other => other,
    })?;
    let endpoint = config.endpoint();
    let key = endpoint.and_then(|e| models.key_for(e)).map(str::to_string);
    if key.is_none() && config.needs_key() {
        return Err(Error::Invalid(format!(
            "no API key is set for {}'s endpoint ({}); add one in Settings → Models",
            C::WHAT,
            endpoint.unwrap_or_default()
        )));
    }
    Ok((config.clone(), key))
}

/// Deferred to the server's models when there are none: cannot happen, as a
/// door defers only when it holds them, but a door never panics.
fn no_server_models() -> Error {
    Error::Invalid("the server's models are not available".into())
}

fn switched_off(slot: ModelSlot) -> Error {
    Error::Invalid(format!(
        "no {} model is configured; set one in Settings → Models",
        slot.label().to_lowercase()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crypto::KdfParams;
    use crate::imagegen::ImageAccess;
    use crate::llm::{LLMConfig, SharedModels};
    use crate::speech::{SpeechAccess, VoiceAccess};
    use crate::vault::VaultConfig;
    use std::sync::Arc;

    /// A server that has a small model, with a key, and nothing else.
    struct Server;

    impl SharedModels for Server {
        fn model_access(&self, tier: ModelTier) -> Result<ModelAccess> {
            if tier == ModelTier::Small {
                Ok(ModelAccess {
                    tier,
                    config: LLMConfig::small(),
                    key: Some("the-servers-key".into()),
                    acknowledgement: "api.example.com".into(),
                    meter: None,
                })
            } else {
                Err(Error::Invalid("the server's other tiers".into()))
            }
        }
        fn decision_access(&self) -> Result<DecisionAccess> {
            Err(Error::Invalid("the server's decision model".into()))
        }
        fn speech_access(&self) -> Result<SpeechAccess> {
            Err(Error::Invalid("the server's speech model".into()))
        }
        fn voice_access(&self) -> Result<VoiceAccess> {
            Err(Error::Invalid("the server's voice".into()))
        }
        fn image_access(&self) -> Result<ImageAccess> {
            Err(Error::Invalid("the server's picture model".into()))
        }
        fn model_settings(&self) -> Result<ModelSettings> {
            Ok(ModelSettings { small: Some(LLMConfig::small()), ..ModelSettings::default() })
        }
    }

    fn vault(dir: &std::path::Path) -> Vault {
        let config = VaultConfig {
            name: "Test".into(),
            backend: "memory".into(),
            settings: Default::default(),
            password: Some("pw".into()),
            kdf: KdfParams::insecure_fast(),
            auto_lock_seconds: 0,
            forget_key_seconds: 0,
        };
        Vault::create(dir, config, crate::testing::registry()).unwrap()
    }

    fn message(e: Result<impl std::fmt::Debug>) -> String {
        e.unwrap_err().to_string()
    }

    #[test]
    fn without_a_server_every_door_answers_from_the_vault_alone() {
        let dir = tempfile::tempdir().unwrap();
        let v = vault(dir.path());
        assert!(message(v.model_access(ModelTier::Small)).contains("no small model"));
        assert!(message(v.decision_access()).contains("no decision model"));
        assert!(message(v.speech_access()).contains("no speech model"));
        let sources = v.model_sources().unwrap();
        assert!(!sources.shared && sources.slots.is_empty() && sources.settings.is_none());
    }

    #[test]
    fn with_a_server_an_unset_slot_is_answered_by_it_and_the_consent_is_the_servers() {
        let dir = tempfile::tempdir().unwrap();
        let v = vault(dir.path());
        v.set_shared_models(Some(Arc::new(Server)));

        let small = v.model_access(ModelTier::Small).unwrap();
        assert_eq!(small.key.as_deref(), Some("the-servers-key"));
        assert_eq!(small.acknowledgement, "server:api.example.com");
        // Medium is at its default, so it is the server's to answer for too.
        assert!(message(v.model_access(ModelTier::Medium)).contains("the server's other tiers"));
        assert!(message(v.decision_access()).contains("the server's decision model"));
        assert!(message(v.speech_access()).contains("the server's speech model"));
        assert!(message(v.voice_access()).contains("the server's voice"));
        assert!(message(v.image_access()).contains("the server's picture model"));

        let sources = v.model_sources().unwrap();
        assert!(sources.shared);
        assert!(sources.slots.contains(&ModelSlot::Small));
        assert!(sources.slots.contains(&ModelSlot::Medium));
        // The server has no decision model, so it is not drawn as its.
        assert!(!sources.slots.contains(&ModelSlot::Decision));
        assert_eq!(sources.acknowledgement.as_deref(), Some("server:https://api.openai.com/v1"));
        // The person's own settings are still only theirs.
        assert!(v.model_settings().unwrap().small.is_none());
    }

    #[test]
    fn a_slot_the_person_set_is_not_the_servers() {
        let default = ModelSettings::default();
        let mut own = default.clone();
        own.small = Some(LLMConfig::small());
        assert!(serves_tier(&default, ModelTier::Small));
        assert!(!serves_tier(&own, ModelTier::Small));
        // Large follows Medium: their own Medium keeps Large on it.
        assert!(serves_tier(&default, ModelTier::Large));
        own.medium.model.model = "mine".into();
        assert!(!serves_tier(&own, ModelTier::Medium));
        assert!(!serves_tier(&own, ModelTier::Large));
        own.large = Some(LLMConfig::large());
        assert!(!serves_tier(&own, ModelTier::Large));
    }
}
