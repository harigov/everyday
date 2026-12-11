//! The tokens in a private file on a phone: Android. See the parent module's
//! doc, "Android".

use super::{refuse_under_test, server_of};
use jatayu_server::client::Connection;
use jatayu_service::error::{CommandError, CommandResult};

/// The tokens on a phone, by connection id: the module doc's "Android".
const TOKENS: &str = "tokens.json";

fn tokens() -> std::collections::BTreeMap<String, String> {
    std::fs::read_to_string(jatayu_vault::config_dir().join(TOKENS))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

fn write_tokens(tokens: &std::collections::BTreeMap<String, String>) -> CommandResult<()> {
    let dir = jatayu_vault::config_dir();
    jatayu_core::fsutil::create_private_dir(&dir)
        .map_err(|e| CommandError::new("io", format!("{}: {e}", dir.display())))?;
    let text =
        serde_json::to_string(tokens).map_err(|e| CommandError::new("internal", e.to_string()))?;
    jatayu_core::fsutil::write_atomic_private(&dir.join(TOKENS), text.as_bytes(), "tokens")
        .map_err(|e| CommandError::new("io", e.to_string()))
}

pub fn token(id: &str) -> CommandResult<String> {
    refuse_under_test()?;
    tokens().remove(id).ok_or_else(|| {
        CommandError::new("unauthorized", "the token for this connection is gone. Pair again.")
    })
}

pub(super) fn put_token(id: &str, token: &str) -> CommandResult<()> {
    refuse_under_test()?;
    let mut all = tokens();
    all.insert(id.to_string(), token.to_string());
    write_tokens(&all)
}

pub(super) fn delete_token(id: &str) {
    let mut all = tokens();
    if all.remove(id).is_some() {
        let _ = write_tokens(&all);
    }
}

/// Where the same key sits in a phone's tokens file.
fn unlock_slot(id: &str) -> String {
    format!("unlock:{id}")
}

/// Keep this device's half of `connection`'s vault key.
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
pub fn forget_unlock_key(connection: &Connection) {
    if jatayu_vault::under_test() {
        return;
    }
    let mut all = tokens();
    if all.remove(&unlock_slot(&connection.id)).is_some() {
        let _ = write_tokens(&all);
    }
}

/// Where the same token sits in a phone's tokens file.
fn admin_slot(connection: &Connection) -> String {
    format!("admin:{}", server_of(connection))
}

/// Keep the administrator's token for `connection`'s server.
pub fn put_admin_token(connection: &Connection, token: &str) -> CommandResult<()> {
    refuse_under_test()?;
    let mut all = tokens();
    all.insert(admin_slot(connection), token.to_string());
    write_tokens(&all)
}

/// The administrator's token for `connection`'s server, when this phone keeps one.
pub fn admin_token(connection: &Connection) -> Option<String> {
    if jatayu_vault::under_test() {
        return None;
    }
    tokens().remove(&admin_slot(connection)).filter(|token| !token.is_empty())
}

/// Forget the administrator's token for `connection`'s server.
pub fn forget_admin_token(connection: &Connection) {
    if jatayu_vault::under_test() {
        return;
    }
    let mut all = tokens();
    if all.remove(&admin_slot(connection)).is_some() {
        let _ = write_tokens(&all);
    }
}
