//! Backups, as the vault sees them: the settings and the last run's outcome,
//! the keys a copy is sealed under, and the files a copy is made of.
//!
//! Making the copy is `jatayu_service::backup`'s. What only the vault can
//! answer is here: it holds the key, it knows its own layout, and it owns the
//! store that knows how to copy a database that is being written to.

use super::Vault;
use crate::backup::{
    BACKUP_SECRET_OWNER_ID, BACKUP_SECRET_OWNER_KIND, BackupKeys, BackupSettings, BackupStatus,
    S3Keys, StagedFile, list_files,
};
use crate::error::{Error, Result};
use crate::store::BackendRegistry;
use std::path::Path;

/// The folder under the vault directory a backup's database copies are made
/// in: on the same disk as the database, so the copy is a fast local write,
/// and somewhere a backup itself never reads from. Emptied before and after
/// every run.
pub const BACKUP_STAGING_DIRNAME: &str = ".backup-staging";

/// The folder beside the store that holds recordings not yet written up. See
/// `jatayu_service::meeting::spool`.
const SPOOL_DIRNAME: &str = "spool";

/// What staging a vault directory that is not open gives back: the files a
/// copy is made of, and the header to keep beside it.
#[derive(Debug)]
pub struct AtRestStaged {
    pub files: Vec<StagedFile>,
    /// The vault's header exactly as it is on disk, byte for byte, so that
    /// fields this build does not know survive a restore.
    pub header: Vec<u8>,
    /// The vault's display name.
    pub name: String,
    /// The storage backend's id.
    pub backend: String,
    /// The vault's identity, when a build that mints them has opened it
    /// writable -- see [`Vault::vault_id`].
    pub vault_id: Option<uuid::Uuid>,
    /// When the header was made: what [`crate::backup::vault_identity`]
    /// names a vault by.
    pub created_at: jiff::Timestamp,
}

impl Vault {
    /// Where backups go and how often. The defaults -- off, nowhere chosen,
    /// daily, seven copies -- until somebody saves something.
    pub fn backup_settings(&self) -> Result<BackupSettings> {
        self.read(|u| Ok(u.store.backup_settings()?.unwrap_or_default()))
    }

    /// Save Settings → Backup, tidied (see
    /// [`crate::backup::Destination::normalized`]) and checked. Answers with
    /// what was stored.
    pub fn save_backup_settings(&self, settings: &BackupSettings) -> Result<BackupSettings> {
        self.writable()?;
        let mut settings = settings.clone();
        settings.destination = settings.destination.map(|d| d.normalized());
        settings.validate()?;
        self.read(|u| u.store.put_backup_settings(&settings))?;
        Ok(settings)
    }

    /// What became of the last backup.
    pub fn backup_status(&self) -> Result<BackupStatus> {
        self.read(|u| Ok(u.store.backup_status()?.unwrap_or_default()))
    }

    /// Record what became of a backup. Only a run calls this.
    pub fn save_backup_status(&self, status: &BackupStatus) -> Result<()> {
        self.writable()?;
        self.read(|u| u.store.put_backup_status(status))
    }

    /// Store, or with `None` forget, the access key an S3 destination signs
    /// its requests with when it was pasted in rather than read from this
    /// computer. Sealed apart from the settings, as every credential in the
    /// vault is, so it is never handed back out with them.
    pub fn set_backup_s3_keys(&self, keys: Option<&S3Keys>) -> Result<()> {
        self.writable()?;
        match keys {
            Some(keys) => {
                if keys.access_key_id.trim().is_empty() || keys.secret_access_key.trim().is_empty()
                {
                    return Err(Error::Invalid(
                        "both the access key id and the secret are needed".into(),
                    ));
                }
                let trimmed = S3Keys {
                    access_key_id: keys.access_key_id.trim().to_string(),
                    secret_access_key: keys.secret_access_key.trim().to_string(),
                };
                let bytes = serde_json::to_vec(&trimmed)?;
                self.with_secrets(|s| {
                    s.put_secret(BACKUP_SECRET_OWNER_KIND, BACKUP_SECRET_OWNER_ID, &bytes)
                })
            }
            None => self.with_secrets(|s| {
                s.delete_secret(BACKUP_SECRET_OWNER_KIND, BACKUP_SECRET_OWNER_ID)
            }),
        }
    }

    /// The pasted S3 access key, if there is one. For the one layer that
    /// signs a request; never sent to the interface.
    pub fn backup_s3_keys(&self) -> Result<Option<S3Keys>> {
        let bytes =
            self.with_secrets(|s| s.get_secret(BACKUP_SECRET_OWNER_KIND, BACKUP_SECRET_OWNER_ID))?;
        bytes.map(|b| serde_json::from_slice(&b).map_err(Error::from)).transpose()
    }

    pub fn has_backup_s3_keys(&self) -> Result<bool> {
        Ok(self.backup_s3_keys()?.is_some())
    }

