//! The shell's side of being a client.
//!
//! A [`Session`] is either a vault this process holds or a connection to one it
//! does not, and everything above this point takes whichever it is handed. That
//! is the claim the whole feature rests on: a remote client is the same
//! application, with its own window, its own tray and its own keyboard, and the
//! only thing that differs is which machine the commands run on.
//!
//! # The events task
//!
//! A connected client keeps one stream open and turns what arrives into the
//! same window events a local vault raises. It reconnects with backoff, and
//! after a few failures says so as a *condition* rather than a toast -- the
//! vault being unreachable is true until it is not, which is what
//! `Notices.svelte` is for.
//!
//! # What else a connection carries
//!
//! The stream's changes arrive stamped with where they were made, and the
//! server names this shell's own windows `"<device>#<window>"`
//! ([`localize_origin`] turns that back into what the interface compares
//! with). The lock state is kept as a flag the shell's gates read
//! ([`Remote::unlocked`]). A desktop paired as a desk also lends its desk to
//! the computer it is connected to (`jatayu_server::client::DeskOffer`), so
//! the assistant there can open a link here, ask a question on this panel and
//! type where this keyboard has focus. And files cross by upload and download
//! ([`Session::import_paths`], [`Session::download_file`],
//! [`Session::open_copy`]), since a path on this computer means nothing on
//! that one.

#[cfg(desktop)]
use jatayu_core::files::{FileEntry, FileOrigin};
#[cfg(desktop)]
use jatayu_core::id::FileId;
#[cfg(desktop)]
use jatayu_server::client::AdminClient;
use jatayu_server::client::{Connection, RemoteClient, ServerEvent};
use jatayu_service::error::{CommandError, CommandResult};
use jatayu_service::events::EventSink;
use jatayu_service::{Ctx, Service};
#[cfg(desktop)]
use std::path::{Path, PathBuf};
use std::sync::{Arc, Weak};
use std::time::Duration;

/// What this window is looking at.
pub enum Session {
    /// A vault in this process.
    Local(Arc<Service>),
    /// A vault on another machine.
    Remote(Arc<Remote>),
}

/// Where a file being added should go, as the interface asked. All of it
/// optional: the service has a folder and a sealing rule for every origin, and
/// these only say otherwise.
#[cfg(desktop)]
#[derive(Debug, Clone, Default)]
pub struct Placement {
    /// Relative to the files folder; `None` is the top.
    pub dir: Option<String>,
    pub origin: Option<FileOrigin>,
    pub encrypted: Option<bool>,
}

/// A connection, and the task watching it.
pub struct Remote {
    pub client: Arc<RemoteClient>,
    /// Cancels the events task when the session is replaced.
    stop: tokio::sync::watch::Sender<bool>,
    /// Whether the vault at the other end is unlocked, as its event stream
    /// last said -- `false` until it says otherwise, so a gate that asks
    /// before the first word fails closed. See [`Remote::unlocked`].
    unlocked: std::sync::atomic::AtomicBool,
    /// The administrator's client for this connection's server, built from the
    /// token this device holds the first time it is asked for and dropped with
    /// the connection (or when the token is forgotten). The token itself stays
    /// in the keychain; the page never has it. See [`Remote::admin`].
    #[cfg(desktop)]
    admin: std::sync::Mutex<Option<Arc<AdminClient>>>,
}

impl Drop for Remote {
    fn drop(&mut self) {
        let _ = self.stop.send(true);
        self.client.clear_cache();
        // The connection is over: so are the copies of its files made to open.
        copies::wipe(&self.client.connection().id);
    }
}

/// How long to wait before trying the stream again, and how far that grows.
const RECONNECT_MIN: Duration = Duration::from_secs(1);
const RECONNECT_MAX: Duration = Duration::from_secs(30);

/// Failures in a row before the window is told the vault is unreachable.
///
/// Not the first one. A laptop closing its lid, a phone changing cell, a
/// Tailscale route settling -- all of those drop a stream and all of them come
/// back within a second, and a banner for each would be a banner most of the
/// time.
const QUIET_FAILURES: u32 = 3;

/// This loop's own schedule, as a [`jatayu_service::retry::RetryPolicy`]
/// -- capped exponential backoff, unjittered (unlike the supervisor's own;
/// see [`RetryPolicy::exponential`](jatayu_service::retry::RetryPolicy::exponential)'s
/// doc for why jitter exists there and not here: one desktop client
/// reconnecting to one server is not the stampede a jittered schedule
/// guards against), and no give-up -- only the session being replaced ends
/// [`Remote::start`]'s loop, never this schedule. Phase 9.3 of
/// `docs/plans/architecture-refactor.md`'s fifth schedule, brought in once
/// `RetryPolicy` went `pub` for exactly this (see that type's own doc).
fn remote_reconnect() -> jatayu_service::retry::RetryPolicy {
    jatayu_service::retry::RetryPolicy::exponential(RECONNECT_MIN, RECONNECT_MAX, false, None)
}

