//! The vault itself: its lock, its password, its housekeeping.
//!
//! What is deliberately not here is opening a vault, creating one, and
//! choosing which one this session is about. Those decide what the service
//! *is* and belong to whatever owns the process -- see [`crate::service`].

use super::Nothing;
use crate::command;
use crate::ctx::Ctx;
use crate::error::{CommandError, CommandResult};
use crate::service::{Service, blocking};
use jatayu_core::VaultStatus;
use jatayu_core::profile::Profile;
use jatayu_core::store::StoreStats;
use serde::Deserialize;
use std::sync::Arc;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Unlock {
    pub password: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChangePassword {
    pub current: String,
    pub next: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResetWithRecovery {
    pub code: String,
    pub next: String,
}

/// A recovery code, as shown to the person once. Never logged and never
/// stored by the service: this answer is the only place it leaves the vault.
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecoveryIssued {
    pub code: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AutoLock {
    pub seconds: u64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveProfile {
    pub profile: Profile,
}

/// Who this vault belongs to.
///
/// Under `Journals` rather than `Agent`: the assistant reads it into every
/// prompt, and may change it when told to in chat (`update_profile`), but it
/// is not the assistant's -- a birthday is a calendar's business and a
/// location is the weather's, when either of those exists. See
/// `jatayu_core::profile` for why a fact that changes is a memory instead.
async fn profile(svc: Arc<Service>, _ctx: Ctx, _args: Nothing) -> CommandResult<Profile> {
    svc.on_vault(move |vault| vault.profile()).await
}

async fn save_profile(svc: Arc<Service>, _ctx: Ctx, args: SaveProfile) -> CommandResult<Profile> {
    let vault = svc.require()?;
    blocking(move || {
        vault.save_profile(&args.profile)?;
        // Read back rather than echoing what was sent: the vault stamps
        // `updated_at`, and a client that drew what it sent would show a
        // profile that had not been saved yet as though it had.
        Ok(vault.profile()?)
    })
    .await
}

async fn status(svc: Arc<Service>, _ctx: Ctx, _args: Nothing) -> CommandResult<VaultStatus> {
    let vault = svc.require()?;
    blocking(move || Ok(vault.status())).await
}

async fn unlock(svc: Arc<Service>, _ctx: Ctx, args: Unlock) -> CommandResult<VaultStatus> {
    let vault = svc.require()?;
    // One step with `svc.unlocked()` below, and never beside a lock: see
    // `Service::lock_gate`.
    let _gate = svc.lock_gate().await;
    let v = vault.clone();
    blocking(move || {
        v.unlock(Some(&args.password))?;
        // Typing the password is itself evidence the switch's own shortcut
        // -- the auto-unlock on startup -- did not already run, or ran and
        // failed (a keychain that could not be reached, say). Either way,
        // check now whether this machine still holds a working key for this
        // vault, so an idle timer that should be suspended is, without
        // waiting for a restart to notice. One blocking keychain read, on an
        // explicit unlock rather than the five-second poll loop -- see
        // `jatayu_vault::autounlock` and `Vault::seconds_until_forget_key`.
        v.set_key_in_keychain(jatayu_vault::autounlock::enabled(v.path()));
        Ok::<_, CommandError>(())
    })
    .await?;
    // Inline, as before: what it does is quick now that mail's index opens
    // in the background, and the tasks it starts announce themselves in an
    // order a reply that waited on another thread would no longer pin.
    svc.unlocked();
    // Answered here rather than from the blocking pool: it is two counts
    // now, and a reply that waited on another thread would let the tasks
    // `unlocked` just started announce themselves before it, in no fixed
    // order.
    Ok(vault.status())
}

/// Check a password without unlocking anything.
///
/// This is the other half of the split between a screen and a key. A client
/// that locked its own screen has not closed the vault -- the other windows
/// looking at it, and the assistant's scheduler, carried on -- so what it
/// needs on the way back in is proof of the person, not a second unlock.
///
/// It costs the same Argon2 derivation an unlock costs, deliberately, and
/// the server runs it behind the same rate limit for the same reason.
async fn verify_password(svc: Arc<Service>, _ctx: Ctx, args: Unlock) -> CommandResult<()> {
    let vault = svc.require()?;
    blocking(move || vault.verify_password(Some(&args.password)).map_err(CommandError::from)).await
}

async fn lock(svc: Arc<Service>, _ctx: Ctx, _args: Nothing) -> CommandResult<VaultStatus> {
    let vault = svc.require()?;
    // The key going and the session's tasks stopping are one step: an unlock
    // in between would leave a live key with nothing running.
    let _gate = svc.lock_gate().await;
    let status = blocking(move || {
        vault.lock();
        Ok(vault.status())
    })
    .await?;
    svc.locked().await;
    Ok(status)
}

async fn change_password(svc: Arc<Service>, _ctx: Ctx, args: ChangePassword) -> CommandResult<()> {
    jatayu_vault::validate_password(&args.next)?;
    let vault = svc.require()?;
    blocking(move || {
        vault.change_password(Some(&args.current), Some(&args.next)).map_err(CommandError::from)
    })
    .await
}

/// Recovery codes are the person's own: the assistant, running by itself,
/// has no business minting or spending one.
fn refuse_assistant(ctx: &Ctx) -> CommandResult<()> {
    if matches!(ctx.caller, crate::ctx::Caller::Assistant(_)) {
        return Err(CommandError::new(
            crate::error::codes::FORBIDDEN,
            "the recovery code can only be changed by you",
        ));
    }
    Ok(())
}

/// Mint a new recovery code, proving the password, and replace any old one.
async fn set_recovery_code(
    svc: Arc<Service>,
    ctx: Ctx,
    args: Unlock,
) -> CommandResult<RecoveryIssued> {
    refuse_assistant(&ctx)?;
    let vault = svc.require()?;
    blocking(move || {
        let code = vault.set_recovery(&args.password).map_err(CommandError::from)?;
        Ok(RecoveryIssued { code: code.display() })
    })
    .await
}

/// Take the recovery code away, proving the password.
async fn clear_recovery_code(svc: Arc<Service>, ctx: Ctx, args: Unlock) -> CommandResult<()> {
    refuse_assistant(&ctx)?;
    let vault = svc.require()?;
    blocking(move || vault.clear_recovery(&args.password).map_err(CommandError::from)).await
}

/// The forgotten-password path: the code opens the key, `next` becomes the
/// password, and a fresh code replaces the one just spent.
///
/// Works while the vault is locked -- that is the whole point of it -- and so
/// the server runs it behind the same rate limit as `unlock`. Answers the new
/// code; the vault is left locked, as a password change leaves it.
async fn reset_password_with_recovery(
    svc: Arc<Service>,
    ctx: Ctx,
    args: ResetWithRecovery,
) -> CommandResult<RecoveryIssued> {
    refuse_assistant(&ctx)?;
    jatayu_vault::validate_password(&args.next)?;
    let vault = svc.require()?;
    blocking(move || {
        let code = vault
            .reset_password_with_recovery(&args.code, &args.next)
            .map_err(CommandError::from)?;
        Ok(RecoveryIssued { code: code.display() })
    })
    .await
}

async fn set_auto_lock(svc: Arc<Service>, _ctx: Ctx, args: AutoLock) -> CommandResult<()> {
    svc.on_vault(move |vault| vault.set_auto_lock(args.seconds)).await
}

async fn set_forget_key(svc: Arc<Service>, _ctx: Ctx, args: AutoLock) -> CommandResult<()> {
    svc.on_vault(move |vault| vault.set_forget_key(args.seconds)).await
}

/// Defer the moment the key is dropped. Called on real interaction, so it
/// must be cheap.
///
/// Counted across every client: a vault being used from a phone is a vault
/// being used, and locking it out from under somebody because the machine
/// holding it has an idle keyboard would be a strange thing to do. Not
/// counted for the assistant, which is why [`crate::command::Command::invoke`]
/// calls this rather than the vault's own read and write paths.
async fn touch(svc: Arc<Service>, ctx: Ctx, _args: Nothing) -> CommandResult<()> {
    if let Some(v) = svc.get() {
        v.touch();
    }
    // A window's activity ping is the surest sign the owner is at the
    // application, which the assistant folds into the day's first and last sign
    // of them, and so is a paired desktop's (the person is at that copy of the
    // application, and its desk is the one background work should prefer
    // now). A paired device's is the phone. Anything else (the command line,
    // a socket) says nothing about where they are.
    match &ctx.caller {
        crate::ctx::Caller::Local | crate::ctx::Caller::Window(_) => {
            svc.saw_owner(jatayu_core::agent::proactive::Place::App);
        }
        crate::ctx::Caller::Desktop(id) => {
            svc.saw_owner(jatayu_core::agent::proactive::Place::App);
            svc.note_desk_used(id);
        }
        crate::ctx::Caller::Device(_) => {
            svc.saw_owner(jatayu_core::agent::proactive::Place::Remote);
            // And for the notices router: what reaches the desktop is not
            // pushed to a phone whose person is in the app on it.
            svc.phones.touched_at(svc.now());
        }
        _ => {}
    }
    Ok(())
}

/// True if the vault just dropped its key for idleness.
///
/// Named for what it used to do. What it polls now is the *key* timeout, not
/// the screen one: a client's screen is its own business and is timed on its
/// own clock, and the vault behind it is shared. The name stays because
/// renaming it is a wire change that buys nothing.
///
/// A local window polls this. A remote client does not: it is told by the
/// `lockState` event instead, because a poll every few seconds is free over an
/// IPC bridge and is a round trip over a network. The assistant's scheduler
/// polls it too, so a machine serving a vault with no window attached still
/// honours the timeout.
async fn poll_auto_lock(svc: Arc<Service>, _ctx: Ctx, _args: Nothing) -> CommandResult<bool> {
    let _gate = svc.lock_gate().await;
    let locked = svc.get().is_some_and(|v| v.forget_key_if_idle());
    if locked {
        svc.locked().await;
    }
    Ok(locked)
}

async fn vault_stats(svc: Arc<Service>, _ctx: Ctx, _args: Nothing) -> CommandResult<StoreStats> {
    svc.on_vault(move |vault| vault.stats()).await
}

async fn collect_garbage(svc: Arc<Service>, _ctx: Ctx, _args: Nothing) -> CommandResult<u64> {
    svc.on_vault(move |vault| vault.collect_garbage(jatayu_core::store::GC_GRACE)).await
}

/// Push pending writes to durable storage.
///
/// Its caller is whoever is about to stop: the shell's close handshake, or a
/// server being shut down. Best-effort by nature -- the data is committed
/// either way, and a checkpoint that fails is not a reason to refuse to quit.
async fn flush(svc: Arc<Service>, _ctx: Ctx, _args: Nothing) -> CommandResult<()> {
    let vault = svc.require()?;
    blocking(move || {
        let _ = vault.flush();
        Ok(())
    })
    .await
}

pub static COMMANDS: &[crate::command::Command] = &[
    command! {
        name: "status", scope: Journals, effect: Read,
        args: Nothing, returns: "VaultStatus", signature: &[],
        run: status,
    },
    command! {
        name: "unlock", scope: Journals, effect: Write,
        args: Unlock, returns: "VaultStatus",
        signature: &[("password", "string", true)],
        run: unlock,
    },
    command! {
        name: "verify_password", scope: Journals, effect: Write,
        args: Unlock, returns: "void",
        signature: &[("password", "string", true)],
        run: verify_password,
    },
    command! {
        name: "lock", scope: Journals, effect: Write,
        args: Nothing, returns: "VaultStatus", signature: &[],
        run: lock,
    },
    command! {
        name: "change_password", scope: Journals, effect: Write,
        change: Settings / Updated,
        args: ChangePassword, returns: "void",
        signature: &[("current", "string", true), ("next", "string", true)],
        run: change_password,
    },
    command! {
        name: "set_recovery_code", scope: Journals, effect: Write,
        change: Settings / Updated,
        args: Unlock, returns: "RecoveryIssued",
        signature: &[("password", "string", true)],
        run: set_recovery_code,
    },
    command! {
        name: "clear_recovery_code", scope: Journals, effect: Write,
        change: Settings / Updated,
        args: Unlock, returns: "void",
        signature: &[("password", "string", true)],
        run: clear_recovery_code,
    },
    command! {
        name: "reset_password_with_recovery", scope: Journals, effect: Write,
        change: Settings / Updated,
        args: ResetWithRecovery, returns: "RecoveryIssued",
        signature: &[("code", "string", true), ("next", "string", true)],
        run: reset_password_with_recovery,
    },
    command! {
        name: "set_auto_lock", scope: Journals, effect: Write,
        change: Settings / Updated,
        args: AutoLock, returns: "void",
        signature: &[("seconds", "number", true)],
        run: set_auto_lock,
    },
    command! {
        name: "set_forget_key", scope: Journals, effect: Write,
        change: Settings / Updated,
        args: AutoLock, returns: "void",
        signature: &[("seconds", "number", true)],
        run: set_forget_key,
    },
    command! {
        name: "touch", scope: Journals, effect: Write,
        args: Nothing, returns: "void", signature: &[],
        run: touch,
    },
    command! {
        name: "poll_auto_lock", scope: Journals, effect: Write,
        args: Nothing, returns: "boolean", signature: &[],
        run: poll_auto_lock,
    },
    command! {
        name: "profile", scope: Journals, effect: Read,
        args: Nothing, returns: "Profile", signature: &[],
        run: profile,
    },
    command! {
        name: "save_profile", scope: Journals, effect: Write,
        change: Settings / Updated,
        args: SaveProfile, returns: "Profile",
        signature: &[("profile", "Profile", true)],
        run: save_profile,
    },
    command! {
        name: "vault_stats", scope: Journals, effect: Read,
        args: Nothing, returns: "StoreStats", signature: &[],
        run: vault_stats,
    },
    command! {
        name: "collect_garbage", scope: Journals, effect: Destructive,
        args: Nothing, returns: "number", signature: &[],
        run: collect_garbage,
    },
    command! {
        name: "flush", scope: Journals, effect: Write,
        args: Nothing, returns: "void", signature: &[],
        run: flush,
    },
];

// ---- device unlock: the server's half -----------------------------------
//
// Not commands: they need the server's device registry, which holds the
// wrap beside the device's row, so `jatayu-server` intercepts the three
// calls (`enable_device_unlock`, `unlock_device`, `disable_device_unlock`)
// and calls these. See `jatayu_core::vault::device_key`.

/// Wrap this person's data key for `device_id`'s key, proving `password`.
///
/// The password is checked by the vault itself (it unwraps the key to wrap
/// it again), so a device cannot enrol on the strength of a session alone.
/// Nothing here is logged: not the password, not the device's key, not the
/// wrap.
pub async fn wrap_device_key(
    svc: &Arc<Service>,
    password: String,
    device_key_hex: String,
    user: String,
    device_id: String,
) -> CommandResult<jatayu_core::DeviceWrap> {
    let vault = svc.require()?;
    blocking(move || {
        vault
            .wrap_for_device(&password, &device_key_hex, &user, &device_id)
            .map_err(CommandError::from)
    })
    .await
}

/// Unlock with a device's key and the wrap the server kept for it, then
/// start everything an unlock starts -- as `unlock` does, without the
/// keychain.
///
/// No keychain on purpose: a multi-user server has none to ask, and a
/// personal one never calls this. A key the vault rejects is the device's
/// own copy being stale, which is not the same thing as a wrong password and
/// is told apart so the app can forget the key and ask once.
pub async fn unlock_with_device_wrap(
    svc: &Arc<Service>,
    wrap: jatayu_core::DeviceWrap,
    device_key_hex: String,
    user: String,
    device_id: String,
) -> CommandResult<VaultStatus> {
    let vault = svc.require()?;
    let _gate = svc.lock_gate().await;
    let v = vault.clone();
    blocking(move || {
        v.unlock_with_device_wrap(&wrap, &device_key_hex, &user, &device_id).map_err(|e| match e {
            jatayu_core::Error::Decrypt | jatayu_core::Error::BadPassword => CommandError::new(
                crate::error::codes::BAD_DEVICE_KEY,
                "this device's key no longer opens the vault; sign in with your password",
            ),
            other => CommandError::from(other),
        })
    })
    .await?;
    svc.unlocked();
    Ok(vault.status())
}
