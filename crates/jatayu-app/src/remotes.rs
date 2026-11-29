//! Where a client remembers the servers it has paired with.
//!
//! Two halves, kept apart on purpose. The *connection* -- a host, a name, and
//! the certificate to pin -- goes in a file beside the application's other
//! settings, because it is configuration and losing it costs a re-pairing. The
//! *token* goes in the operating system's keychain, because it is a bearer
//! credential to an unlocked vault and a file in a home directory is readable
//! by anything running as that user.
//!
//! # When the keychain is not there
//!
//! A Linux session with no secret service, a container, a machine where the
//! user declined. The honest answer is to say so and refuse to connect rather
//! than quietly writing the token to a file the user thinks is settings: the
//! difference between "your token is in your keychain" and "your token is in
//! `~/.config`" is exactly the thing somebody choosing to self-host cares
//! about, and it must not be decided silently.
//!
//! # Android
//!
//! The keychain library reaches no store there. What the keychain buys on a
//! desktop -- a token no other program running as this user can read -- is
//! what Android gives every app's private storage: each app runs as a user of
//! its own, and its data directory is readable by that user alone. So on a
//! phone the token goes in a file there (`tokens.json`, beside
//! `remotes.json`), and nowhere a home directory would put it.

use jatayu_server::client::Connection;
use jatayu_service::error::{CommandError, CommandResult};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[cfg(not(target_os = "android"))]
/// The keychain entry every token is filed under.
const SERVICE: &str = "app.jatayu.Jatayu";

const FILE: &str = "remotes.json";

#[derive(Debug, Default, Serialize, Deserialize)]
struct File {
    #[serde(default)]
    connections: Vec<Connection>,
}

fn path() -> PathBuf {
    jatayu_vault::config_dir().join(FILE)
}

pub fn list() -> Vec<Connection> {
    std::fs::read_to_string(path())
        .ok()
        .and_then(|text| serde_json::from_str::<File>(&text).ok())
        .map(|f| f.connections)
        .unwrap_or_default()
}

fn write(connections: &[Connection]) -> CommandResult<()> {
    let path = path();
    if let Some(parent) = path.parent() {
        jatayu_core::fsutil::create_private_dir(parent)
            .map_err(|e| CommandError::new("io", format!("{}: {e}", parent.display())))?;
    }
    let text = serde_json::to_string_pretty(&File { connections: connections.to_vec() })
        .map_err(|e| CommandError::new("internal", e.to_string()))?;
    jatayu_core::fsutil::write_atomic(&path, text.as_bytes(), "remotes")
        .map_err(|e| CommandError::new("io", e.to_string()))
}

/// Record a pairing: the connection to a file, the token to the keychain.
///
/// The token first. A connection saved without one is a row in the picker that
/// cannot be used, and the reverse -- a token with nothing pointing at it -- is
/// merely an unused keychain entry.
pub fn remember(connection: &Connection, token: &str) -> CommandResult<()> {
    put_token(&connection.id, token)?;
    // Pairing again with a computer already paired -- the app set up anew, a
    // link carried over twice -- makes a new device there, with a new id,
    // and here a second row with no way to tell them apart. The new pairing
    // replaces the old one, token and all.
    let (stale, mut connections): (Vec<_>, Vec<_>) =
        list().into_iter().partition(|c| c.id == connection.id || same_server(c, connection));
    connections.push(connection.clone());
    write(&connections)?;
    if !jatayu_vault::under_test() {
        for old in stale.iter().filter(|c| c.id != connection.id) {
            delete_token(&old.id);
            // This device's half of that pairing's vault key goes with it:
            // the server dropped its half when the old device row went.
            forget_unlock_key(old);
        }
    }
    Ok(())
}

/// The same server: the same certificate, or, where nothing was pinned, the
/// same address. Not the vault's name as well: a pairing is with the
/// server, not with whichever vault it serves -- its device list and its
/// certificate are its installation's, kept beside its settings
/// (`jatayu_server::prepare`), so a token from the older row reaches the
/// very same server, whatever vault it holds now, and nothing is lost by
/// forgetting it. A vault renamed, or another served, keeps its row too.
///
/// On a server holding several people's vaults the pairing is with the
/// server *and the person*: a second person signing in on a shared laptop
/// is not the first one pairing again, and replacing the first's row would
/// delete their token (and their device key) for a server they still use. So
/// the sign-in name is part of the identity; on a personal server it is
/// empty on both sides and nothing changes.
fn same_server(a: &Connection, b: &Connection) -> bool {
    a.user == b.user && same_place(&a.host, &a.fingerprint, &b.host, &b.fingerprint)
}