/// The delay to wait once `failures` attempts in a row have failed --
/// `failures` is 1-indexed the way [`Remote::start`]'s loop counts it: the
/// value passed is the count *after* the failure this delay is waited out
/// for, so `reconnect_delay(1)` is what the loop waits after the very first
/// one.
///
/// Named and pulled out of the loop, rather than a `delay` variable doubled
/// in place, so it can be pinned in `tests` below -- see that test's own
/// doc for why.
fn reconnect_delay(failures: u32) -> Duration {
    remote_reconnect().delay_for(failures)
}

/// Whether the `failures`th failure in a row is the one that should finally
/// tell the user the vault is unreachable -- see `QUIET_FAILURES`'s own doc
/// for why not the first, and `told` is what stops this firing twice for the
/// same bad streak. [`Remote::start`] resets `told` to `false` the moment a
/// reconnect succeeds, so the same threshold warns again on a later,
/// unrelated streak -- see the pinning test in `tests` below.
fn should_warn(failures: u32, told: bool) -> bool {
    failures >= QUIET_FAILURES && !told
}

/// What a connection's origin means in this shell's own scheme: the one the
/// interface compares a change's `origin` with its own to decide whether to
/// reload.
///
/// - `"<me>#<window>"` is this shell's own window (`"local"`, `"window:app-todo"`
///   ...), as the server stamped it from the window header: `"<window>"`.
/// - `"local"` and `"window:*"` from the server are the *server's* own windows
///   -- when that is a desktop app too -- and must not equal ours, or the main
///   window would take the host's writes for its own and not reload: `"host:..."`.
/// - Everything else (other devices, `"socket"`, `"assistant"`, web sessions)
///   is unchanged, as is no origin.
pub(crate) fn localize_origin(me: &str, origin: Option<String>) -> Option<String> {
    let origin = origin?;
    if !me.is_empty()
        && let Some(window) = origin.strip_prefix(me).and_then(|rest| rest.strip_prefix('#'))
        && !window.is_empty()
    {
        return Some(window.to_string());
    }
    if origin == "local" || origin.starts_with("window:") {
        return Some(format!("host:{origin}"));
    }
    Some(origin)
}

impl Remote {
    /// Connect, and start listening for what the server says.
    ///
    /// `app` is for the desk this desktop lends the computer it connects to;
    /// a phone has none to lend.
    pub fn start(
        client: RemoteClient,
        sink: Arc<dyn EventSink>,
        app: &tauri::AppHandle,
    ) -> Arc<Self> {
        let client = Arc::new(client);
        let (stop, mut rx) = tokio::sync::watch::channel(false);
        let desk_stop = stop.subscribe();
        let remote = Arc::new(Self {
            client: client.clone(),
            stop,
            unlocked: std::sync::atomic::AtomicBool::new(false),
            #[cfg(desktop)]
            admin: std::sync::Mutex::new(None),
        });
        // The device's id is what the server prefixes this shell's windows'
        // origins with.
        let me = client.connection().id.clone();
        let weak = Arc::downgrade(&remote);

        #[cfg(desktop)]
        {
            let offer = desk_offer(app);
            let client = client.clone();
            // In the runtime, because starting the link spawns on it.
            tauri::async_runtime::spawn(async move {
                // Detached: the link ends when `desk_stop` turns true, with the session.
                drop(client.start_desk_link(offer, desk_stop));
            });
        }
        #[cfg(mobile)]
        let _ = (app, desk_stop);

        tauri::async_runtime::spawn(async move {
            let mut failures = 0u32;
            let mut told = false;
            // What the other end says about its lock, now: the stream only
            // says when it *changes*.
            seed_unlocked(&weak, &client).await;
            loop {
                if *rx.borrow() {
                    return;
                }
                let sink_for_stream = sink.clone();
                let cache_owner = client.clone();
                let lock_owner = weak.clone();
                let me = me.clone();
                let stream = client.events(move |event| match event {
                    ServerEvent::Notify(notification) => sink_for_stream.notify(notification),
                    ServerEvent::Changed(mut change) => {
                        change.origin = localize_origin(&me, change.origin.take());
                        // A file changed by anybody but the mirror asks it
                        // for a pass. See `mirror::on_change`.
                        #[cfg(desktop)]
                        crate::mirror::on_change(&me, &change);
                        sink_for_stream.changed(change)
                    }
                    ServerEvent::LockState { locked } => {
                        if let Some(remote) = lock_owner.upgrade() {
                            remote.set_unlocked(!locked);
                        }
                        // A mirror waiting on the lock can go now.
                        #[cfg(desktop)]
                        if !locked {
                            crate::mirror::on_unlocked(&me);
                        }
                        if locked {
                            // Every cached byte belongs to a vault that is no
                            // longer open. This is the one place a client holds
                            // plaintext, and the lock screen must mean it holds
                            // none -- the pictures and blobs in memory, and the
                            // copies of files made to open in other programs.
                            cache_owner.clear_cache();
                            copies::wipe(&cache_owner.connection().id);
                        }
                        sink_for_stream.lock_state(locked);
                    }
                    ServerEvent::MeetingOffer(offer) => sink_for_stream.meeting_offer(offer),
                    ServerEvent::Ring(ring) => sink_for_stream.ring(ring),
                });

                // Raced against the stop signal, not merely checked before it.
                //
                // The stream is a request with a day-long timeout, so awaiting
                // it on its own means a session that has been replaced keeps
                // pumping another machine's events into this window until that
                // day is up -- lists reloading for a vault nobody is looking
                // at, and a lock screen appearing over a local one.
                let outcome = tokio::select! {
                    outcome = stream => outcome,
                    _ = rx.changed() => return,
                };
                if *rx.borrow() {
                    return;
                }

                // Both endings are the same thing from here. `Ok` means the
                // request succeeded and the body later finished, which for a
                // stream that is meant to stay open all day means the server
                // went away; `Err` means it never opened. Neither is
                // distinguishable from the other by anything this can see, so
                // both widen the delay.
                match &outcome {
                    Ok(()) => tracing::debug!("the event stream ended"),
                    Err(e) => tracing::debug!(error = %e, "the event stream failed"),
                }
                failures += 1;

                if should_warn(failures, told) {
                    told = true;
                    sink.notify(
                        jatayu_service::Notification::warning("Not connected")
                            .body(
                                "This vault is on another computer and it is not answering. \
                                 Your work is safe there; nothing can be saved until it is back.",
                            )
                            .for_user()
                            .key("remote:unreachable"),
                    );
                }

                tokio::select! {
                    _ = tokio::time::sleep(reconnect_delay(failures)) => {}
                    _ = rx.changed() => return,
                }

                // Whether the *next* attempt gets a fresh budget is decided by
                // whether it works, not by anything here. `hello` is a short
                // request against the same connection, so it answers quickly
                // either way, and a server that is back resets both the delay
                // and the banner -- which the old code could not do, because it
                // reset them only when `failures` was zero and nothing ever set
                // it back to zero.
                if client.reachable().await {
                    failures = 0;
                    // What was last heard, before asking again: a vault that
                    // was open when the stream dropped and is locked now is a
                    // server that restarted, and one the person had locked
                    // themselves is not -- see `settle_lock_after_outage`.
                    let had_open = weak.upgrade().is_some_and(|remote| remote.unlocked());
                    // It may have locked, or been unlocked, while nobody could
                    // hear: the stream said nothing about an outage.
                    settle_lock_after_outage(&weak, &client, &sink, had_open).await;
                    if told {
                        told = false;
                        sink.notify(
                            jatayu_service::Notification::new(
                                jatayu_service::Level::Success,
                                "Connected again",
                            )
                            .for_user()
                            .key("remote:unreachable"),
                        );
                    }
                }
            }
        });

        remote
    }
}

