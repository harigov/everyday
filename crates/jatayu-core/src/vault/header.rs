//! The vault's header: the one plaintext file that says how to get in.
//!
//! [`VaultHeader`] is what [`super::Vault::create`] writes and
//! [`super::Vault::open`] reads before anything else, and everything else in
//! this module exists to keep that file honest: durable writes with a spare
//! copy, sealing the pieces that must not be read without the data key, and
//! the hex encoding those sealed pieces are stored in.

use super::{HEADER_BACKUP_FILENAME, HEADER_FILENAME, STORE_DIRNAME};
use crate::crypto::{
    AeadCipher, Cipher, KdfParams, NullCipher, Pinned, Pins, SUITE_NONE, SecretKey,
};
use crate::error::{Error, Result};
use crate::fsutil;
use crate::store::BackendSettings;
use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::sync::Arc;

/// Persisted, unencrypted vault metadata.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VaultHeader {
    pub format: u32,
    /// Display name for the vault.
    pub name: String,
    /// Storage backend id, e.g. `"sqlite"`.
    pub backend: String,
    /// Cipher suite id, or `"none"` for an unencrypted vault.
    pub cipher: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kdf: Option<KdfParams>,
    /// Hex-encoded Argon2 salt. Absent on unencrypted vaults.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub salt: Option<String>,
    /// Hex-encoded data key, sealed under the password-derived key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wrapped_key: Option<String>,
    /// Hex-encoded [`BackendSettings`], sealed under the *data* key.
    ///
    /// Sealed rather than stored plainly because of what tends to be in it:
    /// a connection URL with a password. Absent on a backend that needs no
    /// settings, which is every file-backed one.
    ///
    /// Sealing it here is also what makes the ordering work. The store is
    /// only ever opened from [`Vault::activate`], which already holds the
    /// data key, so nothing needs these before there is a key to open them
    /// with. On an unencrypted vault the cipher is a no-op and this is hex
    /// of cleartext -- honest, and one more thing "no password" costs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backend_settings: Option<String>,
    pub created_at: Timestamp,
    /// Seconds of inactivity before a *client* hides what it is showing and
    /// asks for the password again. 0 disables.
    ///
    /// This is a screen timeout, not a key timeout: it is enforced by each
    /// client on its own clock, and the vault it is looking at stays open.
    /// See [`VaultHeader::forget_key_seconds`] for the other one.
    #[serde(default)]
    pub auto_lock_seconds: u64,
    /// A known plaintext sealed under the *data* key, so that a key offered
    /// without a password can be checked before it is trusted.
    ///
    /// It exists because of one specific way to lose everything. Nothing else
    /// in this file can tell a wrong data key from a right one: the wrapped
    /// key checks a *password*, and a key that arrives already unwrapped --
    /// from the keychain, when a vault opens itself -- is checked only by
    /// failing to decrypt some record. A vault with no records yet decrypts
    /// nothing, so a stale key would open it, every write of that session
    /// would be sealed under a key the header does not hold, and the right
    /// password would afterwards open a vault it could not read a line of.
    ///
    /// Absent on vaults written before this existed, and on unencrypted ones.
    /// [`Vault::unlock`] writes it the first time such a vault is opened with
    /// a password, so it appears without anybody being asked for anything.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key_check: Option<String>,
    /// Seconds of inactivity before the *key* is dropped. 0 disables, and
    /// that is the default.
    ///
    /// The distinction matters because of what a vault is now. A machine
    /// holding one serves it -- to its own window, to a phone, and to the
    /// assistant's own scheduler -- so the key has to outlive any one
    /// window's screen going dark. What ends it is quitting, locking the
    /// vault deliberately, or this.
    #[serde(default)]
    pub forget_key_seconds: u64,
    /// What this vault is, apart from where it is kept: minted when it was
    /// made, or the first time a build that knows about it opened it
    /// writable. A server's directory records it, and a device's unlock wrap
    /// is bound to it, so a wrap for one vault opens no other.
    ///
    /// Not the same as [`crate::backup::vault_identity`], which is
    /// `created_at` and is what backups already key on; that stays as it was.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vault_id: Option<uuid::Uuid>,
    /// Further ways to the data key beside the password: today only the
    /// recovery code (see `super::recovery`). The password's own `salt` and
    /// `wrapped_key` stay where they always were, so a build that knows
    /// nothing of slots still opens the vault with the password.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub slots: Vec<KeySlot>,
    /// Derivation inputs this vault keeps from before 1.0, sealed under the
    /// data key: see [`crate::crypto::Pinned`]. Absent in every vault made
    /// by 1.0 or later; written once by the upgrade of an older one, so that
    /// what was derived then -- blob addresses, keyed lookup tokens, the keys
    /// of the mail packs, thread ids -- is derived the same way for ever.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pins: Option<String>,
    /// Whatever else the header held that this build does not know about --
    /// a field a newer build wrote. Kept and written back, so opening a vault
    /// with an older build and changing a setting does not quietly drop it.
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

