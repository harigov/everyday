//! The local AI engines, in processes of their own.
//!
//! On a server holding several people, one process holds every signed-in
//! person's keys. The native code that runs the models (llama.cpp, ONNX
//! runtime, Vulkan drivers) can abort that process: a prompt larger than its
//! batch, an empty clip, a failed allocation on the card. So on a multi-user
//! server the engines do not run in it. A *worker* -- this same binary,
//! started as `jatayu __infer` -- holds them, and the server talks to it over
//! a socket pair. When a worker dies the server notes it, fails what the
//! worker was in the middle of with a sentence that says so, and starts it
//! again. The server itself does not go down, and the worker was never given
//! a key, a vault or a password to lose: its inputs are audio, prompt text and
//! model names.
//!
//! ```text
//!   wire      the frames and the requests (pure)
//!   status    what the workers have said of themselves, kept for sync readers
//!   lane      one worker's life: start, watch, restart, back off, break
//!   spawn     starting the process with a clean environment (unix)
//!   client    the Pool the rest of the crate calls (unix)
//!   vad       the streaming voice detector, over a worker session
//!   parse     documents read by a worker of the other kind (below)
//!   worker    the other end: what a worker runs
//! ```
//!
//! # The one rule
//!
//! [`pool`] is `None` unless this is a multi-user server *and* the command
//! line enabled it ([`enable`]). Every seam in the rest of the crate
//! (`local::decide`, `speech::local`, `speech::detect`, `speech::synth`)
//! begins with `if let Some(pool) = infer::pool()`, so a personal
//! installation -- the desktop on its own vault, `jatayu serve` on one vault,
//! the command line -- runs the engines in its own process exactly as it
//! always did, and never starts, or even looks for, a worker.
//!
//! # Two workers, not one
//!
//! llama.cpp (decision models and the Qwen recognisers) and ONNX runtime
//! (Parakeet, Whisper, the speech kit, the streaming detector, Kokoro) each
//! have their own [`Kind`] of worker. They once clashed in one address space
//! (`local::llama`'s doc), and a Qwen crash should not interrupt a voice
//! turn. Only the llama worker touches the graphics card, so the card is freed
//! when that process dies. A [`Kind::Voice`] worker is there for Phonon later;
//! nothing is routed to it yet.
//!
//! A worker is started the first time it is used, so a server whose people
//! use no local model holds no engine process.
//!
//! # A worker for documents, everywhere
//!
//! The one rule above is about the *engines*. A [`Kind::Parse`] worker is the
//! exception: it reads documents (PDF, EPUB, Markdown, text, web pages), whose
//! parsers are written in Rust but run on whatever file a person -- or
//! somebody who sent them one -- put in the folder. A file that makes a
//! parser run out of memory, or hang, must not do that to the process that
//! holds the vault's key. So on every Unix installation, personal ones
//! included, `jatayu` and the desktop app call [`enable_parse`] at start, and
//! [`parse`] sends the bytes to a worker of their own (started on first use,
//! one small pool, memory-limited, and given a time limit per file) and takes
//! the parsed document back. Nothing of the vault goes with it, and the
//! worker's environment has no `JATAYU_*` in it. Where it is not enabled (a
//! test, a platform without Unix sockets) documents are read in this process
//! as they always were.

pub mod parse;
pub mod status;
pub mod vad;
pub mod wire;
pub mod worker;

#[cfg(unix)]
mod client;
#[cfg(unix)]
mod lane;
#[cfg(unix)]
mod spawn;

#[cfg(unix)]
pub use client::{Pool, Stream};
#[cfg(not(unix))]
pub use stub::{Pool, Stream};

pub use parse::enable_parse;
pub use status::Status;
pub use wire::{Req, Threads};

use crate::error::{CommandError, CommandResult, codes};
use serde::{Deserialize, Serialize};
use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

/// Which family of engine a worker runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// llama.cpp: the decision models and the Qwen3-ASR recognisers. The only
    /// one that uses the graphics card.
    Llama,
    /// ONNX runtime: Parakeet, Whisper, the speech kit, the streaming voice
    /// detector and Kokoro.
    Onnx,
    /// A voice that runs on the processor and keeps threads of its own
    /// (Phonon). Not used yet.
    Voice,
    /// Reads documents. Unlike the engines it runs on personal installations
    /// too, from its own pool ([`parse`]); see the module docs.
    Parse,
}