/// Ask the other end whether its vault is unlocked. `None` when it did not
/// answer.
async fn remote_unlocked(client: &RemoteClient) -> Option<bool> {
    let value = client.call(&Ctx::local(), "status", serde_json::json!({})).await.ok()?;
    Some(
        serde_json::from_value::<jatayu_core::VaultStatus>(value)
            .map(|status| status.unlocked)
            .unwrap_or(false),
    )
}

/// Ask the other end whether its vault is unlocked and remember the answer.
/// An answer that does not come leaves what was there: the stream's own
/// lock-state events keep it right from then on, and unknown is locked.
async fn seed_unlocked(remote: &Weak<Remote>, client: &RemoteClient) {
    let Some(unlocked) = remote_unlocked(client).await else {
        return;
    };
    if let Some(remote) = remote.upgrade() {
        remote.set_unlocked(unlocked);
    }
}

/// What came of sending the vault this device's half of its key.
#[derive(Debug)]
pub(crate) enum DeviceUnlock {
    /// The vault is open: it was, or this opened it.
    Open,
    /// This device keeps no half for the connection: nothing was sent.
    NoKey,
    /// The server refused the key -- it holds no wrapped key for this device,
    /// or the wrap no longer opens with this half -- so the half is forgotten
    /// and the lock screen is what is left.
    Refused,
    /// The request did not get through. The key is kept: a server that is
    /// not answering says nothing about whether it would have taken it.
    Unreachable,
}

/// Whether `code` is the server saying this device's half will never open
/// the vault, as against a request that merely did not work.
fn key_is_dead(code: &str) -> bool {
    use jatayu_service::error::codes;
    code == codes::NO_DEVICE_KEY || code == codes::BAD_DEVICE_KEY
}

/// This device's half of the connection's vault key, read off the async
/// workers: the keychain is a blocking call, and on Linux a D-Bus round trip.
async fn device_key(client: &RemoteClient) -> Option<jatayu_core::crypto::KeyText> {
    let connection = client.connection().clone();
    tauri::async_runtime::spawn_blocking(move || crate::remotes::unlock_key(&connection))
        .await
        .ok()
        .flatten()
}

