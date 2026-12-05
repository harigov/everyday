//! `jatayu admin backup-key`, `backups`, `restore-user` and `restore-server`:
//! the backups of everybody on a server holding several people's vaults.
//!
//! What a backup of a person is, and why it needs no key of theirs, is
//! `jatayu_service::backup::keyless`'s to say. What lives here is what an
//! administrator at a terminal does with it: make and keep the server's
//! backup key, see how everybody's last copy went, check the copies are
//! whole, and lay a person -- or the whole server -- back down.
//!
//! None of it reads anybody's data. The administrator holds the server's key
//! and so can open the outer layer of a copy, which holds the person's own
//! sealed bytes and no more; what is inside stays under the person's key. The
//! status the commands show is times, counts and error sentences.
//!
//! Which of these need the running server: making a backup now and the key's
//! first keeping (the server owns the system vault and the schedule), and
//! taking a person's vault off the server for a restore. Everything that only
//! reads the destination -- status, verify, restoring a whole server into a
//! new place -- works with the server stopped.
//!
//! This binary is otherwise synchronous, so those that talk to a destination
//! build a runtime of their own, as `backups.rs` does.

use crate::args::{AdminBackupsCmd, BackupKeyCmd, Cli, LocationArgs};
use crate::format::human_bytes;
use crate::users::{ask_server, control_socket, ensure_layout, passphrase};
use jatayu_core::backup::{BackupSettings, BackupStatus, Destination, MAX_KEEP, S3Keys};
use jatayu_core::id::UserId;
use jatayu_core::server_backup::{ServerBackupKey, tail_matches};
use jatayu_core::{Error, Result};
use jatayu_service::backup::keyless::{SERVER_PREFIX, has_vault, person_prefix};
use jatayu_service::backup::restore::{
    RestoreUserOptions, restore_person_fresh, restore_user as restore_one_person,
};
use jatayu_service::backup::server::{StatusFile, VerifyDepth, verify_person};
use jatayu_service::backup::target::Target;
use jatayu_service::backup::{
    self, BackupError, BackupSlot, LocationOptions, Plan, Progress, RestoreOptions, under_prefix,
};
use jatayu_vault::layout::ServerLayout;
use jatayu_vault::system::SystemVault;
use jatayu_vault::users::{UserDirectory, UserRecord, UserState};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

/// How often the server's own backup looks at the clock.
const SYSTEM_BACKUP_CHECK: Duration = Duration::from_secs(300);

/// How many times a restore waits, two seconds apiece, for the server to let
/// go of a person's vault after being told to.
const RELEASE_TRIES: u32 = 8;

// ---- small shared things ---------------------------------------------------

fn runtime() -> Result<tokio::runtime::Runtime> {
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|e| Error::Invalid(format!("could not start: {e}")))
}

fn location_options(location: &LocationArgs) -> LocationOptions {
    LocationOptions {
        region: location.region.clone(),
        endpoint: location.endpoint.clone(),
        profile: location.profile.clone(),
        credentials_file: location.credentials_file.clone(),
    }
}

fn failed(e: BackupError) -> Error {
    match e {
        BackupError::Vault(e) => e,
        other => Error::Invalid(other.to_string()),
    }
}

/// A line every few seconds while something long runs, on stderr.
async fn report_progress(progress: Arc<Progress>) {
    let mut tick = tokio::time::interval(Duration::from_secs(5));
    tick.tick().await;
    loop {
        tick.tick().await;
        let p = progress.snapshot();
        eprintln!(
            "  {:?}: {} of {} read, {} sent",
            p.phase,
            human_bytes(p.bytes_done),
            human_bytes(p.bytes_total),
            human_bytes(p.uploaded_bytes)
        );
    }
}

/// Whether `dir` is not there or has nothing in it.
fn is_empty(dir: &Path) -> bool {
    std::fs::read_dir(dir).map(|mut d| d.next().is_none()).unwrap_or(true)
}

/// How long ago, in words a person says: "just now", "5 minutes ago",
/// "1 hour ago", "3 days ago". A time in the future reads as "just now".
pub(crate) fn ago(now: jiff::Timestamp, then: jiff::Timestamp) -> String {
    let secs = now.as_second().saturating_sub(then.as_second());
    let unit = |n: i64, name: &str| format!("{n} {name}{} ago", if n == 1 { "" } else { "s" });
    match secs {
        s if s < 90 => "just now".to_string(),
        s if s < 3_600 => unit(s / 60, "minute"),
        s if s < 86_400 => unit(s / 3_600, "hour"),
        s => unit(s / 86_400, "day"),
    }
}

