//! What the administrator may be told about the server, worked out from files
//! the server owns and from facts about the process -- never from inside a
//! person's vault.
//!
//! The sizes come from file metadata (a walk over the person's folders that
//! works while their vault is locked), the backup lines from a clear-text
//! status file the backup writes beside the directory, the device lists from
//! the registry. Nothing here opens, asks or calls a person's service.

use super::wire::{
    AdminState, AdminUser, BackupBrief, BackupLine, BackupOverview, Disk, Health, PeopleCount,
    ServerInfo, SharedModelsInfo, StorageUse, SystemVaultInfo, UsageOverview,
};
use super::{PersonState, UserAdmin, admin_of};
use crate::host::Host;
use jatayu_core::id::UserId;
use jatayu_core::llm::{ModelSettings, ModelSlot};
use jatayu_service::error::{CommandError, CommandResult, codes};
use jiff::Timestamp;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// How long a measured size is believed before the next listing measures it
/// again.
const STORAGE_FRESH: Duration = Duration::from_secs(10 * 60);

/// How long a listing waits for a measurement before it answers with what it
/// has; the measurement carries on and is there at the next listing.
const MEASURE_WAIT: Duration = Duration::from_millis(1500);

/// The longest an error line from a backup is passed on.
const MAX_ERROR_CHARS: usize = 200;

/// When this process started, fixed the first time anybody asks (the admin
/// router asks as it is built).
pub fn started_at() -> Timestamp {
    static STARTED: OnceLock<Timestamp> = OnceLock::new();
    *STARTED.get_or_init(Timestamp::now)
}

/// What the server is.
pub fn server_info(host: &Host) -> ServerInfo {
    ServerInfo {
        name: host.name.clone(),
        version: env!("CARGO_PKG_VERSION").to_string(),
        protocol: jatayu_service::PROTOCOL,
        started_at: started_at(),
    }
}

/// Sizes already measured, kept per person so a listing does not walk
/// gigabytes every time it is drawn. Held by the [`Host`].
#[derive(Default)]
pub struct AdminCache {
    measured: Mutex<HashMap<UserId, (Instant, StorageUse)>>,
    measuring: Mutex<HashSet<UserId>>,
}

impl AdminCache {
    fn get(&self, user: &UserId) -> Option<(StorageUse, bool)> {
        let map = self.measured.lock().unwrap_or_else(|p| p.into_inner());
        map.get(user).map(|(at, use_)| (*use_, at.elapsed() < STORAGE_FRESH))
    }

    fn put(&self, user: UserId, value: StorageUse) {
        self.measured
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .insert(user, (Instant::now(), value));
    }

    /// Claim the right to measure `user`; `false` when somebody already is.
    fn begin(&self, user: UserId) -> bool {
        self.measuring.lock().unwrap_or_else(|p| p.into_inner()).insert(user)
    }

    fn end(&self, user: &UserId) {
        self.measuring.lock().unwrap_or_else(|p| p.into_inner()).remove(user);
    }
}

/// The bytes in the files under `dir`, by their sizes alone. A link is
/// counted as the link and not followed, so a loop cannot spin the walk and
/// nothing outside the folder is measured. A folder that is not there is
/// empty.
pub fn dir_size(dir: &Path) -> u64 {
    let mut total = 0u64;
    let mut pending = vec![dir.to_path_buf()];
    while let Some(next) = pending.pop() {
        let Ok(entries) = std::fs::read_dir(&next) else { continue };
        for entry in entries.flatten() {
            let Ok(meta) = std::fs::symlink_metadata(entry.path()) else { continue };
            if meta.is_dir() {
                pending.push(entry.path());
            } else if meta.is_file() {
                total = total.saturating_add(meta.len());
            }
        }
    }
    total
}

