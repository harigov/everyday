//! The server's backup key, kept in the server's own (system) vault.
//!
//! See [`crate::server_backup`] for what the key is for. It lives here, in
//! the per-record secret store beside the S3 keys a backup may have pasted
//! in, because the system vault is the one thing on a server that only its
//! administrator's passphrase opens: the key is as private as everything
//! else that vault holds, and a person's vault never sees it.

use super::Vault;
use super::header::from_hex;
use crate::backup::BACKUP_SECRET_OWNER_KIND;
use crate::error::{Error, Result};
use crate::server_backup::{SERVER_BACKUP_KEY_OWNER_ID, ServerBackupKey, tail_matches};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

/// What is sealed: the key and which generation of it this is, so that a
/// later release can rotate it without guessing what it is reading.
#[derive(Serialize, Deserialize)]
struct StoredKey {
    generation: u32,
    key: String,
    created: Timestamp,
}

/// The only generation there is. Rotation changes every chunk name, which
/// is a whole new upload; it is not offered yet.
const GENERATION: u32 = 1;

fn encode_record(key: &ServerBackupKey, created: Timestamp) -> Result<Zeroizing<Vec<u8>>> {
    let record =
        StoredKey { generation: GENERATION, key: crate::hex::encode(key.expose()), created };
    Ok(Zeroizing::new(serde_json::to_vec(&record)?))
}

fn decode_record(bytes: &[u8]) -> Result<ServerBackupKey> {
    let record: StoredKey = serde_json::from_slice(bytes)?;
    if record.generation != GENERATION {
        return Err(Error::Invalid(format!(
            "the server's backup key is generation {}; this build understands generation \
             {GENERATION}",
            record.generation
        )));
    }
    let raw = Zeroizing::new(from_hex(&record.key)?);
    let bytes: [u8; 32] = raw
        .as_slice()
        .try_into()
        .map_err(|_| Error::Invalid("the server's backup key is not 32 bytes".into()))?;
    Ok(ServerBackupKey::from_bytes(bytes))
}

impl Vault {
    /// The server's backup key, if one has been set up. Asked of the system
    /// vault, which must be unlocked; a person's vault has none.
    pub fn server_backup_key(&self) -> Result<Option<ServerBackupKey>> {
        let bytes = self
            .with_secrets(|s| s.get_secret(BACKUP_SECRET_OWNER_KIND, SERVER_BACKUP_KEY_OWNER_ID))?;
        bytes.map(|b| decode_record(&b)).transpose()
    }

    /// Keep `key` as the server's backup key, once the administrator has
    /// typed back the last characters of the code that was shown for it
    /// ([`ServerBackupKey::to_code`]). A server therefore cannot come to
    /// run on a key nobody has seen written down.
    ///
    /// Setting the key it already has is fine and changes nothing. Setting a
    /// different one is refused: every backup made so far is sealed under
    /// the first, and rotation is not supported.
    pub fn set_server_backup_key(&self, key: &ServerBackupKey, confirm_tail: &str) -> Result<()> {
        self.writable()?;
        if !tail_matches(&key.to_code(), confirm_tail) {
            return Err(Error::Invalid(
                "what was typed is not the end of the backup code that was shown; check it \
                 and try again"
                    .into(),
            ));
        }
        if let Some(existing) = self.server_backup_key()? {
            if existing.expose() == key.expose() {
                return Ok(());
            }
            return Err(Error::Invalid(
                "this server already has a backup key, and backups made under it could not be \
                 opened with another"
                    .into(),
            ));
        }
        let record = encode_record(key, Timestamp::now())?;
        self.with_secrets(|s| {
            s.put_secret(BACKUP_SECRET_OWNER_KIND, SERVER_BACKUP_KEY_OWNER_ID, &record)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_stored_record_round_trips_and_names_its_generation() {
        let key = ServerBackupKey::generate();
        let bytes = encode_record(&key, Timestamp::now()).unwrap();
        let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(json["generation"], 1);
        assert_eq!(json["key"].as_str().unwrap().len(), 64);
        let back = decode_record(&bytes).unwrap();
        assert_eq!(back.expose(), key.expose());
    }

    #[test]
    fn a_later_generation_or_a_damaged_key_is_refused_not_misread() {
        let key = ServerBackupKey::generate();
        let hex = crate::hex::encode(key.expose());
        let later = format!(r#"{{"generation":2,"key":"{hex}","created":"2026-11-29T00:00:00Z"}}"#);
        assert!(decode_record(later.as_bytes()).is_err());
        let short = r#"{"generation":1,"key":"abcd","created":"2026-11-29T00:00:00Z"}"#;
        assert!(decode_record(short.as_bytes()).is_err());
        assert!(decode_record(b"not json").is_err());
    }
}
