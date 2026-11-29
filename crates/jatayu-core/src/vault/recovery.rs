//! The recovery code: a second way to the vault's data key, shown once when
//! somebody joins a server, for the day they forget their password.
//!
//! An extra key slot in the header wraps the same data key under a key
//! derived from the code; the password's own slot stays where it always was,
//! so older builds still open the vault with the password. Using the code
//! sets a new password and issues a new code, and the old one stops working.
//! Nobody else -- the server's administrator included -- ever holds it.
//!
//! CONTRACT STUB (multi-user, wave 2): the core owner writes the slot, the
//! code and the reset.

use super::Vault;
use crate::error::{Error, Result};

/// A recovery code, wiped from memory when dropped. Shown to the person once.
pub struct RecoveryCode(zeroize::Zeroizing<String>);

impl RecoveryCode {
    /// The code as typed, without grouping.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The code grouped for reading aloud and writing down: `XXXX-XXXX-...`.
    pub fn display(&self) -> String {
        self.0.to_string()
    }
}

fn not_yet() -> Error {
    Error::Unsupported("recovery codes are not built yet")
}

impl Vault {
    /// Whether this vault has a recovery code set.
    pub fn has_recovery(&self) -> bool {
        false
    }

    /// Prove the password, mint a fresh recovery code, and replace any code
    /// this vault had. Answers the new code, to be shown once.
    pub fn set_recovery(&self, password: &str) -> Result<RecoveryCode> {
        let _ = password;
        Err(not_yet())
    }

    /// Prove the password and take the recovery code away.
    pub fn clear_recovery(&self, password: &str) -> Result<()> {
        let _ = password;
        Err(not_yet())
    }

    /// The forgotten-password path; works while the vault is locked. Opens
    /// the data key with `code`, wraps it under `new_password`, replaces the
    /// used code with a new one, and answers the new code.
    pub fn reset_password_with_recovery(
        &self,
        code: &str,
        new_password: &str,
    ) -> Result<RecoveryCode> {
        let _ = (code, new_password);
        Err(not_yet())
    }
}
