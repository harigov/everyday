//! Installing the extension and asking GNOME Shell about it.
//!
//! Over D-Bus first (`org.gnome.Shell.Extensions` on the session bus, the
//! interface the Extensions app uses), because the running Shell is the only
//! one that knows whether the extension is actually loaded. The settings
//! (`org.gnome.shell enabled-extensions`, through the `gsettings` command so
//! no GSettings binding is linked for two keys) are the fallback: for an
//! extension the Shell has not discovered yet -- a fresh install on Wayland,
//! until the next login -- and for a session bus with no Shell on it.

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::Duration;

use jatayu_service::error::{CommandError, CommandResult};
use zbus::zvariant::OwnedValue;

/// The app id is `app.jatayu.Jatayu`; the browser extension's Gecko id
/// is the same string as this.
pub const UUID: &str = "screentime@jatayu.app";

/// Heard from within this long is "active".
pub const ACTIVE_WITHIN_SECS: i64 = 120;

const BUS: &str = "org.gnome.Shell.Extensions";
const PATH: &str = "/org/gnome/Shell/Extensions";
const INTERFACE: &str = "org.gnome.Shell.Extensions";
const SCHEMA: &str = "org.gnome.shell";
/// A Shell that does not answer in this long is treated as absent.
const DBUS_TIMEOUT: Duration = Duration::from_secs(3);
/// `ExtensionState.ACTIVE` (`ENABLED` before GNOME 45; the same number).
const STATE_ACTIVE: f64 = 1.0;

pub(super) const METADATA: &str =
    include_str!("../../../../../extensions/gnome/screentime@jatayu.app/metadata.json");
const EXTENSION_JS: &str =
    include_str!("../../../../../extensions/gnome/screentime@jatayu.app/extension.js");

/// `$XDG_DATA_HOME/gnome-shell/extensions`, where the Shell looks for a
/// user's own extensions.
pub fn extensions_dir() -> Option<PathBuf> {
    let data = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| {
            std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local").join("share"))
        })?;
    Some(data.join("gnome-shell").join("extensions"))
}

pub fn installed() -> bool {
    extensions_dir().is_some_and(|dir| dir.join(UUID).is_dir())
}

/// Copy the extension compiled into this binary over whatever is there:
/// installing again is also how it is updated.
pub fn write_files() -> CommandResult<PathBuf> {
    let dir = extensions_dir()
        .ok_or_else(|| CommandError::new("io", "no home directory to install the extension into"))?
        .join(UUID);
    std::fs::create_dir_all(&dir)
        .map_err(|e| CommandError::new("io", format!("{}: {e}", dir.display())))?;
    for (name, text) in [("metadata.json", METADATA), ("extension.js", EXTENSION_JS)] {
        jatayu_core::fsutil::write_atomic(
            &dir.join(name),
            text.as_bytes(),
            &jatayu_core::fsutil::unique_tag(),
        )
        .map_err(|e| CommandError::new("io", e.to_string()))?;
    }
    Ok(dir)
}

/// What the running Shell says about the extension.
pub struct ShellInfo {
    /// The Shell has discovered it (it has been there since login).
    pub known: bool,
    pub enabled: bool,
    /// Why it failed to load, if it did.
    pub error: String,
}

async fn proxy() -> zbus::Result<zbus::Proxy<'static>> {
    let connection = zbus::Connection::session().await?;
    zbus::Proxy::new(&connection, BUS, PATH, INTERFACE).await
}

/// `None` when there is no Shell to ask.
pub async fn shell_info() -> Option<ShellInfo> {
    let ask = async {
        let proxy = proxy().await?;
        let info: HashMap<String, OwnedValue> = proxy.call("GetExtensionInfo", &(UUID,)).await?;
        Ok::<_, zbus::Error>(info)
    };
    let info = match tokio::time::timeout(DBUS_TIMEOUT, ask).await {
        Ok(Ok(info)) => info,
        Ok(Err(e)) => {
            tracing::debug!(error = %e, "screentime: GNOME Shell did not answer GetExtensionInfo");
            return None;
        }
        Err(_) => return None,
    };
    // An extension the Shell has not discovered serializes to nothing.
    let known = info.contains_key("uuid") || info.contains_key("state");
    let state = info.get("state").and_then(|v| f64::try_from(v).ok());
    let enabled = info
        .get("enabled")
        .and_then(|v| bool::try_from(v).ok())
        .unwrap_or(state == Some(STATE_ACTIVE));
    let error = info.get("error").and_then(|v| <&str>::try_from(v).ok()).unwrap_or("").to_string();
    Some(ShellInfo { known, enabled, error })
}