impl Kind {
    pub const ALL: [Kind; 4] = [Kind::Llama, Kind::Onnx, Kind::Voice, Kind::Parse];

    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Llama => "llama",
            Kind::Onnx => "onnx",
            Kind::Voice => "voice",
            Kind::Parse => "parse",
        }
    }

    pub fn parse(name: &str) -> Option<Kind> {
        Kind::ALL.into_iter().find(|k| k.as_str() == name.trim())
    }

    #[cfg_attr(not(unix), allow(dead_code))]
    pub(crate) fn index(self) -> usize {
        match self {
            Kind::Llama => 0,
            Kind::Onnx => 1,
            Kind::Voice => 2,
            Kind::Parse => 3,
        }
    }
}

/// The code a call fails with when a handle or session it names belonged to a
/// worker that has since been restarted. Never leaves the crate: the seams
/// that hold handles catch it, open another, and try once more. (Not one of
/// [`codes::ALL`]; the set of codes a client sees does not grow.)
pub(crate) const STALE_HANDLE: &str = "stale_handle";

/// Whether `error` is [`STALE_HANDLE`].
pub(crate) fn is_stale(error: &CommandError) -> bool {
    error.code == STALE_HANDLE
}

/// The error for a handle that is gone with its worker.
pub(crate) fn stale() -> CommandError {
    CommandError::new(STALE_HANDLE, "the engine was restarted since this was opened")
}

/// How the supervisor treats a worker. The defaults are what a server runs
/// with; tests shorten them.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// A worker that has sent no heartbeat for this long is stuck: it is
    /// killed and counted as a crash.
    pub silent_for: Duration,
    /// How long a decision request may run once started, before the worker
    /// is killed.
    pub decide_hard: Duration,
    /// The same for everything else (recognising a long clip, a model load).
    pub long_hard: Duration,
    /// How often the watchdog looks.
    pub tick: Duration,
    /// This many crashes within [`Self::breaker_window`] stop the worker from
    /// being started again for [`Self::breaker_pause`].
    pub breaker_crashes: usize,
    pub breaker_window: Duration,
    pub breaker_pause: Duration,
    /// The wait before the first restart, doubling to [`Self::backoff_max`].
    pub backoff_base: Duration,
    pub backoff_max: Duration,
    /// How long a document may take to read once the parse worker has begun
    /// it, before the worker is killed and the file is given up on.
    pub parse_hard: Duration,
    /// How long a new worker has to say hello.
    pub handshake: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            silent_for: Duration::from_secs(15),
            decide_hard: Duration::from_secs(10 * 60),
            long_hard: Duration::from_secs(30 * 60),
            tick: Duration::from_secs(1),
            breaker_crashes: 4,
            breaker_window: Duration::from_secs(10 * 60),
            breaker_pause: Duration::from_secs(10 * 60),
            backoff_base: Duration::from_millis(500),
            backoff_max: Duration::from_secs(30),
            parse_hard: Duration::from_secs(5 * 60),
            handshake: Duration::from_secs(20),
        }
    }
}

/// How to start workers.
#[derive(Debug, Clone)]
pub struct Config {
    /// The program to run. A server runs itself: `std::env::current_exe()`.
    pub exe: PathBuf,
    /// Its arguments, before anything else: `["__infer"]` for the binary that
    /// dispatches to [`worker::main`]. Which [`Kind`] it is to be comes in the
    /// environment (`JATAYU_INFER_KIND`), so a test can start the test binary
    /// itself with arguments of its own.
    pub args: Vec<OsString>,
    /// Environment to give the worker besides the short allowlist
    /// (`spawn::env_allowed`). A server adds none; a test turns its fake
    /// engine on here.
    pub env: Vec<(OsString, OsString)>,
    /// Where the models are, which the worker takes from here and nowhere
    /// else.
    pub models_dir: PathBuf,
    pub threads: Threads,
    pub limits: Limits,
}

impl Config {
    /// A config that starts `exe __infer`.
    pub fn new(exe: PathBuf, models_dir: PathBuf) -> Self {
        Self {
            exe,
            args: vec![OsString::from("__infer")],
            env: Vec::new(),
            models_dir,
            threads: Threads::default(),
            limits: Limits::default(),
        }
    }

