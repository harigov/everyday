//! The recovery code: a second way to the vault's data key, shown once when
//! somebody joins a server, for the day they forget their password.
//!
//! An extra key slot in the header wraps the same data key under a key
//! derived from the code; the password's own slot stays where it always was,
//! so older builds still open the vault with the password. Using the code
//! sets a new password and issues a new code, and the old one stops working.
//! Nobody else -- the server's administrator included -- ever holds it.
//!
//! The code is 160 random bits in Crockford's base32 (no letters that read as
//! digits), so guessing it is out of the question and the key derivation over
//! it is a formality kept for the sake of using one shape for every way in.
//! Every write of a slot goes through [`write_rekeyed_header`], because the
//! header it replaces still holds the slot being retired -- the spare copy
//! must not keep a code that has been used or cleared.

use super::Vault;
use super::header::{
    KeySlot, SLOT_RECOVERY, VaultHeader, from_hex, key_check_passes, seal_key_check,
    write_rekeyed_header,
};
use crate::crypto::{
    KdfParams, SUITE_XCHACHA20_POLY1305, SecretKey, derive_key, random_salt, unwrap_key, wrap_key,
};
use crate::error::{Error, Result};
use rand::RngCore;
use zeroize::Zeroizing;

/// The context a recovery code is derived under, so the key it makes is not
/// the key any other use of the same text would make. Pinned.
pub const RECOVERY_LABEL: &str = "jatayu.recovery.v1";

/// Crockford's base32: digits and letters without I, L, O and U.
const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

/// Characters in a code: 160 bits at five a character.
const CODE_CHARS: usize = 32;

/// A recovery code, wiped from memory when dropped. Shown to the person once.
pub struct RecoveryCode(Zeroizing<String>);

impl RecoveryCode {
    /// The code as typed, without grouping.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The code grouped for reading aloud and writing down: `XXXX-XXXX-...`.
    pub fn display(&self) -> String {
        group(&self.0)
    }
}

/// Never let a code reach a log line.
impl std::fmt::Debug for RecoveryCode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("RecoveryCode(<redacted>)")
    }
}

fn group(code: &str) -> String {
    let mut out = String::with_capacity(code.len() + code.len() / 4);
    for (i, c) in code.chars().enumerate() {
        if i > 0 && i % 4 == 0 {
            out.push('-');
        }
        out.push(c);
    }
    out
}

fn encode(bytes: &[u8; 20]) -> Zeroizing<String> {
    let mut out = Zeroizing::new(String::with_capacity(CODE_CHARS));
    let mut acc: u32 = 0;
    let mut bits = 0u32;
    for &b in bytes {
        acc = (acc << 8) | u32::from(b);
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            out.push(ALPHABET[((acc >> bits) & 31) as usize] as char);
        }
        // Only the bits not yet written are kept, so `acc` never grows.
        acc &= (1 << bits) - 1;
    }
    out
}

fn mint_code() -> Zeroizing<String> {
    let mut bytes = Zeroizing::new([0u8; 20]);
    rand::rng().fill_bytes(&mut bytes[..]);
    encode(&bytes)
}

/// A code as typed, made ready to derive from: grouping and case do not
/// matter, and the letters Crockford folds together are folded (`O` is `0`,
/// `I` and `L` are `1`). Anything else that is not in the alphabet, or the
/// wrong length, is a typo and is refused before any work is done.
fn normalise(typed: &str) -> Result<Zeroizing<String>> {
    let typo = || Error::Invalid("that is not a recovery code: check it for a typing slip".into());
    let mut out = Zeroizing::new(String::with_capacity(CODE_CHARS));
    for c in typed.chars() {
        if c == '-' || c.is_whitespace() {
            continue;
        }
        let c = match c.to_ascii_uppercase() {
            'O' => '0',
            'I' | 'L' => '1',
            other => other,
        };
        if !c.is_ascii() || !ALPHABET.contains(&(c as u8)) || out.len() >= CODE_CHARS {
            return Err(typo());
        }
        out.push(c);
    }
    if out.len() != CODE_CHARS {
        return Err(typo());
    }
    Ok(out)
}

/// The key a code and a salt make.
fn slot_key(code: &str, salt: &[u8], kdf: KdfParams) -> Result<SecretKey> {
    let mut input = Zeroizing::new(String::with_capacity(RECOVERY_LABEL.len() + 1 + code.len()));
    input.push_str(RECOVERY_LABEL);
    input.push(':');
    input.push_str(code);
    derive_key(&input, salt, kdf)
}

