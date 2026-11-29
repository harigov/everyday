//! Signing in to a server holding several people's vaults, joining one, and
//! letting this device unlock the vault after the server restarts.
//!
//! CONTRACT STUB (multi-user, wave 2): the client owner writes these.

use super::RemoteClient;
use crate::pairing::Invite;
use crate::wire::Hello;
use jatayu_core::VaultStatus;
use jatayu_service::Ctx;
use jatayu_service::error::{CommandError, CommandResult, codes};

fn not_yet() -> CommandError {
    CommandError::new(codes::UNSUPPORTED, "several people on one server is not built yet")
}

impl RemoteClient {
    /// Sign in to the server `invite` names (a link with no code) as `user`,
    /// pinning its certificate as pairing does, and get this device a token.
    /// Answers the client and the token to keep.
    pub async fn login(
        invite: &Invite,
        user: &str,
        password: &str,
        device_name: &str,
        desktop: bool,
    ) -> CommandResult<(Self, String)> {
        let _ = (invite, user, password, device_name, desktop);
        Err(not_yet())
    }

    /// Join the server `invite` names with its invitation `code`, choosing
    /// `password`. Answers the client, the token to keep, and the recovery
    /// code to show once.
    pub async fn enroll(
        invite: &Invite,
        code: &str,
        password: &str,
        device_name: &str,
        desktop: bool,
        timezone: Option<&str>,
    ) -> CommandResult<(Self, String, String)> {
        let _ = (invite, code, password, device_name, desktop, timezone);
        Err(not_yet())
    }

    /// What the server says of itself, whole.
    pub async fn hello(&self) -> CommandResult<Hello> {
        Err(not_yet())
    }

    /// Let this device unlock the vault after a restart: send `device_key`
    /// (this device's own half, hex) with the password; the server keeps the
    /// vault's key wrapped under it.
    pub async fn enable_device_unlock(
        &self,
        ctx: &Ctx,
        password: &str,
        device_key: &str,
    ) -> CommandResult<()> {
        let _ = (ctx, password, device_key);
        Err(not_yet())
    }

    /// Unlock the vault with this device's half of the key.
    pub async fn unlock_device(&self, ctx: &Ctx, device_key: &str) -> CommandResult<VaultStatus> {
        let _ = (ctx, device_key);
        Err(not_yet())
    }

    /// Stop this device unlocking the vault: the server drops its half.
    pub async fn disable_device_unlock(&self, ctx: &Ctx) -> CommandResult<()> {
        let _ = ctx;
        Err(not_yet())
    }
}
