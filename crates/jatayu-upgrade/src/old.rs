//! Every label and constant format 1 used outside the per-table AADs
//! (those are in `tables`). Spelled exactly as the shipped code spelled them
//! before 1.0; never change one.

/// The wrapped data key's AAD in `vault.json` (`jatayu_core::crypto::WRAP_AAD`).
pub const WRAP_AAD: &[u8] = b"everyday.vault.dek.v1";
/// The key check's plaintext and AAD (`vault/header.rs`).
pub const KEY_CHECK_PLAINTEXT: &[u8] = b"everyday.key-check.v1";
pub const KEY_CHECK_AAD: &[u8] = b"everyday.key-check.v1";
/// The sealed backend settings in `vault.json` (`vault/header.rs`).
pub const BACKEND_SETTINGS_AAD: &[u8] = b"everyday.backend-settings.v1";

// ---- File stores (owned by the files agent) -------------------------------

/// The blob container's magic (`jatayu_core::blobstore`, 24-byte header:
/// magic | version u8 = 1 | reserved u8 | chunk u32 LE | overhead u32 LE |
/// plaintext length u64 LE | 2 pad bytes). 1.0 writes `JTYB`.
pub const BLOB_MAGIC: &[u8; 4] = b"EVDB";
/// The container version byte format 1 wrote and accepted.
pub const BLOB_VERSION: u8 = 1;
/// Bytes in the container header.
pub const BLOB_HEADER_LEN: usize = 24;
/// A chunk's AAD is `{BLOB_CHUNK_AAD_PREFIX}{blob id hex}:{index}/{count}`.
pub const BLOB_CHUNK_AAD_PREFIX: &str = "everyday.blob.v1:";

/// The mail pack store's key: `derive_subkey(PACK_KEY_LABEL)` (sealed with
/// `AeadCipher` even in an unencrypted vault, whose subkey derives from zeros).
pub const PACK_KEY_LABEL: &str = "everyday.mail.packstore.v1";
/// A pack frame's AAD is `{PACK_FRAME_AAD_PREFIX}{pack id}:{offset}`, where
/// `offset` is the position of the sealed bytes, just past the frame's
/// 4-byte little-endian length prefix.
pub const PACK_FRAME_AAD_PREFIX: &str = "everyday.mailpack.v1:";

/// The kept-extracts store's key (already spelled the 1.0 way in format 1).
pub const EXTRACTS_KEY_LABEL: &str = "jatayu.extract.kept.v1";
/// An extracts entry's AAD is `{EXTRACTS_AAD_PREFIX}{entry file name}`.
pub const EXTRACTS_AAD_PREFIX: &str = "karmayoga.documents.text.v1:";

/// How Gmail's `X-GM-THRID` becomes a thread id: the first 16 bytes of
/// `blake3::hash("<prefix>:{account}:{thrid}")`.
pub const GMAIL_THREAD_PREFIX: &str = "everyday.mail.gmailthread.v1";

/// Every label format 1 passed to `derive_subkey`, and the name 1.0 gives it
/// (the leading `everyday`/`karmayoga` word replaced by `jatayu`). A vault
/// upgraded from format 1 pins the subkey bytes of the OLD label under the
/// NEW one, so clear columns derived from them stay bit-identical.
///
/// Not here, on purpose: `chat-store:{link}` (never renamed), and the labels
/// that were `jatayu.*` already and are not derived from the data key
/// (`jatayu.recovery.v1`, `jatayu.device-unlock.v1`, `jatayu.server-backup.*`).
/// `karmayoga.backup.repository` is a keyed-hash context, not a subkey label.
pub const KDF_LABELS: &[(&str, &str)] = &[
    ("everyday 2026-10 blob address v1", "jatayu 2026-10 blob address v1"),
    ("everyday.mail.packstore.v1", "jatayu.mail.packstore.v1"),
    ("everyday.mail.searchindex.v1", "jatayu.mail.searchindex.v1"),
    ("everyday.mail.message-id.v1", "jatayu.mail.message-id.v1"),
    ("everyday.news.key.v1", "jatayu.news.key.v1"),
    ("everyday.money.key.v1", "jatayu.money.key.v1"),
    ("everyday.screentime.stream.v1", "jatayu.screentime.stream.v1"),
    ("karmayoga.health.key.v1", "jatayu.health.key.v1"),
    ("karmayoga.files.token.v1", "jatayu.files.token.v1"),
    ("karmayoga.documents.cache.v1", "jatayu.documents.cache.v1"),
    ("karmayoga.documents.cache.names.v1", "jatayu.documents.cache.names.v1"),
    ("karmayoga.documents.cache.index.v1", "jatayu.documents.cache.index.v1"),
    ("karmayoga.backup.seal.v1", "jatayu.backup.seal.v1"),
    ("karmayoga.backup.name.v1", "jatayu.backup.name.v1"),
    // Already the 1.0 spelling in format 1.
    ("jatayu.extract.kept.v1", "jatayu.extract.kept.v1"),
];