/// A recovery slot holding `dek` under `code` (already normalised).
fn new_slot(dek: &SecretKey, code: &str, kdf: KdfParams) -> Result<KeySlot> {
    let salt = random_salt();
    let key = slot_key(code, &salt, kdf)?;
    Ok(KeySlot {
        kind: SLOT_RECOVERY.into(),
        kdf: Some(kdf),
        salt: crate::hex::encode(&salt),
        wrapped_key: crate::hex::encode(&wrap_key(&key, dek)?),
        extra: Default::default(),
    })
}

/// The data key `header`'s recovery slot gives for `code` as typed.
///
/// A wrong code is [`Error::BadPassword`], the same as a wrong password; a
/// code with a typing slip in it is [`Error::Invalid`], before any
/// derivation. Does not check the key against `key_check`: callers that
/// trust the header do (see [`Vault::reset_password_with_recovery`]), and one
/// working from a backup's untrusted header is protected by the manifests
/// failing to open under a key that is not the vault's.
pub(crate) fn data_key_from_recovery(header: &VaultHeader, typed: &str) -> Result<SecretKey> {
    if !header.is_encrypted() {
        return Err(Error::Invalid("a vault with no password has no recovery code".into()));
    }
    let code = normalise(typed)?;
    let mut any = false;
    for slot in header.slots.iter().filter(|s| s.kind == SLOT_RECOVERY) {
        any = true;
        let kdf = slot
            .kdf
            .ok_or_else(|| Error::Invalid("the recovery slot is missing its parameters".into()))?;
        let key = slot_key(&code, &from_hex(&slot.salt)?, kdf)?;
        if let Ok(dek) = unwrap_key(&key, &from_hex(&slot.wrapped_key)?) {
            return Ok(dek);
        }
    }
    if any {
        Err(Error::BadPassword)
    } else {
        Err(Error::Invalid("no recovery code is set for this vault".into()))
    }
}

impl Vault {
    /// Whether this vault has a recovery code set.
    pub fn has_recovery(&self) -> bool {
        self.header_read().slots.iter().any(|s| s.kind == SLOT_RECOVERY)
    }

    /// Prove the password, mint a fresh recovery code, and replace any code
    /// this vault had. Answers the new code, to be shown once.
    pub fn set_recovery(&self, password: &str) -> Result<RecoveryCode> {
        self.writable()?;
        let header = self.header_read().clone();
        if !header.is_encrypted() {
            return Err(Error::Unsupported("a recovery code on a vault with no password"));
        }
        let dek = self.data_key(Some(password))?.ok_or(Error::BadPassword)?;
        let kdf = header.kdf.ok_or_else(|| Error::Invalid("missing KDF params".into()))?;
        let code = mint_code();
        let slot = new_slot(&dek, &code, kdf)?;
        // A vault old enough to have no key check gets one now, as a password
        // change would give it: the reset path will not trust a key it cannot
        // check.
        let check = if header.key_check.is_none() { Some(seal_key_check(&dek)?) } else { None };
        self.commit_rekey(&header, |next| {
            next.slots.retain(|s| s.kind != SLOT_RECOVERY);
            next.slots.push(slot);
            if next.key_check.is_none() {
                next.key_check = check;
            }
        })?;
        Ok(RecoveryCode(code))
    }

    /// Prove the password and take the recovery code away.
    pub fn clear_recovery(&self, password: &str) -> Result<()> {
        self.writable()?;
        let header = self.header_read().clone();
        if !header.is_encrypted() {
            return Err(Error::Unsupported("a recovery code on a vault with no password"));
        }
        // Proved even when there is nothing to clear: the answer must not
        // depend on a password nobody has shown.
        drop(self.data_key(Some(password))?);
        if !header.slots.iter().any(|s| s.kind == SLOT_RECOVERY) {
            return Ok(());
        }
        self.commit_rekey(&header, |next| next.slots.retain(|s| s.kind != SLOT_RECOVERY))
    }