/// The kind of slot that holds the data key under the recovery code.
pub const SLOT_RECOVERY: &str = "recovery";

/// One more way to the data key: the same key the password's slot wraps,
/// wrapped under a key derived from something else.
///
/// Every field but `kind` has a default, and anything unknown is kept, so a
/// slot of a kind this build has never heard of -- written by a newer one --
/// still parses and is written back as it was, rather than making the whole
/// header unreadable.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KeySlot {
    /// What opens it; see [`SLOT_RECOVERY`].
    pub kind: String,
    /// The key derivation's cost, recorded with the slot so a later change
    /// to the header's own parameters does not strand it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kdf: Option<KdfParams>,
    /// Hex of the Argon2 salt.
    #[serde(default)]
    pub salt: String,
    /// Hex of the data key, wrapped under the derived key.
    #[serde(default)]
    pub wrapped_key: String,
    /// Fields of a newer build's slot, kept.
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

impl VaultHeader {
    pub fn is_encrypted(&self) -> bool {
        self.cipher != SUITE_NONE
    }

    /// Refuse a header that says it is not encrypted while still carrying
    /// what only an encrypted one has.
    ///
    /// `cipher` is one word in a file anybody who can write the vault's
    /// folder -- or a backup's -- can change, and "none" is the word that
    /// asks for no password and no key. A vault that was never encrypted has
    /// no salt, no wrapped key, no key parameters and no key check, because
    /// [`Vault::create`](super::Vault::create) writes none of them; so a
    /// header that says "none" and holds them is an encrypted header with its
    /// one word altered, and is refused rather than believed. It is not a
    /// defence against somebody who rewrites the whole file -- see
    /// [`refuse_downgrade`] for the little that can be said then.
    pub(super) fn check_plain_is_plain(&self) -> Result<()> {
        if self.is_encrypted() {
            return Ok(());
        }
        if self.salt.is_some()
            || self.wrapped_key.is_some()
            || self.kdf.is_some()
            || self.key_check.is_some()
            || !self.slots.is_empty()
        {
            return Err(Error::Invalid(
                "this vault's header says it is not encrypted, but it holds a salt or a wrapped \
                 key, which only an encrypted vault has; the header has been damaged or \
                 tampered with, and the vault is not opened without its password on its say-so"
                    .into(),
            ));
        }
        Ok(())
    }
}

/// Refuse to open a vault whose header says it is not encrypted when its own
/// spare copy says it is.
///
/// What a vault was made as is not written anywhere a header edit cannot
/// reach: the store holds records sealed or not by the cipher it is handed,
/// and records no more say which it was than the header does. The spare copy
/// is the one second witness there is. [`write_header`] only ever promotes a
/// header that parsed, [`write_rekeyed_header`] makes it the new one, and
/// nothing in this program ever turns an encrypted vault into an unencrypted
/// one (see [`Vault::change_password`](super::Vault::change_password)) -- so
/// a live header that says "none" beside a spare that says otherwise is a
/// header somebody edited, in a folder that is often shared or synced. Left
/// alone, the vault would open with no password at all, and everything
/// written afterwards would go to disk in the clear.
///
/// Best-effort by nature: somebody who rewrites both files, or deletes the
/// spare, is not caught here. That takes a second write; the one-word edit
/// takes none. The real fix for that is a record in the store that says it
/// was made encrypted, which is a change of format and not made here.
pub(super) fn refuse_downgrade(root: &Path, live: &VaultHeader) -> Result<()> {
    live.check_plain_is_plain()?;
    if live.is_encrypted() {
        return Ok(());
    }
    let Ok(bytes) = std::fs::read(root.join(HEADER_BACKUP_FILENAME)) else { return Ok(()) };
    if let Ok(spare) = serde_json::from_slice::<VaultHeader>(&bytes)
        && spare.is_encrypted()
    {
        return Err(Error::Invalid(format!(
            "{HEADER_FILENAME} says this vault is not encrypted, but {HEADER_BACKUP_FILENAME} \
             says it is; one of them has been changed. Not opening it: nothing would ask for \
             the password, and what was saved next would be written unencrypted. If you \
             changed {HEADER_FILENAME} yourself, put it back from {HEADER_BACKUP_FILENAME}."
        )));
    }
    Ok(())
}