/// Each person's last backup as the coordinator wrote it down in
/// `server/backup-status.json`, by the id as text. Empty when there is no
/// file or it is not one: this is metadata for a screen, and never a reason
/// for anything to fail.
pub(crate) fn read_status(layout: &ServerLayout) -> BTreeMap<String, BackupStatus> {
    StatusFile::new(layout.backup_status_file()).read()
}

/// How a person's last backup went, in a few words for the administrator's
/// list: `ok, 3 hours ago`, `failing; last copy 2 days ago`. `None` when no
/// backup has been tried. Never what was in it, and not the error either --
/// `jatayu admin backups status` has that.
pub(crate) fn backup_line(status: &BackupStatus, now: jiff::Timestamp) -> Option<String> {
    match (status.last_success, status.last_error.is_some()) {
        (Some(ok), false) => Some(format!("ok, {}", ago(now, ok))),
        (Some(ok), true) => Some(format!("failing; last copy {}", ago(now, ok))),
        (None, true) => Some("failing, no copy yet".to_string()),
        (None, false) => None,
    }
}

/// Everybody who has joined, with how their last backup went, as the
/// `backups_status` answer: the half of it a file can give. The running
/// server adds where backups go and whether it can make them.
pub(crate) fn status_json(layout: &ServerLayout, directory: &UserDirectory) -> Result<Value> {
    let status = read_status(layout);
    let stamp = |t: Option<jiff::Timestamp>| t.map(|t| t.to_string());
    let mut rows = Vec::new();
    for record in directory.list()? {
        if matches!(record.state, UserState::Invited { .. }) {
            continue;
        }
        let s = status.get(&record.id.to_string()).cloned().unwrap_or_default();
        rows.push(json!({
            "handle": record.handle,
            "displayName": record.display_name,
            "lastAttempt": stamp(s.last_attempt),
            "lastSuccess": stamp(s.last_success),
            "lastError": s.last_error,
            "failingSince": stamp(s.failing_since),
        }));
    }
    Ok(json!({ "people": rows }))
}

/// The `backups_status` answer as a table.
pub(crate) fn format_backup_status(answer: &Value, now: jiff::Timestamp) -> String {
    let mut out = String::new();
    if let Some(destination) = answer.get("destination").and_then(Value::as_str) {
        let on = answer.get("enabled").and_then(Value::as_bool).unwrap_or(false);
        let every = answer.get("everyHours").and_then(Value::as_u64).unwrap_or(0);
        let keep = answer.get("keep").and_then(Value::as_u64).unwrap_or(0);
        out.push_str(&format!(
            "Destination: {destination}\nSchedule:    {}, every {every} hour(s), keeping {keep}\n",
            if on { "on" } else { "off" }
        ));
    } else if answer.get("systemVault").is_some() {
        out.push_str("Destination: none chosen yet\n");
    }
    if let Some(key) = answer.get("keySet").and_then(Value::as_bool) {
        out.push_str(&format!(
            "Backup key:  {}\n",
            if key {
                "kept in the system vault"
            } else {
                "not made: `jatayu admin backup-key init`"
            }
        ));
    }
    if let Some(state) = answer.get("systemVault").and_then(Value::as_str) {
        out.push_str(&format!("System vault: {state}\n"));
    }
    if let Some(why) = answer.get("blocked").and_then(Value::as_str) {
        out.push_str(&format!("Paused:      {why}\n"));
    }
    let people = answer.get("people").and_then(Value::as_array).cloned().unwrap_or_default();
    if people.is_empty() {
        out.push_str("Nobody has joined yet.\n");
        return out;
    }
    let when = |row: &Value, key: &str| -> Option<String> {
        row.get(key)
            .and_then(Value::as_str)
            .and_then(|t| t.parse::<jiff::Timestamp>().ok())
            .map(|t| ago(now, t))
    };
    let width = people
        .iter()
        .filter_map(|p| p.get("handle").and_then(Value::as_str))
        .map(|h| h.chars().count())
        .chain([6])
        .max()
        .unwrap_or(6);
    out.push_str(&format!("\n{:width$}  LAST COPY\n", "HANDLE"));
    for row in &people {
        let handle = row.get("handle").and_then(Value::as_str).unwrap_or("?");
        let last = when(row, "lastSuccess").unwrap_or_else(|| "never".to_string());
        let mut line = format!("{handle:width$}  {last}");
        if let Some(error) = row.get("lastError").and_then(Value::as_str) {
            let since =
                when(row, "failingSince").map(|s| format!(" since {s}")).unwrap_or_default();
            let shown: String = error.chars().take(160).collect();
            line.push_str(&format!("   failing{since}: {shown}"));
        }
        out.push_str(&line);
        out.push('\n');
    }
    out
}

