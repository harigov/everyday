//! The server's shared models: what answers for anyone who has not chosen a
//! model of their own, and the keys behind them.
//!
//! These routes work on the system vault -- the server's own, which holds the
//! models and their keys and nothing of anybody's -- and on nothing else. A
//! key goes in and is never read back: what comes out is the settings and
//! which endpoints have a key stored. The shared door every person's service
//! reads the system vault through takes the settings live, so a save here is
//! what the next request of every person sees.

use super::stats::system_vault_refusal;
use super::{UserAdmin, admin_of};
use crate::host::Host;
use jatayu_core::Vault;
use jatayu_core::llm::{ModelSettings, ModelSlot};
use jatayu_service::error::{CommandError, CommandResult, codes};
use serde::Deserialize;
use serde_json::Value;
use std::sync::Arc;

/// The system vault, open, or the sentence that says why not.
fn open_system_vault(host: &Host) -> CommandResult<Arc<Vault>> {
    let admin: Arc<dyn UserAdmin> = admin_of(host)?;
    let vault = admin.system_vault().ok_or_else(|| system_vault_refusal(false))?;
    if !vault.is_unlocked() {
        return Err(system_vault_refusal(true));
    }
    Ok(vault)
}

/// What a save, a key or a read of the models answers: the settings and which
/// endpoints have a key, in the shape Settings → Models draws.
fn view(vault: &Vault) -> CommandResult<Value> {
    let view = jatayu_service::domains::models::model_settings_view(vault)?;
    serde_json::to_value(view).map_err(|e| CommandError::new(codes::INTERNAL, e.to_string()))
}

/// Run `work` on the system vault away from the request's thread. A vault that
/// closed meanwhile reads as the locked refusal, whatever the vault called it.
async fn on_system_vault<T: Send + 'static>(
    host: &Host,
    work: impl FnOnce(&Vault) -> CommandResult<T> + Send + 'static,
) -> CommandResult<T> {
    let vault = open_system_vault(host)?;
    tokio::task::spawn_blocking(move || work(&vault))
        .await
        .map_err(|e| CommandError::new(codes::INTERNAL, e.to_string()))?
        .map_err(|e| if e.code == codes::LOCKED { system_vault_refusal(true) } else { e })
}

/// `GET /models`.
pub async fn get(host: &Host) -> CommandResult<Value> {
    on_system_vault(host, view).await
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveBody {
    pub settings: ModelSettings,
}

/// `PUT /models`: replace the settings, and answer the new view.
pub async fn save(host: &Host, body: SaveBody) -> CommandResult<Value> {
    on_system_vault(host, move |vault| {
        vault.save_model_settings(&body.settings)?;
        view(vault)
    })
    .await
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KeyBody {
    pub tier: ModelSlot,
    pub key: String,
}

/// `PUT /models/key`: keep a key for the endpoint `tier` points at. A blank
/// one is refused. The key is not echoed, and not written to any log.
pub async fn set_key(host: &Host, body: KeyBody) -> CommandResult<Value> {
    on_system_vault(host, move |vault| {
        vault.set_model_key(body.tier, &body.key)?;
        view(vault)
    })
    .await
}

/// A slot as a path segment spells it (`large`, `medium`, ...).
pub fn slot_from_segment(segment: &str) -> CommandResult<ModelSlot> {
    serde_json::from_value(Value::String(segment.to_string()))
        .map_err(|_| CommandError::new(codes::INVALID, "that is not one of the model slots"))
}

/// `DELETE /models/key/{tier}`.
pub async fn clear_key(host: &Host, tier: ModelSlot) -> CommandResult<Value> {
    on_system_vault(host, move |vault| {
        vault.clear_model_key(tier)?;
        view(vault)
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slot_is_read_from_its_plain_name_and_nothing_else() {
        assert_eq!(slot_from_segment("large").unwrap(), ModelSlot::Large);
        assert_eq!(slot_from_segment("voice").unwrap(), ModelSlot::Voice);
        for bad in ["", "Large", "huge", "../large", "large/"] {
            assert_eq!(slot_from_segment(bad).unwrap_err().code, codes::INVALID, "{bad}");
        }
    }

    #[test]
    fn a_save_takes_settings_and_a_key_takes_a_tier_and_a_key() {
        let save: SaveBody = serde_json::from_value(serde_json::json!({
            "settings": serde_json::to_value(ModelSettings::default()).unwrap()
        }))
        .unwrap();
        assert!(save.settings.large.is_none());
        let key: KeyBody =
            serde_json::from_value(serde_json::json!({ "tier": "medium", "key": "k" })).unwrap();
        assert_eq!((key.tier, key.key.as_str()), (ModelSlot::Medium, "k"));
        assert!(serde_json::from_value::<KeyBody>(serde_json::json!({ "key": "k" })).is_err());
    }
}