/// Send `key` and say what came of it, forgetting it when the server says it
/// is no use. The key itself never reaches a log line.
async fn send_device_key(
    client: &RemoteClient,
    key: &jatayu_core::crypto::KeyText,
) -> DeviceUnlock {
    match client.unlock_device(&Ctx::local(), key.as_str()).await {
        Ok(status) if status.unlocked => DeviceUnlock::Open,
        // An answer that says it is still locked is no unlock; the key is
        // not at fault, so it stays.
        Ok(_) => DeviceUnlock::Unreachable,
        Err(e) if key_is_dead(&e.code) => {
            tracing::debug!(code = %e.code, "the server refused this device's key; forgetting it");
            let connection = client.connection().clone();
            let _ = tauri::async_runtime::spawn_blocking(move || {
                crate::remotes::forget_unlock_key(&connection)
            })
            .await;
            DeviceUnlock::Refused
        }
        Err(e) => {
            tracing::debug!(code = %e.code, "could not send this device's key; keeping it");
            DeviceUnlock::Unreachable
        }
    }
}

/// Open the vault with this device's half of its key, if the vault is
/// locked and the device has one. For a connection just made or resumed: the
/// server may have restarted while this device was away, and the person
/// should come back to an open vault, not a password prompt, when they said
/// that is what they want.
///
/// A vault that is open is left alone (no request is made), and so is a
/// device with no key -- that costs a keychain read and nothing else.
pub(crate) async fn open_with_device_key(client: &RemoteClient) -> DeviceUnlock {
    let Some(key) = device_key(client).await else {
        return DeviceUnlock::NoKey;
    };
    match remote_unlocked(client).await {
        Some(true) => DeviceUnlock::Open,
        Some(false) => send_device_key(client, &key).await,
        None => DeviceUnlock::Unreachable,
    }
}

/// The server answered again after an outage: learn whether its vault is
/// open, and open it with this device's key if it restarted.
///
/// Only a vault that was open when the stream dropped (`had_open`) and is
/// locked now is a restart. One the person locked -- or the idle timer did --
/// before the stream dropped is `had_open == false` and stays locked: the
/// key is for a server that lost its own, never for undoing a Lock. For the
/// same reason nothing here runs on a `LockState` event over a live stream.
///
/// A restart this device cannot undo -- no key, a refused one, a server still
/// not taking requests after a few tries -- puts up the lock screen and says
/// why, once for the outage.
async fn settle_lock_after_outage(
    remote: &Weak<Remote>,
    client: &RemoteClient,
    sink: &Arc<dyn EventSink>,
    had_open: bool,
) {
    seed_unlocked(remote, client).await;
    if !had_open || remote.upgrade().is_none_or(|remote| remote.unlocked()) {
        return;
    }

    let mut outcome = DeviceUnlock::NoKey;
    if let Some(key) = device_key(client).await {
        for attempt in 1..=3u32 {
            outcome = send_device_key(client, &key).await;
            if !matches!(outcome, DeviceUnlock::Unreachable) {
                break;
            }
            tokio::time::sleep(reconnect_delay(attempt)).await;
        }
    }
    let Some(this) = remote.upgrade() else { return };
    match outcome {
        DeviceUnlock::Open => {
            this.set_unlocked(true);
            // Nothing the window shows is stale -- the same vault, opened
            // again -- but it was not told, and what it does on hearing it
            // is reload.
            sink.lock_state(false);
        }
        _ => {
            // The vault is not open, and the window must say so: every
            // cached byte belongs to a vault that is not open (the same as a
            // `LockState` event does), and the lock screen is the way back.
            this.set_unlocked(false);
            client.clear_cache();
            copies::wipe(&client.connection().id);
            sink.lock_state(true);
            sink.notify(
                jatayu_service::Notification::warning(restarted_title(&client.connection().name))
                    .body("Unlock to resume mail, reminders and briefs.")
                    .for_user()
                    .key("remote:restarted"),
            );
        }
    }
}

/// The notice's title: which server came back locked.
fn restarted_title(name: &str) -> String {
    let name = name.trim();
    if name.is_empty() {
        "Jatayu restarted on the server".to_string()
    } else {
        format!("Jatayu restarted on {name}")
    }
}

/// This desktop's desk, panel, typist and presence, as lent to the computer
/// holding the vault.
///
/// The typist is a getter because it is the talk key's session's, which comes
/// and goes -- and is only ever offered to a conversation the talk key or the
/// wake word began (`crate::talk::current_typist` answers `None` otherwise).
#[cfg(desktop)]
fn desk_offer(app: &tauri::AppHandle) -> jatayu_server::client::DeskOffer {
    use jatayu_service::agent::Typist;
    let for_typist = app.clone();
    let typist: Arc<dyn Fn() -> Option<Arc<dyn Typist>> + Send + Sync> =
        Arc::new(move || crate::talk::current_typist(&for_typist));
    jatayu_server::client::DeskOffer {
        desk: Arc::new(crate::desk::AppDesk::new(app.clone())),
        asker: Some(Arc::new(crate::askcard::PanelAsker::new(app.clone()))),
        typist: Some(typist),
        presence: Some(Arc::new(crate::presence::DeskPresence::new(app))),
    }
}

impl Remote {
    /// Whether the vault at the other end is unlocked, as last heard.
    pub fn unlocked(&self) -> bool {
        self.unlocked.load(std::sync::atomic::Ordering::Acquire)
    }