    /// The keys this vault's backups are sealed and named under. Needs the
    /// vault unlocked.
    pub fn backup_keys(&self) -> Result<BackupKeys> {
        let identity = crate::backup::vault_identity(&self.header_read());
        self.read(|u| Ok(BackupKeys::from_cipher(u.cipher.as_ref(), &identity)))
    }

    /// The vault's header as it stands, to be kept beside a backup: what
    /// turns the password into the key that opens it. Holds nothing that
    /// opens without the password -- see [`crate::backup`].
    pub fn backup_header(&self) -> Result<Vec<u8>> {
        Ok(serde_json::to_vec_pretty(&*self.header_read())?)
    }

    /// Whether this vault's storage can be backed up from here: true for a
    /// vault whose database is on this machine, false for one on a server,
    /// which whoever runs the server backs up. Needs the vault unlocked to
    /// say.
    pub fn supports_backup(&self) -> bool {
        self.read(|u| Ok(u.store.backup_job().is_ok())).unwrap_or(false)
    }

    /// Everything a backup of this vault copies, with each database first
    /// copied consistently into `staging` -- an empty directory, which the
    /// caller makes and removes; see [`BACKUP_STAGING_DIRNAME`].
    ///
    /// The store's files, then the meeting spool beside it. The header is
    /// not among them: a backup keeps the latest one apart (see
    /// [`Vault::backup_header`]), and a restore writes it last, so a
    /// restore interrupted halfway is not yet a vault.
    ///
    /// The vault's lock is held only long enough to ask the store for its
    /// job; the copying runs outside it, so saves carry on while a large
    /// database is copied.
    pub fn stage_for_backup(&self, staging: &Path) -> Result<Vec<StagedFile>> {
        let job = self.read(|u| u.store.backup_job())?;
        let mut files = job(staging)?;
        let spool = self.root.join(SPOOL_DIRNAME);
        if spool.is_dir() {
            files.extend(list_files(&spool, SPOOL_DIRNAME, &|_| false)?);
        }
        Ok(files)
    }

    /// Stage a vault directory that is not open: needs no key and no
    /// [`Vault`], which is what lets a server back up somebody who is locked.
    ///
    /// Everything in the directory is already sealed on disk, and a backup
    /// copies those bytes -- see [`Vault::stage_for_backup`], whose job holds
    /// no key either. The header is read as the raw bytes of `vault.json`,
    /// or of the spare `vault.json.bak` when that one does not parse, and
    /// is only looked into for what the caller needs to say whose it is.
    /// Nothing is written to the vault directory except under `staging`.
    ///
    /// A backend whose data is not in the directory has no such job, and is
    /// refused as [`Vault::stage_for_backup`] refuses it.
    ///
    /// A person who unlocks while this runs is safe for the reasons a backup
    /// of an open vault is: the database is copied in one read transaction,
    /// files are read only up to the size listed, and one that goes away is
    /// skipped and said.
    pub fn stage_at_rest(
        registry: &BackendRegistry,
        vault_dir: &Path,
        staging: &Path,
    ) -> Result<AtRestStaged> {
        let (header_bytes, header) = read_raw_header(vault_dir)?;
        let factory = registry
            .factory(&header.backend)
            .ok_or_else(|| Error::UnknownBackend(header.backend.clone()))?;
        let job = factory
            .at_rest_backup_job(&vault_dir.join(super::STORE_DIRNAME))?
            .ok_or(Error::Unsupported("backing up this storage backend"))?;
        let mut files = job(staging)?;
        let spool = vault_dir.join(SPOOL_DIRNAME);
        if spool.is_dir() {
            files.extend(list_files(&spool, SPOOL_DIRNAME, &|_| false)?);
        }
        Ok(AtRestStaged {
            files,
            header: header_bytes,
            name: header.name,
            backend: header.backend,
            vault_id: header.vault_id,
            created_at: header.created_at,
        })
    }
}

/// The header's raw bytes and what they parse to: the live file, or the
/// spare when the live one is missing or damaged. Read-only, unlike
/// opening the vault, which would put a recovered header back.
fn read_raw_header(dir: &Path) -> Result<(Vec<u8>, super::VaultHeader)> {
    let mut first_error = None;
    for name in [super::HEADER_FILENAME, super::HEADER_BACKUP_FILENAME] {
        let path = dir.join(name);
        match std::fs::read(&path) {
            Ok(bytes) => match serde_json::from_slice::<super::VaultHeader>(&bytes) {
                Ok(header) => return Ok((bytes, header)),
                Err(e) => {
                    first_error.get_or_insert(Error::Serde(e));
                }
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => {
                first_error.get_or_insert(Error::io(&path, e));
            }
        }
    }
    Err(first_error.unwrap_or_else(|| Error::NoVault(dir.to_path_buf())))
}
