//! What the shell holds, and what this window is looking at.
//!
//! Almost nothing beyond the session, which is the point of the refactor that
//! moved the commands out. What is left here is the two facts that are about a
//! *window* rather than about a vault -- whether the close handshake has begun,
//! and where this session's remarks are emitted -- plus the choice between a
//! vault in this process and one on another machine.

#[cfg(desktop)]
use jatayu_server::Registry;
use jatayu_service::Service;
#[cfg(desktop)]
use jatayu_service::error::{CommandError, CommandResult};
use jatayu_service::events::EventSink;
use std::sync::Mutex;
#[cfg(desktop)]
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};

#[cfg(desktop)]
use crate::mcp::Mcp;
use crate::remote::Session;
#[cfg(desktop)]
use crate::sharing::Sharing;

pub struct AppState {
    /// The service, which exists whether or not this window is using it.
    ///
    /// A remote session leaves it holding no vault. It is kept rather than
    /// replaced because it also owns the confirmations the assistant is waiting
    /// on and the record of answered requests, and because switching back to a
    /// local vault should not mean rebuilding either.
    service: Arc<Service>,
    session: RwLock<Session>,
    /// Set once the interface has been told to save and close, so the second
    /// `CloseRequested` -- the one we ask for ourselves -- is let through.
    #[cfg(desktop)]
    closing: AtomicBool,
    /// Set by an explicit Quit, so the close it asks for is not turned into a
    /// hide, which is what closing the window does. See [`AppState::quit`].
    #[cfg(desktop)]
    quitting: AtomicBool,
    /// Where the service's remarks go. Kept so a remote session can re-emit the
    /// server's events through the same channel a local vault uses.
    sink: RwLock<Option<Arc<dyn EventSink>>>,
    /// Serving this window's vault to other machines, when that is on.
    #[cfg(desktop)]
    sharing: Arc<Sharing>,
    /// Serving this vault's tools to an MCP client, when that is on.
    #[cfg(desktop)]
    mcp: Arc<Mcp>,
    /// Web access -- the interface in a browser on the tailnet. A third
    /// switch beside sharing and MCP, composed into the fan-out the same way.
    #[cfg(desktop)]
    web: Arc<crate::web::WebAccess>,
    /// A meeting being recorded, or being started, for the life of the
    /// capture. See `capture.rs`'s `CaptureSlot` and `meeting.rs`'s
    /// `begin_headless`, which reserves this with `CaptureSlot::Starting`
    /// before it is ever `Some(CaptureSlot::Recording(_))` -- `meeting_start`
    /// refuses a second recording while this is `Some` at all, whichever
    /// variant.
    #[cfg(desktop)]
    capture: Mutex<Option<crate::capture::CaptureSlot>>,
    /// A conversation being talked, for as long as it lasts. See `voice`.
    voice: Mutex<Option<crate::voice::VoiceHandle>>,
    /// Something being read aloud, for as long as it lasts. See `listen`.
    #[cfg(desktop)]
    listen: Mutex<Option<crate::listen::ListenHandle>>,
    /// Someone dictating, for as long as it lasts. See `dictation`.
    #[cfg(desktop)]
    dictation: Mutex<Option<crate::dictation::DictationHandle>>,
    /// The one open handle onto `devices.json`, for the life of this
    /// process.
    ///
    /// `None` until first asked for, then kept. `sharing` and `mcp` are two
    /// independent switches over the *same* device list -- a paired phone
    /// and an issued MCP token are rows in one file -- and
    /// [`jatayu_server::Registry`]'s own doc explains why that file must
    /// never be behind two open `Registry`s in one process: each keeps the
    /// whole list in memory and writes all of it back on every change, so a
    /// write through one copy is invisible to, and gets overwritten by, the
    /// other. `registry()` below is the one place this process opens that
    /// file; `Sharing` and `Mcp` themselves hold no path to it at all, only
    /// whatever `Arc` a caller hands them.
    #[cfg(desktop)]
    registry: Mutex<Option<Arc<Registry>>>,
    /// The copy of the connected server's files kept on this computer, while
    /// this window looks at a vault on another one. See `mirror`: off until the
    /// person turns it on, and never present for a vault in this process.
    #[cfg(desktop)]
    mirror: Mutex<Option<Arc<crate::mirror::Mirror>>>,
}

impl Default for AppState {
    fn default() -> Self {
        Self::new()
    }
}

impl AppState {
    pub fn new() -> Self {
        let service = Arc::new(Service::new());
        Self {
            session: RwLock::new(Session::Local(service.clone())),
            service,
            #[cfg(desktop)]
            closing: AtomicBool::new(false),
            #[cfg(desktop)]
            quitting: AtomicBool::new(false),
            sink: RwLock::new(None),
            #[cfg(desktop)]
            sharing: Arc::default(),
            #[cfg(desktop)]
            mcp: Arc::default(),
            #[cfg(desktop)]
            web: Arc::default(),
            #[cfg(desktop)]
            capture: Mutex::new(None),
            voice: Mutex::new(None),
            #[cfg(desktop)]
            listen: Mutex::new(None),
            #[cfg(desktop)]
            dictation: Mutex::new(None),
            #[cfg(desktop)]
            registry: Mutex::new(None),
            #[cfg(desktop)]
            mirror: Mutex::new(None),
        }
    }