    /// Record what the other end said about its lock.
    pub fn set_unlocked(&self, unlocked: bool) {
        self.unlocked.store(unlocked, std::sync::atomic::Ordering::Release);
    }
}

#[cfg(desktop)]
impl Remote {
    /// The administrator's client for this connection's server, from the token
    /// this device holds for it.
    ///
    /// Built once and kept; the token is read from the keychain off the async
    /// runtime, because that is a blocking call and on Linux a D-Bus round trip.
    /// A device with no token answers `unauthorized`, which the Server page reads
    /// as "paste one".
    pub async fn admin(&self) -> CommandResult<Arc<AdminClient>> {
        if let Some(client) = self.admin.lock().unwrap().clone() {
            return Ok(client);
        }
        let connection = self.client.connection().clone();
        let token =
            jatayu_service::blocking(move || Ok(crate::remotes::admin_token(&connection))).await?;
        let Some(token) = token else {
            return Err(CommandError::new(
                "unauthorized",
                "this device holds no administrator's token for this server",
            ));
        };
        let client = Arc::new(self.client.admin(token));
        *self.admin.lock().unwrap() = Some(client.clone());
        Ok(client)
    }

    /// Keep `client`, which has just been shown to work, as this connection's
    /// administrator's client.
    pub fn set_admin(&self, client: Arc<AdminClient>) {
        *self.admin.lock().unwrap() = Some(client);
    }

    /// Drop the administrator's client: its token was forgotten.
    pub fn clear_admin(&self) {
        *self.admin.lock().unwrap() = None;
    }
}

impl Session {
    /// Whether this is a vault on another computer.
    pub fn is_remote(&self) -> bool {
        matches!(self, Session::Remote(_))
    }

    /// Whether the vault is unlocked, wherever it is (unknown: locked).
    pub fn unlocked(&self) -> bool {
        match self {
            Session::Local(service) => service.get().is_some_and(|vault| vault.is_unlocked()),
            Session::Remote(remote) => remote.unlocked(),
        }
    }

    /// Start dictating, wherever the vault is: the speech models of the
    /// computer holding it, this computer's microphone either way.
    pub async fn dictation_open(
        &self,
        opts: jatayu_service::speech::SpeechOpts,
    ) -> CommandResult<jatayu_service::speech::dictate::DictationLink> {
        match self {
            Session::Local(service) => service.dictation_open().await,
            Session::Remote(remote) => remote.client.dictation_open(opts).await,
        }
    }

    /// Read `source` aloud from sentence `from` (0 is the top), wherever the
    /// vault is: the voice of the computer holding it, this computer's
    /// speakers either way.
    pub async fn listen_open(
        &self,
        source: jatayu_service::listen::ListenSource,
        speed: f32,
        from: u32,
    ) -> CommandResult<jatayu_service::listen::ListenOpened> {
        match self {
            Session::Local(service) => service.listen_open_from(source, speed, from as usize).await,
            Session::Remote(remote) => remote.client.listen_open(source, speed, from).await,
        }
    }

    /// Talk to the assistant, wherever the vault is. With `open.typist` (the
    /// talk key or the wake word began it) the session may type into this
    /// computer; without, it is the microphone button in a window.
    pub async fn voice_open(
        &self,
        conversation: jatayu_core::ConversationId,
        open: jatayu_server::client::VoiceOpen,
    ) -> CommandResult<jatayu_service::voice::VoiceLink> {
        match self {
            Session::Local(service) => match open.typist {
                Some(typist) => service.voice_open_typing(conversation, typist, open.woken).await,
                None => service.voice_open(conversation).await,
            },
            Session::Remote(remote) => remote.client.voice_open_with(conversation, open).await,
        }
    }

    /// The owner's recorded voice, wherever the vault is, for this computer's
    /// microphone filter. Biometric: asked of the owner's own vault only.
    #[cfg(desktop)]
    pub async fn owner_voice(
        &self,
    ) -> CommandResult<Option<jatayu_service::speech::owner::OwnerVoice>> {
        match self {
            Session::Local(service) => service.owner_voice().await,
            Session::Remote(remote) => {
                let value =
                    remote.client.call(&Ctx::local(), "owner_voice", serde_json::json!({})).await?;
                serde_json::from_value(value).map_err(|e| {
                    CommandError::new("internal", format!("the owner's voice did not read: {e}"))
                })
            }
        }
    }

    /// Add files from this computer, wherever the vault is. In this process the
    /// service copies them from where they are, as it always did; on another
    /// computer each is read here and uploaded, resuming after a dropped
    /// connection. Either way one entry per path, in order.
    #[cfg(desktop)]
    pub async fn import_paths(
        &self,
        ctx: Ctx,
        paths: &[PathBuf],
        placement: &Placement,
    ) -> CommandResult<Vec<FileEntry>> {
        crate::files::import_paths_via(self, ctx, paths, placement).await
    }

    /// Save a copy of file `id` in `dest_dir`, wherever the vault is, under
    /// its own name or a free one beside it (never over anything), and answer
    /// where it went. `name_hint` is what the caller knows it is called;
    /// empty to have it looked up.
    #[cfg(desktop)]
    pub async fn download_file(
        &self,
        ctx: Ctx,
        id: FileId,
        dest_dir: &Path,
        name_hint: &str,
    ) -> CommandResult<PathBuf> {
        crate::files::download_file(self, &ctx, id, dest_dir, name_hint).await
    }

