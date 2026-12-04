//! Vault lifecycle: creation, locking, unlocking and password changes.
//!
//! A *vault* is a directory holding one person's journals. It contains a
//! plaintext header (`vault.json`) and whatever layout the chosen storage
//! backend wants underneath.
//!
//! ```text
//!   ~/Documents/Jatayu/
//!     vault.json          <- header: backend, cipher suite, KDF params,
//!                            random salt, and the wrapped data key
//!     store/              <- owned by the backend
//! ```
//!
//! The header is deliberately *not* encrypted: something has to be readable
//! before the password is known in order to know how to ask for it. It
//! contains no journal content — only the parameters needed to derive a key,
//! the data key sealed under that key, and the backend's own settings sealed
//! under the same one. That last field is why the header is a *mixture*
//! rather than plaintext throughout: a Postgres URL carries a password, and
//! a vault that wrote its database credential in the clear next to the salt
//! would be handing away everything it had just encrypted.
//!
//! # Locking
//!
//! [`Vault::lock`] drops the storage backend, drops the search index and
//! zeroizes the data key. After it returns there is no plaintext journal
//! content in the process, which is what makes the app-level lock screen
//! meaningful rather than cosmetic.

mod accounts;
mod agent;
mod backup;
mod calendars;
mod chat;
mod connections;
mod device_key;
mod files;
mod growth;
mod header;
mod health;
mod index;
mod jobs;
mod journal;
mod karma;
mod keepintouch;
mod keys;
mod library;
mod lifecycle;
mod listening;
mod llm;
mod mail;
mod maintenance;
mod meetings;
mod money;
mod multiuser;
mod news;
mod notes;
mod notices;
mod proactive;
mod profile;
mod proposals;
mod purpose;
mod recovery;
mod routines;
mod screentime;
mod server_backup;
mod session;
mod setup;
mod tasks;
mod templates;
#[cfg(test)]
mod tests;
pub mod touched;
mod trackers;
mod trash;
pub mod upnext_entry;
mod writing;

pub use backup::{AtRestStaged, BACKUP_STAGING_DIRNAME};
pub use device_key::{DEVICE_UNLOCK_LABEL, DeviceWrap, device_unlock_aad};
pub use files::UploadState;
pub use header::{KeySlot, SLOT_RECOVERY, VaultHeader};
pub use listening::{MAX_AUTOFILL, MAX_CRITERIA, MAX_CRITERION_CHARS, QueuePlace};
pub(crate) use recovery::data_key_from_recovery;
pub use recovery::{RECOVERY_LABEL, RecoveryCode};

/// Refuse a vault that is not encrypted when this process is a server
/// holding several people's vaults.
///
/// On such a server nothing is left to a person's own care that the
/// administrator could end up reading: an unencrypted vault is sealed under a
/// key everybody knows, so it is no vault at all there. Making one, opening
/// one, and restoring one from a backup all come here. A personal
/// installation -- where an unencrypted vault is a legitimate choice -- is
/// never refused.
pub fn refuse_unencrypted_on_server(header: &VaultHeader) -> Result<()> {
    if crate::host::is_multi_user() && !header.is_encrypted() {
        return Err(Error::Invalid(
            "a server shared by several people holds only vaults with a password; this one has \
             none"
                .into(),
        ));
    }
    Ok(())
}

/// Unwrap `header`'s data key with `password`, without a vault: what
/// [`Vault::unlock`] does first, and all a restore from a backup has to go on
/// (see [`crate::backup::BackupKeys::from_header`]). `None` for an
/// unencrypted vault, which has no key.
pub(crate) fn data_key_from(
    header: &VaultHeader,
    password: Option<&str>,
) -> Result<Option<SecretKey>> {
    if !header.is_encrypted() {
        // "None" is one word in a file others may be able to write; see
        // `check_plain_is_plain` for what it takes to be believed.
        header.check_plain_is_plain()?;
        return Ok(None);
    }
    let password = password.ok_or(Error::BadPassword)?;
    let salt_hex = header
        .salt
        .as_deref()
        .ok_or_else(|| Error::Invalid("encrypted vault header is missing its salt".into()))?;
    let wrapped_hex = header.wrapped_key.as_deref().ok_or_else(|| {
        Error::Invalid("encrypted vault header is missing its wrapped key".into())
    })?;
    let kdf = header.kdf.ok_or_else(|| {
        Error::Invalid("encrypted vault header is missing its KDF parameters".into())
    })?;
    let kek = derive_key(password, &header::from_hex(salt_hex)?, kdf)?;
    Ok(Some(crypto::unwrap_key(&kek, &header::from_hex(wrapped_hex)?)?))
}