/// Every person the directory lists, as the administrator sees them.
pub async fn users(host: &Arc<Host>) -> CommandResult<Vec<AdminUser>> {
    let admin = admin_of(host)?;
    let people = admin.people()?;
    let details = admin.details().unwrap_or_default();
    measure_stale(host, &admin, people.iter().map(|p| p.id).collect()).await;

    let registry = host.registry();
    Ok(people
        .into_iter()
        .map(|person| {
            let detail = details.iter().find(|d| d.id == person.id);
            let devices = registry.devices_for(&person.id);
            let open = host
                .resolve(&person.id)
                .is_some_and(|rt| rt.service.get().is_some_and(|v| v.is_unlocked()));
            AdminUser {
                handle: person.handle,
                display_name: person.display_name,
                state: state_of(person.state),
                invite_expires_at: detail.and_then(|d| d.invite_expires_at),
                disabled_since: detail.and_then(|d| d.disabled_since),
                is_admin: person.is_admin,
                created_at: person.created_at,
                last_login: person.last_login,
                last_seen: devices.iter().map(|d| d.last_seen).max(),
                devices: u32::try_from(devices.len()).unwrap_or(u32::MAX),
                open,
                device_unlock: devices.iter().any(|d| registry.unlock_of(&d.id).is_some()),
                storage: host.admin_cache().get(&person.id).map(|(use_, _)| use_),
            }
        })
        .collect())
}

fn state_of(state: PersonState) -> AdminState {
    match state {
        PersonState::Invited => AdminState::Invited,
        PersonState::Active => AdminState::Active,
        PersonState::Disabled => AdminState::Disabled,
    }
}

/// Measure whoever has no fresh size, off the request's own thread, waiting a
/// moment for the answer and no longer.
async fn measure_stale(host: &Arc<Host>, admin: &Arc<dyn UserAdmin>, ids: Vec<UserId>) {
    let cache = host.admin_cache();
    let mut jobs = Vec::new();
    for id in ids {
        if cache.get(&id).is_some_and(|(_, fresh)| fresh) {
            continue;
        }
        let Some((vault, files)) = admin.storage_dirs(&id) else { continue };
        if !cache.begin(id) {
            continue;
        }
        let host = host.clone();
        jobs.push(tokio::task::spawn_blocking(move || {
            let measured = StorageUse {
                vault_bytes: dir_size(&vault),
                files_bytes: dir_size(&files),
                measured_at: Timestamp::now(),
            };
            host.admin_cache().put(id, measured);
            host.admin_cache().end(&id);
        }));
    }
    if jobs.is_empty() {
        return;
    }
    let _ = tokio::time::timeout(MEASURE_WAIT, futures::future::join_all(jobs)).await;
}

// ---- backups ------------------------------------------------------------------

/// One person's row of the backup status file, as written.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct StatusRow {
    pub last_attempt: Option<Timestamp>,
    pub last_success: Option<Timestamp>,
    pub last_error: Option<String>,
    pub failing_since: Option<Timestamp>,
}

fn timestamp_of(value: &Value, key: &str) -> Option<Timestamp> {
    value.get(key).and_then(Value::as_str).and_then(|s| s.parse().ok())
}

fn clipped(text: &str) -> String {
    text.chars().take(MAX_ERROR_CHARS).collect()
}

/// Read the backup's clear-text status file: a map of person id to their last
/// outcome, either bare or under a `users` key. What does not parse is left
/// out -- a status line the administrator cannot see is better than a
/// listing that fails.
pub(super) fn parse_status(text: &str) -> HashMap<UserId, StatusRow> {
    let Ok(root) = serde_json::from_str::<Value>(text) else { return HashMap::new() };
    let map = match root.get("users").and_then(Value::as_object) {
        Some(users) => users,
        None => match root.as_object() {
            Some(map) => map,
            None => return HashMap::new(),
        },
    };
    map.iter()
        .filter_map(|(id, row)| {
            let id = UserId::parse(id).ok()?;
            row.as_object()?;
            Some((
                id,
                StatusRow {
                    last_attempt: timestamp_of(row, "lastAttempt"),
                    last_success: timestamp_of(row, "lastSuccess"),
                    last_error: row
                        .get("lastError")
                        .and_then(Value::as_str)
                        .filter(|s| !s.is_empty())
                        .map(clipped),
                    failing_since: timestamp_of(row, "failingSince"),
                },
            ))
        })
        .collect()
}

