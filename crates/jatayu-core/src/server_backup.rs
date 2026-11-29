//! The key a server backs everybody up under, so that a person who is locked
//! is backed up as well as one who is not.
//!
//! A backup made under a person's own data key (see [`crate::backup`]) can
//! only be made while that person is unlocked, and only they can open it.
//! On a server holding several people's vaults neither is acceptable: the
//! nightly run must not wait for anybody to sign in, and the administrator
//! must be able to put a person's data back after a disk dies.
//!
//! So a server holds one random key, `K`, in its own system vault. A person's
//! backups are sealed under `K_u`, derived from `K` and their id -- an outer
//! layer around chunks that are already sealed under the person's own key.
//! Whoever holds `K` can open the outer layer and so lay a person's data
//! back down, and gets nothing more than the sealed bytes the server's own
//! disk already holds: the administrator can restore, and cannot read. Whoever
//! has only the bucket gets nothing at all.
//!
//! `K` is a single point of failure -- lose the system vault and every
//! backup is unreadable -- so it is never stored until the administrator has
//! been shown a code that spells it ([`ServerBackupCode`]) and has typed part
//! of it back.

use crate::crypto::SecretKey;
use crate::error::{Error, Result};
use crate::id::UserId;
use zeroize::Zeroizing;

/// The context `K_u` is derived from `K` under. Pinned.
pub const SERVER_BACKUP_USER_LABEL: &str = "jatayu.server-backup.user.v1";
/// The context a user's chunks and manifests are sealed under. Pinned.
pub const SERVER_BACKUP_SEAL_LABEL: &str = "jatayu.server-backup.seal.v1";
/// The context a user's chunk names are keyed under. Pinned.
pub const SERVER_BACKUP_NAME_LABEL: &str = "jatayu.server-backup.name.v1";
/// The context the code's checksum is derived under. Pinned.
pub const SERVER_BACKUP_CODE_LABEL: &str = "jatayu.server-backup.code.v1";
/// What a repository's identity is hashed with, before the user id. Pinned.
pub const SERVER_BACKUP_REPOSITORY_LABEL: &str = "jatayu.server-backup.repository";
/// The id `K` is kept under in the system vault's secret store, beside
/// [`crate::backup::BACKUP_SECRET_OWNER_KIND`]. Pinned.
pub const SERVER_BACKUP_KEY_OWNER_ID: &str = "server-key";
/// What a code starts with.
pub const SERVER_BACKUP_CODE_PREFIX: &str = "JBK1";

/// Crockford's base32, as `vault::recovery` spells it. Copied rather than
/// shared so that module is not touched.
const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

/// Bytes a code spells: the key, then a four-byte checksum of it.
const CODE_BYTES: usize = 36;
/// Characters that spell [`CODE_BYTES`] at five bits each, the last holding
/// only three.
const CODE_CHARS: usize = 58;
/// How many characters of the code the administrator types back.
pub const SERVER_BACKUP_CONFIRM_CHARS: usize = 8;

/// The server's backup key. Wiped when dropped, never printed.
pub struct ServerBackupKey(SecretKey);

impl std::fmt::Debug for ServerBackupKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ServerBackupKey(<redacted>)")
    }
}

/// One person's backup key, derived from the server's: what their chunks,
/// manifests and header are sealed under.
pub struct UserBackupKey {
    user: UserId,
    key: SecretKey,
}

impl std::fmt::Debug for UserBackupKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("UserBackupKey").field("user", &self.user).finish_non_exhaustive()
    }
}

impl UserBackupKey {
    /// Whose backups this opens.
    pub fn user(&self) -> &UserId {
        &self.user
    }

    pub(crate) fn secret(&self) -> &SecretKey {
        &self.key
    }
}

impl ServerBackupKey {
    /// A fresh random key.
    pub fn generate() -> Self {
        Self(SecretKey::random())
    }