    /// The forgotten-password path; works while the vault is locked. Opens
    /// the data key with `code`, wraps it under `new_password`, replaces the
    /// used code with a new one, and answers the new code.
    pub fn reset_password_with_recovery(
        &self,
        code: &str,
        new_password: &str,
    ) -> Result<RecoveryCode> {
        self.writable()?;
        if new_password.is_empty() {
            return Err(Error::Invalid("password must not be empty".into()));
        }
        let header = self.header_read().clone();
        if !header.is_encrypted() {
            return Err(Error::Unsupported("a recovery code on a vault with no password"));
        }
        let kdf = header.kdf.ok_or_else(|| Error::Invalid("missing KDF params".into()))?;
        let dek = data_key_from_recovery(&header, code)?;
        // The header is a plain file: a slot somebody else wrote would hand
        // back a key that is not the vault's, and wrapping *that* under the
        // new password would lock the person out of everything. Only a key
        // that opens the key check goes any further.
        match header.key_check.as_deref() {
            Some(check) if key_check_passes(&dek, check) => {}
            Some(_) => return Err(Error::BadPassword),
            None => {
                return Err(Error::Invalid(
                    "this vault has nothing to check a recovery code against; it cannot be \
                     reset this way"
                        .into(),
                ));
            }
        }

        let salt = random_salt();
        let kek = derive_key(new_password, &salt, kdf)?;
        let wrapped = wrap_key(&kek, &dek)?;
        let next_code = mint_code();
        let slot = new_slot(&dek, &next_code, kdf)?;
        self.commit_rekey(&header, |next| {
            next.cipher = SUITE_XCHACHA20_POLY1305.into();
            next.kdf = Some(kdf);
            next.salt = Some(crate::hex::encode(&salt));
            next.wrapped_key = Some(crate::hex::encode(&wrapped));
            next.slots.retain(|s| s.kind != SLOT_RECOVERY);
            next.slots.push(slot);
        })?;
        Ok(RecoveryCode(next_code))
    }

    /// Write a header that changes a key slot, if no key slot has changed
    /// since `seen` was read.
    ///
    /// The derivations that made the change ran without the header's lock --
    /// each is a second of Argon2 -- so anything that wrote the header in the
    /// meantime is in the copy held now and not in `seen`, and `change` is
    /// applied to that one. If a key slot itself moved, the answer was to a
    /// question nobody is asking any more. Goes through
    /// [`write_rekeyed_header`] so the spare is the new header and keeps
    /// neither the old password's slot nor a retired code.
    fn commit_rekey(
        &self,
        seen: &VaultHeader,
        change: impl FnOnce(&mut VaultHeader),
    ) -> Result<()> {
        let mut held = self.header_write();
        let moved = held.salt != seen.salt
            || held.wrapped_key != seen.wrapped_key
            || held.slots != seen.slots;
        if moved {
            return Err(Error::Invalid(
                "the password or recovery code was changed somewhere else at the same time; try \
                 again"
                    .into(),
            ));
        }
        let mut next = held.clone();
        change(&mut next);
        write_rekeyed_header(&self.root, &mut held, next)
    }
}

#[cfg(test)]
mod tests {
    use super::super::header::read_header;
    use super::super::{HEADER_BACKUP_FILENAME, HEADER_FILENAME, VaultConfig};
    use super::*;
    use crate::store::BackendSettings;
    use crate::testing::registry;
    use std::path::Path;

    fn cfg(password: Option<&str>) -> VaultConfig {
        VaultConfig {
            name: "Test".into(),
            backend: "memory".into(),
            settings: BackendSettings::default(),
            password: password.map(str::to_string),
            kdf: KdfParams::insecure_fast(),
            auto_lock_seconds: 0,
            forget_key_seconds: 0,
        }
    }

    fn made(dir: &Path) -> Vault {
        Vault::create(dir, cfg(Some("first pw")), registry()).unwrap()
    }

    /// Both header files that are on disk.
    fn headers(root: &Path) -> Vec<VaultHeader> {
        [HEADER_FILENAME, HEADER_BACKUP_FILENAME]
            .into_iter()
            .filter_map(|name| serde_json::from_slice(&std::fs::read(root.join(name)).ok()?).ok())
            .collect()
    }

    fn password_opens(header: &VaultHeader, password: &str) -> bool {
        let kek = derive_key(
            password,
            &from_hex(header.salt.as_deref().unwrap()).unwrap(),
            header.kdf.unwrap(),
        )
        .unwrap();
        unwrap_key(&kek, &from_hex(header.wrapped_key.as_deref().unwrap()).unwrap()).is_ok()
    }

