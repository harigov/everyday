//! Backing up a person whose vault nobody has open.
//!
//! A server holding several people cannot wait for each of them to unlock: a
//! backup that ran only while somebody was signed in would quietly skip the
//! person who is away for a week. But a person's data is sealed on disk
//! already -- the database's cells, the attachments, the mail packs, the
//! recordings not yet written up -- and a backup copies those bytes. Only
//! *getting the list of what to copy* ever needed the vault's key. So this
//! stages the vault directory as it lies on disk (a consistent copy of the
//! database, no key, no `Vault` value) and seals the pieces under the
//! person's key on the server, `K_u` -- see `jatayu_core::server_backup`.
//!
//! Everything after staging is the engine's, shared with a personal backup:
//! the destination's lock, the chunks already there, naming, dedup, the
//! manifest, keeping the last few copies. Dedup is within one person: a
//! chunk's name is a keyed hash under that person's key, so two people with
//! the same file share nothing -- which is what keeps one person's backups
//! from telling another's what they hold.
//!
//! What the copy holds is the same bytes root on the disk already sees, no
//! more: the administrator, who holds the server's key, can open the outer
//! layer and restore a person, but the person's own key is still around the
//! data inside it.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use jatayu_core::backup::{BackupKeys, BackupReport, Destination, S3Credentials};
use jatayu_core::server_backup::UserBackupKey;
use jatayu_core::vault::{HEADER_BACKUP_FILENAME, HEADER_FILENAME, VaultHeader};
use jatayu_core::{BackendRegistry, Vault};

use super::manifest::{Area, ServerInfo};
use super::run::{FilesFolder, SourceKind, Staged, run_source};
use super::{BackupError, Plan, Progress, repo};

/// What a person who is not backed up from their vault looks like to the
/// engine: who they are, and where their vault directory is.
#[derive(Debug, Clone)]
pub struct PersonInfo {
    /// The directory's id for them, as text.
    pub user_id: String,
    pub handle: String,
    pub display_name: String,
    pub is_admin: bool,
}

/// What [`run_at_rest`] needs to back one person up.
pub struct AtRestInput {
    /// `K_u`: what the copies are sealed under.
    pub key: Arc<UserBackupKey>,
    /// Which stores this build can read a directory of.
    pub registry: Arc<BackendRegistry>,
    /// The person's vault directory (`users/<id>/vault`).
    pub vault_dir: PathBuf,
    pub person: PersonInfo,
}

/// What is said, once, about a person whose database is not a file here.
pub const NO_AT_REST_COPY: &str =
    "this person's database is on a server, which is backed up by whoever runs it";

/// Make one backup of a person's vault directory as it lies on disk, as
/// `plan` says. `plan.config_dir` and `plan.files` are ignored: a person's
/// files folder on a server is sealed files the vault's own store holds, and
/// the server's settings are never in a person's copy.
///
/// The vault may be open meanwhile, or open at any point during the run: the
/// database is copied through SQLite's own backup, which takes one read
/// transaction, and a pack read only up to the size it was listed at.
pub async fn run_at_rest(
    plan: Plan,
    input: AtRestInput,
    progress: Arc<Progress>,
) -> Result<BackupReport, BackupError> {
    let AtRestInput { key, registry, vault_dir, person } = input;
    let keys = Arc::new(BackupKeys::from_server_key(&key));
    let stage = {
        let (keys, dir) = (keys.clone(), vault_dir.clone());
        Box::new(move |staging: &Path| -> Result<Staged, BackupError> {
            let staged = Vault::stage_at_rest(&registry, &dir, staging)?;
            let header: VaultHeader = serde_json::from_slice(&staged.header)
                .map_err(|e| BackupError::Refused(format!("the vault's header is damaged: {e}")))?;
            let sealed = keys.seal_header(&staged.header)?;
            Ok(Staged {
                files: staged.files.into_iter().map(|f| (Area::Vault, f)).collect(),
                files_folder: FilesFolder::Left,
                header: Some(sealed),
                vault_name: Some(staged.name),
                server: Some(ServerInfo {
                    user_id: person.user_id,
                    handle: person.handle,
                    display_name: person.display_name,
                    is_admin: person.is_admin,
                    vault_id: header.vault_id,
                    header_created_at: header.created_at,
                }),
            })
        })
    };
    let source = SourceKind {
        keys,
        header_object: repo::SERVER_HEADER,
        header: None,
        vault_name: String::new(),
        root: vault_dir,
        stage,
    };
    run_source(source, plan, progress).await
}

/// The vault header's raw bytes as they lie in `vault_dir`: `vault.json`, or
/// `vault.json.bak` when that is not there -- the same pair the vault itself
/// reads, in the same order. `None` when neither is: not a vault.
pub fn read_header_file(vault_dir: &Path) -> Option<Vec<u8>> {
    [HEADER_FILENAME, HEADER_BACKUP_FILENAME]
        .iter()
        .find_map(|name| std::fs::read(vault_dir.join(name)).ok().filter(|bytes| !bytes.is_empty()))
}