    /// A path on this computer for file `id` to be opened from: the vault's
    /// own copy in this process; for another computer's, a download into a
    /// private cache folder that is emptied when the vault locks, the
    /// connection ends, the app quits, and an hour after it was made.
    #[cfg(desktop)]
    pub async fn open_copy(&self, ctx: Ctx, id: FileId) -> CommandResult<PathBuf> {
        crate::files::open_copy(self, &ctx, id).await
    }

    /// Run a command, wherever the vault is.
    pub async fn call(
        &self,
        ctx: Ctx,
        name: &str,
        args: serde_json::Value,
    ) -> CommandResult<serde_json::Value> {
        match self {
            Session::Local(service) => service.call(ctx, name, args).await,
            Session::Remote(remote) => remote.client.call(&ctx, name, args).await,
        }
    }

    pub async fn put_blob(&self, ctx: &Ctx, bytes: Vec<u8>) -> CommandResult<String> {
        match self {
            Session::Local(service) => service.put_blob(ctx, bytes).await,
            Session::Remote(remote) => remote.client.put_blob(bytes).await,
        }
    }

    /// One chunk of an upload to the files folder, wherever the vault is: the
    /// service's own `upload_chunk` for a vault in this process, the server's
    /// `POST /v1/files/upload/{upload}?offset=` for one that is not. Answers
    /// the bytes received so far. Bytes rather than JSON, so not a command --
    /// see `jatayu_service::domains::files::upload_chunk`.
    pub async fn upload_chunk(
        &self,
        ctx: Ctx,
        upload: &str,
        offset: u64,
        bytes: Vec<u8>,
    ) -> CommandResult<u64> {
        match self {
            Session::Local(service) => {
                jatayu_service::domains::files::upload_chunk(
                    service.clone(),
                    ctx,
                    upload.to_string(),
                    offset,
                    bytes,
                )
                .await
            }
            Session::Remote(remote) => {
                remote.client.upload_chunk(&ctx, upload, offset, bytes).await
            }
        }
    }

    /// A turn of the assistant.
    pub async fn send_message(
        &self,
        ctx: Ctx,
        args: serde_json::Value,
        sink: jatayu_service::agent::Sink,
    ) -> CommandResult<()> {
        match self {
            Session::Local(service) => service.send_message(ctx, args, sink).await,
            Session::Remote(remote) => remote.client.send_message(&ctx, args, sink).await,
        }
    }

    /// What the interface should draw. `None` means no vault at all.
    pub async fn status(&self) -> Option<jatayu_core::VaultStatus> {
        match self {
            Session::Local(service) => service.get().map(|v| v.status()),
            Session::Remote(remote) => {
                let ctx = Ctx::local();
                let value = remote.client.call(&ctx, "status", serde_json::json!({})).await.ok()?;
                serde_json::from_value(value).ok()
            }
        }
    }

    /// The connection this session is over, if it is a remote one.
    pub fn connection(&self) -> Option<Connection> {
        match self {
            Session::Local(_) => None,
            Session::Remote(remote) => Some(remote.client.connection().clone()),
        }
    }
}

/// The copies of files from a vault on another computer, made so they can be
/// opened in programs of this one.
///
/// `<cache>/jatayu/open-copies/<connection id>/<file id>/<name>`, every level
/// `0700`. Plaintext of a vault that is not here, so it is kept as briefly as
/// being opened allows: wiped when that vault locks, when its connection
/// ends, at start and quit, and by an hour's age ([`STALE`]).
#[cfg_attr(mobile, allow(dead_code))]
pub(crate) mod copies {
    use jatayu_core::id::FileId;
    use jatayu_service::error::{CommandError, CommandResult, codes};
    use std::path::PathBuf;
    use std::time::{Duration, SystemTime};

    /// How long a copy lives however it is used, as on the vault's own machine.
    pub(crate) const STALE: Duration = Duration::from_secs(60 * 60);

    /// The user's cache directory, by the platform's convention.
    fn cache_dir() -> PathBuf {
        let from_env =
            |name: &str| std::env::var_os(name).map(PathBuf::from).filter(|p| p.is_absolute());
        #[cfg(target_os = "macos")]
        let found = from_env("HOME").map(|h| h.join("Library").join("Caches"));
        #[cfg(windows)]
        let found = from_env("LOCALAPPDATA");
        #[cfg(not(any(target_os = "macos", windows)))]
        let found =
            from_env("XDG_CACHE_HOME").or_else(|| from_env("HOME").map(|h| h.join(".cache")));
        found.unwrap_or_else(std::env::temp_dir)
    }

    /// Where every connection's copies live.
    pub(crate) fn root() -> PathBuf {
        cache_dir().join("jatayu").join("open-copies")
    }