// ---- the system vault, for the verbs that read it ---------------------------

/// The system vault, opened here and unlocked with the administrator's
/// passphrase, for a verb that has to read what it keeps. Read-only in
/// effect: a running server holds the write lock.
fn open_system(cli: &Cli, layout: &ServerLayout, prompt: &str) -> Result<SystemVault> {
    if !jatayu_vault::exists(&layout.system_vault()) {
        return Err(Error::Invalid(
            "this server has no system vault: make one with `jatayu admin init`".into(),
        ));
    }
    let pass = passphrase(cli, prompt, false)?;
    let system = SystemVault::open(layout)?;
    system.unlock(&pass)?;
    Ok(system)
}

/// Where the server's backups are, how to reach it, and the key they are
/// sealed under. From the system vault, unless the command named a place
/// (`--from`) or the key (`--backup-code`) itself -- which, given both, needs
/// no system vault at all.
struct ServerAccess {
    destination: Destination,
    s3: Option<S3Keys>,
    key: ServerBackupKey,
}

fn server_access(
    cli: &Cli,
    layout: &ServerLayout,
    from: Option<&str>,
    location: &LocationArgs,
    backup_code: Option<&str>,
) -> Result<ServerAccess> {
    let system = if from.is_some() && backup_code.is_some() {
        None
    } else {
        Some(open_system(cli, layout, "System vault passphrase: ")?)
    };
    let (destination, s3) = match (from, &system) {
        (Some(raw), _) => (
            backup::parse_location(raw, &location_options(location)).map_err(Error::Invalid)?,
            None,
        ),
        (None, Some(system)) => {
            let destination = system.vault.backup_settings()?.destination.ok_or_else(|| {
                Error::Invalid(
                    "the system vault names no destination for backups: set one first, or name \
                     one with --from"
                        .into(),
                )
            })?;
            (destination, system.vault.backup_s3_keys()?)
        }
        (None, None) => unreachable!("a system vault was opened unless both were named"),
    };
    let key = match (backup_code, &system) {
        (Some(code), _) => ServerBackupKey::from_code(code)?,
        (None, Some(system)) => system.vault.server_backup_key()?.ok_or_else(|| {
            Error::Invalid(
                "this server has no backup key yet: make one with `jatayu admin backup-key init`"
                    .into(),
            )
        })?,
        (None, None) => unreachable!("a system vault was opened unless both were named"),
    };
    Ok(ServerAccess { destination, s3, key })
}

fn person_named(directory: &UserDirectory, handle: &str) -> Result<UserRecord> {
    let handle = handle.trim().to_lowercase();
    directory
        .by_handle(&handle)?
        .ok_or_else(|| Error::Invalid(format!("there is nobody called {handle}")))
}

/// Where one person's copies are, inside the server's destination.
fn person_target(access: &ServerAccess, user: &UserId) -> Result<Target> {
    let destination = under_prefix(&access.destination, &person_prefix(&user.to_string()))
        .map_err(Error::Invalid)?;
    Target::open(&destination, access.s3.clone()).map_err(|e| Error::Invalid(e.message))
}

// ---- jatayu admin backup-key -----------------------------------------------

pub(crate) fn backup_key(cli: &Cli, layout: &ServerLayout, cmd: &BackupKeyCmd) -> Result<()> {
    match cmd {
        BackupKeyCmd::Init => backup_key_init(cli, layout),
        BackupKeyCmd::Show => {
            let socket = control_socket(layout);
            // The server checks the passphrase itself when it is the one
            // answering; with none running it is checked by unlocking.
            let probe = json!({ "op": "ping" });
            let code = if ask_server(&socket, &probe).is_some() {
                let pass = passphrase(cli, "System vault passphrase: ", false)?;
                let answer =
                    ask_server(&socket, &json!({ "op": "backup_key_show", "passphrase": pass }))
                        .unwrap_or_else(|| {
                            Err(Error::Invalid("the server stopped answering".into()))
                        })?;
                answer.get("code").and_then(Value::as_str).unwrap_or_default().to_string()
            } else {
                let system = open_system(cli, layout, "System vault passphrase: ")?;
                let key = system.vault.server_backup_key()?.ok_or_else(|| {
                    Error::Invalid(
                        "this server has no backup key yet: `jatayu admin backup-key init`".into(),
                    )
                })?;
                key.to_code().display()
            };
            eprintln!(
                "This code opens every backup on this server. Keep it where the system \
                 vault's passphrase is not."
            );
            println!("{code}");
            Ok(())
        }
    }
}