use crate::crypto::{
    self, KdfParams, SUITE_NONE, SUITE_XCHACHA20_POLY1305, SecretKey, derive_key, random_salt,
    wrap_key,
};
use crate::error::{Error, Result};
use crate::store::{BackendRegistry, BackendSettings, Capabilities, StoreStats};
use header::{
    cipher_for, read_header, remove_partial_vault, seal_key_check, seal_settings, write_header,
};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use session::Unlocked;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Instant;

/// Header format version. Bumped only for breaking changes; readers refuse
/// anything newer rather than guessing.
pub const FORMAT_VERSION: u32 = 1;

pub const HEADER_FILENAME: &str = "vault.json";

/// The spare copy of the header, kept one write behind the live one -- except
/// across a password change, which leaves it matching the live one so that
/// no copy of the old wrapped key survives it.
pub const HEADER_BACKUP_FILENAME: &str = "vault.json.bak";

const STORE_DIRNAME: &str = "store";

/// Options for [`Vault::create`].
#[derive(Clone)]
pub struct VaultConfig {
    pub name: String,
    pub backend: String,
    /// What the chosen backend needs to be told. Empty for the local ones.
    pub settings: BackendSettings,
    /// `None` creates an *unencrypted* vault. This is a deliberate choice
    /// the UI must surface, never a default.
    pub password: Option<String>,
    pub kdf: KdfParams,
    pub auto_lock_seconds: u64,
    #[allow(clippy::doc_markdown)]
    /// See [`VaultHeader::forget_key_seconds`]. 0, meaning never, is right
    /// for a vault that is going to be served.
    pub forget_key_seconds: u64,
}

/// Without the password, and without the backend's settings' values -- see
/// [`BackendSettings`]'s own `Debug`: this holds both while a vault is made.
impl std::fmt::Debug for VaultConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VaultConfig")
            .field("name", &self.name)
            .field("backend", &self.backend)
            .field("settings", &self.settings)
            .field("password", &self.password.as_ref().map(|_| "<redacted>"))
            .field("kdf", &self.kdf)
            .field("auto_lock_seconds", &self.auto_lock_seconds)
            .field("forget_key_seconds", &self.forget_key_seconds)
            .finish()
    }
}

impl Default for VaultConfig {
    fn default() -> Self {
        Self {
            name: "My Journal".into(),
            backend: "sqlite".into(),
            settings: BackendSettings::default(),
            password: None,
            kdf: KdfParams::default(),
            auto_lock_seconds: 15 * 60,
            forget_key_seconds: 0,
        }
    }
}

/// What the UI needs to decide which screen to show.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VaultStatus {
    pub name: String,
    pub backend: String,
    pub unlocked: bool,
    pub encrypted: bool,
    pub auto_lock_seconds: u64,
    #[serde(default)]
    pub forget_key_seconds: u64,
    /// Whether a recovery code is set. Left out of the answer when it is not,
    /// so a personal installation's answer reads as it always did.
    #[serde(default, skip_serializing_if = "is_false")]
    pub recovery_set: bool,
    pub path: PathBuf,
    /// False when another process holds the vault's write lock, so this copy
    /// reads but cannot save. The interface uses it to say so plainly rather
    /// than letting every write fail one at a time.
    #[serde(default = "default_true")]
    pub writable: bool,
    /// `None` while locked — reading it would require decrypting.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stats: Option<StoreStats>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub capabilities: Option<Capabilities>,
}

fn default_true() -> bool {
    true
}

fn is_false(b: &bool) -> bool {
    !*b
}

