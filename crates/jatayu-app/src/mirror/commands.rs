//! What the settings page asks of the mirror: how it is doing, how it is set,
//! where its folder is, to sync now, and to go ahead with removals it held back.
//!
//! Commands of the shell's own, not the vault's: a folder on this computer is a
//! fact about *this* computer, and a vault on another one must never be the one
//! to name it. A window looking at a vault in this process has no mirror, and
//! each of these answers so (`unsupported`, or an "unavailable" status for the
//! read).

use super::settings::{self, MirrorSettings};
use super::{Mirror, MirrorStatus};
use crate::state::AppState;
use jatayu_service::blocking;
use jatayu_service::error::{CommandError, CommandResult, codes};
use std::path::PathBuf;
use std::sync::Arc;
use tauri::State;
use tauri_plugin_opener::OpenerExt;

/// The mirror of the connection this window is on, or why there is none.
fn this_mirror(state: &AppState) -> CommandResult<Arc<Mirror>> {
    state.mirror().ok_or_else(|| {
        CommandError::new(
            codes::UNSUPPORTED,
            "A copy of your files is kept for a vault on another computer. This window is \
             looking at a vault on this one, whose files are already here.",
        )
    })
}

/// How the mirror is doing. Answers an unavailable, switched-off status for a
/// window on a vault in this process, so the settings page can say so.
#[tauri::command]
pub async fn mirror_status(state: State<'_, AppState>) -> CommandResult<MirrorStatus> {
    Ok(state.mirror().map(|mirror| mirror.status()).unwrap_or_else(MirrorStatus::none))
}

/// Save how the mirror is set, and run a pass.
///
/// When it is being switched on, the folder is checked first: never a vault's
/// files folder, never another account's mirror, and a folder with things in it
/// only with `adopt_existing` -- everything in it will be uploaded, which is the
/// person's to agree to (the refusal is `confirm_required`, with the count in
/// its message). The folder is made if it is not there yet. Nothing is deleted
/// by changing a setting: a folder left out of the mirror, or a size limit, only
/// makes it stop looking at those files.
#[tauri::command]
pub async fn mirror_save_settings(
    state: State<'_, AppState>,
    settings: MirrorSettings,
    adopt_existing: bool,
) -> CommandResult<MirrorStatus> {
    let mirror = this_mirror(&state)?;
    let connection = mirror.connection().clone();
    let settings = settings::tidy(settings);
    if settings.enabled {
        let root = settings::root_of(&connection, &settings);
        let checked = connection.clone();
        blocking(move || {
            settings::validate_root(&root, &checked, adopt_existing)?;
            std::fs::create_dir_all(&root)
                .map_err(|e| CommandError::new(codes::IO, format!("{}: {e}", root.display())))
        })
        .await?;
    }
    let (id, kept) = (connection.id, settings);
    blocking(move || settings::save(&id, &kept)).await?;
    mirror.sync_now();
    Ok(mirror.status())
}

/// Ask for the folder to keep the mirror in. Answers its path, or `None` when the
/// dialog was dismissed.
#[tauri::command]
pub async fn mirror_pick_root(app: tauri::AppHandle) -> CommandResult<Option<String>> {
    Ok(crate::files::ask_folder(&app, "Choose a folder for a copy of your files")
        .await
        .map(|path| path.to_string_lossy().into_owned()))
}

/// Run a pass now, without waiting for things to settle.
#[tauri::command]
pub async fn mirror_sync_now(state: State<'_, AppState>) -> CommandResult<()> {
    this_mirror(&state)?.sync_now();
    Ok(())
}

/// Go ahead with the removals the last pass held back, because so many files
/// disappeared at once that it would not act without being told.
#[tauri::command]
pub async fn mirror_confirm_held_back(state: State<'_, AppState>) -> CommandResult<()> {
    this_mirror(&state)?.confirm_held_back();
    Ok(())
}

/// Show the mirror's folder in the system's file manager.
#[tauri::command]
pub async fn mirror_reveal(app: tauri::AppHandle, state: State<'_, AppState>) -> CommandResult<()> {
    let root = PathBuf::from(this_mirror(&state)?.status().root);
    // A call to the desktop's file manager, which on Linux is a D-Bus round
    // trip: not for the thread the window runs on (see `files::reveal_file`).
    blocking(move || {
        app.opener()
            .open_path(root.to_string_lossy().into_owned(), None::<&str>)
            .map_err(|e| CommandError::new(codes::IO, e.to_string()))
    })
    .await
}