fn backup_key_init(cli: &Cli, layout: &ServerLayout) -> Result<()> {
    let socket = control_socket(layout);
    let running = ask_server(&socket, &json!({ "op": "ping" })).is_some();
    let key = ServerBackupKey::generate();
    let code = key.to_code();
    eprintln!(
        "This code is the key that seals everybody's backups on this server. Write it down \
         and keep it somewhere other than this machine: with the system vault lost and this \
         code lost, no backup can ever be opened. It is shown once."
    );
    eprintln!();
    println!("{}", code.display());
    eprintln!();
    eprint!("Type the last 8 characters of it, to show it was written down: ");
    let _ = std::io::Write::flush(&mut std::io::stderr());
    let mut typed = String::new();
    std::io::stdin().read_line(&mut typed).map_err(Error::RawIo)?;
    let typed = typed.trim().to_string();
    if !tail_matches(&code, &typed) {
        return Err(Error::Invalid(
            "that is not the end of the code, and nothing was kept. Run this again for a new \
             one."
                .into(),
        ));
    }
    if running {
        let answer = ask_server(
            &socket,
            &json!({ "op": "backup_key_set", "code": code.as_str(), "tail": typed }),
        )
        .unwrap_or_else(|| Err(Error::Invalid("the server stopped answering".into())));
        answer?;
    } else {
        let system = open_system(cli, layout, "System vault passphrase: ")?;
        if system.vault.server_backup_key()?.is_some() {
            return Err(Error::Invalid(already_has_a_key().into()));
        }
        system.vault.set_server_backup_key(&key, &typed)?;
        system.vault.flush()?;
    }
    println!("Kept in the system vault. Backups of everybody can be turned on now.");
    Ok(())
}

/// Said when a second key is asked for.
pub(crate) fn already_has_a_key() -> &'static str {
    "this server already has a backup key. It is not replaced: a new one would make every \
     copy made so far unreadable."
}

// ---- jatayu admin backups ---------------------------------------------------

pub(crate) fn backups(cli: &Cli, layout: &ServerLayout, cmd: &AdminBackupsCmd) -> Result<()> {
    match cmd {
        AdminBackupsCmd::Status => {
            let socket = control_socket(layout);
            let answer = match ask_server(&socket, &json!({ "op": "backups_status" })) {
                Some(answer) => answer?,
                None => {
                    if !layout.server_dir().is_dir() {
                        return Err(Error::Invalid(format!(
                            "there is no server state under {}",
                            layout.root().display()
                        )));
                    }
                    println!("(The server is not running; this is what it last wrote down.)");
                    status_json(layout, &UserDirectory::open(&layout.users_file())?)?
                }
            };
            print!("{}", format_backup_status(&answer, jiff::Timestamp::now()));
            Ok(())
        }
        AdminBackupsCmd::Run { handle } => {
            let socket = control_socket(layout);
            let answer = ask_server(&socket, &json!({ "op": "backups_run", "handle": handle }))
                .ok_or_else(|| {
                Error::Invalid(
                    "the server is not running, and it is the one that makes backups: start \
                         it first"
                        .into(),
                )
            })??;
            let started = answer.get("started").and_then(Value::as_u64).unwrap_or(0);
            println!(
                "{started} backup(s) started. `jatayu admin backups status` shows how they go."
            );
            Ok(())
        }
        AdminBackupsCmd::Verify { handle, read, drill, all_snapshots } => verify(
            cli,
            layout,
            handle.as_deref(),
            VerifyDepth { read: *read, all_snapshots: *all_snapshots, drill: *drill },
        ),
    }
}

