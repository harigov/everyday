//! Encryption envelope.
//!
//! # Design
//!
//! Jatayu uses the standard two-key layout:
//!
//! ```text
//!   password ──Argon2id(salt, params)──▶ KEK ──unwraps──▶ DEK ──encrypts──▶ records + blobs
//! ```
//!
//! A random 256-bit **data encryption key** (DEK) encrypts everything in the
//! vault. The DEK itself is stored wrapped by a **key encryption key** (KEK)
//! derived from the user's password with Argon2id. Changing the password
//! re-wraps the DEK, which is O(1) — no re-encryption of the journal.
//!
//! Records are sealed with XChaCha20-Poly1305: a 24-byte random nonce makes
//! collisions negligible without a counter, and the Poly1305 tag makes
//! tampering detectable. Each record is sealed with **associated data** that
//! binds it to its own identity, so an attacker with write access to the
//! store cannot move entry A's ciphertext over entry B and have it decrypt.

use crate::error::{Error, Result};
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{Key, XChaCha20Poly1305, XNonce};
use rand::RngCore;
use serde::{Deserialize, Serialize};
use zeroize::{Zeroize, ZeroizeOnDrop};

pub const KEY_LEN: usize = 32;
pub const NONCE_LEN: usize = 24;
pub const SALT_LEN: usize = 16;

/// Identifier written into the vault header, so a future release can add a
/// suite without breaking existing vaults.
pub const SUITE_XCHACHA20_POLY1305: &str = "xchacha20poly1305";
pub const SUITE_NONE: &str = "none";

/// A 256-bit secret that is wiped from memory when dropped.
#[derive(Clone, Zeroize, ZeroizeOnDrop)]
pub struct SecretKey([u8; KEY_LEN]);

impl SecretKey {
    pub fn random() -> Self {
        let mut k = [0u8; KEY_LEN];
        rand::rng().fill_bytes(&mut k);
        Self(k)
    }

    pub fn from_bytes(b: [u8; KEY_LEN]) -> Self {
        Self(b)
    }

    pub fn expose(&self) -> &[u8; KEY_LEN] {
        &self.0
    }

    /// The BLAKE3 keyed hash of `identity` under this key, as the first 32
    /// lowercase hex characters: what a clear dedupe column may hold so that
    /// it cannot be checked against a list of known names. Deterministic for
    /// one key, which is all a dedupe key needs to be.
    pub fn keyed_id(&self, identity: &str) -> String {
        blake3::keyed_hash(&self.0, identity.as_bytes()).to_hex()[..32].to_string()
    }
}

/// A key on its way to or from somewhere that is not this process.
///
/// There is one such place -- the operating system's keychain, when a vault
/// has been told to open itself -- and getting a key there means it exists as
/// text for a moment. A plain `String` would leave that text in the heap after
/// the vault was locked, which is precisely what [`SecretKey`]'s zeroization
/// exists to prevent; a crash dump or a swap file would then hold the key long
/// after the lock screen came up.
///
/// So the hex is wiped on drop too. This is not perfect -- the keychain crate
/// takes a `&str` and does what it likes with it — but it closes the copies
/// this crate is responsible for.
#[derive(Zeroize, ZeroizeOnDrop)]
pub struct KeyText(String);

impl KeyText {
    pub fn new(text: String) -> Self {
        Self(text)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for KeyText {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Never let a key reach a log line.
        f.write_str("KeyText(<redacted>)")
    }
}

impl std::fmt::Debug for SecretKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Never let a key reach a log line.
        f.write_str("SecretKey(<redacted>)")
    }
}

/// Sealing and opening of record payloads.
///
/// Implementors must be cheap to clone-free share across threads: the store
/// holds one behind an `Arc` for the lifetime of an unlocked session.
pub trait Cipher: Send + Sync + std::fmt::Debug {
    /// Suite identifier recorded in the vault header.
    fn id(&self) -> &'static str;

    /// True if this cipher actually protects the data. The UI uses it to
    /// decide whether to show the "unencrypted vault" warning.
    fn is_encrypting(&self) -> bool {
        true
    }

    /// Seal `plaintext`, binding it to `aad`.
    fn seal(&self, aad: &[u8], plaintext: &[u8]) -> Result<Vec<u8>>;

    /// Open a sealed payload. Fails if `aad` differs from sealing time or if
    /// the ciphertext was modified.
    fn open(&self, aad: &[u8], sealed: &[u8]) -> Result<Vec<u8>>;