    #[cfg(desktop)]
    /// The active (or starting) recording's slot -- what `meeting.rs`'s
    /// commands take a handle out of (`meeting_stop`) or check the presence
    /// of (`begin_headless`'s "already running" reservation, `meeting_status`).
    pub fn capture(&self) -> &Mutex<Option<crate::capture::CaptureSlot>> {
        &self.capture
    }

    pub fn voice(&self) -> &Mutex<Option<crate::voice::VoiceHandle>> {
        &self.voice
    }

    #[cfg(desktop)]
    pub fn listen(&self) -> &Mutex<Option<crate::listen::ListenHandle>> {
        &self.listen
    }

    #[cfg(desktop)]
    pub fn dictation(&self) -> &Mutex<Option<crate::dictation::DictationHandle>> {
        &self.dictation
    }

    #[cfg(desktop)]
    pub fn sharing(&self) -> Arc<Sharing> {
        self.sharing.clone()
    }

    #[cfg(desktop)]
    pub fn web(&self) -> Arc<crate::web::WebAccess> {
        self.web.clone()
    }

    #[cfg(desktop)]
    pub fn mcp(&self) -> Arc<Mcp> {
        self.mcp.clone()
    }

    #[cfg_attr(mobile, allow(dead_code))] // The phone's shell asks its session.
    pub fn service(&self) -> Arc<Service> {
        self.service.clone()
    }

    #[cfg(desktop)]
    /// The shared device registry, opened the first time anything asks and
    /// reused after that.
    ///
    /// See this struct's own doc on `registry` for why there must be only
    /// one. Every caller in this crate that needs to read or write
    /// `devices.json` -- starting sharing, starting MCP, revoking a device,
    /// drawing either settings pane -- goes through here rather than
    /// opening the file itself.
    pub fn registry(&self) -> CommandResult<Arc<Registry>> {
        let mut slot = self.registry.lock().unwrap();
        if let Some(registry) = slot.as_ref() {
            return Ok(registry.clone());
        }
        let dir = jatayu_vault::config_dir();
        jatayu_core::fsutil::create_private_dir(&dir)
            .map_err(|e| CommandError::new("io", format!("{}: {e}", dir.display())))?;
        let registry = Arc::new(Registry::open(dir.join(jatayu_server::DEVICES_FILE))?);
        *slot = Some(registry.clone());
        Ok(registry)
    }

    #[cfg(desktop)]
    /// Is there work here that does not need a window?
    ///
    /// A routine the assistant is expected to run on a schedule, a vault being
    /// served to another machine, or a vault being served to an MCP client:
    /// all three would stop dead if the process went, and none of them is
    /// something a person closing a window is asking to stop.
    ///
    /// Closing the window hides it whenever the tray is up, since Quit is
    /// there. This is what still hides it with only the hotkey to come back
    /// by -- see the close handler in `lib.rs`: with work like this to do, a
    /// process with no Quit to hand is better than one that stops serving.
    pub fn stays_resident(&self) -> bool {
        if self.sharing.is_running() || self.mcp.is_running() || self.web.is_running() {
            return true;
        }
        let Some(vault) = self.service.get() else { return false };
        if !vault.is_unlocked() || !vault.supports_routines() {
            return false;
        }
        vault.routines().is_ok_and(|rs| rs.iter().any(|r| r.enabled))
    }

    /// Where events go. Set once, when Tauri has an app handle to emit through.
    pub fn set_sink(&self, sink: Arc<dyn EventSink>) {
        *self.sink.write().unwrap() = Some(sink.clone());
        self.service.set_events(sink);
    }

    pub fn sink(&self) -> Option<Arc<dyn EventSink>> {
        self.sink.read().unwrap().clone()
    }

    #[cfg(desktop)]
    /// Point the service's events at the window, and at sharing and MCP,
    /// whichever of them happen to be on right now.
    ///
    /// The one place this is decided. Before this existed, every call site
    /// that started or stopped either listener had to ask the *other* one
    /// for its current sink and fold the two together itself -- seven
    /// places in `commands.rs` doing the same three lines -- and forgetting
    /// the other listener's sink at any one of them silently dropped its
    /// stream rather than failing loudly: a phone that stopped hearing
    /// about writes, or an MCP client that stopped hearing that the vault
    /// had unlocked, with nothing in a log to say why. Now `Sharing` and
    /// `Mcp` only start and stop their own listener, and every caller in
    /// `commands.rs` that does either calls this afterwards and nothing
    /// else touches `service.set_events`.
    ///
    /// A no-op before the window has a sink to give -- the earliest moment
    /// in startup, before `set_sink` runs -- since composing around nothing
    /// would silently throw away whatever sharing or MCP had to say.
    pub fn recompose_events(&self) {
        let Some(window) = self.sink() else { return };
        let mut other = Vec::new();
        other.extend(self.sharing.sink());
        other.extend(self.mcp.sink());
        other.extend(self.web.sink());
        self.service.set_events(crate::fanout::compose(window, other));
    }