/// A journal vault. Cheap to share: every method takes `&self`.
pub struct Vault {
    root: PathBuf,
    header: RwLock<VaultHeader>,
    state: RwLock<Option<Unlocked>>,
    registry: Arc<BackendRegistry>,
    /// Milliseconds since `epoch` at the last user-initiated operation.
    last_activity_ms: AtomicU64,
    epoch: Instant,
    /// Cached answer to "is this vault's key being kept in this computer's
    /// keychain right now". `false` until something that already knows the
    /// answer says otherwise -- the auto-unlock this vault was opened with,
    /// an explicit unlock while the switch was already on, or the switch
    /// itself -- never computed in here, because asking the keychain is a
    /// blocking call this struct has no business making and the idle timer
    /// below polls every few seconds. See [`Vault::set_key_in_keychain`] and
    /// `jatayu_vault::autounlock`'s module doc for who sets it and why.
    key_in_keychain: AtomicBool,
    /// Whether a chat link is switched on, and so whether the key has to
    /// outlast the idle timeout for the bot to keep answering. `false` until
    /// the service says otherwise after it unlocks the vault and reads the
    /// links; the same kind of cached bit as `key_in_keychain`, for the same
    /// reason -- the idle timer polls every few seconds and must not read a
    /// settings record to decide. See [`Vault::set_kept_for_chat`].
    kept_for_chat: AtomicBool,
    /// The exclusive write claim on this directory, or `None` if another
    /// process holds it and this vault is therefore read-only. Dropped with
    /// the vault, which is what releases it. See [`crate::lockfile`].
    write_lock: Option<crate::lockfile::VaultLock>,
    /// The store's integrity check, from the first unlock on; `None` until
    /// then. See [`Vault::start_integrity_check`].
    integrity_check: Mutex<Option<maintenance::IntegrityCheck>>,
    /// The per-domain write gates -- see [`Vault::write_in`].
    gates: session::Gates,
    /// The person's time zone, read once from their assistant settings and
    /// kept until those change or the vault locks. `None` until first read.
    /// Only consulted on a server holding several people's vaults -- see
    /// [`Vault::zone`].
    person_zone: RwLock<Option<jiff::tz::TimeZone>>,
    /// Uploads begun here and neither finished nor cancelled, by ticket. A
    /// ticket belongs to the vault that issued it: another person's vault in
    /// the same process neither sees it nor counts against its table.
    uploads: files::UploadTable,
    /// When the screen-time retention sweep last ran from this vault, in
    /// seconds since the epoch -- see `Vault::record_heartbeats`.
    last_prune: AtomicI64,
    /// The locks that make a read-change-write of one record whole.
    edit_locks: EditLocks,
    /// Where this person's files live on a server holding several people's
    /// vaults; `None` on a personal installation. See [`Vault::set_layout`].
    layout: RwLock<Option<crate::host::UserLayout>>,
    /// The server's models, for the slots this person left to the server;
    /// `None` on a personal installation. See [`Vault::set_shared_models`].
    shared_models: RwLock<Option<Arc<dyn crate::llm::SharedModels>>>,
}

/// One lock for each record this vault changes by reading it whole, changing
/// it and writing it back, held across those three steps so two changes at
/// once cannot each write over what the other added. Per vault, because the
/// records are: a process may hold several people's vaults open, and one
/// person's save must not wait for another's.
#[derive(Default)]
struct EditLocks {
    /// A brief's routine found or made -- see `Vault::set_brief`.
    set_brief: Mutex<()>,
    /// The keep-in-touch record -- see `Vault::update_keep_in_touch`.
    keep_in_touch: Mutex<()>,
    /// The connections row -- see the connections module.
    connections: Mutex<()>,
    /// The assistant's settings -- see `Vault::update_agent_settings`.
    agent_settings: Mutex<()>,
    /// The assistant's book -- see `Vault::update_assistant_book`.
    assistant_book: Mutex<()>,
    /// The person's half of the notices row -- see `Vault::update_notice_settings`.
    notice_settings: Mutex<()>,
}

impl Vault {
    // ---- construction ---------------------------------------------------

    /// Is there a vault here?
    ///
    /// The backup header counts. It is what [`Vault::create`] consults before
    /// refusing to overwrite, and a vault whose live header was lost to a bad
    /// shutdown is still a vault -- answering "no" would invite creating a
    /// fresh one on top of it, which is the one mistake this code must never
    /// make.
    pub fn exists(root: &Path) -> bool {
        root.join(HEADER_FILENAME).is_file() || root.join(HEADER_BACKUP_FILENAME).is_file()
    }