    /// A fresh key, deterministically derived from this cipher's own key
    /// material and `label`, for a subsystem that wants its own cipher
    /// rather than reusing the vault's.
    ///
    /// Blob storage and media reuse the vault's cipher directly -- an
    /// attachment is already scoped by the entry that references it, so a
    /// second key buys nothing. Mail's pack store and search index are
    /// different: they are new storage this plan adds, sealed under a key
    /// that never otherwise leaves the vault's own records, and a mistake in
    /// either one's framing (a nonce reused, an AAD miscomputed) should not
    /// be able to say anything about the key that seals a journal entry.
    /// Domain separation by label, via BLAKE3's own key-derivation mode
    /// (`blake3::derive_key`), is what keeps every subkey independent of
    /// every other one and of the parent key, without a second secret to
    /// manage: the label is public, the derivation is one-way, and the same
    /// vault key with a different label can never be mistaken for this one.
    fn derive_subkey(&self, label: &str) -> SecretKey;

    /// What a derivation that is not a subkey starts from -- a namespace a
    /// stable id is hashed under. `label` itself, unless this vault pinned
    /// something else under it (see [`Pinned`]).
    fn derivation_input(&self, label: &str) -> Vec<u8> {
        label.as_bytes().to_vec()
    }
}

/// Derivation inputs a vault keeps, by the label today's code asks with.
///
/// A key is 32 bytes; anything else is a namespace ([`Cipher::derivation_input`]).
/// Each value is wiped when it is dropped, like [`SecretKey`]: the pinned
/// subkeys are keys of this vault's data.
pub type Pins = std::collections::BTreeMap<String, zeroize::Zeroizing<Vec<u8>>>;

/// A vault's cipher with some derivations pinned.
///
/// A vault made before Jatayu 1.0 derived its subkeys -- the blob address
/// key, the keyed lookup tokens, the mail pack key -- and its Gmail thread
/// ids under labels spelled in the application's earlier names, and the
/// results are baked into what it stored: file names, clear lookup columns,
/// ids. When such a vault is upgraded, the upgrade records each of those
/// derived values here, under the label today's code asks with, so that
/// every derivation comes out exactly as it did, without one old name in the
/// code. A vault made by 1.0 or later pins nothing and is never wrapped.
#[derive(Debug)]
pub struct Pinned {
    inner: std::sync::Arc<dyn Cipher>,
    pins: Pins,
}

impl Pinned {
    pub fn new(inner: std::sync::Arc<dyn Cipher>, pins: Pins) -> Self {
        Self { inner, pins }
    }
}

impl Cipher for Pinned {
    fn id(&self) -> &'static str {
        self.inner.id()
    }

    fn is_encrypting(&self) -> bool {
        self.inner.is_encrypting()
    }

    fn seal(&self, aad: &[u8], plaintext: &[u8]) -> Result<Vec<u8>> {
        self.inner.seal(aad, plaintext)
    }

    fn open(&self, aad: &[u8], sealed: &[u8]) -> Result<Vec<u8>> {
        self.inner.open(aad, sealed)
    }

    fn derive_subkey(&self, label: &str) -> SecretKey {
        match self.pins.get(label).and_then(|b| <[u8; KEY_LEN]>::try_from(b.as_slice()).ok()) {
            Some(key) => SecretKey::from_bytes(key),
            None => self.inner.derive_subkey(label),
        }
    }

    fn derivation_input(&self, label: &str) -> Vec<u8> {
        match self.pins.get(label) {
            Some(bytes) => bytes.to_vec(),
            None => self.inner.derivation_input(label),
        }
    }
}

/// XChaCha20-Poly1305. Wire format is `nonce (24) || ciphertext || tag (16)`.
pub struct AeadCipher {
    /// Kept alongside the constructed cipher, not merely fed into it, so
    /// that [`Cipher::derive_subkey`] has key material to derive from --
    /// `XChaCha20Poly1305` itself exposes no way to read the key back out.
    key: SecretKey,
    inner: XChaCha20Poly1305,
}

impl AeadCipher {
    pub fn new(key: &SecretKey) -> Self {
        Self { key: key.clone(), inner: XChaCha20Poly1305::new(&Key::from(*key.expose())) }
    }
}

impl std::fmt::Debug for AeadCipher {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("AeadCipher(xchacha20poly1305)")
    }
}

