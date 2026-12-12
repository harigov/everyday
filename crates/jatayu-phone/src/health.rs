//! Health data: Health Connect on Android, HealthKit on iOS.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use tauri::Runtime;

use crate::{NO_ARGS, Phone, Result};

/// What [`Phone::health_read`] read: one batch to send, and the cursor to
/// commit once the computer has taken it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HealthRead {
    /// A `jatayu_core::health::connect::phone::PhoneHealthBatch`, as JSON:
    /// `records`, `workouts`, and the readings sent before that the phone
    /// takes back (`retract`, Android only: a record changed on the phone).
    /// Passed to the computer as it is, in several calls when it is large.
    pub batch: Value,
    /// Opaque to Rust: where the next read starts, once committed.
    pub cursor: String,
    /// More is waiting: read again after committing this one.
    #[serde(default)]
    pub more: bool,
}

impl<R: Runtime> Phone<R> {
    /// The next batch of health data since the last committed cursor.
    pub async fn health_read(&self) -> Result<HealthRead> {
        self.run("healthRead", NO_ARGS).await
    }

    /// The computer has taken the batch `cursor` came with: read on from it.
    /// On Android the cursor holds what was sent for each record too, so a
    /// record changed later can be taken back; that moves on only here.
    pub async fn health_commit(&self, cursor: &str) -> Result<()> {
        let _: Value = self.run("healthCommit", serde_json::json!({ "cursor": cursor })).await?;
        Ok(())
    }

    /// Forget where health reading had got to, so the next read starts over
    /// (a new source on the computer, which has none of it).
    pub async fn health_reset(&self) -> Result<()> {
        let _: Value = self.run("healthReset", NO_ARGS).await?;
        Ok(())
    }
}
