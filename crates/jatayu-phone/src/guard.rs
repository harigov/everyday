//! The focus guard: Screen time's limits, kept on the phone.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use tauri::Runtime;

use crate::{NativeStatus, Phone, Result};

/// What the guard is to enforce. `limits` are Screen time's limits exactly
/// as the vault keeps them (`jatayu_core::screentime::SiteLimit`, camelCase
/// JSON), passed through untouched: the native side reads `id`, `name`,
/// `apps`, `enabled`, `dailyMinutes`, `sessionMinutes`, `sessionsPerDay`,
/// `cooldownMinutes`, `days`, `windowStart` and `windowEnd`, and ignores
/// `sites` (a phone cannot see which website a browser is on).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GuardConfig {
    pub enabled: bool,
    #[serde(default)]
    pub limits: Vec<Value>,
}

impl<R: Runtime> Phone<R> {
    /// Hand the guard its limits, and turn it on or off.
    pub async fn set_guard(&self, config: &GuardConfig) -> Result<NativeStatus> {
        self.run("setGuard", config).await
    }

    /// iOS: let the person choose, on the iPhone, which apps, categories and
    /// websites limit `limit_id` covers there. Android answers
    /// [`Error::Unsupported`]: there a limit names its apps itself.
    pub async fn pick_apps(&self, limit_id: &str, name: &str) -> Result<NativeStatus> {
        self.run("pickApps", serde_json::json!({ "limitId": limit_id, "name": name })).await
    }
}