fn read_status(admin: &Arc<dyn UserAdmin>) -> HashMap<UserId, StatusRow> {
    admin
        .backup_status_file()
        .and_then(|path| std::fs::read_to_string(path).ok())
        .map(|text| parse_status(&text))
        .unwrap_or_default()
}

/// The server's backup settings, read from the system vault when it is open:
/// `(enabled, destination label, every hours, keep)`, or `None` while there
/// is nothing to read.
async fn backup_settings(admin: &Arc<dyn UserAdmin>) -> Option<(bool, Option<String>, u32, u32)> {
    let vault = admin.system_vault().filter(|v| v.is_unlocked())?;
    tokio::task::spawn_blocking(move || {
        let settings = vault.backup_settings().ok()?;
        Some((
            settings.enabled,
            settings.destination.as_ref().map(|d| d.label()),
            settings.every_hours,
            settings.keep,
        ))
    })
    .await
    .ok()
    .flatten()
}

/// `GET /backups`.
pub async fn backups(host: &Arc<Host>) -> CommandResult<BackupOverview> {
    let admin = admin_of(host)?;
    let people = admin.people()?;
    let status = read_status(&admin);
    let settings = backup_settings(&admin).await;
    let lines = people
        .iter()
        .filter(|p| p.state != PersonState::Invited)
        .map(|p| {
            let row = status.get(&p.id).cloned().unwrap_or_default();
            BackupLine {
                handle: p.handle.clone(),
                last_attempt: row.last_attempt,
                last_success: row.last_success,
                last_error: row.last_error,
                failing_since: row.failing_since,
                open: host
                    .resolve(&p.id)
                    .is_some_and(|rt| rt.service.get().is_some_and(|v| v.is_unlocked())),
            }
        })
        .collect();
    Ok(BackupOverview {
        configured: settings.as_ref().is_some_and(|(_, destination, _, _)| destination.is_some()),
        enabled: settings.as_ref().is_some_and(|(enabled, _, _, _)| *enabled),
        destination: settings.as_ref().and_then(|(_, destination, _, _)| destination.clone()),
        every_hours: settings.as_ref().map(|(_, _, every, _)| *every),
        keep: settings.as_ref().map(|(_, _, _, keep)| *keep),
        people: lines,
    })
}

// ---- usage --------------------------------------------------------------------

/// This month, as `2026-11`, by the clock in UTC.
pub fn current_month() -> String {
    Timestamp::now().to_zoned(jiff::tz::TimeZone::UTC).strftime("%Y-%m").to_string()
}

/// `GET /usage`: what the backend measured, or an empty answer that says
/// nothing is measured so the page hides the section.
pub fn usage(admin: &Arc<dyn UserAdmin>, month: Option<&str>) -> CommandResult<UsageOverview> {
    Ok(match admin.usage(month)? {
        Some(report) => {
            UsageOverview { available: true, month: report.month, people: report.people }
        }
        None => UsageOverview {
            available: false,
            month: month.map(str::to_string).unwrap_or_else(current_month),
            people: Vec::new(),
        },
    })
}

// ---- health -------------------------------------------------------------------