fn verify(
    cli: &Cli,
    layout: &ServerLayout,
    handle: Option<&str>,
    depth: VerifyDepth,
) -> Result<()> {
    let directory = UserDirectory::open(&layout.users_file())?;
    let people: Vec<UserRecord> = match handle {
        Some(handle) => vec![person_named(&directory, handle)?],
        None => directory
            .list()?
            .into_iter()
            .filter(|r| !matches!(r.state, UserState::Invited { .. }))
            .collect(),
    };
    let access = server_access(cli, layout, None, &LocationArgs::default(), None)?;
    let registry = jatayu_vault::registry();
    let rt = runtime()?;
    let mut unsound = 0usize;
    for record in people {
        let dirs = layout.user(&record.id);
        if !has_vault(&dirs.vault) {
            println!("{}: no vault yet, nothing to copy", record.handle);
            continue;
        }
        let user_key = access.key.for_user(&record.id);
        let target = person_target(&access, &record.id)?;
        let checked = rt.block_on(verify_person(&target, &user_key, &dirs, &registry, depth));
        let (report, drill) = match checked {
            Ok(done) => done,
            Err(e) => {
                println!("{}: {e}", record.handle);
                unsound += 1;
                continue;
            }
        };
        println!("{}", verify_line(&record.handle, &report, depth.read || depth.all_snapshots));
        for (name, why) in &report.unreadable {
            eprintln!("  {name}: {why}");
        }
        let mut sound = report.sound();
        if report.snapshots.is_empty() {
            println!("  no copy has been made yet");
            sound = false;
        }
        if let Some(drill) = &drill {
            if drill.sound() {
                println!(
                    "  drill: restored {} file(s), {}, from {}; the database is whole and the \
                     header is the live vault's",
                    drill.files,
                    human_bytes(drill.bytes),
                    drill.snapshot
                );
            } else {
                for problem in &drill.problems {
                    println!("  drill: {problem}");
                }
                sound = false;
            }
        }
        if !sound {
            unsound += 1;
        }
    }
    if unsound == 0 {
        Ok(())
    } else {
        Err(Error::Invalid(format!("{unsound} person(s) have backups that are not whole")))
    }
}

/// What a verification of one person found, in a line.
fn verify_line(handle: &str, report: &backup::VerifyReport, read: bool) -> String {
    format!(
        "{handle}: {} cop{}, {} piece(s) named, {} missing{}",
        report.snapshots.len(),
        if report.snapshots.len() == 1 { "y" } else { "ies" },
        report.chunks_referenced,
        report.missing.len(),
        if read {
            format!(", {} read back and {} damaged", report.chunks_read, report.damaged.len())
        } else {
            String::new()
        }
    )
}

// ---- jatayu admin restore-user ----------------------------------------------

/// What `restore-user` was asked.
pub(crate) struct RestoreUserArgs<'a> {
    pub handle: &'a str,
    pub snapshot: Option<&'a str>,
    pub use_backup_header: bool,
    pub from: Option<&'a str>,
    pub backup_code: Option<&'a str>,
    pub location: &'a LocationArgs,
}

pub(crate) fn restore_user(
    cli: &Cli,
    layout: &ServerLayout,
    args: RestoreUserArgs<'_>,
) -> Result<()> {
    let directory = UserDirectory::open(&layout.users_file())?;
    let record = person_named(&directory, args.handle)?;
    if matches!(record.state, UserState::Invited { .. }) {
        return Err(Error::Invalid(format!(
            "{} has not joined yet: there is nothing of theirs to put back",
            record.handle
        )));
    }
    let access = server_access(cli, layout, args.from, args.location, args.backup_code)?;
    let target = person_target(&access, &record.id)?;
    let user_key = access.key.for_user(&record.id);
    let dirs = layout.user(&record.id);
    let options = RestoreUserOptions {
        snapshot: args.snapshot.map(str::to_string),
        use_backup_header: args.use_backup_header,
    };

    // A running server holds the person's vault open or ready to open: have
    // it let go and keep them out until this is done.
    let socket = control_socket(layout);
    let held = match ask_server(&socket, &json!({ "op": "restore_begin", "handle": record.handle }))
    {
        None => false,
        Some(answer) => {
            answer?;
            true
        }
    };
    let rt = runtime()?;
    let progress = Progress::new(true);
    println!("Putting {} back from {}…", record.handle, access.destination.label());
    let result = rt.block_on(async {
        let watching = tokio::spawn(report_progress(progress.clone()));
        let mut result = Err(BackupError::Refused("not tried".into()));
        for attempt in 0..RELEASE_TRIES {
            result =
                restore_one_person(&target, &user_key, &dirs, options.clone(), Some(&progress))
                    .await;
            // The server lets go a moment after it says it has.
            let still_held = held
                && matches!(&result, Err(BackupError::Refused(why)) if why.contains("is open"));
            if !still_held || attempt + 1 == RELEASE_TRIES {
                break;
            }
            tokio::time::sleep(Duration::from_secs(2)).await;
        }
        watching.abort();
        result
    });
    if held {
        let _ = ask_server(&socket, &json!({ "op": "restore_end", "handle": record.handle }));
    }
    let report = result.map_err(failed)?;
    println!(
        "Put back {} from {}: {} file(s), {}.",
        record.handle,
        report.restore.snapshot,
        report.restore.files,
        human_bytes(report.restore.bytes)
    );
    match &report.kept_old {
        Some(old) => println!(
            "Their vault as it was is kept at {}; nothing was deleted. Remove it by hand when \
             you are sure.",
            old.display()
        ),
        None => println!("They had no vault on disk to keep."),
    }
    if report.used_backup_header {
        println!(
            "The copy's own header was laid down, so they sign in with the password they had \
             when it was made."
        );
    } else {
        println!("They sign in with the password they have now.");
    }
    Ok(())
}