    /// A config that starts this program again as a worker.
    pub fn for_current_exe(models_dir: PathBuf) -> std::io::Result<Self> {
        Ok(Self::new(std::env::current_exe()?, models_dir))
    }
}

/// Why [`enable`] said no.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InferError {
    /// Engines run in a process of their own only on a server holding
    /// several people; anywhere else they stay where they were.
    NotMultiUser,
    /// This platform cannot start workers (they need Unix sockets).
    Unsupported,
    /// Already enabled.
    AlreadyEnabled,
}

impl std::fmt::Display for InferError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::NotMultiUser => {
                "local engines run in a process of their own only on a multi-user server"
            }
            Self::Unsupported => {
                "local engines in a process of their own are not supported on this platform"
            }
            Self::AlreadyEnabled => "local engines were already enabled",
        })
    }
}

impl std::error::Error for InferError {}

static POOL: OnceLock<Pool> = OnceLock::new();

/// Run the local engines in worker processes from now on. Call once, in
/// `serve --multi-user`, right after the host mode is set. Refused unless
/// [`jatayu_core::host::is_multi_user`], so a personal installation cannot
/// end up here by accident.
pub fn enable(config: Config) -> Result<(), InferError> {
    if !jatayu_core::host::is_multi_user() {
        return Err(InferError::NotMultiUser);
    }
    enable_pool(config)
}

#[cfg(unix)]
fn enable_pool(config: Config) -> Result<(), InferError> {
    POOL.set(Pool::new(config)).map_err(|_| InferError::AlreadyEnabled)
}

#[cfg(not(unix))]
fn enable_pool(_config: Config) -> Result<(), InferError> {
    Err(InferError::Unsupported)
}

/// The workers, if the engines are to run in them; `None` everywhere else, and
/// the caller runs its engine in this process as it always did.
pub fn pool() -> Option<&'static Pool> {
    POOL.get()
}

/// How many engine worker processes this process has started (the parse
/// worker, which personal installations run too, is not one). A test hook:
/// personal mode must start none.
pub fn workers_started() -> usize {
    STARTED.load(Ordering::Relaxed)
}

static STARTED: AtomicUsize = AtomicUsize::new(0);

#[cfg_attr(not(unix), allow(dead_code))]
pub(crate) fn note_started(kind: Kind) {
    if kind == Kind::Parse {
        return;
    }
    STARTED.fetch_add(1, Ordering::Relaxed);
}

/// A worker's answer to a request: the header's `ok` value, and the payload.
#[derive(Debug, Clone, PartialEq)]
pub struct Reply {
    pub header: serde_json::Value,
    pub payload: Vec<u8>,
}

impl Reply {
    /// The answer as `T`, or an error that says it was not.
    pub fn parse<T: serde::de::DeserializeOwned>(&self) -> CommandResult<T> {
        serde_json::from_value(self.header.clone()).map_err(|e| {
            CommandError::new(
                codes::INTERNAL,
                format!("the engine's answer was not understood: {e}"),
            )
        })
    }
}

/// One worker's condition, for the administrator's page: states, counts and
/// the way it last ended -- nothing of what it was asked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LaneHealth {
    /// `llama`, `onnx` or `voice`.
    pub kind: String,
    /// `stopped` (not used yet, or let go), `ready`, `restarting` (waiting
    /// out a backoff) or `paused` (too many crashes: ask the administrator).
    pub state: String,
    pub pid: Option<u32>,
    /// Requests it is working on now.
    pub in_flight: u32,
    pub crashes_total: u64,
    /// Crashes within the breaker's window.
    pub crashes_recent: u32,
    /// How the last one ended, in a sentence: "killed by signal 9 (the system
    /// ran out of memory?)", "stopped answering".
    pub last_exit: Option<String>,
    /// Seconds since then.
    pub last_exit_secs_ago: Option<u64>,
    /// Seconds until a paused worker may be started again.
    pub paused_for_secs: Option<u64>,
}

#[cfg(not(unix))]
mod stub {
    //! Platforms without Unix sockets: nothing starts a worker, and
    //! [`super::enable`] refuses, so none of this is reached.
    use super::*;

    pub struct Pool(());

    pub struct Stream(());

    fn nothing() -> CommandError {
        CommandError::new(codes::UNSUPPORTED, InferError::Unsupported.to_string())
    }