impl Cipher for AeadCipher {
    fn id(&self) -> &'static str {
        SUITE_XCHACHA20_POLY1305
    }

    fn seal(&self, aad: &[u8], plaintext: &[u8]) -> Result<Vec<u8>> {
        let mut nonce = [0u8; NONCE_LEN];
        rand::rng().fill_bytes(&mut nonce);
        let ct = self
            .inner
            .encrypt(&XNonce::from(nonce), Payload { msg: plaintext, aad })
            .map_err(|_| Error::Invalid("encryption failed".into()))?;
        let mut out = Vec::with_capacity(NONCE_LEN + ct.len());
        out.extend_from_slice(&nonce);
        out.extend_from_slice(&ct);
        Ok(out)
    }

    fn open(&self, aad: &[u8], sealed: &[u8]) -> Result<Vec<u8>> {
        if sealed.len() < NONCE_LEN {
            return Err(Error::Decrypt);
        }
        let (nonce, ct) = sealed.split_at(NONCE_LEN);
        let nonce: &XNonce = nonce.try_into().map_err(|_| Error::Decrypt)?;
        self.inner.decrypt(nonce, Payload { msg: ct, aad }).map_err(|_| Error::Decrypt)
    }

    fn derive_subkey(&self, label: &str) -> SecretKey {
        SecretKey::from_bytes(blake3::derive_key(label, self.key.expose()))
    }
}

/// Pass-through "cipher" for unencrypted vaults.
///
/// This exists so that the storage backends have exactly one code path.
/// A plaintext vault is a legitimate choice — a Markdown vault inside an
/// already-encrypted home directory, say — but it is never the default.
#[derive(Debug, Default)]
pub struct NullCipher;

impl Cipher for NullCipher {
    fn id(&self) -> &'static str {
        SUITE_NONE
    }

    fn is_encrypting(&self) -> bool {
        false
    }

    fn seal(&self, _aad: &[u8], plaintext: &[u8]) -> Result<Vec<u8>> {
        Ok(plaintext.to_vec())
    }

    fn open(&self, _aad: &[u8], sealed: &[u8]) -> Result<Vec<u8>> {
        Ok(sealed.to_vec())
    }

    /// There is no real key to derive from, so this hands back a value
    /// derived from `label` alone -- deterministic, and distinct per label,
    /// which is all a caller that also treats this cipher as
    /// non-encrypting can rely on. An unencrypted vault's mail pack store
    /// and search index are exactly as unencrypted as everything else in it.
    fn derive_subkey(&self, label: &str) -> SecretKey {
        SecretKey::from_bytes(blake3::derive_key(label, &[0u8; KEY_LEN]))
    }
}

/// Argon2id cost parameters, persisted in the vault header so that a vault
/// created on a fast desktop still opens on a phone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KdfParams {
    /// Memory cost in KiB.
    pub memory_kib: u32,
    /// Number of passes.
    pub iterations: u32,
    /// Degree of parallelism.
    pub lanes: u32,
}

impl Default for KdfParams {
    /// ~64 MiB / 3 passes. Comfortably above the OWASP 2024 floor for
    /// Argon2id (19 MiB, t=2) while still unlocking in well under a second
    /// on a laptop and remaining viable on mobile.
    fn default() -> Self {
        Self { memory_kib: 64 * 1024, iterations: 3, lanes: 4 }
    }
}

/// The most memory a vault header may ask Argon2 to use: 4 GiB. Far above
/// anything this program writes (see [`KdfParams::default`]) and enough room
/// for somebody who chose to make unlocking dear; far below what a header
/// can ask for, which is whatever fits in a `u32` of KiB.
pub const MAX_KDF_MEMORY_KIB: u32 = 4 * 1024 * 1024;
/// The most passes a header may ask for.
pub const MAX_KDF_ITERATIONS: u32 = 64;
/// The most lanes a header may ask for.
pub const MAX_KDF_LANES: u32 = 64;

/// The most memory a password's key derivation may use on a server holding
/// several people's vaults: 256 MiB. A person's header is a plain file they
/// can edit, and every unlock on a shared machine borrows the same memory
/// everybody else's work needs; four times the default is room for anyone
/// who wants unlocking dear and not enough to starve the rest.
pub const SERVER_MAX_KDF_MEMORY_KIB: u32 = 256 * 1024;
/// The most passes a password's key derivation may make on such a server.
pub const SERVER_MAX_KDF_ITERATIONS: u32 = 4;

impl KdfParams {
    /// Deliberately weak parameters for tests, so the suite does not spend
    /// seconds burning memory. Never use outside `cfg(test)` code paths.
    pub fn insecure_fast() -> Self {
        Self { memory_kib: 8, iterations: 1, lanes: 1 }
    }

