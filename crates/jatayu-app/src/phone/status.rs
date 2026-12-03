//! What the settings page is shown about the phone's own half: every
//! `phone_*` command answers with it (`PhoneStatus` in `ui/src/lib/types.ts`,
//! whose shape this is, field for field).
//!
//! Two sources go into it: what the native side says now (what this phone
//! can do and has been allowed to -- asked every time, since a person may
//! take a permission away in the system's settings and nothing tells the
//! app), and `phone.json` (what the person turned on here and what became of
//! each feature's last sync). Generic over the permission's type so the shape
//! can be tested on a desktop, where the plugin that names them is not built.

use std::collections::BTreeMap;

use jatayu_service::error::{CommandError, codes};
use jiff::Timestamp;
use serde::Serialize;

use super::config::Outcome;

/// `PhoneStatus`.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PhoneStatus<P> {
    /// `"android"` or `"ios"`.
    pub platform: &'static str,
    /// The name this phone's usage is filed under in Screen time.
    pub device: String,
    pub usage: FeatureStatus,
    pub guard: GuardStatus<P>,
    pub health: HealthStatus,
    /// What the native side said about itself, when it said anything ("Run
    /// xcodegen generate"), or why it could not be asked. Never about Health
    /// alone, which is [`HealthStatus::note`]: this is shown on the Screen
    /// time page.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// `PhoneFeature`: one of the three, as the page draws its switch.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct FeatureStatus {
    /// The person turned it on here.
    pub enabled: bool,
    /// This phone can do it at all.
    pub available: bool,
    /// ...and its system allows it.
    pub permitted: bool,
    /// When its last sync worked.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_at: Option<Timestamp>,
    /// Why its last sync failed; absent when it worked.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
}

impl FeatureStatus {
    pub(crate) fn new(enabled: bool, available: bool, permitted: bool, last: &Outcome) -> Self {
        Self {
            enabled,
            available,
            permitted,
            last_at: last.at,
            last_error: (!last.error.is_empty()).then(|| last.error.clone()),
        }
    }
}

/// The focus guard: a feature, and what it still needs and is doing.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct GuardStatus<P> {
    #[serde(flatten)]
    pub feature: FeatureStatus,
    /// What it still needs before it can enforce anything; each is a button
    /// to the system's page for it.
    pub missing: Vec<P>,
    /// On and enforcing.
    pub running: bool,
    /// How many limits it is enforcing on this phone.
    pub limits: u32,
    /// iPhone: what was chosen there for each limit, in words, by limit id.
    pub picked: BTreeMap<String, String>,
}

/// Health: a feature, and the source on the computer it sends to.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct HealthStatus {
    #[serde(flatten)]
    pub feature: FeatureStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_id: Option<String>,
    /// What the native side said about Health ("Health Connect needs to be
    /// installed or updated"), for the Health page.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// A failure the computer answered with, as the settings page says it under
/// the feature it stopped: a sentence for a person, not a code.
///
/// The one every phone meets is its own sentence -- the vault locked on the
/// computer, which the person fixes there and the sync then gets past by
/// itself. The rest are the server's own messages, which are written to be
/// read; they start in lower case because they are usually read after
/// something ("could not save: ..."), and here they stand alone.
pub(crate) fn said(error: &CommandError) -> String {
    match error.code.as_str() {
        codes::LOCKED => "The vault on the computer is locked".to_string(),
        codes::NO_VAULT => "The computer has no vault open".to_string(),
        _ => capitalised(error.message.trim()),
    }
}

fn capitalised(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => "The computer did not say what went wrong".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_status_is_the_shape_the_interface_reads() {
        let worked =
            Outcome { at: Some("2026-12-02T10:00:00Z".parse().unwrap()), error: String::new() };
        let failing = Outcome { at: None, error: "The vault on the computer is locked".into() };
        let status = PhoneStatus {
            platform: "android",
            device: "Google Pixel 7".into(),
            usage: FeatureStatus::new(true, true, true, &worked),
            guard: GuardStatus {
                feature: FeatureStatus::new(true, true, false, &Outcome::default()),
                missing: vec!["overlay", "notifications"],
                running: false,
                limits: 2,
                picked: BTreeMap::new(),
            },
            health: HealthStatus {
                feature: FeatureStatus::new(true, true, true, &failing),
                source_id: Some("hsrc_1".into()),
                note: None,
            },
            note: None,
        };
        assert_eq!(
            serde_json::to_value(&status).unwrap(),
            json!({
                "platform": "android",
                "device": "Google Pixel 7",
                "usage": {
                    "enabled": true, "available": true, "permitted": true,
                    "lastAt": "2026-12-02T10:00:00Z",
                },
                "guard": {
                    "enabled": true, "available": true, "permitted": false,
                    "missing": ["overlay", "notifications"],
                    "running": false,
                    "limits": 2,
                    "picked": {},
                },
                "health": {
                    "enabled": true, "available": true, "permitted": true,
                    "lastError": "The vault on the computer is locked",
                    "sourceId": "hsrc_1",
                },
            })
        );
    }

    #[test]
    fn notes_and_what_was_picked_on_an_iphone_are_there_when_there_are_some() {
        let off = FeatureStatus::new(false, false, false, &Outcome::default());
        let picked = BTreeMap::from([("social".to_string(), "3 apps, 1 category".to_string())]);
        let status = PhoneStatus::<&str> {
            platform: "ios",
            device: "An iPhone".into(),
            usage: off.clone(),
            guard: GuardStatus {
                feature: off.clone(),
                missing: vec![],
                running: true,
                limits: 1,
                picked,
            },
            health: HealthStatus {
                feature: off,
                source_id: None,
                note: Some("Health data is not available on this device".into()),
            },
            note: Some("Run xcodegen generate".into()),
        };
        let value = serde_json::to_value(&status).unwrap();
        assert_eq!(value["note"], "Run xcodegen generate");
        assert_eq!(value["health"]["note"], "Health data is not available on this device");
        assert_eq!(value["guard"]["picked"], json!({ "social": "3 apps, 1 category" }));
        assert!(value["health"].get("sourceId").is_none());
    }

    #[test]
    fn a_locked_vault_is_said_in_a_sentence_and_the_rest_as_the_server_wrote_it() {
        assert_eq!(
            said(&CommandError::new(codes::LOCKED, "the vault is locked")),
            "The vault on the computer is locked"
        );
        assert_eq!(
            said(&CommandError::new(codes::UNREACHABLE, "could not reach the computer")),
            "Could not reach the computer"
        );
        assert_eq!(
            said(&CommandError::new(codes::INTERNAL, "  ")),
            "The computer did not say what went wrong"
        );
    }
}
