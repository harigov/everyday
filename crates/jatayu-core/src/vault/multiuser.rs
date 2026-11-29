//! A vault on a server holding several people's vaults: where its files go,
//! whose models it may use, and what it is called in the server's directory.
//!
//! Nothing here is consulted on a personal installation: no layout, no
//! shared models, and every path and door reads exactly what it always read.

use super::Vault;
use crate::error::Result;
use crate::host::UserLayout;
use crate::llm::{DecisionAccess, ModelAccess, ModelSettings, ModelTier, SharedModels};
use std::sync::Arc;

impl Vault {
    /// Tell this vault where its person's files live on a server: its Files
    /// folder and the scratch directory its decrypted copies and staging
    /// go to. Set before the vault unlocks; a personal installation never
    /// calls it.
    pub fn set_layout(&self, layout: UserLayout) {
        *self.layout.write().unwrap_or_else(|e| e.into_inner()) = Some(layout);
    }

    /// This person's layout on a server, or `None` on a personal installation.
    pub fn layout(&self) -> Option<UserLayout> {
        self.layout.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Hand this vault the server's models, for the slots its person has not
    /// set themselves -- see [`SharedModels`]. A personal installation never
    /// calls it.
    pub fn set_shared_models(&self, shared: Option<Arc<dyn SharedModels>>) {
        *self.shared_models.write().unwrap_or_else(|e| e.into_inner()) = shared;
    }

    /// The server's models, when this vault was handed them.
    pub fn shared_models(&self) -> Option<Arc<dyn SharedModels>> {
        self.shared_models.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// What this person has used of the server's models this month, against
    /// their limits -- see [`crate::usage`]. `shared: false`, with nothing
    /// in it, on a personal installation and wherever the server's models
    /// are not counted. Counts only; never what was asked.
    pub fn usage_summary(&self) -> crate::usage::UsageSummary {
        self.shared_models()
            .and_then(|shared| match shared.usage() {
                Ok(summary) => summary,
                Err(e) => {
                    tracing::warn!(error = %e, "could not read this month's usage");
                    None
                }
            })
            .unwrap_or_default()
    }

    /// This vault's identity, minted when it was made (or the first time a
    /// build that knows about it opened it writable): what a server's
    /// directory records, and what a device's unlock wrap is bound to.
    /// `None` only for a vault no build with identities has yet opened
    /// writable.
    pub fn vault_id(&self) -> Option<uuid::Uuid> {
        self.header_read().vault_id
    }
}

/// The server's own vault serves its models to everybody else's: its five
/// doors are exactly the doors every vault has, over its own settings and
/// keys.
impl SharedModels for Vault {
    fn model_access(&self, tier: ModelTier) -> Result<ModelAccess> {
        Vault::model_access(self, tier)
    }
    fn decision_access(&self) -> Result<DecisionAccess> {
        Vault::decision_access(self)
    }
    fn speech_access(&self) -> Result<crate::speech::SpeechAccess> {
        Vault::speech_access(self)
    }
    fn voice_access(&self) -> Result<crate::speech::VoiceAccess> {
        Vault::voice_access(self)
    }
    fn image_access(&self) -> Result<crate::imagegen::ImageAccess> {
        Vault::image_access(self)
    }
    fn model_settings(&self) -> Result<ModelSettings> {
        Vault::model_settings(self)
    }
}
