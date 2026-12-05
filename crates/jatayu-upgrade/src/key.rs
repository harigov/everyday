//! Reading a format-1 vault header and getting its data key.
//!
//! Format 1 wrapped the data key and sealed its key check under labels from
//! the application's first name; they are spelled out in [`crate::old`].
//! Everything else -- Argon2id, XChaCha20-Poly1305 -- is the same primitive
//! the shipped crates use, taken from `jatayu_core::crypto` directly so a
//! change of label there cannot change what this tool reads.

use crate::{Result, fail, old};
use jatayu_core::crypto::{AeadCipher, Cipher, KdfParams, SecretKey, derive_key};
use serde_json::{Map, Value};
use std::path::{Path, PathBuf};
use zeroize::Zeroize;

/// The header file of a vault.
pub const HEADER_FILE: &str = "vault.json";

/// A format-1 header, as written. `raw` keeps every field, known or not, so
/// the upgrade can carry fields this tool does not interpret.
#[derive(Debug, Clone)]
pub struct Header {
    pub raw: Map<String, Value>,
    pub format: u64,
    pub backend: String,
    pub cipher: String,
    pub kdf: Option<KdfParams>,
    pub salt: Option<Vec<u8>>,
    pub wrapped_key: Option<Vec<u8>>,
    pub key_check: Option<Vec<u8>>,
    pub backend_settings: Option<Vec<u8>>,
    /// Key slots (a recovery code's wrap of the same data key), as written.
    pub slots: Vec<Value>,
}

impl Header {
    pub fn is_encrypted(&self) -> bool {
        self.cipher != jatayu_core::crypto::SUITE_NONE
    }
}

pub fn read_header(vault: &Path) -> Result<Header> {
    let path = vault.join(HEADER_FILE);
    let text =
        std::fs::read_to_string(&path).map_err(|e| fail!("cannot read {}: {e}", path.display()))?;
    let raw: Map<String, Value> = serde_json::from_str(&text)
        .map_err(|e| fail!("{} is not a vault header: {e}", path.display()))?;
    let str_field = |name: &str| raw.get(name).and_then(Value::as_str).map(str::to_owned);
    let hex_field = |name: &str| -> Result<Option<Vec<u8>>> {
        str_field(name).map(|s| from_hex(&s).map_err(|e| fail!("{name}: {e}"))).transpose()
    };
    let kdf = match raw.get("kdf") {
        Some(v) if !v.is_null() => {
            Some(serde_json::from_value::<KdfParams>(v.clone()).map_err(|e| fail!("kdf: {e}"))?)
        }
        _ => None,
    };
    Ok(Header {
        format: raw
            .get("format")
            .and_then(Value::as_u64)
            .ok_or_else(|| fail!("vault.json has no format"))?,
        backend: str_field("backend").unwrap_or_default(),
        cipher: str_field("cipher").unwrap_or_default(),
        kdf,
        salt: hex_field("salt")?,
        wrapped_key: hex_field("wrappedKey")?,
        key_check: hex_field("keyCheck")?,
        backend_settings: hex_field("backendSettings")?,
        slots: raw.get("slots").and_then(Value::as_array).cloned().unwrap_or_default(),
        raw,
    })
}

/// Where the data key comes from.
#[derive(Debug, Clone)]
pub enum Source {
    /// Ask on the terminal.
    Prompt,
    /// This password (tests).
    Password(String),
    /// The keychain entry the app's "open on this computer" switch filed:
    /// service `app.jatayu.Jatayu`, account `vault-key:<canonical path>`, the
    /// key as hex.
    Keychain,
}

/// The keychain service the app files a vault's key under.
pub const KEYCHAIN_SERVICE: &str = "app.jatayu.Jatayu";

/// Get the data key of an encrypted vault (`None` for an unencrypted one),
/// and check it against the header's key check before handing it back.
pub fn unlock(vault: &Path, header: &Header, source: &Source) -> Result<Option<SecretKey>> {
    if !header.is_encrypted() {
        return Ok(None);
    }
    let dek = match source {
        Source::Keychain => from_keychain(vault)?,
        Source::Prompt => {
            let password = rpassword::prompt_password("Vault password: ")
                .map_err(|e| fail!("cannot read the password: {e}"))?;
            from_password(header, password)?
        }
        Source::Password(p) => from_password(header, p.clone())?,
    };
    if let Some(check) = &header.key_check
        && !key_check_passes(&dek, check)
    {
        return Err(fail!("the key does not open this vault's key check"));
    }
    Ok(Some(dek))
}