    /// Create a new vault at `root` and leave it unlocked.
    pub fn create(root: &Path, cfg: VaultConfig, registry: Arc<BackendRegistry>) -> Result<Self> {
        if Self::exists(root) {
            return Err(Error::AlreadyInitialised(root.to_path_buf()));
        }
        if !registry.ids().contains(&cfg.backend.as_str()) {
            return Err(Error::UnknownBackend(cfg.backend.clone()));
        }
        // Before anything is made: a server shared by several people holds
        // only vaults with a password, and none that asks for more of the
        // machine than it allows to unlock.
        if crate::host::is_multi_user() {
            if cfg.password.is_none() {
                return Err(Error::Invalid(
                    "a server shared by several people holds only vaults with a password".into(),
                ));
            }
            cfg.kdf.validate()?;
        }
        // Owner-only when this is what makes it: the header in it is an
        // offline guessing target for the password, and on an unencrypted
        // vault everything in it is plain. A folder somebody picked that
        // already exists keeps the mode they gave it.
        crate::fsutil::create_private_dir(root)?;

        let (mut header, dek) = match cfg.password.as_deref() {
            Some(password) => {
                if password.is_empty() {
                    return Err(Error::Invalid("password must not be empty".into()));
                }
                let salt = random_salt();
                let kek = derive_key(password, &salt, cfg.kdf)?;
                let dek = SecretKey::random();
                let wrapped = wrap_key(&kek, &dek)?;
                (
                    VaultHeader {
                        format: FORMAT_VERSION,
                        name: cfg.name.clone(),
                        backend: cfg.backend.clone(),
                        cipher: SUITE_XCHACHA20_POLY1305.into(),
                        kdf: Some(cfg.kdf),
                        salt: Some(crate::hex::encode(&salt)),
                        wrapped_key: Some(crate::hex::encode(&wrapped)),
                        backend_settings: None,
                        // Made by a build that has both timers, so there is
                        // nothing to carry across.
                        migrated_lock: Some(true),
                        key_check: Some(seal_key_check(&dek)?),
                        created_at: Timestamp::now(),
                        auto_lock_seconds: cfg.auto_lock_seconds,
                        forget_key_seconds: cfg.forget_key_seconds,
                        vault_id: Some(uuid::Uuid::new_v4()),
                        slots: Vec::new(),
                        extra: Default::default(),
                    },
                    Some(dek),
                )
            }
            None => (
                VaultHeader {
                    format: FORMAT_VERSION,
                    name: cfg.name.clone(),
                    backend: cfg.backend.clone(),
                    cipher: SUITE_NONE.into(),
                    kdf: None,
                    salt: None,
                    wrapped_key: None,
                    backend_settings: None,
                    migrated_lock: Some(true),
                    // Nothing to check: an unencrypted vault has no key.
                    key_check: None,
                    created_at: Timestamp::now(),
                    auto_lock_seconds: cfg.auto_lock_seconds,
                    forget_key_seconds: cfg.forget_key_seconds,
                    vault_id: Some(uuid::Uuid::new_v4()),
                    slots: Vec::new(),
                    extra: Default::default(),
                },
                None,
            ),
        };

        // Sealed with the key that was just made, before it is handed to the
        // cipher that `activate` builds. Nothing else can read it afterwards
        // without the password, which is the point.
        header.backend_settings = seal_settings(&cipher_for(dek.as_ref()), &cfg.settings)?;

        write_header(root, &header)?;

        let vault = Self {
            root: root.to_path_buf(),
            header: RwLock::new(header),
            state: RwLock::new(None),
            registry,
            last_activity_ms: AtomicU64::new(0),
            epoch: Instant::now(),
            key_in_keychain: AtomicBool::new(false),
            kept_for_chat: AtomicBool::new(false),
            // A vault nobody could write to is not worth creating, so unlike
            // `open` this does not fall back to read-only. In practice it is
            // always ours: `create` refused an existing vault above, and the
            // only way to lose the race is two processes creating the same
            // new vault at the same instant.
            write_lock: crate::lockfile::acquire(root)?,
            integrity_check: Mutex::new(None),
            gates: session::Gates::default(),
            person_zone: RwLock::new(None),
            uploads: files::UploadTable::default(),
            last_prune: AtomicI64::new(0),
            edit_locks: EditLocks::default(),
            layout: RwLock::new(None),
            shared_models: RwLock::new(None),
        };

        // A backend that cannot be opened must not leave a vault behind.
        //
        // Until there was a backend on the far side of a network, nothing
        // here could realistically fail: opening a file inside a directory
        // this function had just made is about as certain as anything gets.
        // A *connection* is not -- a typo in the URL, a password that has
        // changed, a server that is down -- and by the time that is known the
        // header is already on disk. `Vault::exists` would then be true, so
        // the corrected retry is refused with `AlreadyInitialised` and the
        // only way forward is deleting a directory by hand. That is a poor
        // thing to ask of someone whose first attempt at making a journal has
        // just failed, and impossible to ask through a window that offers no
        // way to do it.
        let held_the_lock = vault.write_lock.is_some();
        if let Err(e) = vault.activate(dek) {
            // The lock is released by dropping the vault, which has to happen
            // before its file is removed.
            drop(vault);
            remove_partial_vault(root, held_the_lock);
            return Err(e);
        }
        Ok(vault)
    }