fn same_place(host_a: &str, print_a: &str, host_b: &str, print_b: &str) -> bool {
    if print_a.is_empty() || print_b.is_empty() { host_a == host_b } else { print_a == print_b }
}

/// The device id this device holds on the server at `host` (pinned to
/// `fingerprint`, when the link had one) for `user`, if it has paired or
/// signed in there before. A sign-in sends it so the server can revoke that
/// row: `remember` drops the old token here, and nothing else would tell the
/// server the row is dead.
pub fn previous_device(host: &str, fingerprint: &str, user: &str) -> Option<String> {
    let user = user.trim().to_lowercase();
    list()
        .into_iter()
        .find(|c| c.user == user && same_place(&c.host, &c.fingerprint, host, fingerprint))
        .map(|c| c.id)
}

pub fn forget(id: &str) -> CommandResult<()> {
    let (gone, connections): (Vec<_>, Vec<_>) = list().into_iter().partition(|c| c.id == id);
    write(&connections)?;
    // Best-effort: the connection is gone from the picker either way, and a
    // token with nothing pointing at it cannot be used from here.
    if jatayu_vault::under_test() {
        return Ok(());
    }
    delete_token(id);
    // The device's half of the vault key too: it names the connection, so it
    // is found by the row that is going.
    for connection in &gone {
        forget_unlock_key(connection);
        // The administrator's token is the server's, not this pairing's: it goes
        // only with the last row that names the server, so forgetting one
        // person on a shared laptop does not cost another their access.
        if !server_still_paired(&connections, connection) {
            forget_admin_token(connection);
        }
    }
    // What the person chose about a copy of this connection's files is about
    // the connection; the files themselves are theirs and stay.
    #[cfg(desktop)]
    crate::mirror::settings::forget(id);
    Ok(())
}

#[cfg(not(target_os = "android"))]
fn delete_token(id: &str) {
    for service in std::iter::once(SERVICE).chain(former_services()) {
        if let Ok(entry) = keyring::Entry::new(service, id) {
            let _ = entry.delete_credential();
        }
    }
}

/// The keychain services a build under a former name filed its tokens
/// under -- its bundle id -- newest first.
#[cfg(not(target_os = "android"))]
fn former_services() -> impl Iterator<Item = &'static str> {
    jatayu_core::legacy::FORMERS.into_iter().map(|f| f.bundle_id).filter(|s| !s.is_empty())
}

#[cfg(not(target_os = "android"))]
pub fn token(id: &str) -> CommandResult<String> {
    refuse_under_test()?;
    let entry = keyring::Entry::new(SERVICE, id).map_err(keychain_unavailable)?;
    match entry.get_password() {
        Ok(token) => Ok(token),
        Err(keyring::Error::NoEntry) => carry_over(id).ok_or_else(|| {
            CommandError::new(
                "unauthorized",
                "the token for this connection is not in your keychain any more. Pair again.",
            )
        }),
        Err(other) => Err(keychain_unavailable(other)),
    }
}

/// A token a build under a former name (Karma Yoga, Every Day) filed under
/// its own service, filed again under this one, straight from whichever
/// name has it, newest first. Once the new entry is written, every former
/// name's entry for the connection goes: an older one beside a newer one is
/// the same pairing's, left by a rename that could not delete it.
#[cfg(not(target_os = "android"))]
fn carry_over(id: &str) -> Option<String> {
    let token = former_services().find_map(|service| {
        let entry = keyring::Entry::new(service, id).ok()?;
        entry.get_password().ok().filter(|t| !t.is_empty())
    })?;
    if put_token(id, &token).is_ok() {
        for service in former_services() {
            if let Ok(old) = keyring::Entry::new(service, id) {
                let _ = old.delete_credential();
            }
        }
    }
    Some(token)
}