    /// A connection's own folder. Its id is a device id the server minted, but
    /// is kept to a single plain path component all the same.
    fn connection_dir(connection: &str) -> PathBuf {
        let clean: String =
            connection.chars().filter(|c| c.is_ascii_alphanumeric() || "-_".contains(*c)).collect();
        root().join(if clean.is_empty() { "_".to_string() } else { clean })
    }

    /// An empty private folder for file `id` of `connection`, anything there
    /// from before gone: a copy is always made anew, so it is never stale.
    pub(crate) fn fresh_dir(connection: &str, id: FileId) -> CommandResult<PathBuf> {
        sweep_stale(STALE);
        let dir = connection_dir(connection).join(id.to_string());
        let _ = std::fs::remove_dir_all(&dir);
        for level in [root(), connection_dir(connection), dir.clone()] {
            jatayu_core::fsutil::create_private_dir(&level)
                .map_err(|e| CommandError::new(codes::IO, format!("{}: {e}", level.display())))?;
        }
        Ok(dir)
    }

    /// Delete everything made for `connection`.
    pub(crate) fn wipe(connection: &str) {
        let _ = std::fs::remove_dir_all(connection_dir(connection));
    }

    /// Delete every connection's copies. At start, to clear what a crash left,
    /// and at quit.
    pub(crate) fn wipe_all() {
        let _ = std::fs::remove_dir_all(root());
    }

    /// Delete the copies older than `older_than`, in every connection's folder.
    pub(crate) fn sweep_stale(older_than: Duration) {
        let Ok(connections) = std::fs::read_dir(root()) else { return };
        for connection in connections.flatten() {
            let Ok(files) = std::fs::read_dir(connection.path()) else { continue };
            for file in files.flatten() {
                let old = file
                    .metadata()
                    .and_then(|m| m.modified())
                    .ok()
                    .and_then(|made| SystemTime::now().duration_since(made).ok())
                    .is_some_and(|age| age >= older_than);
                if old {
                    let _ = std::fs::remove_dir_all(file.path());
                }
            }
        }
    }
}

/// Run a command from code that is not `async` -- a menu rebuild, a recount on
/// a blocking thread -- and wait for it, at most `wait`; `None` for a failure
/// or a vault that did not answer in time.
///
/// On a thread of its own, so it is never the async runtime blocking on
/// itself, which is what calling `block_on` from one of its workers is. The
/// tray and the badge ask this way: they are drawn by threads that cannot
/// `await`, and what they ask is the same wherever the vault is.
#[cfg(desktop)]
pub(crate) fn call_blocking(
    session: Session,
    name: &'static str,
    args: serde_json::Value,
    wait: Duration,
) -> Option<serde_json::Value> {
    std::thread::scope(|scope| {
        scope
            .spawn(move || {
                tauri::async_runtime::block_on(async move {
                    tokio::time::timeout(wait, session.call(Ctx::local(), name, args))
                        .await
                        .ok()
                        .and_then(Result::ok)
                })
            })
            .join()
            .ok()
            .flatten()
    })
}