    /// Run something against whichever vault this window is looking at.
    ///
    /// A closure rather than a returned guard, because a `Session` is behind a
    /// lock and a command is `async`: holding the guard across the await would
    /// make every command serialise against every other, which is the mistake
    /// this whole change set exists to undo one layer down.
    pub fn session(&self) -> SessionHandle {
        match &*self.session.read().unwrap() {
            Session::Local(service) => SessionHandle::Local(service.clone()),
            Session::Remote(remote) => SessionHandle::Remote(remote.clone()),
        }
    }

    /// Look at a vault on another machine.
    pub async fn connect(&self, remote: Arc<crate::remote::Remote>) {
        // Release the local vault first. Its write lock is this process's, and
        // a window that has gone remote has no business holding one.
        self.service.close().await;
        #[cfg(desktop)]
        let mirror = Arc::new(crate::mirror::attach(remote.clone()));
        *self.session.write().unwrap() = Session::Remote(remote);
        // The old connection's mirror, if there was one, stops with its session.
        #[cfg(desktop)]
        if let Some(old) = self.mirror.lock().unwrap().replace(mirror) {
            old.stop();
        }
    }

    /// Look at a vault in this process again.
    pub fn disconnect(&self) {
        *self.session.write().unwrap() = Session::Local(self.service.clone());
        // No mirror without a connection: its task ends with the session.
        #[cfg(desktop)]
        if let Some(old) = self.mirror.lock().unwrap().take() {
            old.stop();
        }
    }

    /// The mirror of the server this window is on, when it is on one. See
    /// `mirror`.
    #[cfg(desktop)]
    pub fn mirror(&self) -> Option<Arc<crate::mirror::Mirror>> {
        self.mirror.lock().unwrap().clone()
    }

    pub fn is_remote(&self) -> bool {
        matches!(&*self.session.read().unwrap(), Session::Remote(_))
    }

    /// Whether the vault this window is looking at is unlocked, wherever it
    /// is: the vault in this process, or the one on the other computer as its
    /// event stream last said (unknown counts as locked).
    ///
    /// What every "is it open?" gate in the shell asks -- the tray, the badge,
    /// the wake word, the talk key -- rather than [`AppState::service`], which
    /// while this window looks at another computer holds no vault at all.
    #[cfg_attr(mobile, allow(dead_code))] // Its gates are the desktop's.
    pub fn is_unlocked(&self) -> bool {
        match &*self.session.read().unwrap() {
            Session::Local(service) => service.get().is_some_and(|vault| vault.is_unlocked()),
            Session::Remote(remote) => remote.unlocked(),
        }
    }

    /// The service in this process, when it is the one holding the vault
    /// this window looks at; `None` while the window looks at another
    /// computer. For what only makes sense about a vault in this process --
    /// the keychain, keeping local models ready -- so each such use is a
    /// decision rather than a quiet read of a closed vault.
    pub fn local_service(&self) -> Option<Arc<Service>> {
        (!self.is_remote()).then(|| self.service.clone())
    }

    #[cfg(desktop)]
    /// Claim the right to run the save-before-close handshake.
    ///
    /// True the first time and false afterwards, so the close that follows a
    /// completed flush is not intercepted a second time and turned into a
    /// window that will not shut.
    pub fn begin_closing(&self) -> bool {
        !self.closing.swap(true, Ordering::SeqCst)
    }

    #[cfg(desktop)]
    /// Mark the close about to be asked for as a quit, not a hide.
    ///
    /// The tray's Quit closes the window the same way its close button does,
    /// so that quitting saves and locks through the one handshake -- and so,
    /// without this, Quit was answered by hiding a window that was usually
    /// hidden already, and nothing happened at all.
    /// Never cleared: once asked, the process goes, if only by the close
    /// handler's own fallback.
    pub fn quit(&self) {
        self.quitting.store(true, Ordering::SeqCst);
    }

    #[cfg(desktop)]
    pub fn is_quitting(&self) -> bool {
        self.quitting.load(Ordering::SeqCst)
    }
}

/// A session, borrowed without holding a lock across an await.
#[derive(Clone)]
pub enum SessionHandle {
    Local(Arc<Service>),
    Remote(Arc<crate::remote::Remote>),
}

impl SessionHandle {
    pub fn as_session(&self) -> Session {
        match self {
            SessionHandle::Local(service) => Session::Local(service.clone()),
            SessionHandle::Remote(remote) => Session::Remote(remote.clone()),
        }
    }
}