    /// From its 32 bytes, as the system vault stores it.
    pub fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(SecretKey::from_bytes(bytes))
    }

    pub(crate) fn expose(&self) -> &[u8; 32] {
        self.0.expose()
    }

    /// `K_u`: this key and one person's id, mixed so that a person's key is
    /// the same every time, and nobody's is any other's.
    pub fn for_user(&self, user: &UserId) -> UserBackupKey {
        let mut material = Zeroizing::new(Vec::with_capacity(48));
        material.extend_from_slice(self.0.expose());
        material.extend_from_slice(user.as_uuid().as_bytes());
        UserBackupKey {
            user: *user,
            key: SecretKey::from_bytes(blake3::derive_key(SERVER_BACKUP_USER_LABEL, &material)),
        }
    }

    /// The code that spells this key, for the administrator to write down.
    pub fn to_code(&self) -> ServerBackupCode {
        let mut bytes = Zeroizing::new([0u8; CODE_BYTES]);
        bytes[..32].copy_from_slice(self.0.expose());
        bytes[32..].copy_from_slice(&checksum(self.0.expose()));
        ServerBackupCode(encode(&bytes))
    }

    /// The key a code spells, however it was typed: case, spaces and dashes
    /// do not matter and `O`, `I` and `L` read as `0` and `1`. A slip is
    /// refused, never turned into some other key.
    pub fn from_code(typed: &str) -> Result<Self> {
        let slip = || {
            Error::Invalid(
                "that is not the server's backup code: check it for a typing slip".into(),
            )
        };
        let mut body = Zeroizing::new(String::with_capacity(CODE_CHARS + 4));
        for c in typed.chars() {
            if c == '-' || c.is_whitespace() {
                continue;
            }
            let c = match c.to_ascii_uppercase() {
                'O' => '0',
                'I' | 'L' => '1',
                other => other,
            };
            body.push(c);
        }
        let body = body.strip_prefix(SERVER_BACKUP_CODE_PREFIX).ok_or_else(slip)?;
        if body.chars().count() != CODE_CHARS {
            return Err(slip());
        }
        let bytes = decode(body).ok_or_else(slip)?;
        let (key, sum) = bytes.split_at(32);
        let key: [u8; 32] = key.try_into().map_err(|_| slip())?;
        if sum != checksum(&key) {
            return Err(slip());
        }
        Ok(Self::from_bytes(key))
    }
}

/// The server's backup key as text: `JBK1-` and fifty-eight Crockford
/// characters, grouped by six. Wiped when dropped, never printed.
pub struct ServerBackupCode(Zeroizing<String>);

impl std::fmt::Debug for ServerBackupCode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ServerBackupCode(<redacted>)")
    }
}

impl ServerBackupCode {
    /// The code as typed, without grouping, prefix first.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The code grouped for writing down: `JBK1-XXXXXX-XXXXXX-...`.
    pub fn display(&self) -> String {
        let body = &self.0[SERVER_BACKUP_CODE_PREFIX.len()..];
        let mut out = String::with_capacity(self.0.len() + CODE_CHARS / 6 + 1);
        out.push_str(SERVER_BACKUP_CODE_PREFIX);
        for (i, c) in body.chars().enumerate() {
            if i % 6 == 0 {
                out.push('-');
            }
            out.push(c);
        }
        out
    }

    /// The last [`SERVER_BACKUP_CONFIRM_CHARS`] characters of the code: what
    /// the administrator types back before the key is kept.
    pub fn tail(&self) -> String {
        self.0[self.0.len() - SERVER_BACKUP_CONFIRM_CHARS..].to_string()
    }
}

/// Whether `typed` is the tail of `code`, forgiving case, spaces, dashes and
/// the letters Crockford folds together.
pub fn tail_matches(code: &ServerBackupCode, typed: &str) -> bool {
    let fold = |s: &str| -> String {
        s.chars()
            .filter(|c| *c != '-' && !c.is_whitespace())
            .map(|c| match c.to_ascii_uppercase() {
                'O' => '0',
                'I' | 'L' => '1',
                other => other,
            })
            .collect()
    };
    let typed = fold(typed);
    typed.chars().count() == SERVER_BACKUP_CONFIRM_CHARS && typed == fold(&code.tail())
}

fn checksum(key: &[u8; 32]) -> [u8; 4] {
    let hash = blake3::derive_key(SERVER_BACKUP_CODE_LABEL, key);
    [hash[0], hash[1], hash[2], hash[3]]
}

fn encode(bytes: &[u8; CODE_BYTES]) -> Zeroizing<String> {
    let mut out =
        Zeroizing::new(String::with_capacity(CODE_CHARS + SERVER_BACKUP_CODE_PREFIX.len()));
    out.push_str(SERVER_BACKUP_CODE_PREFIX);
    let mut acc: u32 = 0;
    let mut bits = 0u32;
    for &b in bytes {
        acc = (acc << 8) | u32::from(b);
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            out.push(ALPHABET[((acc >> bits) & 31) as usize] as char);
        }
        acc &= (1 << bits) - 1;
    }
    if bits > 0 {
        // The last three bits, padded with zeros to a whole character.
        out.push(ALPHABET[((acc << (5 - bits)) & 31) as usize] as char);
    }
    out
}