    /// Open an existing vault. The returned vault is **locked** if it is
    /// encrypted, and already unlocked if it is not.
    pub fn open(root: &Path, registry: Arc<BackendRegistry>) -> Result<Self> {
        Self::open_inner(root, registry, true)
    }

    /// Open a vault's *header* without opening its storage backend.
    ///
    /// The repair path, and the only one there can be. Everything else here
    /// reaches the backend: `open` activates an unencrypted vault
    /// immediately, and `unlock` activates an encrypted one -- so a vault
    /// whose database has moved, or whose database password has been rotated,
    /// cannot be opened at all in the ordinary way. That would be fine if the
    /// thing needing to change lived somewhere else, but it does not: the
    /// connection URL is sealed in this vault's own header, and reading it
    /// needs the vault password and nothing else. See
    /// [`Vault::backend_settings`].
    ///
    /// The result is inert. It knows its name, its backend and its header,
    /// and every method that touches a record answers [`Error::Locked`].
    pub fn open_dormant(root: &Path, registry: Arc<BackendRegistry>) -> Result<Self> {
        Self::open_inner(root, registry, false)
    }

    fn open_inner(root: &Path, registry: Arc<BackendRegistry>, activate: bool) -> Result<Self> {
        let mut header = read_header(root)?;
        // Before the vault is claimed or anything is written, and before an
        // unencrypted-looking header activates the store with no key.
        header::refuse_downgrade(root, &header)?;
        // And before the vault is claimed: a server shared by several people
        // does not open one with no password on its say-so.
        refuse_unencrypted_on_server(&header)?;
        if header.format > FORMAT_VERSION {
            return Err(Error::UnsupportedVaultVersion {
                found: header.format,
                supported: FORMAT_VERSION,
            });
        }
        // Claim the vault for writing if nobody else has it. Failing to get
        // it is not an error: the vault opens read-only, so `jatayu list`
        // beside an open window still works and only the writes are refused.
        let write_lock = crate::lockfile::acquire(root)?;
        if write_lock.is_none() {
            tracing::info!(
                path = %root.display(),
                "vault is open for writing elsewhere; opening read-only"
            );
        }

        // A vault written before the lock was split into two.
        //
        // `auto_lock_seconds` used to drop the key; it now hides a screen, and
        // the timer that drops the key is `forget_key_seconds`. Somebody who
        // had set fifteen minutes had set fifteen minutes for *the key*, and
        // an upgrade that silently turned that into "never" would have made
        // their vault less careful than they left it. So the old value is
        // carried across, once, on the first open by a build that knows about
        // both. Zero is honoured as zero -- "never" was already sayable.
        //
        // *After* the write lock, and only while holding it. This ran before
        // it and wrote the header regardless, which made a read-only open a
        // writing one: `jatayu list` in a terminal would read the header,
        // and a moment later write its own stale copy back over whatever the
        // open window had done in between -- a `change_password` landing in
        // that window leaves the new salt and wrapped key overwritten by the
        // old pair, and the new password no longer opens the vault. Every
        // other header write in this file is gated on `writable()`; this is
        // the same gate, taken before there is a `self` to ask.
        if write_lock.is_some()
            && header.forget_key_seconds == 0
            && header.auto_lock_seconds > 0
            && header.migrated_lock.is_none()
        {
            header.forget_key_seconds = header.auto_lock_seconds;
            header.migrated_lock = Some(true);
            // Best effort: a failure here is retried on the next open, and
            // nothing below depends on it having landed.
            let _ = write_header(root, &header);
        }

        let encrypted = header.is_encrypted();
        let vault = Self {
            root: root.to_path_buf(),
            header: RwLock::new(header),
            state: RwLock::new(None),
            registry,
            last_activity_ms: AtomicU64::new(0),
            epoch: Instant::now(),
            key_in_keychain: AtomicBool::new(false),
            kept_for_chat: AtomicBool::new(false),
            write_lock,
            integrity_check: Mutex::new(None),
            gates: session::Gates::default(),
            person_zone: RwLock::new(None),
            uploads: files::UploadTable::default(),
            last_prune: AtomicI64::new(0),
            edit_locks: EditLocks::default(),
            layout: RwLock::new(None),
            shared_models: RwLock::new(None),
        };
        if activate && !encrypted {
            vault.activate(None)?;
        }
        Ok(vault)
    }

