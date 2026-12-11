//! GNOME's Shell extension, which is how screen time sees which app has focus
//! on Wayland: installing it, and asking the Shell about it. See [`super`] for
//! what each function is for; `none.rs` has the same ones for a system without.

use std::collections::BTreeMap;

use jatayu_focus::Backend;
use jatayu_service::Scope;
use jatayu_service::error::{CommandError, CommandResult};
use jiff::Timestamp;
use tauri::{AppHandle, Manager};

use super::{AppState, ExtensionStatus, GnomeConfig, ScreenTime, endpoint};

pub(super) mod gnome;

pub(super) async fn extension_status(
    backend: Backend,
    heard: &BTreeMap<String, Timestamp>,
) -> (Option<ExtensionStatus>, Option<String>) {
    let installed = gnome::installed();
    if backend != Backend::Gnome && !installed {
        return (None, None);
    }
    let active = heard.get("gnome").is_some_and(|at| {
        Timestamp::now().as_second() - at.as_second() <= gnome::ACTIVE_WITHIN_SECS
    });
    let shell = gnome::shell_info().await;
    let known = shell.as_ref().map(|s| s.known);
    let enabled = match &shell {
        Some(s) if s.known => s.enabled,
        _ => gnome::listed_in_gsettings().await.unwrap_or(false),
    };
    let mut note = shell.filter(|s| s.known && !s.error.is_empty()).map(|s| {
        format!("The GNOME Shell extension did not load: {}.", s.error.trim_end_matches('.'))
    });
    if installed && gnome::user_extensions_off().await {
        note = Some(
            "GNOME has every extension switched off (Extensions → Use Extensions), so the              Screen time one cannot run until that is on again."
                .into(),
        );
    }
    let status = ExtensionStatus {
        installed,
        enabled,
        active,
        needs_login: installed && enabled && known == Some(false),
    };
    (Some(status), note)
}

impl ScreenTime {
    /// Write the extension, give it a token, and switch it on.
    pub(super) async fn install_gnome(&self, app: &AppHandle) -> CommandResult<()> {
        let _guard = self.setup.lock().await;
        gnome::write_files()?;

        let registry = app.state::<AppState>().registry()?;
        let config = self.shared.config();
        let dir = jatayu_vault::config_dir();
        let (token, id) = registry.issue("GNOME Shell", vec![Scope::Heartbeats], false)?;
        let file = GnomeConfig {
            endpoint: endpoint(config.port),
            token,
            device: config.device.clone(),
            fingerprint: String::new(),
        };
        // The old token stays good until the new one is where the extension
        // will read it, so a failure here leaves it working as it was.
        if let Err(e) = file.save(&dir) {
            let _ = registry.revoke(&id);
            return Err(e);
        }
        if let Err(e) = self.update_config(|c| c.gnome_token_device = Some(id.clone())) {
            tracing::warn!(error = %e, "screentime: the GNOME extension's token works but is not remembered");
        }
        if let Some(old) = config.gnome_token_device.filter(|old| *old != id)
            && let Err(e) = registry.revoke(&old)
        {
            tracing::warn!(error = %e, "screentime: could not revoke the GNOME extension's old token");
        }

        // The running Shell enables an extension it knows at once. One it
        // has not seen -- the first install, on Wayland -- it will only
        // discover at the next login, and refuses; listing it in the
        // settings is what makes that login turn it on.
        if gnome::enable_over_dbus().await != Some(true) {
            gnome::enable_in_gsettings().await.map_err(|e| {
                CommandError::new("gnome", format!("could not enable the extension: {e}"))
            })?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::gnome;

    /// The extension's page and version are Cargo's own: the repository field
    /// is the one place the project's home is written.
    #[test]
    fn the_gnome_extension_names_this_project_and_version() {
        let meta: serde_json::Value = serde_json::from_str(gnome::METADATA).unwrap();
        assert_eq!(meta["url"], env!("CARGO_PKG_REPOSITORY"));
        assert_eq!(meta["version-name"], env!("CARGO_PKG_VERSION"));
    }

    #[test]
    fn gsettings_string_arrays_parse_and_print() {
        assert_eq!(gnome::parse_strv("@as []"), Vec::<String>::new());
        assert_eq!(
            gnome::parse_strv("['a@b', 'screentime@jatayu.app']\n"),
            vec!["a@b".to_string(), "screentime@jatayu.app".to_string()]
        );
        assert_eq!(gnome::format_strv(&["a@b".into(), "c@d".into()]), "['a@b', 'c@d']");
        assert_eq!(gnome::format_strv(&[]), "[]");
    }
}