/// The bytes `body` spells, or `None` for a character outside the alphabet
/// or a last character whose padding bits are not zero.
fn decode(body: &str) -> Option<Zeroizing<[u8; CODE_BYTES]>> {
    let mut out = Zeroizing::new([0u8; CODE_BYTES]);
    let mut n = 0usize;
    let mut acc: u32 = 0;
    let mut bits = 0u32;
    for c in body.chars() {
        if !c.is_ascii() {
            return None;
        }
        let v = ALPHABET.iter().position(|&a| a == c as u8)? as u32;
        acc = (acc << 5) | v;
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            if n >= CODE_BYTES {
                return None;
            }
            out[n] = ((acc >> bits) & 0xff) as u8;
            n += 1;
            acc &= (1 << bits) - 1;
        }
    }
    // What is left over is padding, and must be zero for the code to have
    // exactly one spelling.
    if n != CODE_BYTES || acc != 0 {
        return None;
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(byte: u8) -> ServerBackupKey {
        ServerBackupKey::from_bytes([byte; 32])
    }

    #[test]
    fn a_users_key_is_the_same_every_time_and_nobody_elses() {
        let k = key(3);
        let (a, b) = (UserId::new(), UserId::new());
        assert_eq!(k.for_user(&a).secret().expose(), k.for_user(&a).secret().expose());
        assert_ne!(k.for_user(&a).secret().expose(), k.for_user(&b).secret().expose());
        assert_ne!(key(4).for_user(&a).secret().expose(), k.for_user(&a).secret().expose());
        assert_eq!(k.for_user(&a).user(), &a);
    }

    #[test]
    fn a_users_key_is_derived_under_the_pinned_label() {
        let k = key(9);
        let u = UserId::parse("01234567-89ab-cdef-0123-456789abcdef").unwrap();
        let mut material = vec![9u8; 32];
        material.extend_from_slice(u.as_uuid().as_bytes());
        let expected = blake3::derive_key("jatayu.server-backup.user.v1", &material);
        assert_eq!(k.for_user(&u).secret().expose(), &expected);
    }

    #[test]
    fn a_code_is_fifty_eight_characters_after_its_prefix_and_round_trips() {
        let k = ServerBackupKey::generate();
        let code = k.to_code();
        assert!(code.as_str().starts_with("JBK1"));
        assert_eq!(code.as_str().len(), 4 + CODE_CHARS);
        let shown = code.display();
        assert!(shown.starts_with("JBK1-"));
        assert_eq!(shown.replace('-', ""), code.as_str());
        let groups: Vec<_> = shown.split('-').collect();
        assert_eq!(groups.len(), 1 + 10);
        assert!(groups[1..10].iter().all(|g| g.len() == 6));
        assert_eq!(groups[10].len(), 4);
        let back = ServerBackupKey::from_code(&shown).unwrap();
        assert_eq!(back.expose(), k.expose());
        // As typed lower case, with spaces.
        let sloppy = shown.to_lowercase().replace('-', " ");
        assert_eq!(ServerBackupKey::from_code(&sloppy).unwrap().expose(), k.expose());
    }

    #[test]
    fn a_slip_in_a_code_is_refused() {
        let code = key(5).to_code();
        let s = code.as_str().to_string();
        // Change one character in the middle to another in the alphabet.
        let mut chars: Vec<char> = s.chars().collect();
        chars[20] = if chars[20] == '2' { '3' } else { '2' };
        let wrong: String = chars.into_iter().collect();
        let err = ServerBackupKey::from_code(&wrong).unwrap_err().to_string();
        assert!(err.contains("typing slip"), "{err}");
        // Short, long, wrong prefix, not in the alphabet.
        assert!(ServerBackupKey::from_code(&s[..s.len() - 1]).is_err());
        assert!(ServerBackupKey::from_code(&format!("{s}0")).is_err());
        assert!(ServerBackupKey::from_code(&s.replacen("JBK1", "JBK2", 1)).is_err());
        assert!(ServerBackupKey::from_code(&s.replacen(&s[10..11], "U", 1)).is_err());
        assert!(ServerBackupKey::from_code("").is_err());
    }

    #[test]
    fn the_last_character_has_one_spelling() {
        let s = key(5).to_code().as_str().to_string();
        let last = s.chars().last().unwrap();
        // Setting the padding bits changes the character but not the bytes,
        // and is refused: a code must be typed as it was shown.
        let v = ALPHABET.iter().position(|&a| a == last as u8).unwrap();
        assert_eq!(v & 3, 0);
        let other = ALPHABET[v | 1] as char;
        let tampered = format!("{}{other}", &s[..s.len() - 1]);
        assert!(ServerBackupKey::from_code(&tampered).is_err());
    }

    #[test]
    fn the_tail_is_the_last_eight_characters_and_is_checked_forgivingly() {
        let code = key(7).to_code();
        let tail = code.tail();
        assert_eq!(tail.len(), SERVER_BACKUP_CONFIRM_CHARS);
        assert!(code.as_str().ends_with(&tail));
        assert!(tail_matches(&code, &tail));
        assert!(tail_matches(&code, &tail.to_lowercase()));
        assert!(!tail_matches(&code, &tail[1..]));
        assert!(!tail_matches(&code, "AAAAAAAA"));
        assert!(!tail_matches(&code, ""));
    }

    #[test]
    fn nothing_prints_a_key() {
        let k = key(1);
        assert!(!format!("{k:?}").contains("01"));
        assert!(format!("{:?}", k.to_code()).contains("redacted"));
        assert!(format!("{:?}", k.for_user(&UserId::new())).starts_with("UserBackupKey"));
    }
}