// ---- header i/o ---------------------------------------------------------

/// Read the header, falling back to the backup copy if the live one is
/// unreadable.
///
/// This is the single most valuable file in the vault: it holds the wrapped
/// data key, which exists nowhere else. If it is lost, every entry in the
/// store is ciphertext under a key nobody can derive any more -- so a
/// header that fails to parse is worth a second look at the spare before
/// reporting that there is no vault here.
pub(super) fn read_header(root: &Path) -> Result<VaultHeader> {
    let path = root.join(HEADER_FILENAME);
    let backup = root.join(HEADER_BACKUP_FILENAME);

    let live = match std::fs::read(&path) {
        Ok(bytes) => match serde_json::from_slice::<VaultHeader>(&bytes) {
            Ok(header) => return Ok(header),
            Err(e) => Some(Error::Serde(e)),
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => Some(Error::io(&path, e)),
    };

    // Either there is no live header or it did not parse. Try the spare.
    if let Ok(bytes) = std::fs::read(&backup)
        && let Ok(header) = serde_json::from_slice::<VaultHeader>(&bytes)
    {
        tracing::warn!(
            path = %path.display(),
            "vault header was unreadable; recovered it from the backup copy"
        );
        // Put the recovered copy back so the next open does not have to.
        let _ = write_header(root, &header);
        return Ok(header);
    }

    match live {
        // A header that exists but is corrupt is a different problem from no
        // vault at all, and saying so is the difference between "you picked
        // the wrong folder" and "restore your backup".
        Some(e) => Err(e),
        None => Err(Error::NoVault(root.to_path_buf())),
    }
}

/// Write the header durably, keeping the previous one as a spare.
///
/// Two things beyond a plain write, both because of what this file holds:
///
/// * The write goes through [`fsutil::write_atomic`], which fsyncs the bytes
///   before the rename and the directory after it. A rename alone is atomic
///   for readers but says nothing about a power cut, and the failure mode
///   here is not a lost setting -- it is a vault whose data key is gone.
///
/// * The header it replaces is copied to `vault.json.bak` first, so there is
///   always a second copy of a *working* wrapped key on disk.
///
/// Not for a header whose wrapped key has changed: the one it replaces holds
/// the key wrapped under the *old* password, which is exactly what must not
/// be kept. That goes through [`write_rekeyed_header`].
pub(super) fn write_header(root: &Path, header: &VaultHeader) -> Result<()> {
    let path = root.join(HEADER_FILENAME);
    let backup = root.join(HEADER_BACKUP_FILENAME);

    // Only ever promote a header we can actually read back -- copying a
    // corrupt live file over the last good spare would defeat the point.
    if let Ok(bytes) = std::fs::read(&path)
        && serde_json::from_slice::<VaultHeader>(&bytes).is_ok()
    {
        let _ = fsutil::write_atomic(&backup, &bytes, &fsutil::unique_tag());
    }

    let json = serde_json::to_vec_pretty(header)?;
    fsutil::write_atomic(&path, &json, &fsutil::unique_tag())?;

    // Seed the spare on the very first write, rather than waiting for a
    // second one to promote this header into it. Otherwise a vault created
    // and then not reconfigured -- which is most of them -- runs on a single
    // copy of its data key for as long as nobody changes a setting, and
    // that is precisely the window the spare exists to cover.
    if !backup.is_file() {
        let _ = fsutil::write_atomic(&backup, &json, &fsutil::unique_tag());
    }
    Ok(())
}

/// Write a header whose wrapped key has just been replaced, and make the
/// spare a copy of it rather than of the header it replaces.
///
/// [`write_header`]'s spare is the outgoing header, which is right for every
/// other change and wrong for this one. A password change rewraps the data
/// key without rotating it, so the outgoing header is that same key wrapped
/// under the old password: kept as the spare, it would let anyone who knew
/// the old password and later got a copy of this directory unwrap the key the
/// new password was meant to protect. The spare's job is a second copy of a
/// *working* key, and the new header is the working one. (Turning encryption
/// on for a vault made without it is refused outright -- see
/// `Vault::change_password` -- since nothing would re-seal what it holds.)
///
/// The live file goes first: until it lands the old header is still the
/// vault's, and its spare still matches it. `slot` -- the header held in
/// memory -- follows the moment it does, before anything else can fail,
/// because a later write from a stale copy would put the old wrapped key back.
/// A spare that cannot be rewritten is removed instead, and the next header
/// write seeds a fresh one. One that can be neither is logged, loudly, and
/// is still not an error: by then the new password is the vault's, and an
/// error would tell the person it was not.
pub(super) fn write_rekeyed_header(
    root: &Path,
    slot: &mut VaultHeader,
    next: VaultHeader,
) -> Result<()> {
    let path = root.join(HEADER_FILENAME);
    let backup = root.join(HEADER_BACKUP_FILENAME);

    let json = serde_json::to_vec_pretty(&next)?;
    fsutil::write_atomic(&path, &json, &fsutil::unique_tag())?;
    *slot = next;

    if let Err(e) = fsutil::write_atomic(&backup, &json, &fsutil::unique_tag()) {
        match std::fs::remove_file(&backup) {
            Ok(()) => fsutil::sync_dir(root),
            Err(gone) if gone.kind() == std::io::ErrorKind::NotFound => {}
            Err(stuck) => {
                tracing::error!(
                    error = %e,
                    removing = %stuck,
                    path = %backup.display(),
                    "the header's spare copy could be neither refreshed nor removed, so it still \
                     opens with the old password; delete it by hand"
                );
                return Ok(());
            }
        }
        tracing::warn!(error = %e, "could not refresh the header's spare copy, so removed it");
    }
    Ok(())
}

/// Undo a [`Vault::create`](super::Vault::create) that got as far as the
/// header and no further.
///
/// Best effort, and deliberately narrow: only the files `create` itself
/// writes. `create` refused an existing vault before any of them, so none can
/// belong to anybody else -- but `root` may well have existed already, and
/// the store directory may have had something in it before today, so both are
/// removed only by the non-recursive call that refuses when they are not
/// empty. Leaving a stray directory behind is a much smaller failure than
/// deleting one, and either way the header is gone, which is the part that
/// decides whether the retry is allowed.
pub(super) fn remove_partial_vault(root: &Path, held_the_lock: bool) {
    let _ = std::fs::remove_file(root.join(HEADER_FILENAME));
    let _ = std::fs::remove_file(root.join(HEADER_BACKUP_FILENAME));
    if held_the_lock {
        let _ = std::fs::remove_file(root.join(crate::lockfile::LOCK_FILENAME));
    }
    let _ = std::fs::remove_dir(root.join(STORE_DIRNAME));
    let _ = std::fs::remove_dir(root);
}

/// Associated data for the sealed backend settings.
///
/// Distinct from every record AAD in the store, so a sealed connection URL
/// cannot be pasted into an entry's `data` column and decrypt there.
const SETTINGS_AAD: &[u8] = b"jatayu.backend-settings.v1";

/// The cipher a data key implies. `None` -- an unencrypted vault -- gets the
/// no-op one, which is the same substitution [`Vault::activate`](super::Vault::activate) makes.
pub(super) fn cipher_for(dek: Option<&SecretKey>) -> Arc<dyn Cipher> {
    match dek {
        Some(k) => Arc::new(AeadCipher::new(k)),
        None => Arc::new(NullCipher),
    }
}

/// The cipher a vault's records are sealed with: [`cipher_for`] its data key,
/// answering derivations from the header's pins where it has any.
pub(super) fn vault_cipher(
    dek: Option<&SecretKey>,
    header: &VaultHeader,
) -> Result<Arc<dyn Cipher>> {
    let base = cipher_for(dek);
    let pins = open_pins(base.as_ref(), header.pins.as_deref())?;
    Ok(if pins.is_empty() { base } else { Arc::new(Pinned::new(base, pins)) })
}

/// Associated data for the sealed pins.
const PINS_AAD: &[u8] = b"jatayu.pins.v1";

/// Seal `pins` for the header (`None` when there are none) with the data key
/// `dek`, or as plain JSON for an unencrypted vault: what the one-shot upgrade
/// to 1.0 wrote. Nothing writes pins any more; this is kept so the tests can
/// make a header holding them.
#[cfg(test)]
fn seal_pins(dek: Option<&SecretKey>, pins: &Pins) -> Result<Option<String>> {
    if pins.is_empty() {
        return Ok(None);
    }
    use zeroize::Zeroize;
    let mut text: std::collections::BTreeMap<&str, String> =
        pins.iter().map(|(label, bytes)| (label.as_str(), crate::hex::encode(bytes))).collect();
    let json = serde_json::to_vec(&text).map(zeroize::Zeroizing::new);
    text.values_mut().for_each(Zeroize::zeroize);
    let sealed = cipher_for(dek).seal(PINS_AAD, &json?)?;
    Ok(Some(crate::hex::encode(&sealed)))
}

/// Recover the pins the upgrade to 1.0 sealed into the header (see
/// [`crate::crypto::Pinned`]); empty when the header has none.
pub(super) fn open_pins(cipher: &dyn Cipher, sealed: Option<&str>) -> Result<Pins> {
    let Some(sealed) = sealed else { return Ok(Pins::new()) };
    let plain = zeroize::Zeroizing::new(cipher.open(PINS_AAD, &from_hex(sealed)?)?);
    let text: std::collections::BTreeMap<String, String> = serde_json::from_slice(&plain)?;
    text.into_iter()
        .map(|(label, hex)| {
            let hex = zeroize::Zeroizing::new(hex);
            Ok((label, zeroize::Zeroizing::new(from_hex(&hex)?)))
        })
        .collect()
}

/// Seal `settings` for the header, or `None` if there is nothing to seal.
///
/// Empty settings are stored as an absent field rather than as the sealed
/// bytes of `{}`, so a SQLite vault's header looks exactly as it always did.
pub(super) fn seal_settings(
    cipher: &Arc<dyn Cipher>,
    settings: &BackendSettings,
) -> Result<Option<String>> {
    if settings.is_empty() {
        return Ok(None);
    }
    let sealed = cipher.seal(SETTINGS_AAD, &serde_json::to_vec(settings)?)?;
    Ok(Some(crate::hex::encode(&sealed)))
}

/// Recover what [`seal_settings`] wrote.
pub(super) fn open_settings(cipher: &dyn Cipher, sealed: Option<&str>) -> Result<BackendSettings> {
    let Some(sealed) = sealed else { return Ok(BackendSettings::default()) };
    let plain = cipher.open(SETTINGS_AAD, &from_hex(sealed)?)?;
    Ok(serde_json::from_slice(&plain)?)
}

/// What a key-check value seals, and the label it is sealed under.
///
/// Constant and public knowledge, which is the point: an attacker already
/// knows the plaintext, and the thing being tested is whether a candidate key
/// produces a tag that matches. That is the same question the wrapped key
/// answers about a password, asked about a key instead.
const KEY_CHECK_PLAINTEXT: &[u8] = b"jatayu.key-check.v1";

/// Associated data the key-check value is sealed under. A constant rather
/// than a function that rebuilds the same bytes on every call -- there was
/// never anything to compute here, only a byte string to name.
const KEY_CHECK_AAD: &[u8] = b"jatayu.key-check.v1";

pub(super) fn seal_key_check(dek: &SecretKey) -> Result<String> {
    Ok(crate::hex::encode(&AeadCipher::new(dek).seal(KEY_CHECK_AAD, KEY_CHECK_PLAINTEXT)?))
}

/// Does this key open the check value in the header?
///
/// Anything unreadable -- bad hex, a tag that does not verify, a plaintext
/// that is not the constant -- is a no. There is no case here where a
/// malformed header should be taken as a pass.
pub(super) fn key_check_passes(dek: &SecretKey, sealed_hex: &str) -> bool {
    let Ok(sealed) = from_hex(sealed_hex) else { return false };
    AeadCipher::new(dek).open(KEY_CHECK_AAD, &sealed).is_ok_and(|p| p == KEY_CHECK_PLAINTEXT)
}

pub(super) fn from_hex(s: &str) -> Result<Vec<u8>> {
    if !s.len().is_multiple_of(2) || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(Error::Invalid("vault header contains malformed hex".into()));
    }
    Ok(s.as_bytes()
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| {
            let hi = (c[0] as char).to_digit(16).unwrap() as u8;
            let lo = (c[1] as char).to_digit(16).unwrap() as u8;
            hi << 4 | lo
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::super::{Vault, VaultConfig};
    use super::*;
    use crate::testing::registry;

    /// The strings the header's sealed settings and key check are bound to;
    /// a vault written under one cannot be opened under another.
    #[test]
    fn header_seal_labels_are_pinned() {
        assert_eq!(SETTINGS_AAD, b"jatayu.backend-settings.v1");
        assert_eq!(KEY_CHECK_AAD, b"jatayu.key-check.v1");
        assert_eq!(KEY_CHECK_PLAINTEXT, b"jatayu.key-check.v1");
    }

    /// A header written before this build -- no vault id, no slots -- loads
    /// with both empty, and writes back without either.
    #[test]
    fn an_older_shaped_header_loads_and_does_not_grow_fields() {
        let old = r#"{"format":1,"name":"x","backend":"sqlite","cipher":"none",
            "createdAt":"2026-01-01T00:00:00Z"}"#;
        let header: VaultHeader = serde_json::from_str(old).unwrap();
        assert!(header.vault_id.is_none() && header.slots.is_empty() && header.extra.is_empty());
        let back = serde_json::to_string(&header).unwrap();
        assert!(!back.contains("vaultId") && !back.contains("slots"), "{back}");
    }

    /// What a newer build wrote that this one does not know is kept through a
    /// load and a write, in the header and in its slots.
    #[test]
    fn fields_a_newer_build_wrote_survive_a_round_trip() {
        let newer = r#"{"format":1,"name":"x","backend":"sqlite","cipher":"xchacha20poly1305",
            "createdAt":"2026-01-01T00:00:00Z","futureThing":{"a":[1,2]},
            "slots":[{"kind":"hardware-key","credentialId":"abc"}]}"#;
        let header: VaultHeader = serde_json::from_str(newer).unwrap();
        assert_eq!(header.slots.len(), 1);
        assert_eq!(header.slots[0].kind, "hardware-key");
        let back: serde_json::Value =
            serde_json::from_str(&serde_json::to_string(&header).unwrap()).unwrap();
        assert_eq!(back["futureThing"]["a"][1], 2);
        assert_eq!(back["slots"][0]["credentialId"], "abc");
        assert_eq!(back["format"], 1, "known fields are not duplicated into the extras");
    }

    /// A vault upgraded from before 1.0 keeps what it derived then in the
    /// header's pins: a pinned label answers with what was pinned -- its blob
    /// addresses, mail packs and thread ids depend on exactly that -- any
    /// other label is derived from the data key as in every other vault, and
    /// records are sealed and opened with the data key all the same.
    #[test]
    fn a_header_with_pins_answers_those_derivations_from_them() {
        let header = |pins: Option<String>| {
            let mut h: VaultHeader = serde_json::from_str(
                r#"{"format":2,"name":"x","backend":"sqlite","cipher":"xchacha20poly1305",
                "createdAt":"2026-01-01T00:00:00Z"}"#,
            )
            .unwrap();
            h.pins = pins;
            h
        };
        let dek = SecretKey::from_bytes([7u8; 32]);
        let base = AeadCipher::new(&dek);
        let pinned_key = [42u8; 32];
        let namespace = b"a thread namespace from before 1.0".to_vec();
        let pins: Pins = [
            ("jatayu.mail.packstore.v1".to_string(), zeroize::Zeroizing::new(pinned_key.to_vec())),
            ("jatayu.mail.gmailthread.v1".to_string(), zeroize::Zeroizing::new(namespace.clone())),
        ]
        .into_iter()
        .collect();
        let upgraded = header(seal_pins(Some(&dek), &pins).unwrap());

        let cipher = vault_cipher(Some(&dek), &upgraded).unwrap();
        assert_eq!(cipher.derive_subkey("jatayu.mail.packstore.v1").expose(), &pinned_key);
        assert_eq!(cipher.derivation_input("jatayu.mail.gmailthread.v1"), namespace);
        assert_eq!(
            cipher.derive_subkey("jatayu.files.token.v1").expose(),
            base.derive_subkey("jatayu.files.token.v1").expose(),
            "a label nothing pinned is derived from the data key"
        );
        assert_eq!(
            cipher.derivation_input("jatayu.files.token.v1"),
            base.derivation_input("jatayu.files.token.v1")
        );
        let sealed = base.seal(b"jatayu.entry.v1:x", b"a record").unwrap();
        assert_eq!(cipher.open(b"jatayu.entry.v1:x", &sealed).unwrap(), b"a record");

        let made_by_1_0 = vault_cipher(Some(&dek), &header(None)).unwrap();
        assert_eq!(
            made_by_1_0.derive_subkey("jatayu.mail.packstore.v1").expose(),
            base.derive_subkey("jatayu.mail.packstore.v1").expose(),
            "a vault without pins derives everything from its data key"
        );
        assert!(seal_pins(Some(&dek), &Pins::new()).unwrap().is_none(), "no pins, no field");

        let other = SecretKey::from_bytes([8u8; 32]);
        assert!(vault_cipher(Some(&other), &upgraded).is_err(), "pins open only with their key");
    }

    #[test]
    fn a_header_that_says_none_but_holds_a_slot_is_refused() {
        let tampered = r#"{"format":1,"name":"x","backend":"sqlite","cipher":"none",
            "createdAt":"2026-01-01T00:00:00Z","slots":[{"kind":"recovery"}]}"#;
        let header: VaultHeader = serde_json::from_str(tampered).unwrap();
        assert!(header.check_plain_is_plain().is_err());
    }

    fn config(password: Option<&str>) -> VaultConfig {
        VaultConfig {
            name: "Test".into(),
            backend: "memory".into(),
            password: password.map(str::to_string),
            kdf: KdfParams::insecure_fast(),
            auto_lock_seconds: 0,
            ..VaultConfig::default()
        }
    }

    fn edit_live(root: &Path, change: impl FnOnce(&mut VaultHeader)) {
        let mut header = read_header(root).unwrap();
        change(&mut header);
        std::fs::write(root.join(HEADER_FILENAME), serde_json::to_vec_pretty(&header).unwrap())
            .unwrap();
    }

    #[test]
    fn one_word_changed_to_none_does_not_open_an_encrypted_vault_without_its_password() {
        let dir = tempfile::tempdir().unwrap();
        drop(Vault::create(dir.path(), config(Some("pw")), registry()).unwrap());
        edit_live(dir.path(), |h| h.cipher = SUITE_NONE.into());
        let Err(err) = Vault::open(dir.path(), registry()) else { panic!("refused") };
        assert!(err.to_string().contains("not encrypted"), "{err}");
    }

    #[test]
    fn a_live_header_stripped_down_to_none_is_refused_while_the_spare_says_encrypted() {
        let dir = tempfile::tempdir().unwrap();
        drop(Vault::create(dir.path(), config(Some("pw")), registry()).unwrap());
        edit_live(dir.path(), |h| {
            h.cipher = SUITE_NONE.into();
            h.kdf = None;
            h.salt = None;
            h.wrapped_key = None;
            h.key_check = None;
        });
        let Err(err) = Vault::open(dir.path(), registry()) else { panic!("refused") };
        assert!(err.to_string().contains(HEADER_BACKUP_FILENAME), "{err}");
        // Refused before the vault was claimed or anything written: the
        // header on disk is exactly what the edit left.
        assert!(!read_header(dir.path()).unwrap().is_encrypted());
    }

    #[test]
    fn a_vault_that_was_never_encrypted_still_opens_and_is_not_mistaken_for_a_downgrade() {
        let dir = tempfile::tempdir().unwrap();
        drop(Vault::create(dir.path(), config(None), registry()).unwrap());
        let v = Vault::open(dir.path(), registry()).unwrap();
        assert!(v.is_unlocked(), "an unencrypted vault opens by itself");
        // A password cannot be added to it (see `Vault::change_password`),
        // so it stays what it was made as, and opens again the same way.
        assert!(v.change_password(None, Some("pw")).is_err());
        drop(v);
        let again = Vault::open(dir.path(), registry()).unwrap();
        assert!(again.is_unlocked());
    }

    #[test]
    fn a_header_asking_for_a_huge_key_derivation_is_refused_before_it_is_run() {
        let dir = tempfile::tempdir().unwrap();
        drop(Vault::create(dir.path(), config(Some("pw")), registry()).unwrap());
        edit_live(dir.path(), |h| {
            h.kdf = Some(KdfParams { memory_kib: u32::MAX, iterations: 3, lanes: 4 });
        });
        let v = Vault::open(dir.path(), registry()).unwrap();
        let err = v.unlock(Some("pw")).unwrap_err();
        assert!(matches!(err, Error::Invalid(_)), "{err:?}");
        assert!(!v.is_unlocked());
    }
}