/// The slots of `settings` that have a model set. The assistant's own is
/// always set, and counts only when it could be used.
pub(super) fn slots_set(settings: &ModelSettings, medium_usable: bool) -> Vec<ModelSlot> {
    let mut slots = Vec::new();
    if settings.large.is_some() {
        slots.push(ModelSlot::Large);
    }
    if medium_usable {
        slots.push(ModelSlot::Medium);
    }
    if settings.small.is_some() {
        slots.push(ModelSlot::Small);
    }
    if settings.decision.is_some() {
        slots.push(ModelSlot::Decision);
    }
    if settings.speech.is_some() {
        slots.push(ModelSlot::Speech);
    }
    if settings.voice.is_some() {
        slots.push(ModelSlot::Voice);
    }
    if settings.image.is_some() {
        slots.push(ModelSlot::Image);
    }
    slots
}

/// `GET /health`: counts and facts about the machine.
pub async fn health(host: &Arc<Host>) -> CommandResult<Health> {
    let admin = admin_of(host)?;
    let people = admin.people()?;
    let count = |state: PersonState| {
        u32::try_from(people.iter().filter(|p| p.state == state).count()).unwrap_or(u32::MAX)
    };
    let open = host
        .runtimes()
        .iter()
        .filter(|rt| rt.service.get().is_some_and(|v| v.is_unlocked()))
        .count();

    let system = admin.system_vault();
    let unlocked = system.as_ref().is_some_and(|v| v.is_unlocked());
    let models = match system.filter(|v| v.is_unlocked()) {
        Some(vault) => tokio::task::spawn_blocking(move || {
            let (settings, keyed) = vault.model_settings_and_keyed().ok()?;
            let medium = &settings.medium;
            let usable = !medium.needs_key() || keyed.iter().any(|e| e == medium.endpoint());
            Some(SharedModelsInfo { slots: slots_set(&settings, usable), usable })
        })
        .await
        .ok()
        .flatten(),
        None => None,
    };

    let status = read_status(&admin);
    let failing = people
        .iter()
        .filter(|p| status.get(&p.id).is_some_and(|row| row.failing_since.is_some()))
        .count();
    let configured =
        backup_settings(&admin).await.is_some_and(|(_, destination, _, _)| destination.is_some());

    let disk = admin
        .data_root()
        .and_then(|root| jatayu_core::fsutil::available_space(&root))
        .map(|free| Disk { free, total: None });

    Ok(Health {
        server: server_info(host),
        people: PeopleCount {
            total: u32::try_from(people.len()).unwrap_or(u32::MAX),
            active: count(PersonState::Active),
            invited: count(PersonState::Invited),
            disabled: count(PersonState::Disabled),
            open: u32::try_from(open).unwrap_or(u32::MAX),
        },
        system_vault: SystemVaultInfo { unlocked },
        shared_models: models.unwrap_or(SharedModelsInfo { slots: Vec::new(), usable: false }),
        backup: BackupBrief { configured, failing: u32::try_from(failing).unwrap_or(u32::MAX) },
        disk,
    })
}