// ---- jatayu admin restore-server --------------------------------------------

pub(crate) fn restore_server(
    cli: &Cli,
    from: &str,
    into: &Path,
    backup_code: Option<&str>,
    location: &LocationArgs,
) -> Result<()> {
    let destination =
        backup::parse_location(from, &location_options(location)).map_err(Error::Invalid)?;
    let into = std::path::absolute(into).map_err(Error::RawIo)?;
    if !is_empty(&into) {
        return Err(Error::Invalid(format!(
            "{} is not empty: restore a server into a folder of its own",
            into.display()
        )));
    }
    let runtime_dir = match &cli.runtime {
        Some(r) => Some(std::path::absolute(r).map_err(Error::RawIo)?),
        None => None,
    };
    let layout = ServerLayout::new(into.clone(), runtime_dir);
    ensure_layout(&layout)?;
    let pass = passphrase(cli, "System vault passphrase: ", false)?;
    let rt = runtime()?;

    // The system vault and the server's settings: the directory of people,
    // the device list, the certificate. Sealed under the system vault's own
    // key, so its passphrase opens them.
    let server_target =
        Target::open(&under_prefix(&destination, SERVER_PREFIX).map_err(Error::Invalid)?, None)
            .map_err(|e| Error::Invalid(e.message))?;
    println!("Putting the server's own state back from {}…", destination.label());
    let progress = Progress::new(true);
    let report = rt
        .block_on(async {
            let watching = tokio::spawn(report_progress(progress.clone()));
            let result = backup::restore(
                &server_target,
                RestoreOptions {
                    snapshot: None,
                    into: layout.system_vault(),
                    config_into: Some(layout.server_dir()),
                    files_into: None,
                    password: Some(pass.clone()),
                    allow_unencrypted: false,
                },
                Some(&progress),
            )
            .await;
            watching.abort();
            result
        })
        .map_err(failed)?;
    println!(
        "Restored the system vault and {} settings file(s) from {}.",
        report.config_restored.len(),
        report.snapshot
    );

    let key = match backup_code {
        Some(code) => ServerBackupKey::from_code(code)?,
        None => {
            let system = SystemVault::open(&layout)?;
            system.unlock(&pass)?;
            system.vault.server_backup_key()?.ok_or_else(|| {
                Error::Invalid(
                    "the restored system vault holds no backup key: pass the code with \
                     --backup-code"
                        .into(),
                )
            })?
        }
    };

    // Then each person the restored directory names.
    let directory = UserDirectory::open(&layout.users_file())?;
    let mut missed = 0usize;
    for record in directory.list()? {
        if matches!(record.state, UserState::Invited { .. }) {
            continue;
        }
        let dirs = layout.user_dirs(&record.id)?;
        let user_key = key.for_user(&record.id);
        let target = Target::open(
            &under_prefix(&destination, &person_prefix(&record.id.to_string()))
                .map_err(Error::Invalid)?,
            None,
        )
        .map_err(|e| Error::Invalid(e.message))?;
        let progress = Progress::new(true);
        let done = rt.block_on(async {
            let watching = tokio::spawn(report_progress(progress.clone()));
            let result =
                restore_person_fresh(&target, &user_key, &dirs.vault, None, Some(&progress)).await;
            watching.abort();
            result
        });
        match done {
            Ok(report) => println!(
                "{}: {} file(s), {}, from {}",
                record.handle,
                report.files,
                human_bytes(report.bytes),
                report.snapshot
            ),
            Err(e) => {
                missed += 1;
                println!("{}: not restored ({e})", record.handle);
            }
        }
    }
    println!();
    println!(
        "Start the server with `jatayu serve --multi-user --root {}`. Every vault is locked \
         until its person signs in, with the password they had at the last backup; the \
         system vault opens with `jatayu admin unlock`.",
        layout.root().display()
    );
    if missed > 0 {
        return Err(Error::Invalid(format!("{missed} person(s) could not be put back")));
    }
    Ok(())
}