#[cfg(not(target_os = "android"))]
fn put_token(id: &str, token: &str) -> CommandResult<()> {
    refuse_under_test()?;
    let entry = keyring::Entry::new(SERVICE, id).map_err(keychain_unavailable)?;
    entry.set_password(token).map_err(keychain_unavailable)
}

/// The tokens on a phone, by connection id: the module doc's "Android".
#[cfg(target_os = "android")]
const TOKENS: &str = "tokens.json";

#[cfg(target_os = "android")]
fn tokens() -> std::collections::BTreeMap<String, String> {
    std::fs::read_to_string(jatayu_vault::config_dir().join(TOKENS))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

#[cfg(target_os = "android")]
fn write_tokens(tokens: &std::collections::BTreeMap<String, String>) -> CommandResult<()> {
    let dir = jatayu_vault::config_dir();
    jatayu_core::fsutil::create_private_dir(&dir)
        .map_err(|e| CommandError::new("io", format!("{}: {e}", dir.display())))?;
    let text =
        serde_json::to_string(tokens).map_err(|e| CommandError::new("internal", e.to_string()))?;
    jatayu_core::fsutil::write_atomic_private(&dir.join(TOKENS), text.as_bytes(), "tokens")
        .map_err(|e| CommandError::new("io", e.to_string()))
}

#[cfg(target_os = "android")]
pub fn token(id: &str) -> CommandResult<String> {
    refuse_under_test()?;
    tokens().remove(id).ok_or_else(|| {
        CommandError::new("unauthorized", "the token for this connection is gone. Pair again.")
    })
}

#[cfg(target_os = "android")]
fn put_token(id: &str, token: &str) -> CommandResult<()> {
    refuse_under_test()?;
    let mut all = tokens();
    all.insert(id.to_string(), token.to_string());
    write_tokens(&all)
}

#[cfg(target_os = "android")]
fn delete_token(id: &str) {
    let mut all = tokens();
    if all.remove(id).is_some() {
        let _ = write_tokens(&all);
    }
}

/// A test does not reach this computer's keychain; see
/// [`jatayu_vault::under_test`].
fn refuse_under_test() -> CommandResult<()> {
    if jatayu_vault::under_test() {
        return Err(CommandError::new(
            "no_keychain",
            "a test may not use this computer's keychain",
        ));
    }
    Ok(())
}

#[cfg(not(target_os = "android"))]
fn keychain_unavailable(e: keyring::Error) -> CommandError {
    CommandError::new(
        "no_keychain",
        format!(
            "this computer's keychain could not be reached, and a token for another machine's \
             vault is not something to write into a settings file. ({e})"
        ),
    )
}

// ---- this device's half of the vault key ---------------------------------
//
// For a server that restarted: the device keeps a random key of its own in
// the keychain, the server keeps the vault's key wrapped under it, and the
// device sends its half back when it finds the vault locked. See
// `jatayu_core::vault::device_key`.
//
// Filed beside the token, under the same service, but in an account of its
// own -- `device-unlock:...` -- that cannot be a bare device id's, and so
// cannot collide with a token or with an autounlock `vault-key:` entry. The
// same rule as for the token holds: no keychain, no key; it is never written
// to a settings file. On a phone it goes in the private tokens file, under
// `unlock:<connection id>`.

/// The keychain account this device's half of `connection`'s vault key is
/// filed under: the server (its certificate, or its address where nothing was
/// pinned), the person on it, and this device's id there. All three, because
/// a laptop shared by two people holds two keys for one server, and a server
/// that is re-paired makes a new device id whose old key opens nothing.
#[cfg(not(target_os = "android"))]
fn unlock_account(connection: &Connection) -> String {
    let server =
        if connection.fingerprint.is_empty() { &connection.host } else { &connection.fingerprint };
    format!("device-unlock:{server}:{}:{}", connection.user, connection.id)
}

/// Where the same key sits in a phone's tokens file.
#[cfg(target_os = "android")]
fn unlock_slot(id: &str) -> String {
    format!("unlock:{id}")
}

/// Keep this device's half of `connection`'s vault key.
#[cfg(not(target_os = "android"))]
pub fn put_unlock_key(
    connection: &Connection,
    key: &jatayu_core::crypto::KeyText,
) -> CommandResult<()> {
    refuse_under_test()?;
    let entry =
        keyring::Entry::new(SERVICE, &unlock_account(connection)).map_err(keychain_unavailable)?;
    entry.set_password(key.as_str()).map_err(keychain_unavailable)
}

/// This device's half of `connection`'s vault key, when it keeps one. `None`
/// on any failure -- a keychain that does not answer is a device with no key,
/// and the lock screen is the safe thing to show for either.
#[cfg(not(target_os = "android"))]
pub fn unlock_key(connection: &Connection) -> Option<jatayu_core::crypto::KeyText> {
    if jatayu_vault::under_test() {
        return None;
    }
    keyring::Entry::new(SERVICE, &unlock_account(connection))
        .ok()?
        .get_password()
        .ok()
        .filter(|key| !key.is_empty())
        .map(jatayu_core::crypto::KeyText::new)
}

/// Forget this device's half of `connection`'s vault key.
#[cfg(not(target_os = "android"))]
pub fn forget_unlock_key(connection: &Connection) {
    if jatayu_vault::under_test() {
        return;
    }
    if let Ok(entry) = keyring::Entry::new(SERVICE, &unlock_account(connection)) {
        let _ = entry.delete_credential();
    }
}

/// Keep this device's half of `connection`'s vault key.
#[cfg(target_os = "android")]
pub fn put_unlock_key(
    connection: &Connection,
    key: &jatayu_core::crypto::KeyText,
) -> CommandResult<()> {
    refuse_under_test()?;
    let mut all = tokens();
    all.insert(unlock_slot(&connection.id), key.as_str().to_string());
    write_tokens(&all)
}

/// This device's half of `connection`'s vault key, when it keeps one.
#[cfg(target_os = "android")]
pub fn unlock_key(connection: &Connection) -> Option<jatayu_core::crypto::KeyText> {
    if jatayu_vault::under_test() {
        return None;
    }
    tokens()
        .remove(&unlock_slot(&connection.id))
        .filter(|key| !key.is_empty())
        .map(jatayu_core::crypto::KeyText::new)
}

/// Forget this device's half of `connection`'s vault key.
#[cfg(target_os = "android")]
pub fn forget_unlock_key(connection: &Connection) {
    if jatayu_vault::under_test() {
        return;
    }
    let mut all = tokens();
    if all.remove(&unlock_slot(&connection.id)).is_some() {
        let _ = write_tokens(&all);
    }
}

/// Whether this device keeps a half of `connection`'s vault key.
pub fn has_unlock_key(connection: &Connection) -> bool {
    unlock_key(connection).is_some()
}

// ---- the administrator's token --------------------------------------------------
//
// On a server holding several people's vaults the administrator may use the
// Server page of Settings from a person's own connection, by pasting a token
// `jatayu admin token` printed on the server. The token is a bearer credential
// to every administrator's route, so it is kept as the device token is: in the
// keychain, never in a settings file, never in the webview after it has been
// pasted. It is filed under the *server* -- its certificate, or its address where
// nothing was pinned -- and not under a connection id or a person, because it
// belongs to the server's administration: two people on one laptop share it, and
// forgetting one of them keeps it ([`forget`]).
//
// An account of its own, `admin-token:...`, that cannot be a bare device id's,
// `vault-key:...` or `device-unlock:...`. On a phone it goes in the private tokens
// file under `admin:<server>`.

/// The server `connection` is to: the certificate it pinned, or where nothing
/// was pinned, its address.
fn server_of(connection: &Connection) -> &str {
    if connection.fingerprint.is_empty() { &connection.host } else { &connection.fingerprint }
}

/// Whether some row in `remaining` is still paired with `gone`'s server.
fn server_still_paired(remaining: &[Connection], gone: &Connection) -> bool {
    remaining.iter().any(|c| server_of(c) == server_of(gone))
}

/// The keychain account `connection`'s server's administrator token is filed
/// under.
#[cfg_attr(mobile, allow(dead_code))] // The admin page is the desktop's.
fn admin_account(connection: &Connection) -> String {
    format!("admin-token:{}", server_of(connection))
}

/// Where the same token sits in a phone's tokens file.
#[cfg(target_os = "android")]
fn admin_slot(connection: &Connection) -> String {
    format!("admin:{}", server_of(connection))
}

/// Keep the administrator's token for `connection`'s server.
#[cfg(not(target_os = "android"))]
#[cfg_attr(mobile, allow(dead_code))] // The admin page is the desktop's.
pub fn put_admin_token(connection: &Connection, token: &str) -> CommandResult<()> {
    refuse_under_test()?;
    let entry =
        keyring::Entry::new(SERVICE, &admin_account(connection)).map_err(keychain_unavailable)?;
    entry.set_password(token).map_err(keychain_unavailable)
}

/// The administrator's token for `connection`'s server, when this computer
/// keeps one. `None` on any failure: a keychain that does not answer is a device
/// with no token.
#[cfg(not(target_os = "android"))]
#[cfg_attr(mobile, allow(dead_code))] // The admin page is the desktop's.
pub fn admin_token(connection: &Connection) -> Option<String> {
    if jatayu_vault::under_test() {
        return None;
    }
    keyring::Entry::new(SERVICE, &admin_account(connection))
        .ok()?
        .get_password()
        .ok()
        .filter(|token| !token.is_empty())
}

/// Forget the administrator's token for `connection`'s server.
#[cfg(not(target_os = "android"))]
pub fn forget_admin_token(connection: &Connection) {
    if jatayu_vault::under_test() {
        return;
    }
    if let Ok(entry) = keyring::Entry::new(SERVICE, &admin_account(connection)) {
        let _ = entry.delete_credential();
    }
}

/// Keep the administrator's token for `connection`'s server.
#[cfg(target_os = "android")]
#[cfg_attr(mobile, allow(dead_code))] // The admin page is the desktop's.
pub fn put_admin_token(connection: &Connection, token: &str) -> CommandResult<()> {
    refuse_under_test()?;
    let mut all = tokens();
    all.insert(admin_slot(connection), token.to_string());
    write_tokens(&all)
}

/// The administrator's token for `connection`'s server, when this phone keeps one.
#[cfg(target_os = "android")]
#[cfg_attr(mobile, allow(dead_code))] // The admin page is the desktop's.
pub fn admin_token(connection: &Connection) -> Option<String> {
    if jatayu_vault::under_test() {
        return None;
    }
    tokens().remove(&admin_slot(connection)).filter(|token| !token.is_empty())
}

/// Forget the administrator's token for `connection`'s server.
#[cfg(target_os = "android")]
pub fn forget_admin_token(connection: &Connection) {
    if jatayu_vault::under_test() {
        return;
    }
    let mut all = tokens();
    if all.remove(&admin_slot(connection)).is_some() {
        let _ = write_tokens(&all);
    }
}

/// Whether this device keeps an administrator's token for `connection`'s
/// server.
#[cfg_attr(mobile, allow(dead_code))] // The admin page is the desktop's.
pub fn has_admin_token(connection: &Connection) -> bool {
    admin_token(connection).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paired(id: &str, name: &str, host: &str, fingerprint: &str) -> Connection {
        Connection {
            id: id.into(),
            name: name.into(),
            host: host.into(),
            fingerprint: fingerprint.into(),
            cert_pem: String::new(),
            paired: jiff::Timestamp::UNIX_EPOCH,
            user: String::new(),
        }
    }

    #[test]
    fn pairing_the_same_server_again_is_the_same_pairing() {
        let first = paired("a", "Journal", "10.0.0.2:7397", "ab12");
        // A new device id, and the computer reached at another address.
        assert!(same_server(&first, &paired("b", "Journal", "100.64.0.9:7397", "ab12")));
        // The same server holding another vault: its device list is the
        // server's, so the older token would reach it all the same.
        assert!(same_server(&first, &paired("b", "Work", "10.0.0.2:7397", "ab12")));
        // Nothing pinned: the address is all there is to go by.
        assert!(same_server(
            &paired("a", "Journal", "10.0.0.2:7397", ""),
            &paired("b", "Journal", "10.0.0.2:7397", "")
        ));
    }

    #[cfg(not(target_os = "android"))]
    #[test]
    fn tokens_are_looked_for_under_every_former_name_newest_first() {
        let services: Vec<_> = former_services().collect();
        assert_eq!(services, ["app.karmayogi.KarmaYoga", "app.everyday.journal"]);
        assert!(!services.contains(&SERVICE));
    }

    #[test]
    fn another_person_on_the_same_server_is_another_pairing() {
        let mut first = paired("a", "Home", "10.0.0.2:7397", "ab12");
        first.user = "asha".into();
        let mut second = paired("b", "Home", "10.0.0.2:7397", "ab12");
        second.user = "ravi".into();
        // A shared laptop: signing in as Ravi must not replace Asha's row.
        assert!(!same_server(&first, &second));
        // The same person signing in again is the same pairing.
        second.user = "asha".into();
        assert!(same_server(&first, &second));
        // A personal pairing and a person's on one address are not the same.
        assert!(!same_server(&first, &paired("c", "Home", "10.0.0.2:7397", "ab12")));
    }

    #[cfg(not(target_os = "android"))]
    #[test]
    fn the_device_key_account_names_server_person_and_device() {
        let mut c = paired("dev1", "Home", "10.0.0.2:7397", "ab12");
        c.user = "asha".into();
        assert_eq!(unlock_account(&c), "device-unlock:ab12:asha:dev1");
        // Nothing pinned: the address stands in for the certificate.
        c.fingerprint.clear();
        assert_eq!(unlock_account(&c), "device-unlock:10.0.0.2:7397:asha:dev1");
        // Never the account a token or an autounlock key is filed under.
        assert_ne!(unlock_account(&c), c.id);
        assert!(!unlock_account(&c).starts_with("vault-key:"));
    }

    #[test]
    fn another_computer_is_another_pairing() {
        let first = paired("a", "Journal", "10.0.0.2:7397", "ab12");
        // Another computer whose vault has the default name too.
        assert!(!same_server(&first, &paired("b", "Journal", "10.0.0.3:7397", "cd34")));
        assert!(!same_server(
            &paired("a", "Journal", "10.0.0.2:7397", ""),
            &paired("b", "Journal", "10.0.0.3:7397", "")
        ));
    }

    #[test]
    fn the_admin_token_is_filed_under_the_server_and_not_a_person_or_a_device() {
        let mut asha = paired("dev1", "Home", "10.0.0.2:7397", "ab12");
        asha.user = "asha".into();
        let mut ravi = paired("dev2", "Home", "100.64.0.9:7397", "ab12");
        ravi.user = "ravi".into();
        // Two people on one laptop, reaching one server: one token.
        assert_eq!(admin_account(&asha), "admin-token:ab12");
        assert_eq!(admin_account(&asha), admin_account(&ravi));
        // Nothing pinned: the address stands in for the certificate.
        let unpinned = paired("dev3", "Home", "10.0.0.2:7397", "");
        assert_eq!(admin_account(&unpinned), "admin-token:10.0.0.2:7397");
        // Never the account a device token, a vault key or a device's half of one
        // is filed under.
        for other in [admin_account(&asha), admin_account(&unpinned)] {
            assert_ne!(other, asha.id);
            assert!(!other.starts_with("vault-key:"));
            assert!(!other.starts_with("device-unlock:"));
        }
    }

    #[test]
    fn forgetting_one_person_keeps_the_servers_token_until_the_last_row_goes() {
        let mut asha = paired("dev1", "Home", "10.0.0.2:7397", "ab12");
        asha.user = "asha".into();
        let mut ravi = paired("dev2", "Home", "10.0.0.2:7397", "ab12");
        ravi.user = "ravi".into();
        let elsewhere = paired("dev3", "Work", "10.0.0.9:7397", "cd34");
        // Ravi's row is still there when Asha's goes.
        assert!(server_still_paired(&[ravi.clone(), elsewhere.clone()], &asha));
        // Only another server's row is left.
        assert!(!server_still_paired(&[elsewhere], &ravi));
        assert!(!server_still_paired(&[], &ravi));
    }

    #[test]
    fn no_administrator_token_is_held_under_test() {
        let c = paired("dev1", "Home", "10.0.0.2:7397", "ab12");
        assert!(admin_token(&c).is_none());
        assert!(!has_admin_token(&c));
        assert_eq!(put_admin_token(&c, "x").unwrap_err().code, "no_keychain");
    }
}
