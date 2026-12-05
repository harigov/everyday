//! What the vault keeps for push notifications to the person's phones: the
//! key this vault signs its pushes with, and every phone (or browser) that
//! asked for them -- see `jatayu_service::push`.
//!
//! One sealed secret, opaque here: the service decides its shape, as it does
//! for a backup's S3 keys. It is a secret and not a settings row because the
//! signing key must never reach the interface, and because a phone's push
//! address and keys are only good for sending it notifications -- nothing
//! anybody draws, nothing a change event should announce. Kept in the
//! secrets table every store already has, so it needs no schema step and
//! goes into a backup with the rest: a restored vault goes on reaching the
//! same phones.

use super::Vault;
use crate::error::Result;

/// The owner the push state is sealed for in the secrets table. Pinned: a
/// different name would be a different secret.
pub const PUSH_SECRET_OWNER_KIND: &str = "push";
pub const PUSH_SECRET_OWNER_ID: &str = "web";

impl Vault {
    /// The push state as last saved, or `None` before the first phone asked.
    pub fn push_secret(&self) -> Result<Option<Vec<u8>>> {
        self.with_secrets(|s| s.get_secret(PUSH_SECRET_OWNER_KIND, PUSH_SECRET_OWNER_ID))
    }

    /// Replace the push state. Raises no change: see the module doc.
    pub fn save_push_secret(&self, bytes: &[u8]) -> Result<()> {
        self.writable()?;
        self.with_secrets(|s| s.put_secret(PUSH_SECRET_OWNER_KIND, PUSH_SECRET_OWNER_ID, bytes))
    }
}