    #[test]
    fn a_code_is_160_bits_of_crockford_base32_grouped_for_reading() {
        let code = RecoveryCode(mint_code());
        assert_eq!(code.as_str().len(), 32);
        assert!(code.as_str().bytes().all(|b| ALPHABET.contains(&b)), "{}", code.as_str());
        let shown = code.display();
        assert_eq!(shown.len(), 32 + 7);
        assert!(shown.split('-').all(|g| g.len() == 4), "{shown}");
        assert_eq!(shown.replace('-', ""), code.as_str());
        assert_ne!(code.as_str(), mint_code().as_str(), "codes are random");
        assert_eq!(format!("{code:?}"), "RecoveryCode(<redacted>)");
    }

    #[test]
    fn encoding_fills_every_bit_and_is_exactly_32_characters() {
        assert_eq!(encode(&[0u8; 20]).as_str(), "0".repeat(32));
        assert_eq!(encode(&[0xFF; 20]).as_str(), "Z".repeat(32));
        // 0x08 0x42 0x10 0x84 0x21 is 00001 00001 00001 00001 00001 00001 00001 00001.
        let mut ones = [0u8; 20];
        for chunk in ones.chunks_mut(5) {
            chunk.copy_from_slice(&[0x08, 0x42, 0x10, 0x84, 0x21]);
        }
        assert_eq!(encode(&ones).as_str(), "1".repeat(32));
    }

    #[test]
    fn typing_a_code_forgives_case_grouping_and_look_alikes_only() {
        let code = RecoveryCode(mint_code());
        let typed = code.display().to_lowercase();
        assert_eq!(normalise(&typed).unwrap().as_str(), code.as_str());
        assert_eq!(normalise(&format!("  {}  ", code.display())).unwrap().as_str(), code.as_str());
        // O reads as zero, I and L as one.
        let zeros = "0".repeat(16) + &"1".repeat(16);
        assert_eq!(normalise(&("O".repeat(16) + &"IL".repeat(8))).unwrap().as_str(), zeros);
        // U is not in the alphabet, a short code is not a code, nor a long one.
        assert!(normalise(&"U".repeat(32)).is_err());
        assert!(normalise(&"1".repeat(31)).is_err());
        assert!(normalise(&"1".repeat(33)).is_err());
        assert!(normalise("").is_err());
        assert!(normalise(&("é".to_string() + &"1".repeat(31))).is_err());
    }

    #[test]
    fn a_code_set_on_a_vault_opens_it_after_a_forgotten_password() {
        let dir = tempfile::tempdir().unwrap();
        let v = made(dir.path());
        assert!(!v.has_recovery());
        assert!(!v.status().recovery_set);
        let code = v.set_recovery("first pw").unwrap();
        assert!(v.has_recovery());
        assert!(v.status().recovery_set);
        v.lock();

        // The password still opens it, for a build that knows nothing of slots.
        v.unlock(Some("first pw")).unwrap();
        v.lock();

        let next = v.reset_password_with_recovery(&code.display(), "second pw").unwrap();
        assert_ne!(next.as_str(), code.as_str(), "a used code is replaced");
        assert_eq!(v.unlock(Some("first pw")).unwrap_err().code(), "bad_password");
        v.unlock(Some("second pw")).unwrap();
        v.lock();

        // The code that was used no longer opens anything; the new one does.
        let err = v.reset_password_with_recovery(code.as_str(), "third pw").unwrap_err();
        assert_eq!(err.code(), "bad_password");
        v.reset_password_with_recovery(next.as_str(), "third pw").unwrap();
        v.unlock(Some("third pw")).unwrap();
    }

    #[test]
    fn using_a_code_rewraps_the_same_data_key_and_never_replaces_it() {
        use super::super::data_key_from;
        let dir = tempfile::tempdir().unwrap();
        let v = made(dir.path());
        let code = v.set_recovery("first pw").unwrap();
        let before = read_header(dir.path()).unwrap();
        let original = data_key_from(&before, Some("first pw")).unwrap().unwrap();
        let by_code = data_key_from_recovery(&before, code.as_str()).unwrap();
        assert_eq!(by_code.expose(), original.expose());

        v.reset_password_with_recovery(code.as_str(), "second pw").unwrap();
        let after = read_header(dir.path()).unwrap();
        let rewrapped = data_key_from(&after, Some("second pw")).unwrap().unwrap();
        assert_eq!(rewrapped.expose(), original.expose(), "what was written stays readable");
        assert_eq!(after.key_check, before.key_check);
    }