/// `Some(true)` when the running Shell enabled it; `Some(false)` when it
/// refused (it has not discovered the extension yet); `None` when there
/// is no Shell to ask.
pub async fn enable_over_dbus() -> Option<bool> {
    let ask = async {
        let proxy = proxy().await?;
        let enabled: bool = proxy.call("EnableExtension", &(UUID,)).await?;
        Ok::<_, zbus::Error>(enabled)
    };
    match tokio::time::timeout(DBUS_TIMEOUT, ask).await {
        Ok(Ok(enabled)) => Some(enabled),
        Ok(Err(e)) => {
            tracing::debug!(error = %e, "screentime: GNOME Shell did not answer EnableExtension");
            None
        }
        Err(_) => None,
    }
}

/// Has the person switched every user extension off? Ours too, then;
/// it is theirs to switch back on, not this application's.
pub(super) async fn user_extensions_off() -> bool {
    blocking(|| gsettings(&["get", SCHEMA, "disable-user-extensions"]))
        .await
        .is_ok_and(|v| v == "true")
}

/// Is it in `enabled-extensions`? `None` when that cannot be read.
pub async fn listed_in_gsettings() -> Option<bool> {
    blocking(|| gsettings(&["get", SCHEMA, "enabled-extensions"]))
        .await
        .ok()
        .map(|text| parse_strv(&text).iter().any(|uuid| uuid == UUID))
}

/// List it in `enabled-extensions` (and out of `disabled-extensions`,
/// which wins over it), so the next login discovers it switched on.
pub async fn enable_in_gsettings() -> Result<(), String> {
    blocking(|| {
        let mut enabled = parse_strv(&gsettings(&["get", SCHEMA, "enabled-extensions"])?);
        if !enabled.iter().any(|uuid| uuid == UUID) {
            enabled.push(UUID.to_string());
            let value = format_strv(&enabled);
            gsettings(&["set", SCHEMA, "enabled-extensions", value.as_str()])?;
        }
        if let Ok(text) = gsettings(&["get", SCHEMA, "disabled-extensions"]) {
            let disabled = parse_strv(&text);
            if disabled.iter().any(|uuid| uuid == UUID) {
                let kept: Vec<String> = disabled.into_iter().filter(|uuid| uuid != UUID).collect();
                let value = format_strv(&kept);
                gsettings(&["set", SCHEMA, "disabled-extensions", value.as_str()])?;
            }
        }
        // `disable-user-extensions` is left alone even when it is on:
        // it switches off every extension the person installed, and
        // turning it back off for ours would turn all of theirs back on
        // too. Status says so instead (see `user_extensions_off`).
        Ok(())
    })
    .await
}

async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(f).await.map_err(|e| e.to_string())?
}

fn gsettings(args: &[&str]) -> Result<String, String> {
    let output = std::process::Command::new("gsettings")
        .args(args)
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|e| format!("gsettings: {e}"))?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
    } else {
        Err(format!(
            "gsettings {}: {}",
            args.join(" "),
            String::from_utf8_lossy(&output.stderr).trim()
        ))
    }
}

/// A GVariant string array as `gsettings get` prints it: `['a', 'b']`,
/// or `@as []` when empty. Extension uuids hold no quotes or commas.
pub fn parse_strv(text: &str) -> Vec<String> {
    let text = text.trim();
    let text = text.strip_prefix("@as").unwrap_or(text).trim();
    let inner = text.strip_prefix('[').and_then(|t| t.strip_suffix(']')).unwrap_or("");
    inner
        .split(',')
        .map(|item| item.trim().trim_matches(|c| c == '\'' || c == '"').to_string())
        .filter(|item| !item.is_empty())
        .collect()
}

pub fn format_strv(items: &[String]) -> String {
    let quoted: Vec<String> = items.iter().map(|item| format!("'{item}'")).collect();
    format!("[{}]", quoted.join(", "))
}
