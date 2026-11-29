//! The system vault: an ordinary vault whose key is the server's.
//!
//! What the administrator owns lives here, sealed: the shared models and
//! their keys, OAuth client secrets, backup credentials. It is never copied
//! into anybody's backup but the server's own, and it holds nobody's key and
//! nobody's data. It unlocks with the administrator's passphrase, or at boot
//! from a machine credential (`systemd-creds`, ideally sealed to the TPM)
//! that holds its data key: `$CREDENTIALS_DIRECTORY/jatayu-system-key`.
//!
//! CONTRACT STUB (multi-user, wave 2): the vault-crate owner writes it.

use crate::layout::ServerLayout;
use jatayu_core::Vault;
use jatayu_core::error::{Error, Result};
use std::sync::Arc;

/// The name of the machine credential holding the system vault's key.
pub const CREDENTIAL_NAME: &str = "jatayu-system-key";

/// See the module docs.
pub struct SystemVault {
    pub vault: Arc<Vault>,
}

impl SystemVault {
    /// Make the system vault under `layout`, sealed by `passphrase`, and
    /// leave it unlocked. Refuses if one is already there.
    pub fn create(layout: &ServerLayout, passphrase: &str) -> Result<Self> {
        let _ = (layout, passphrase);
        Err(Error::Unsupported("the system vault is not built yet"))
    }

    /// Open the system vault, locked.
    pub fn open(layout: &ServerLayout) -> Result<Self> {
        let _ = layout;
        Err(Error::Unsupported("the system vault is not built yet"))
    }

    /// Unlock with the machine credential, when systemd handed one over
    /// (`$CREDENTIALS_DIRECTORY`). `Ok(false)`: there is none.
    pub fn unlock_from_credential(&self) -> Result<bool> {
        Ok(false)
    }

    /// Unlock with the administrator's passphrase.
    pub fn unlock(&self, passphrase: &str) -> Result<()> {
        let _ = passphrase;
        Err(Error::Unsupported("the system vault is not built yet"))
    }

    /// The data key, as text, for `systemd-creds encrypt` -- proves the
    /// passphrase first.
    pub fn export_key(&self, passphrase: &str) -> Result<jatayu_core::crypto::KeyText> {
        let _ = passphrase;
        Err(Error::Unsupported("the system vault is not built yet"))
    }
}