/// The refusal for a route that needs the server's own vault when there is
/// none, or it is locked.
pub(super) fn system_vault_refusal(present: bool) -> CommandError {
    if present {
        CommandError::new(
            codes::LOCKED,
            "The server's own vault is locked. Run `jatayu admin unlock` on the server.",
        )
    } else {
        CommandError::new(
            codes::NOT_FOUND,
            "This server has no system vault yet. Make one with `jatayu admin init` on the server.",
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_folder_is_the_sum_of_its_files_and_a_missing_one_is_empty() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("a/b")).unwrap();
        std::fs::write(dir.path().join("one"), vec![0u8; 100]).unwrap();
        std::fs::write(dir.path().join("a/two"), vec![0u8; 250]).unwrap();
        std::fs::write(dir.path().join("a/b/three"), vec![0u8; 7]).unwrap();
        assert_eq!(dir_size(dir.path()), 357);
        assert_eq!(dir_size(&dir.path().join("nothing")), 0);
    }

    #[cfg(unix)]
    #[test]
    fn a_link_is_not_followed() {
        let dir = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        std::fs::write(outside.path().join("big"), vec![0u8; 5000]).unwrap();
        let inside = dir.path().join("inside");
        std::fs::create_dir_all(&inside).unwrap();
        std::fs::write(inside.join("f"), vec![0u8; 10]).unwrap();
        std::os::unix::fs::symlink(outside.path(), inside.join("link")).unwrap();
        std::os::unix::fs::symlink(&inside, inside.join("loop")).unwrap();
        // The two links are counted as links, which have a size of their own
        // and nothing near the five thousand bytes beyond them.
        assert!(dir_size(&inside) < 1000, "{}", dir_size(&inside));
        assert!(dir_size(&inside) >= 10);
    }

    #[test]
    fn the_status_file_is_read_bare_or_under_users_and_clipped() {
        let id = UserId::new();
        let long = "x".repeat(500);
        let row = json!({
            "lastAttempt": "2026-11-02T10:00:00Z",
            "lastSuccess": "2026-11-01T10:00:00Z",
            "lastError": long,
            "failingSince": "2026-11-02T10:00:00Z",
        });
        for text in [
            json!({ id.to_string(): row.clone() }).to_string(),
            json!({ "version": 1, "users": { id.to_string(): row.clone() } }).to_string(),
        ] {
            let parsed = parse_status(&text);
            let got = parsed.get(&id).unwrap();
            assert_eq!(got.last_error.as_ref().unwrap().chars().count(), MAX_ERROR_CHARS);
            assert_eq!(got.last_success, Some("2026-11-01T10:00:00Z".parse().unwrap()));
            assert!(got.failing_since.is_some() && got.last_attempt.is_some());
        }
    }

    #[test]
    fn a_status_file_that_is_wrong_in_places_loses_only_those_places() {
        let id = UserId::new();
        let text = json!({
            "version": 1,
            id.to_string(): { "lastSuccess": "not a time", "lastError": "" },
            "not an id": { "lastSuccess": "2026-11-01T10:00:00Z" },
        })
        .to_string();
        let parsed = parse_status(&text);
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[&id], StatusRow::default());
        assert!(parse_status("not json").is_empty());
        assert!(parse_status("[1,2]").is_empty());
    }

    #[test]
    fn the_models_slots_are_the_ones_that_are_set() {
        let mut settings = ModelSettings::default();
        assert!(slots_set(&settings, false).is_empty());
        assert_eq!(slots_set(&settings, true), vec![ModelSlot::Medium]);
        settings.large = Some(settings.medium.clone());
        settings.small = Some(settings.medium.clone());
        assert_eq!(
            slots_set(&settings, true),
            vec![ModelSlot::Large, ModelSlot::Medium, ModelSlot::Small]
        );
    }

    #[test]
    fn the_month_is_year_and_month() {
        let month = current_month();
        assert_eq!(month.len(), 7, "{month}");
        assert_eq!(&month[4..5], "-");
    }

    #[test]
    fn a_missing_or_locked_system_vault_says_which_in_a_sentence() {
        let locked = system_vault_refusal(true);
        assert_eq!(locked.code, codes::LOCKED);
        assert!(locked.message.contains("jatayu admin unlock"));
        assert_eq!(system_vault_refusal(false).code, codes::NOT_FOUND);
    }

    #[test]
    fn a_size_is_believed_for_a_while_and_one_claim_at_a_time() {
        let cache = AdminCache::default();
        let id = UserId::new();
        assert!(cache.get(&id).is_none());
        assert!(cache.begin(id));
        assert!(!cache.begin(id), "two measurements of one person at once");
        cache.end(&id);
        assert!(cache.begin(id));
        cache.put(id, StorageUse { vault_bytes: 5, files_bytes: 6, measured_at: Timestamp::now() });
        let (value, fresh) = cache.get(&id).unwrap();
        assert!(fresh);
        assert_eq!((value.vault_bytes, value.files_bytes), (5, 6));
    }
}
