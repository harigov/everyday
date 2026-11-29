//! The system vault: an ordinary vault whose key is the server's.
//!
//! What the administrator owns lives here, sealed: the shared models and
//! their keys, OAuth client secrets, backup credentials. It is never copied
//! into anybody's backup but the server's own, and it holds nobody's key and
//! nobody's data. It unlocks with the administrator's passphrase, or at boot
//! from a machine credential (`systemd-creds`, ideally sealed to the TPM)
//! that holds its data key: `$CREDENTIALS_DIRECTORY/jatayu-system-key`.

use crate::layout::ServerLayout;
use jatayu_core::crypto::{KdfParams, KeyText};
use jatayu_core::error::{Error, Result};
use jatayu_core::{Vault, VaultConfig};
use std::path::Path;
use std::sync::Arc;

/// The name of the machine credential holding the system vault's key.
pub const CREDENTIAL_NAME: &str = "jatayu-system-key";

/// The cost of turning the administrator's passphrase into a key. Dearer
/// than a person's default: it is paid once per boot or admin session, and
/// this vault holds every shared secret on the server.
const STRONG_KDF: KdfParams = KdfParams { memory_kib: 256 * 1024, iterations: 4, lanes: 4 };

/// See the module docs.
pub struct SystemVault {
    pub vault: Arc<Vault>,
}

impl SystemVault {
    /// Make the system vault under `layout`, sealed by `passphrase`, and
    /// leave it unlocked. Refuses if one is already there.
    pub fn create(layout: &ServerLayout, passphrase: &str) -> Result<Self> {
        Self::create_with(layout, passphrase, STRONG_KDF)
    }

    /// [`SystemVault::create`] with chosen key-derivation costs, for tests
    /// that cannot spend a quarter of a gigabyte per vault.
    pub fn create_with(layout: &ServerLayout, passphrase: &str, kdf: KdfParams) -> Result<Self> {
        crate::validate_password(passphrase)?;
        let path = layout.system_vault();
        if Vault::exists(&path) {
            return Err(Error::AlreadyInitialised(path));
        }
        layout.ensure()?;
        let config = VaultConfig {
            name: "Jatayu server".into(),
            password: Some(passphrase.to_string()),
            kdf,
            // Nobody is at the screen: it never hides, and never forgets
            // its key until the process ends.
            auto_lock_seconds: 0,
            forget_key_seconds: 0,
            ..VaultConfig::default()
        };
        let vault = crate::create(&path, config)?;
        vault.unlock(Some(passphrase))?;
        Ok(Self { vault: Arc::new(vault) })
    }

    /// Open the system vault, locked.
    pub fn open(layout: &ServerLayout) -> Result<Self> {
        Ok(Self { vault: Arc::new(crate::open(&layout.system_vault())?) })
    }

    /// Unlock with the machine credential, when systemd handed one over
    /// (`$CREDENTIALS_DIRECTORY`). `Ok(false)`: there is none.
    pub fn unlock_from_credential(&self) -> Result<bool> {
        match std::env::var_os("CREDENTIALS_DIRECTORY") {
            Some(dir) if !dir.is_empty() => self.unlock_from_credential_in(Path::new(&dir)),
            _ => Ok(false),
        }
    }

    /// [`SystemVault::unlock_from_credential`] reading the credential from
    /// `dir`. A credential that is there but wrong is an error, not
    /// "none": the administrator should hear that the boot key is stale.
    pub fn unlock_from_credential_in(&self, dir: &Path) -> Result<bool> {
        let file = dir.join(CREDENTIAL_NAME);
        let text = match std::fs::read_to_string(&file) {
            Ok(t) => KeyText::new(t),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
            Err(e) => return Err(Error::io(&file, e)),
        };
        self.vault.unlock_with_key(text.as_str().trim())?;
        Ok(true)
    }

    /// Unlock with the administrator's passphrase.
    pub fn unlock(&self, passphrase: &str) -> Result<()> {
        self.vault.unlock(Some(passphrase))
    }

    /// The data key, as text, for `systemd-creds encrypt` -- proves the
    /// passphrase first.
    pub fn export_key(&self, passphrase: &str) -> Result<KeyText> {
        self.vault.export_data_key(Some(passphrase))
    }
}