    /// Refuse numbers no honest header holds.
    ///
    /// The parameters are read from a plaintext file -- the vault's header,
    /// or the copy of it kept beside backups -- before anybody has proved
    /// anything, so whoever can write that file chooses them. Taken as they
    /// came, a header asking for four billion KiB makes opening the vault, or
    /// a restore from a bucket that somebody else can write to, allocate
    /// until the process is killed. These limits are the ones that stop that
    /// without refusing anything this program has ever written.
    pub fn validate(&self) -> Result<()> {
        let refuse = |what: &str, got: u32, most: u32| {
            Err(Error::Invalid(format!(
                "this vault's header asks for {what} of {got}, which is more than Jatayu will \
                 spend on a password ({most}); the header has been damaged or tampered with"
            )))
        };
        if self.memory_kib == 0 || self.iterations == 0 || self.lanes == 0 {
            return Err(Error::Invalid(
                "this vault's header has a zero where the password's key derivation needs a \
                 number; the header has been damaged or tampered with"
                    .into(),
            ));
        }
        if self.memory_kib > MAX_KDF_MEMORY_KIB {
            return refuse("a memory cost in KiB", self.memory_kib, MAX_KDF_MEMORY_KIB);
        }
        if self.iterations > MAX_KDF_ITERATIONS {
            return refuse("a number of passes", self.iterations, MAX_KDF_ITERATIONS);
        }
        if self.lanes > MAX_KDF_LANES {
            return refuse("a degree of parallelism", self.lanes, MAX_KDF_LANES);
        }
        // Only a server holding several people's vaults is stricter; on a
        // personal installation this adds nothing to what is refused.
        if crate::host::is_multi_user() {
            self.check_server_ceiling()?;
        }
        Ok(())
    }

    /// Whether these parameters are cheap enough for a server holding
    /// several people's vaults: at most [`SERVER_MAX_KDF_MEMORY_KIB`] and
    /// [`SERVER_MAX_KDF_ITERATIONS`]. [`KdfParams::validate`] applies it on
    /// such a server, so it covers making a vault, changing its password,
    /// and unlocking one whose header asks for more.
    pub fn check_server_ceiling(&self) -> Result<()> {
        if self.memory_kib > SERVER_MAX_KDF_MEMORY_KIB
            || self.iterations > SERVER_MAX_KDF_ITERATIONS
        {
            return Err(Error::Invalid(format!(
                "this password's key derivation asks for {} KiB of memory and {} passes, which \
                 is more than a server shared by several people allows ({} KiB and {})",
                self.memory_kib,
                self.iterations,
                SERVER_MAX_KDF_MEMORY_KIB,
                SERVER_MAX_KDF_ITERATIONS
            )));
        }
        Ok(())
    }
}

/// Derive the key-encryption key from a password.
///
/// The parameters are checked first -- see [`KdfParams::validate`] -- because
/// callers pass what a header says.
pub fn derive_key(password: &str, salt: &[u8], params: KdfParams) -> Result<SecretKey> {
    use argon2::{Algorithm, Argon2, ParamsBuilder, Version};

    params.validate()?;
    let params = ParamsBuilder::new()
        .m_cost(params.memory_kib)
        .t_cost(params.iterations)
        .p_cost(params.lanes)
        .output_len(KEY_LEN)
        .build()
        .map_err(|e| Error::Invalid(format!("invalid Argon2 parameters: {e}")))?;

    let argon = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);
    let mut out = [0u8; KEY_LEN];
    argon
        .hash_password_into(password.as_bytes(), salt, &mut out)
        .map_err(|e| Error::Invalid(format!("key derivation failed: {e}")))?;
    Ok(SecretKey::from_bytes(out))
}

pub fn random_salt() -> [u8; SALT_LEN] {
    let mut s = [0u8; SALT_LEN];
    rand::rng().fill_bytes(&mut s);
    s
}

/// Domain separator for the wrapped-DEK ciphertext.
const WRAP_AAD: &[u8] = b"jatayu.vault.dek.v1";

pub fn wrap_key(kek: &SecretKey, dek: &SecretKey) -> Result<Vec<u8>> {
    AeadCipher::new(kek).seal(WRAP_AAD, dek.expose())
}