fn from_password(header: &Header, mut password: String) -> Result<SecretKey> {
    let salt = header.salt.as_ref().ok_or_else(|| fail!("encrypted vault without a salt"))?;
    let kdf = header.kdf.ok_or_else(|| fail!("encrypted vault without KDF parameters"))?;
    let wrapped = header
        .wrapped_key
        .as_ref()
        .ok_or_else(|| fail!("encrypted vault without a wrapped key"))?;
    let kek = derive_key(&password, salt, kdf).map_err(|e| fail!("key derivation failed: {e}"))?;
    password.zeroize();
    unwrap_dek(&kek, wrapped).ok_or_else(|| fail!("wrong password"))
}

/// Open a wrapped data key sealed under format 1's wrap label.
pub fn unwrap_dek(kek: &SecretKey, wrapped: &[u8]) -> Option<SecretKey> {
    let mut bytes = AeadCipher::new(kek).open(old::WRAP_AAD, wrapped).ok()?;
    if bytes.len() != jatayu_core::crypto::KEY_LEN {
        bytes.zeroize();
        return None;
    }
    let mut key = [0u8; jatayu_core::crypto::KEY_LEN];
    key.copy_from_slice(&bytes);
    bytes.zeroize();
    Some(SecretKey::from_bytes(key))
}

pub fn key_check_passes(dek: &SecretKey, sealed: &[u8]) -> bool {
    AeadCipher::new(dek)
        .open(old::KEY_CHECK_AAD, sealed)
        .is_ok_and(|p| p == old::KEY_CHECK_PLAINTEXT)
}

/// Read the keychain entry of the vault at this path instead (`$JATAYU_UPGRADE_KEYCHAIN_VAULT`):
/// for a dry run over a copy of a vault, whose own path has no entry.
const KEYCHAIN_VAULT_ENV: &str = "JATAYU_UPGRADE_KEYCHAIN_VAULT";

fn from_keychain(vault: &Path) -> Result<SecretKey> {
    let vault = std::env::var_os(KEYCHAIN_VAULT_ENV)
        .map(PathBuf::from)
        .unwrap_or_else(|| vault.to_path_buf());
    let path: PathBuf = vault.canonicalize().unwrap_or_else(|_| vault.clone());
    let account = format!("vault-key:{}", path.display());
    let entry = keyring::Entry::new(KEYCHAIN_SERVICE, &account)
        .map_err(|e| fail!("keychain unavailable: {e}"))?;
    let mut text = entry
        .get_password()
        .map_err(|e| fail!("no key in the keychain for {}: {e}", path.display()))?;
    let decoded = from_hex(text.trim());
    text.zeroize();
    let mut bytes = decoded.map_err(|e| fail!("keychain entry is not a key: {e}"))?;
    if bytes.len() != jatayu_core::crypto::KEY_LEN {
        bytes.zeroize();
        return Err(fail!("keychain entry is not a key"));
    }
    let mut key = [0u8; jatayu_core::crypto::KEY_LEN];
    key.copy_from_slice(&bytes);
    bytes.zeroize();
    Ok(SecretKey::from_bytes(key))
}

/// The open cipher for a vault's records: the data key's AEAD, or `None` for
/// an unencrypted vault (whose "sealed" columns hold the plaintext).
pub fn cipher(dek: &Option<SecretKey>) -> Option<AeadCipher> {
    dek.as_ref().map(AeadCipher::new)
}

/// Open `sealed` under `aad`, or pass it through for an unencrypted vault.
pub fn open(cipher: &Option<AeadCipher>, aad: &[u8], sealed: &[u8]) -> Result<Vec<u8>> {
    match cipher {
        Some(c) => c.open(aad, sealed).map_err(|_| fail!("does not open")),
        None => Ok(sealed.to_vec()),
    }
}

/// Seal `plain` under `aad`, or pass it through for an unencrypted vault.
pub fn seal(cipher: &Option<AeadCipher>, aad: &[u8], plain: &[u8]) -> Result<Vec<u8>> {
    match cipher {
        Some(c) => c.seal(aad, plain).map_err(|e| fail!("seal failed: {e}")),
        None => Ok(plain.to_vec()),
    }
}

/// A subkey of the data key, the way format 1 derived one: BLAKE3's
/// `derive_key` with `label` as the context. For an unencrypted vault the
/// "key" is derived from zeros, exactly as `NullCipher::derive_subkey` did.
pub fn subkey(dek: &Option<SecretKey>, label: &str) -> SecretKey {
    match dek {
        Some(k) => SecretKey::from_bytes(blake3::derive_key(label, k.expose())),
        None => {
            SecretKey::from_bytes(blake3::derive_key(label, &[0u8; jatayu_core::crypto::KEY_LEN]))
        }
    }
}

pub fn from_hex(s: &str) -> Result<Vec<u8>> {
    if !s.len().is_multiple_of(2) || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(fail!("not hex"));
    }
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).map_err(|e| fail!("not hex: {e}")))
        .collect()
}

pub fn to_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
