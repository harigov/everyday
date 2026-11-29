//! The directory of people on a server holding several people's vaults.
//!
//! In the clear, by design, and holding nothing secret: who exists, what
//! they sign in as, whether they are active, which vault is theirs, when
//! they last signed in. Never a password, a key, a record or an address.
//! One JSON file, written whole and atomically, by the one server process.
//!
//! CONTRACT STUB (multi-user, wave 2): the vault-crate owner writes the
//! storage and the rules.

use jatayu_core::error::{Error, Result};
use jatayu_core::id::UserId;
use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Where somebody is in joining.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum UserState {
    /// Invited: a single-use code, by its hash, until it expires.
    Invited { code_hash: String, expires_at: Timestamp },
    /// Joined: has a vault and may sign in.
    Active,
    /// Switched off by the administrator: may not sign in, devices revoked.
    Disabled { since: Timestamp },
}

/// One person, as the directory knows them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UserRecord {
    pub id: UserId,
    /// What they sign in as. Unique, lower-case.
    pub handle: String,
    pub display_name: String,
    pub state: UserState,
    /// Their vault's identity, once they have one.
    #[serde(default)]
    pub vault_id: Option<uuid::Uuid>,
    /// May administer the server (only through the admin socket or an
    /// admin token -- never through their own vault).
    #[serde(default)]
    pub is_admin: bool,
    pub created_at: Timestamp,
    #[serde(default)]
    pub last_login: Option<Timestamp>,
}

/// What `UserDirectory::invite` hands back: the person's id and the code to
/// give them, shown once.
pub struct Invitation {
    pub user: UserId,
    pub code: String,
}

/// See the module docs.
pub struct UserDirectory {
    path: PathBuf,
}

fn not_yet() -> Error {
    Error::Unsupported("the directory of people is not built yet")
}

impl UserDirectory {
    /// Open the directory at `path`, creating an empty one if there is none.
    pub fn open(path: &Path) -> Result<Self> {
        Ok(Self { path: path.to_path_buf() })
    }

    /// Everybody, in the order they were added.
    pub fn list(&self) -> Result<Vec<UserRecord>> {
        let _ = &self.path;
        Ok(Vec::new())
    }

    pub fn by_id(&self, id: &UserId) -> Result<Option<UserRecord>> {
        let _ = id;
        Ok(None)
    }

    /// The person who signs in as `handle` (compared case-insensitively).
    pub fn by_handle(&self, handle: &str) -> Result<Option<UserRecord>> {
        let _ = handle;
        Ok(None)
    }

    /// Invite somebody to join as `handle`, valid for `days`.
    pub fn invite(&self, handle: &str, display_name: &str, days: u32) -> Result<Invitation> {
        let _ = (handle, display_name, days);
        Err(not_yet())
    }

    /// The invited person whose code is `code`, if it is current. Does not
    /// use it up -- [`UserDirectory::activate`] does.
    pub fn redeem(&self, code: &str) -> Result<Option<UserRecord>> {
        let _ = code;
        Ok(None)
    }

    /// `user` joined: their vault is `vault_id`; the code is spent.
    pub fn activate(&self, user: &UserId, vault_id: uuid::Uuid) -> Result<()> {
        let _ = (user, vault_id);
        Err(not_yet())
    }

    pub fn disable(&self, user: &UserId) -> Result<()> {
        let _ = user;
        Err(not_yet())
    }

    pub fn enable(&self, user: &UserId) -> Result<()> {
        let _ = user;
        Err(not_yet())
    }

    /// Take `user` out of the directory (their files are the caller's to
    /// delete or keep).
    pub fn remove(&self, user: &UserId) -> Result<()> {
        let _ = user;
        Err(not_yet())
    }

    /// Record a sign-in.
    pub fn signed_in(&self, user: &UserId, at: Timestamp) -> Result<()> {
        let _ = (user, at);
        Ok(())
    }

    /// Add an already-made vault as an active person -- the server's first
    /// person, adopting an existing installation's vault in place.
    pub fn adopt(
        &self,
        handle: &str,
        display_name: &str,
        vault_id: Option<uuid::Uuid>,
        is_admin: bool,
    ) -> Result<UserRecord> {
        let _ = (handle, display_name, vault_id, is_admin);
        Err(not_yet())
    }
}