    impl Pool {
        pub fn call(&self, _kind: Kind, _req: &Req, _payload: &[u8]) -> CommandResult<Reply> {
            Err(nothing())
        }
        pub fn call_within(
            &self,
            _kind: Kind,
            _req: &Req,
            _payload: &[u8],
            _within: Duration,
        ) -> CommandResult<Reply> {
            Err(nothing())
        }
        pub fn notify(&self, _kind: Kind, _req: &Req) {}
        pub fn open_stream(&self, _kind: Kind, _req: &Req) -> CommandResult<Stream> {
            Err(nothing())
        }
        pub fn status(&self) -> std::sync::Arc<Status> {
            std::sync::Arc::new(Status::default())
        }
        pub fn health(&self) -> Vec<LaneHealth> {
            Vec::new()
        }
        pub fn restart(&self, _kind: Kind) {}
        pub fn running(&self, _kind: Kind) -> bool {
            false
        }
    }

    impl Stream {
        pub fn session(&self) -> u64 {
            0
        }
        pub fn call(&self, _req: &Req, _payload: &[u8]) -> CommandResult<Reply> {
            Err(nothing())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_personal_installation_cannot_enable_workers() {
        // The test process never sets the host mode, so it is personal.
        assert!(!jatayu_core::host::is_multi_user());
        let config = Config::new(PathBuf::from("/nonexistent/jatayu"), PathBuf::from("/m"));
        assert_eq!(enable(config), Err(InferError::NotMultiUser));
        assert!(pool().is_none());
        assert_eq!(workers_started(), 0, "nothing was started, or even looked for");
    }

    /// The parse lane is not an engine: it runs on personal installations
    /// too, so starting its worker is not counted against the rule that
    /// engines never start there (other tests in the process start one).
    #[test]
    fn the_parse_lane_is_not_counted_among_the_engines() {
        let before = workers_started();
        note_started(Kind::Parse);
        assert_eq!(workers_started(), before);
    }

    #[test]
    fn kinds_have_names_that_parse_back() {
        for kind in Kind::ALL {
            assert_eq!(Kind::parse(kind.as_str()), Some(kind));
        }
        assert_eq!(Kind::parse(" onnx "), Some(Kind::Onnx));
        assert_eq!(Kind::parse("gpu"), None);
        let indices: Vec<usize> = Kind::ALL.iter().map(|k| k.index()).collect();
        assert_eq!(indices, vec![0, 1, 2, 3]);
        assert_eq!(Kind::parse("parse"), Some(Kind::Parse));
    }

    #[test]
    fn the_stale_code_is_not_one_clients_see() {
        assert!(!codes::ALL.contains(&STALE_HANDLE));
        assert!(is_stale(&stale()));
        assert!(!is_stale(&CommandError::new(codes::INTERNAL, "x")));
    }

    #[test]
    fn the_default_limits_are_the_documented_ones() {
        let l = Limits::default();
        assert_eq!(l.breaker_crashes, 4);
        assert_eq!(l.breaker_window, Duration::from_secs(600));
        assert_eq!(l.breaker_pause, Duration::from_secs(600));
        assert_eq!(l.silent_for, Duration::from_secs(15));
        assert_eq!(l.backoff_base, Duration::from_millis(500));
        assert_eq!(l.backoff_max, Duration::from_secs(30));
    }

    #[test]
    fn a_config_starts_the_hidden_entry() {
        let config = Config::new(PathBuf::from("/bin/jatayu"), PathBuf::from("/m"));
        assert_eq!(config.args, vec![OsString::from("__infer")]);
        assert!(config.env.is_empty());
    }

    #[test]
    fn health_serialises_in_camel_case_with_no_content() {
        let health = LaneHealth {
            kind: "onnx".into(),
            state: "ready".into(),
            pid: Some(7),
            in_flight: 1,
            crashes_total: 2,
            crashes_recent: 1,
            last_exit: Some("killed by signal 9".into()),
            last_exit_secs_ago: Some(5),
            paused_for_secs: None,
        };
        let json = serde_json::to_value(&health).unwrap();
        assert_eq!(json["crashesTotal"], 2);
        assert_eq!(json["lastExit"], "killed by signal 9");
        assert!(json.get("crashes_total").is_none());
    }
}