pub fn unwrap_key(kek: &SecretKey, wrapped: &[u8]) -> Result<SecretKey> {
    let mut bytes = AeadCipher::new(kek).open(WRAP_AAD, wrapped).map_err(|_| Error::BadPassword)?;
    if bytes.len() != KEY_LEN {
        bytes.zeroize();
        return Err(Error::Decrypt);
    }
    let mut key = [0u8; KEY_LEN];
    key.copy_from_slice(&bytes);
    bytes.zeroize();
    Ok(SecretKey::from_bytes(key))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key() -> SecretKey {
        SecretKey::from_bytes([7u8; KEY_LEN])
    }

    #[test]
    fn the_server_ceiling_admits_the_default_and_refuses_more() {
        assert!(KdfParams::default().check_server_ceiling().is_ok());
        assert!(KdfParams::insecure_fast().check_server_ceiling().is_ok());
        let edge = KdfParams { memory_kib: SERVER_MAX_KDF_MEMORY_KIB, iterations: 4, lanes: 4 };
        assert!(edge.check_server_ceiling().is_ok());
        let heavy = KdfParams { memory_kib: SERVER_MAX_KDF_MEMORY_KIB + 1, ..edge };
        assert!(heavy.check_server_ceiling().is_err());
        let slow = KdfParams { iterations: 5, ..edge };
        assert!(slow.check_server_ceiling().is_err());
        // A personal installation is not held to it.
        assert!(heavy.validate().is_ok());
    }

    #[test]
    fn wrap_aad_is_pinned() {
        assert_eq!(WRAP_AAD, b"jatayu.vault.dek.v1");
    }

    #[test]
    fn seal_open_round_trips() {
        let c = AeadCipher::new(&key());
        let sealed = c.seal(b"entry:1", b"dear diary").unwrap();
        assert_eq!(c.open(b"entry:1", &sealed).unwrap(), b"dear diary");
    }

    #[test]
    fn ciphertext_does_not_contain_the_plaintext() {
        let c = AeadCipher::new(&key());
        let sealed = c.seal(b"entry:1", b"dear diary").unwrap();
        assert!(!sealed.windows(10).any(|w| w == b"dear diary"));
    }

    #[test]
    fn same_plaintext_seals_to_different_ciphertexts() {
        let c = AeadCipher::new(&key());
        let a = c.seal(b"x", b"same").unwrap();
        let b = c.seal(b"x", b"same").unwrap();
        assert_ne!(a, b, "a random nonce must be used per seal");
    }

    #[test]
    fn open_rejects_a_different_aad() {
        // This is what stops an attacker swapping entry ciphertexts around.
        let c = AeadCipher::new(&key());
        let sealed = c.seal(b"entry:1", b"secret").unwrap();
        assert!(matches!(c.open(b"entry:2", &sealed), Err(Error::Decrypt)));
    }

    #[test]
    fn open_rejects_tampering() {
        let c = AeadCipher::new(&key());
        let mut sealed = c.seal(b"aad", b"secret").unwrap();
        let last = sealed.len() - 1;
        sealed[last] ^= 0x01;
        assert!(matches!(c.open(b"aad", &sealed), Err(Error::Decrypt)));
    }

    #[test]
    fn open_rejects_a_different_key() {
        let sealed = AeadCipher::new(&key()).seal(b"aad", b"secret").unwrap();
        let other = AeadCipher::new(&SecretKey::from_bytes([9u8; KEY_LEN]));
        assert!(matches!(other.open(b"aad", &sealed), Err(Error::Decrypt)));
    }

    #[test]
    fn open_rejects_truncated_input() {
        let c = AeadCipher::new(&key());
        assert!(matches!(c.open(b"aad", &[0u8; 4]), Err(Error::Decrypt)));
        assert!(matches!(c.open(b"aad", &[]), Err(Error::Decrypt)));
    }

    #[test]
    fn null_cipher_is_transparent_and_advertises_itself() {
        let c = NullCipher;
        assert!(!c.is_encrypting());
        assert_eq!(c.seal(b"a", b"plain").unwrap(), b"plain");
        assert_eq!(c.open(b"a", b"plain").unwrap(), b"plain");
    }

    /// Pins the dedupe-key construction: it is written to vaults' clear
    /// columns, so the same key and identity must always give these strings.
    #[test]
    fn keyed_id_is_the_first_32_hex_characters_of_the_keyed_hash() {
        let key = SecretKey::from_bytes([7; KEY_LEN]);
        assert_eq!(key.keyed_id("identity"), "f3c6bf504b0c4385695cb11bb93c2232");
        let key = SecretKey::from_bytes([1; KEY_LEN]);
        assert_eq!(key.keyed_id("source|m|1|taken"), "f2bbb81c05889d15e4891a6949981dc8");
    }

    #[test]
    fn derive_key_is_deterministic_and_salt_sensitive() {
        let p = KdfParams::insecure_fast();
        let salt = [1u8; SALT_LEN];
        let a = derive_key("hunter2", &salt, p).unwrap();
        let b = derive_key("hunter2", &salt, p).unwrap();
        let c = derive_key("hunter2", &[2u8; SALT_LEN], p).unwrap();
        assert_eq!(a.expose(), b.expose());
        assert_ne!(a.expose(), c.expose());
    }

    #[test]
    fn a_header_cannot_ask_for_a_key_derivation_that_exhausts_the_machine() {
        let salt = [1u8; SALT_LEN];
        let refused = |p: KdfParams| matches!(derive_key("pw", &salt, p), Err(Error::Invalid(_)));
        let fast = KdfParams::insecure_fast();
        // Checked before Argon2 runs, so none of these allocates anything.
        assert!(refused(KdfParams { memory_kib: MAX_KDF_MEMORY_KIB + 1, ..fast }));
        assert!(refused(KdfParams { memory_kib: u32::MAX, ..fast }));
        assert!(refused(KdfParams { iterations: MAX_KDF_ITERATIONS + 1, ..fast }));
        assert!(refused(KdfParams { iterations: u32::MAX, ..fast }));
        assert!(refused(KdfParams { lanes: MAX_KDF_LANES + 1, ..fast }));
        assert!(refused(KdfParams { memory_kib: 0, ..fast }));
        assert!(refused(KdfParams { iterations: 0, ..fast }));
        assert!(refused(KdfParams { lanes: 0, ..fast }));
    }

    #[test]
    fn what_this_program_writes_is_well_inside_the_limits() {
        KdfParams::default().validate().unwrap();
        KdfParams::insecure_fast().validate().unwrap();
        let most = KdfParams {
            memory_kib: MAX_KDF_MEMORY_KIB,
            iterations: MAX_KDF_ITERATIONS,
            lanes: MAX_KDF_LANES,
        };
        most.validate().unwrap();
        assert!(KdfParams::default().memory_kib * 8 < MAX_KDF_MEMORY_KIB);
    }

    #[test]
    fn wrap_unwrap_round_trips_and_rejects_the_wrong_password() {
        let p = KdfParams::insecure_fast();
        let salt = random_salt();
        let kek = derive_key("correct horse", &salt, p).unwrap();
        let dek = SecretKey::random();

        let wrapped = wrap_key(&kek, &dek).unwrap();
        assert_eq!(unwrap_key(&kek, &wrapped).unwrap().expose(), dek.expose());

        let wrong = derive_key("battery staple", &salt, p).unwrap();
        assert!(matches!(unwrap_key(&wrong, &wrapped), Err(Error::BadPassword)));
    }

    #[test]
    fn subkeys_are_stable_per_label_and_distinct_across_labels_and_parents() {
        let a = AeadCipher::new(&key());
        let b = AeadCipher::new(&SecretKey::from_bytes([9u8; KEY_LEN]));

        let packs_1 = a.derive_subkey("jatayu.mail.packstore.v1");
        let packs_2 = a.derive_subkey("jatayu.mail.packstore.v1");
        assert_eq!(packs_1.expose(), packs_2.expose(), "deriving twice must agree");

        let index = a.derive_subkey("jatayu.mail.searchindex.v1");
        assert_ne!(packs_1.expose(), index.expose(), "labels must not collide");
        assert_ne!(
            packs_1.expose(),
            key().expose(),
            "a subkey must not equal the key it was derived from"
        );

        let other_packs = b.derive_subkey("jatayu.mail.packstore.v1");
        assert_ne!(
            packs_1.expose(),
            other_packs.expose(),
            "two vaults must not share a subkey even under the same label"
        );
    }

    #[test]
    fn a_null_ciphers_subkeys_are_still_distinct_per_label() {
        let n = NullCipher;
        let a = n.derive_subkey("a");
        let b = n.derive_subkey("b");
        assert_ne!(a.expose(), b.expose());
    }

    #[test]
    fn secret_key_debug_does_not_leak_material() {
        let s = format!("{:?}", SecretKey::from_bytes([0xAB; KEY_LEN]));
        assert_eq!(s, "SecretKey(<redacted>)");
        assert!(!s.contains("ab"));
    }
}