    #[test]
    fn a_wrong_code_or_a_wrong_password_is_refused_and_changes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let v = made(dir.path());
        assert_eq!(v.set_recovery("not it").unwrap_err().code(), "bad_password");
        assert!(!v.has_recovery());
        let code = v.set_recovery("first pw").unwrap();
        let other = RecoveryCode(mint_code());
        let err = v.reset_password_with_recovery(other.as_str(), "x pw").unwrap_err();
        assert_eq!(err.code(), "bad_password");
        // A typing slip is told apart from a wrong code, before any work.
        assert_eq!(v.reset_password_with_recovery("short", "x pw").unwrap_err().code(), "invalid");
        // An empty new password is refused, and the code is still good.
        assert!(v.reset_password_with_recovery(code.as_str(), "").is_err());
        v.lock();
        v.unlock(Some("first pw")).unwrap();
        v.reset_password_with_recovery(code.as_str(), "second pw").unwrap();
    }

    #[test]
    fn the_spare_header_keeps_neither_the_old_password_nor_the_used_code() {
        let dir = tempfile::tempdir().unwrap();
        let v = made(dir.path());
        // A setting changed first, so the spare is one write behind.
        v.set_auto_lock(60).unwrap();
        let used = v.set_recovery("first pw").unwrap();
        v.set_auto_lock(90).unwrap();
        let next = v.reset_password_with_recovery(used.as_str(), "second pw").unwrap();

        let on_disk = headers(dir.path());
        assert!(on_disk.len() >= 2, "the live header and its spare");
        for h in &on_disk {
            assert!(!password_opens(h, "first pw"), "a header still opens with the old password");
            assert!(password_opens(h, "second pw"));
            assert!(data_key_from_recovery(h, used.as_str()).is_err(), "the used code still opens");
            assert!(data_key_from_recovery(h, next.as_str()).is_ok());
        }
    }

    #[test]
    fn clearing_the_code_removes_it_from_both_headers() {
        let dir = tempfile::tempdir().unwrap();
        let v = made(dir.path());
        let code = v.set_recovery("first pw").unwrap();
        assert_eq!(v.clear_recovery("wrong").unwrap_err().code(), "bad_password");
        assert!(v.has_recovery());
        v.clear_recovery("first pw").unwrap();
        assert!(!v.has_recovery());
        for h in headers(dir.path()) {
            assert!(h.slots.is_empty());
            assert!(data_key_from_recovery(&h, code.as_str()).is_err());
        }
        assert!(v.reset_password_with_recovery(code.as_str(), "x pw").is_err());
        // Clearing what is not there is fine, once the password is proved.
        v.clear_recovery("first pw").unwrap();
        assert_eq!(v.clear_recovery("wrong").unwrap_err().code(), "bad_password");
    }

    #[test]
    fn setting_a_code_again_retires_the_first() {
        let dir = tempfile::tempdir().unwrap();
        let v = made(dir.path());
        let first = v.set_recovery("first pw").unwrap();
        let second = v.set_recovery("first pw").unwrap();
        let h = read_header(dir.path()).unwrap();
        assert_eq!(h.slots.len(), 1);
        assert!(data_key_from_recovery(&h, first.as_str()).is_err());
        assert!(data_key_from_recovery(&h, second.as_str()).is_ok());
    }

    #[test]
    fn a_vault_without_a_password_has_no_recovery_code() {
        let dir = tempfile::tempdir().unwrap();
        let v = Vault::create(dir.path(), cfg(None), registry()).unwrap();
        assert_eq!(v.set_recovery("x").unwrap_err().code(), "unsupported");
        assert!(!v.has_recovery());
    }

    #[test]
    fn a_slot_that_opens_to_the_wrong_key_is_not_wrapped_under_a_new_password() {
        let dir = tempfile::tempdir().unwrap();
        let v = made(dir.path());
        let code = v.set_recovery("first pw").unwrap();
        // Somebody who can write the header puts a slot of their own in it,
        // holding a key that is not the vault's, under a code they know.
        let mut forged = read_header(dir.path()).unwrap();
        let norm = normalise(code.as_str()).unwrap();
        let fake = new_slot(&SecretKey::random(), &norm, forged.kdf.unwrap()).unwrap();
        forged.slots = vec![fake];
        super::super::header::write_header(dir.path(), &forged).unwrap();
        drop(v);
        let v = Vault::open(dir.path(), registry()).unwrap();
        let err = v.reset_password_with_recovery(code.as_str(), "second pw").unwrap_err();
        assert_eq!(err.code(), "bad_password");
        // The real password still opens it: nothing was rewritten.
        v.unlock(Some("first pw")).unwrap();
    }
}