// ---- the server's own backup -------------------------------------------------

/// Back the server's own state up on the system vault's schedule, to the
/// `_server` folder of the destination: the system vault, and beside it the
/// directory of people, the device list, the certificate, the spend ledger and
/// the restart notice settings -- what a whole-server restore needs that is in
/// nobody's vault. Sealed under the system vault's key, with the same
/// passphrase that opens it.
///
/// People's own copies are the coordinator's; this is the one other thing a
/// server needs saved. The outcome is written down in the system vault as a
/// personal vault's is, and a failure is said once on stderr and tried again
/// when the schedule says, never louder.
pub(crate) fn spawn_system_backup(
    layout: ServerLayout,
    system: Arc<SystemVault>,
    mut stop: tokio::sync::watch::Receiver<bool>,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(SYSTEM_BACKUP_CHECK);
        tick.tick().await;
        loop {
            tokio::select! {
                _ = stop.changed() => break,
                _ = tick.tick() => {}
            }
            if *stop.borrow() {
                break;
            }
            if let Some(Err(e)) = system_backup_once(&layout, &system).await {
                eprintln!("warning: the server's own backup failed ({e})");
            }
        }
    })
}

/// One look at the clock: a backup of the server's own state if one is due.
/// `None` when nothing was due or nothing could be done yet.
async fn system_backup_once(
    layout: &ServerLayout,
    system: &Arc<SystemVault>,
) -> Option<std::result::Result<(), BackupError>> {
    let vault = system.vault.clone();
    if !vault.is_unlocked() || !vault.is_writable() || !vault.supports_backup() {
        return None;
    }
    let settings = vault.backup_settings().ok()?;
    if !settings.enabled {
        return None;
    }
    let base = settings.destination.clone()?;
    let destination = under_prefix(&base, SERVER_PREFIX).ok()?;
    let status = vault.backup_status().ok()?.for_destination(&destination);
    let schedule = BackupSettings { destination: Some(destination.clone()), ..settings.clone() };
    if backup::next_due(&schedule, &status)? > jiff::Timestamp::now() {
        return None;
    }
    let keys = vault.backup_keys().ok()?;
    let plan = Plan {
        destination: destination.clone(),
        keep: settings.keep.clamp(1, MAX_KEEP),
        config_dir: Some(layout.server_dir()),
        files: false,
        expect_existing: status.has_used(&destination),
        s3_keys: vault.backup_s3_keys().ok().flatten(),
        cache_dir: Some(backup::task::cache_dir_for(&vault, &keys.repository_id())),
        host: backup::host_name(),
    };
    drop(keys);
    let slot = Arc::new(BackupSlot::default());
    let claim = slot.claim(false)?;
    let attempt = jiff::Timestamp::now();
    let result = backup::run(vault.clone(), plan, claim.progress()).await;
    drop(claim);
    backup::task::save_outcome(&vault, &destination, attempt, &result, false);
    Some(result.map(|_| ()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(s: &str) -> jiff::Timestamp {
        s.parse().unwrap()
    }

    #[test]
    fn how_long_ago_is_said_the_way_a_person_says_it() {
        let now = at("2026-11-29T12:00:00Z");
        assert_eq!(ago(now, at("2026-11-29T11:59:30Z")), "just now");
        assert_eq!(ago(now, at("2026-11-29T12:30:00Z")), "just now", "the future is now");
        assert_eq!(ago(now, at("2026-11-29T11:55:00Z")), "5 minutes ago");
        assert_eq!(ago(now, at("2026-11-29T11:00:00Z")), "1 hour ago");
        assert_eq!(ago(now, at("2026-11-29T09:00:00Z")), "3 hours ago");
        assert_eq!(ago(now, at("2026-11-28T11:00:00Z")), "1 day ago");
        assert_eq!(ago(now, at("2026-11-26T12:00:00Z")), "3 days ago");
    }

    #[test]
    fn a_backup_is_a_few_words_and_none_when_never_tried() {
        let now = at("2026-11-29T12:00:00Z");
        let ok =
            BackupStatus { last_success: Some(at("2026-11-29T09:00:00Z")), ..Default::default() };
        assert_eq!(backup_line(&ok, now).as_deref(), Some("ok, 3 hours ago"));
        let failing = BackupStatus { last_error: Some("denied".into()), ..ok.clone() };
        assert_eq!(backup_line(&failing, now).as_deref(), Some("failing; last copy 3 hours ago"));
        let never_worked = BackupStatus { last_error: Some("denied".into()), ..Default::default() };
        assert_eq!(backup_line(&never_worked, now).as_deref(), Some("failing, no copy yet"));
        assert_eq!(backup_line(&BackupStatus::default(), now), None);
        // The sentence the person's own error carries is not in the line.
        assert!(!backup_line(&failing, now).unwrap().contains("denied"));
    }

    #[test]
    fn the_status_file_is_read_by_id_and_a_bad_one_is_nothing() {
        let tmp = tempfile::tempdir().unwrap();
        let layout = ServerLayout::new(tmp.path(), Some(tmp.path().join("run")));
        assert!(read_status(&layout).is_empty());
        layout.ensure().unwrap();
        std::fs::write(layout.backup_status_file(), b"not json").unwrap();
        assert!(read_status(&layout).is_empty());
        std::fs::write(
            layout.backup_status_file(),
            br#"{"abc":{"lastSuccess":"2026-11-29T09:00:00Z"},"bad":7}"#,
        )
        .unwrap();
        let read = read_status(&layout);
        assert_eq!(read.len(), 1);
        assert_eq!(read["abc"].last_success, Some(at("2026-11-29T09:00:00Z")));
    }

    #[test]
    fn the_status_table_says_where_backups_go_and_who_is_failing() {
        let now = at("2026-11-29T12:00:00Z");
        let table = format_backup_status(
            &json!({
                "destination": "Folder /mnt/backups", "enabled": true, "everyHours": 24,
                "keep": 7, "keySet": false, "systemVault": "unlocked",
                "blocked": "the server's backup key has not been set up",
                "people": [
                    { "handle": "alma", "lastSuccess": "2026-11-29T09:00:00Z" },
                    { "handle": "rafa", "lastSuccess": null, "lastError": "no space",
                      "failingSince": "2026-11-28T12:00:00Z" },
                ],
            }),
            now,
        );
        assert!(table.contains("Destination: Folder /mnt/backups"), "{table}");
        assert!(table.contains("on, every 24 hour(s), keeping 7"), "{table}");
        assert!(table.contains("not made: `jatayu admin backup-key init`"), "{table}");
        assert!(table.contains("Paused:      the server's backup key"), "{table}");
        assert!(table.contains("alma    3 hours ago"), "{table}");
        assert!(table.contains("rafa    never   failing since 1 day ago: no space"), "{table}");
        // From the files alone there is no destination to name.
        let bare = format_backup_status(&json!({ "people": [] }), now);
        assert!(bare.contains("Nobody has joined"), "{bare}");
        assert!(!bare.contains("Destination"), "{bare}");
    }

    #[test]
    fn a_verification_is_a_line_of_counts() {
        let report = backup::VerifyReport {
            snapshots: vec!["a".into(), "b".into()],
            chunks_referenced: 40,
            missing: vec!["x".into()],
            chunks_read: 12,
            damaged: vec![],
            ..Default::default()
        };
        assert_eq!(
            verify_line("alma", &report, false),
            "alma: 2 copies, 40 piece(s) named, 1 missing"
        );
        assert_eq!(
            verify_line("alma", &report, true),
            "alma: 2 copies, 40 piece(s) named, 1 missing, 12 read back and 0 damaged"
        );
    }

    #[test]
    fn a_folder_is_empty_when_absent_or_bare() {
        let tmp = tempfile::tempdir().unwrap();
        assert!(is_empty(&tmp.path().join("nope")));
        assert!(is_empty(tmp.path()));
        std::fs::write(tmp.path().join("f"), b"x").unwrap();
        assert!(!is_empty(tmp.path()));
    }

    #[test]
    fn a_status_answer_names_everybody_who_joined_and_nobody_who_has_not() {
        let tmp = tempfile::tempdir().unwrap();
        let layout = ServerLayout::new(tmp.path(), Some(tmp.path().join("run")));
        layout.ensure().unwrap();
        let directory = UserDirectory::open(&layout.users_file()).unwrap();
        directory.adopt("alma", "Alma", None, true).unwrap();
        directory.invite("maren", "Maren", 3).unwrap();
        let answer = status_json(&layout, &directory).unwrap();
        let handles: Vec<&str> = answer["people"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|p| p["handle"].as_str())
            .collect();
        // `maren` was only invited: nothing of hers exists to back up.
        assert_eq!(handles, ["alma"]);
        // Nothing written down yet reads as no attempt, not as an error.
        assert!(answer["people"][0]["lastSuccess"].is_null());
        assert!(answer["people"][0]["lastError"].is_null());
    }
}