/// Reconnect to a server this copy has paired with before.
pub async fn resume(id: &str) -> CommandResult<RemoteClient> {
    let connection = crate::remotes::list()
        .into_iter()
        .find(|c| c.id == id)
        .ok_or_else(|| CommandError::new("not_found", "there is no such connection"))?;
    let token = crate::remotes::token(&connection.id)?;
    RemoteClient::resume(connection, token).await
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Phase 9.3's pinning step for the fifth schedule, fixed here before
    /// `reconnect_delay` was rewritten to go through a shared `RetryPolicy`
    /// (now `remote_reconnect`) and left in place unchanged afterwards, to
    /// prove the rewrite is the same sequence expressed differently.
    /// `reconnect_delay` is not exercised through `Remote::start` itself
    /// here -- that loop's `client` is a real
    /// `jatayu_server::client::RemoteClient`, which has no in-process fake
    /// and would need a real socket to drive, which this crate's tests do
    /// not open (see `capture.rs` and `meeting.rs` for the same rule applied
    /// to a microphone and a vault). Pinning the named function the loop
    /// calls at its one delay-computing call site is the same technique
    /// `supervisor::backoff_delay` and `meeting::pipeline::retry::
    /// pipeline_transient` were pinned with before their own Phase 9.3
    /// rewrite.
    #[test]
    fn only_a_refusal_of_the_key_forgets_it() {
        assert!(key_is_dead("no_device_key"));
        assert!(key_is_dead("bad_device_key"));
        // A server that is down, rate-limiting or confused says nothing about
        // the key.
        assert!(!key_is_dead("network"));
        assert!(!key_is_dead("locked_out"));
        assert!(!key_is_dead("unauthorized"));
    }

    #[test]
    fn the_restart_notice_names_the_server() {
        assert_eq!(restarted_title("Home"), "Jatayu restarted on Home");
        assert_eq!(restarted_title("  "), "Jatayu restarted on the server");
    }

    #[test]
    fn reconnect_delay_doubles_from_one_second_and_caps_at_thirty() {
        assert_eq!(reconnect_delay(1), Duration::from_secs(1));
        assert_eq!(reconnect_delay(2), Duration::from_secs(2));
        assert_eq!(reconnect_delay(3), Duration::from_secs(4));
        assert_eq!(reconnect_delay(4), Duration::from_secs(8));
        assert_eq!(reconnect_delay(5), Duration::from_secs(16));
        assert_eq!(reconnect_delay(6), Duration::from_secs(30), "capped");
        assert_eq!(reconnect_delay(7), Duration::from_secs(30), "stays capped");
        assert_eq!(
            reconnect_delay(1_000),
            Duration::from_secs(30),
            "never exceeds the cap however long the run"
        );
    }

    /// The banner's own threshold, pinned the same way: quiet for the first
    /// two failures in a row, tells on the third, and -- once told -- stays
    /// quiet for the rest of that streak no matter how long it runs.
    /// `Remote::start` is the only place `told` is ever set back to
    /// `false` (the moment a reconnect succeeds), which is what the last
    /// assertion below stands in for: the same threshold, given a reset
    /// `told`, warns again exactly as it did the first time.
    #[test]
    fn should_warn_fires_once_at_quiet_failures_then_stays_quiet_until_told_resets() {
        for failures in 1..QUIET_FAILURES {
            assert!(!should_warn(failures, false), "failure {failures} is too early to tell");
        }
        assert!(
            should_warn(QUIET_FAILURES, false),
            "the {QUIET_FAILURES}th failure in a row is the one that tells"
        );
        for failures in QUIET_FAILURES..QUIET_FAILURES + 5 {
            assert!(
                !should_warn(failures, true),
                "already told -- stays quiet until a reconnect resets `told`"
            );
        }
        assert!(
            should_warn(QUIET_FAILURES, false),
            "told reset by a reconnect: the same threshold warns again on a later streak"
        );
    }

    fn localized(me: &str, origin: &str) -> Option<String> {
        localize_origin(me, Some(origin.to_string()))
    }

    /// The origin scheme the interface compares with: this shell's own
    /// windows come back as the names it knows them by, the server's own
    /// windows are made not to equal ours, and nobody else's is touched.
    #[test]
    fn an_origin_from_the_server_is_put_into_this_shells_own_scheme() {
        let me = "dev-1";
        assert_eq!(localized(me, "dev-1#local").as_deref(), Some("local"));
        assert_eq!(localized(me, "dev-1#window:app-todo").as_deref(), Some("window:app-todo"));
        // The host's own windows, when it is a desktop app too.
        assert_eq!(localized(me, "local").as_deref(), Some("host:local"));
        assert_eq!(localized(me, "window:app-todo").as_deref(), Some("host:window:app-todo"));
        // Other devices, the assistant, the socket, web sessions: unchanged.
        for other in ["dev-2", "dev-2#local", "socket", "assistant", "abc.tab1", "dev-10#local"] {
            assert_eq!(localized(me, other).as_deref(), Some(other), "{other}");
        }
        // The bare device id is its own echo, which the server never sends;
        // were it to, it is not a window name.
        assert_eq!(localized(me, "dev-1").as_deref(), Some("dev-1"));
        // Nothing stays nothing, and an empty window is not a window.
        assert_eq!(localize_origin(me, None), None);
        assert_eq!(localized(me, "dev-1#").as_deref(), Some("dev-1#"));
        // An unknown device id cannot make everything look like ours.
        assert_eq!(localized("", "#local").as_deref(), Some("#local"));
    }

    /// A copy made to open is put in a folder of its own and wiped by
    /// connection, and the connection's id cannot reach out of its folder.
    #[test]
    fn copies_are_kept_per_connection_and_wiped_with_it() {
        let cache = tempfile::tempdir().unwrap();
        // The only test in this crate that points the cache somewhere: set
        // before anything reads it, and the other tests here never do.
        #[cfg(target_os = "linux")]
        unsafe {
            std::env::set_var("XDG_CACHE_HOME", cache.path());
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = &cache;
            return;
        }
        #[cfg(target_os = "linux")]
        {
            let id = FileId::new();
            let a = copies::fresh_dir("conn-a", id).unwrap();
            let b = copies::fresh_dir("../conn-b", id).unwrap();
            assert!(a.starts_with(cache.path()) && b.starts_with(cache.path()));
            assert!(b.starts_with(copies::root()), "a hostile id stays inside the root");
            std::fs::write(a.join("x.txt"), b"plaintext").unwrap();
            std::fs::write(b.join("y.txt"), b"plaintext").unwrap();

            copies::wipe("conn-a");
            assert!(!a.exists());
            assert!(b.exists(), "another connection's copies are not touched");

            // Made anew every time: nothing from before is left in the folder.
            let again = copies::fresh_dir("../conn-b", id).unwrap();
            assert_eq!(again, b);
            assert!(!again.join("y.txt").exists());

            // Nothing is older than an hour yet, and everything is older than zero.
            std::fs::write(again.join("z.txt"), b"x").unwrap();
            copies::sweep_stale(copies::STALE);
            assert!(again.join("z.txt").exists());
            copies::sweep_stale(Duration::ZERO);
            assert!(!again.exists());
            copies::wipe_all();
            assert!(!copies::root().exists());
        }
    }
}