    // ---- status ---------------------------------------------------------

    pub fn path(&self) -> &Path {
        &self.root
    }

    /// The header, for tests that want to look at or rewrite it directly.
    ///
    /// Nothing outside this crate's own tests names `VaultHeader` today, so
    /// this stays narrower than `path`/`status` rather than growing a public
    /// accessor on the strength of that one caller.
    #[cfg(test)]
    pub(crate) fn header(&self) -> VaultHeader {
        self.header_read().clone()
    }

    /// What the interface needs to pick a screen, and the counts beside it.
    ///
    /// Cheap enough to ask on every settings change: the record counts and
    /// nothing that walks the media folder, so `stats.blobs` and
    /// `stats.blob_bytes` are always 0 here. [`Vault::stats`] has them, at
    /// the cost of a look at every attachment on disk.
    pub fn status(&self) -> VaultStatus {
        let header = self.header_read().clone();
        let guard = self.state_read();
        let recovery_set = header.slots.iter().any(|s| s.kind == header::SLOT_RECOVERY);
        VaultStatus {
            name: header.name,
            backend: header.backend,
            unlocked: guard.is_some(),
            encrypted: header.cipher != SUITE_NONE,
            auto_lock_seconds: header.auto_lock_seconds,
            forget_key_seconds: header.forget_key_seconds,
            recovery_set,
            path: self.root.clone(),
            writable: self.write_lock.is_some(),
            stats: guard.as_ref().and_then(|u| {
                let mut stats = u.store.counts().ok()?;
                stats.assistant_entries = assistant_entries(u.store.as_ref());
                Some(stats)
            }),
            capabilities: guard.as_ref().map(|u| u.store.capabilities()),
        }
    }

    /// The vault's name, from its header: for a caller that wants only that
    /// and not the rest of [`Vault::status`].
    pub fn name(&self) -> String {
        self.header_read().name.clone()
    }

    /// The storage backend's id (`"sqlite"`, `"postgres"`), from the header.
    pub fn backend(&self) -> String {
        self.header_read().backend.clone()
    }

    /// Whether the vault has a password, from the header -- what
    /// [`Vault::status`] reports as `encrypted`.
    pub fn is_encrypted(&self) -> bool {
        self.header_read().cipher != SUITE_NONE
    }
}

/// How many pages the assistant's own journal has -- see
/// [`StoreStats::assistant_entries`](crate::store::StoreStats::assistant_entries).
fn assistant_entries(store: &dyn crate::store::JournalStore) -> u64 {
    let Ok(journals) = store.list_journals() else { return 0 };
    let Some(journal) = journals.into_iter().filter(|j| j.assistant).min_by_key(|j| j.created_at)
    else {
        return 0;
    };
    store.count_entries_in(journal.id).unwrap_or(0)
}

impl Drop for Vault {
    /// Stop the integrity check, and wait for it, before anything it reads
    /// can go away.
    ///
    /// It holds a connection of its own to this vault's files, so leaving it
    /// running would leave them open behind a vault that has been closed --
    /// across a `remove_partial_vault` in [`Vault::create`], say, or a test
    /// deleting its temporary directory. It stops within a few pages of
    /// being told to.
    fn drop(&mut self) {
        self.stop_integrity_check();
    }
}

impl std::fmt::Debug for Vault {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Vault")
            .field("root", &self.root)
            .field("unlocked", &self.is_unlocked())
            .finish()
    }
}
