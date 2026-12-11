//! The tokens in the operating system's keychain: everywhere but Android. See
//! the parent module's doc.

use super::{refuse_under_test, server_of};
use jatayu_server::client::Connection;
use jatayu_service::error::{CommandError, CommandResult};

/// The keychain entry every token is filed under.
const SERVICE: &str = "app.jatayu.Jatayu";

pub(super) fn delete_token(id: &str) {
    if let Ok(entry) = ::keyring::Entry::new(SERVICE, id) {
        let _ = entry.delete_credential();
    }
}

pub fn token(id: &str) -> CommandResult<String> {
    refuse_under_test()?;
    let entry = ::keyring::Entry::new(SERVICE, id).map_err(keychain_unavailable)?;
    match entry.get_password() {
        Ok(token) => Ok(token),
        Err(::keyring::Error::NoEntry) => Err(CommandError::new(
            "unauthorized",
            "the token for this connection is not in your keychain any more. Pair again.",
        )),
        Err(other) => Err(keychain_unavailable(other)),
    }
}

pub(super) fn put_token(id: &str, token: &str) -> CommandResult<()> {
    refuse_under_test()?;
    let entry = ::keyring::Entry::new(SERVICE, id).map_err(keychain_unavailable)?;
    entry.set_password(token).map_err(keychain_unavailable)
}

fn keychain_unavailable(e: ::keyring::Error) -> CommandError {
    CommandError::new(
        "no_keychain",
        format!(
            "this computer's keychain could not be reached, and a token for another machine's \
             vault is not something to write into a settings file. ({e})"
        ),
    )
}

/// The keychain account this device's half of `connection`'s vault key is
/// filed under: the server (its certificate, or its address where nothing was
/// pinned), the person on it, and this device's id there. All three, because
/// a laptop shared by two people holds two keys for one server, and a server
/// that is re-paired makes a new device id whose old key opens nothing.
pub(super) fn unlock_account(connection: &Connection) -> String {
    let server =
        if connection.fingerprint.is_empty() { &connection.host } else { &connection.fingerprint };
    format!("device-unlock:{server}:{}:{}", connection.user, connection.id)
}

/// Keep this device's half of `connection`'s vault key.
pub fn put_unlock_key(
    connection: &Connection,
    key: &jatayu_core::crypto::KeyText,
) -> CommandResult<()> {
    refuse_under_test()?;
    let entry = ::keyring::Entry::new(SERVICE, &unlock_account(connection))
        .map_err(keychain_unavailable)?;
    entry.set_password(key.as_str()).map_err(keychain_unavailable)
}

/// This device's half of `connection`'s vault key, when it keeps one. `None`
/// on any failure -- a keychain that does not answer is a device with no key,
/// and the lock screen is the safe thing to show for either.
pub fn unlock_key(connection: &Connection) -> Option<jatayu_core::crypto::KeyText> {
    if jatayu_vault::under_test() {
        return None;
    }
    ::keyring::Entry::new(SERVICE, &unlock_account(connection))
        .ok()?
        .get_password()
        .ok()
        .filter(|key| !key.is_empty())
        .map(jatayu_core::crypto::KeyText::new)
}

/// Forget this device's half of `connection`'s vault key.
pub fn forget_unlock_key(connection: &Connection) {
    if jatayu_vault::under_test() {
        return;
    }
    if let Ok(entry) = ::keyring::Entry::new(SERVICE, &unlock_account(connection)) {
        let _ = entry.delete_credential();
    }
}

/// The keychain account `connection`'s server's administrator token is filed
/// under.
pub(super) fn admin_account(connection: &Connection) -> String {
    format!("admin-token:{}", server_of(connection))
}

/// Keep the administrator's token for `connection`'s server.
pub fn put_admin_token(connection: &Connection, token: &str) -> CommandResult<()> {
    refuse_under_test()?;
    let entry =
        ::keyring::Entry::new(SERVICE, &admin_account(connection)).map_err(keychain_unavailable)?;
    entry.set_password(token).map_err(keychain_unavailable)
}

/// The administrator's token for `connection`'s server, when this computer
/// keeps one. `None` on any failure: a keychain that does not answer is a device
/// with no token.
pub fn admin_token(connection: &Connection) -> Option<String> {
    if jatayu_vault::under_test() {
        return None;
    }
    ::keyring::Entry::new(SERVICE, &admin_account(connection))
        .ok()?
        .get_password()
        .ok()
        .filter(|token| !token.is_empty())
}

/// Forget the administrator's token for `connection`'s server.
pub fn forget_admin_token(connection: &Connection) {
    if jatayu_vault::under_test() {
        return;
    }
    if let Ok(entry) = ::keyring::Entry::new(SERVICE, &admin_account(connection)) {
        let _ = entry.delete_credential();
    }
}