/// Whether `vault_dir` holds a vault -- a header on disk -- and so has
/// anything to back up. A person who was invited and never joined has none.
pub fn has_vault(vault_dir: &Path) -> bool {
    read_header_file(vault_dir).is_some()
}

/// Whether the store behind `vault_dir` can be copied without being opened:
/// `Ok(false)` for a database that lives on a server, which is backed up by
/// whoever runs that server and is not an error for anybody else.
pub fn supports_at_rest(registry: &BackendRegistry, vault_dir: &Path) -> Result<bool, BackupError> {
    let bytes = read_header_file(vault_dir)
        .ok_or_else(|| BackupError::Refused("there is no vault here to back up".into()))?;
    let header: VaultHeader = serde_json::from_slice(&bytes)
        .map_err(|e| BackupError::Refused(format!("the vault's header is damaged: {e}")))?;
    let factory = registry.factory(&header.backend).ok_or_else(|| {
        BackupError::Refused(format!("this server cannot read a {} store", header.backend))
    })?;
    // The job is a closure over paths: asking for it opens nothing.
    Ok(factory.at_rest_backup_job(&vault_dir.join("store"))?.is_some())
}

/// A person's folder inside the server's destination: `users/<id>`. The id,
/// never the handle -- a handle can change, and a bucket listing is not a
/// place to put names. The same folder a person's own pane shows, because
/// the host aims their `ServerBackup` at it.
pub fn person_prefix(user_id: &str) -> String {
    format!("users/{user_id}")
}

/// What the server's own settings and system vault are kept under, beside
/// `users/`: never a person's folder, since no id is spelled so.
pub const SERVER_PREFIX: &str = "_server";

/// Everything one person's backup needs besides their key.
pub struct PersonRun<'a> {
    /// The server's destination (not yet inside a person's folder).
    pub destination: &'a Destination,
    pub keep: u32,
    /// The backups here are expected to exist already: a scheduled run, to a
    /// place that has held this person's backups before.
    pub expect_existing: bool,
    pub registry: Arc<BackendRegistry>,
    pub vault_dir: PathBuf,
    pub cache_dir: PathBuf,
    pub person: PersonInfo,
}

/// Run the server's backup of one person: the destination inside their
/// folder, the plan, and [`run_at_rest`]. The one entry the coordinator and a
/// command line with the server stopped both use.
pub async fn run_for_person(
    key: Arc<UserBackupKey>,
    run: PersonRun<'_>,
    progress: Arc<Progress>,
) -> Result<BackupReport, BackupError> {
    if matches!(run.destination, Destination::S3 { credentials: S3Credentials::Stored, .. }) {
        return Err(BackupError::Refused(
            "the server's backup destination must use the server's own credentials, not a \
             stored access key"
                .into(),
        ));
    }
    let destination = super::under_prefix(run.destination, &person_prefix(&run.person.user_id))
        .map_err(BackupError::Refused)?;
    {
        let (registry, dir) = (run.registry.clone(), run.vault_dir.clone());
        if !super::run::blocking(move || supports_at_rest(&registry, &dir)).await? {
            return Err(BackupError::Refused(NO_AT_REST_COPY.into()));
        }
    }
    let plan = Plan {
        destination,
        keep: run.keep,
        config_dir: None,
        files: false,
        expect_existing: run.expect_existing,
        s3_keys: None,
        cache_dir: Some(run.cache_dir),
        host: super::host_name(),
    };
    let input =
        AtRestInput { key, registry: run.registry, vault_dir: run.vault_dir, person: run.person };
    run_at_rest(plan, input, progress).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_person_goes_under_their_id() {
        assert_eq!(person_prefix("user_abc"), "users/user_abc");
        // And that is a folder name the destination accepts.
        let dest = Destination::Folder { path: "/srv/backups".into() };
        assert!(super::super::under_prefix(&dest, &person_prefix("user_abc")).is_ok());
        assert_ne!(person_prefix("user_abc"), SERVER_PREFIX);
    }

    #[test]
    fn a_header_is_read_from_vault_json_or_its_twin() {
        let dir = tempfile::tempdir().unwrap();
        assert!(read_header_file(dir.path()).is_none());
        assert!(!has_vault(dir.path()));
        std::fs::write(dir.path().join(HEADER_BACKUP_FILENAME), b"{\"b\":1}").unwrap();
        assert_eq!(read_header_file(dir.path()).unwrap(), b"{\"b\":1}");
        std::fs::write(dir.path().join(HEADER_FILENAME), b"{\"a\":1}").unwrap();
        assert_eq!(read_header_file(dir.path()).unwrap(), b"{\"a\":1}");
        // An empty file (a write that was cut short) is not a header.
        std::fs::write(dir.path().join(HEADER_FILENAME), b"").unwrap();
        assert_eq!(read_header_file(dir.path()).unwrap(), b"{\"b\":1}");
        assert!(has_vault(dir.path()));
    }
}
