//! What runs in an engine worker.
//!
//! The same binary as the server, started as `jatayu __infer` (see
//! `jatayu-cli`'s `main`, which hands over to [`main`] before it parses
//! anything). Its standard input is the socket to the server; the server's
//! first frame says which [`Kind`] of worker it is, whether the server is a
//! multi-user one, where the models are and how many threads to use.
//!
//! The worker holds the engines in the same `Resident`s a personal
//! installation does -- so the idle sweep, the decision model's turnstile and
//! the graphics-card fallback all run unchanged, here -- and answers one
//! request at a time per thread. It is never given a key, a vault or a
//! password: audio, prompt text and model names are all that reach it.
//!
//! A worker of [`Kind::Parse`] runs no engine at all: it reads documents
//! ([`parse`]) under a memory limit, and the same entry point answers it.
//!
//! # Surviving and not surviving
//!
//! Each request runs on a thread of its own under `catch_unwind`: a Rust
//! panic becomes an error reply that names no detail (a panic message can quote
//! what the request held). A native abort -- the very thing the worker is
//! for -- takes the worker down and the server notes it, fails what was
//! running and starts another. When the socket closes, the server is gone and
//! the worker exits.
//!
//! A worker is hardened against leaving anything behind: it is not
//! dumpable and its core files are limited to nothing, since a core would hold
//! whatever it was in the middle of reading.
//!
//! # Heartbeat
//!
//! A thread of its own sends a pulse every second and the worker's status
//! when it changes (and every five seconds regardless), so the server can tell
//! a stuck engine from a quiet worker, and answers "is the decision model
//! loaded" without asking.

// What a worker does, reached only from `unix` below: a system without one
// has no use for any of it.
#[cfg(unix)]
mod decide;
#[cfg(unix)]
mod dispatch;
#[cfg(unix)]
mod fake;
#[cfg(unix)]
mod parse;
#[cfg(unix)]
mod speech;
#[cfg(unix)]
mod synth;
#[cfg(unix)]
mod vad;

use std::process::ExitCode;

std::thread_local! {
    /// What a request's thread runs when its engine's own lock is in hand --
    /// say `Started`, for the requests that may wait for it. See
    /// [`engine_entered`].
    static ENTERED: std::cell::RefCell<Option<Box<dyn FnOnce()>>> =
        const { std::cell::RefCell::new(None) };
}

/// Called by an engine the moment the request on this thread has the engine
/// to itself: the decision model's turn and lock, a recogniser's lock. On a
/// shared server requests queue for those, sometimes for a long while, and a
/// request's hard limit must measure the work, not the wait -- otherwise a
/// queue behind somebody's long transcription gets the whole worker killed.
/// Does nothing on a thread that did not ask for it (every personal install,
/// and every request that is not queued).
// Called from the engines, which a build without them (the phone's) has not.
#[cfg_attr(not(any(feature = "speech", feature = "decisions")), allow(dead_code))]
pub(crate) fn engine_entered() {
    if let Some(started) = ENTERED.with(|e| e.borrow_mut().take()) {
        started();
    }
}

/// The entry `jatayu __infer` runs. Returns when the server has gone.
#[cfg(unix)]
pub fn main() -> ExitCode {
    unix::serve()
}

/// Workers need Unix sockets; there is none here.
#[cfg(not(unix))]
pub fn main() -> ExitCode {
    eprintln!("local engines in a process of their own are not supported on this platform");
    ExitCode::FAILURE
}

#[cfg(unix)]
mod unix {
    use super::dispatch::{self, State};
    use crate::error::codes;
    use crate::infer::Kind;
    use crate::infer::status::Status;
    use crate::infer::wire::{
        self, Frame, FrameKind, Hello, HelloOk, Pulse, ReplyHeader, Req, VERSION, WireError,
    };
    use std::collections::{HashMap, HashSet};
    use std::os::fd::AsFd;
    use std::os::unix::net::UnixStream;
    use std::process::ExitCode;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    /// The most requests running at once. Every caller blocks on its own, so
    /// this is generous; it is a bound on threads, not a queue.
    const MAX_RUNNING: usize = 256;

    /// How often the status is sent when nothing changed.
    const STATUS_EVERY: Duration = Duration::from_secs(5);

    fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
        m.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Everything the worker's threads share.
    struct Shared {
        kind: Kind,
        writer: Mutex<UnixStream>,
        state: State,
        /// Requests running now, by job number, and since when.
        running: Mutex<HashMap<u64, Instant>>,
        jobs: AtomicU64,
        /// Ids the server asked to stop before they began.
        cancelled: Mutex<HashSet<u64>>,
    }

    impl Shared {
        /// Send a frame. If the server cannot be written to it has gone, and
        /// so does the worker.
        fn send(&self, frame: &Frame) {
            let written = {
                let mut writer = lock(&self.writer);
                wire::write_frame(&mut *writer, frame)
            };
            if written.is_err() {
                std::process::exit(0);
            }
        }

        fn reply(&self, id: u64, answer: dispatch::Answer) {
            match answer {
                Ok((value, payload)) => self.send(&Frame::json(
                    FrameKind::Reply,
                    id,
                    &ReplyHeader { ok: Some(value), err: None },
                    payload,
                )),
                Err(err) => self.send(&Frame::json(
                    FrameKind::Reply,
                    id,
                    &ReplyHeader { ok: None, err: Some(err) },
                    Vec::new(),
                )),
            }
        }

        fn fail(&self, id: u64, code: &str, message: &str) {
            let err = WireError { code: code.to_string(), message: message.to_string() };
            self.send(&Frame::json(
                FrameKind::Reply,
                id,
                &ReplyHeader { ok: None, err: Some(err) },
                Vec::new(),
            ));
        }
    }

    pub(super) fn serve() -> ExitCode {
        harden();
        let stream = match std::io::stdin().as_fd().try_clone_to_owned() {
            Ok(fd) => UnixStream::from(fd),
            Err(e) => {
                eprintln!("the engine worker could not take its socket: {e}");
                return ExitCode::FAILURE;
            }
        };
        match run(stream) {
            Ok(()) => ExitCode::SUCCESS,
            Err(message) => {
                eprintln!("{message}");
                ExitCode::FAILURE
            }
        }
    }

    /// Not dumpable and no core files: a core would hold what the worker was
    /// in the middle of reading.
    fn harden() {
        // SAFETY: plain system calls with constant arguments.
        unsafe {
            #[cfg(target_os = "linux")]
            libc::prctl(
                libc::PR_SET_DUMPABLE,
                0 as libc::c_ulong,
                0 as libc::c_ulong,
                0 as libc::c_ulong,
                0 as libc::c_ulong,
            );
            let none = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
            libc::setrlimit(libc::RLIMIT_CORE, &none);
        }
    }

    /// The most address space the parse worker may have: four times the
    /// largest document it will be sent, so that a parser which runs away with
    /// memory (a PDF that claims a billion pages, a zip that inflates a
    /// thousandfold) fails here, in a process that only reads, rather than
    /// taking the machine's memory from the server beside it. Where the
    /// system does not take the limit the worker runs without one.
    const PARSE_MEMORY: u64 = 4 * 1024 * 1024 * 1024;

    fn limit_memory() {
        let limit = libc::rlimit {
            rlim_cur: PARSE_MEMORY as libc::rlim_t,
            rlim_max: PARSE_MEMORY as libc::rlim_t,
        };
        // SAFETY: a plain system call with a value that lives through it.
        unsafe {
            libc::setrlimit(libc::RLIMIT_AS, &limit);
        }
    }

    fn run(stream: UnixStream) -> Result<(), String> {
        let mut reader = stream.try_clone().map_err(|e| format!("engine worker: {e}"))?;
        let mut greeting = &stream;

        // The server's first frame.
        let first = wire::read_frame(&mut reader).map_err(|e| format!("engine worker: {e}"))?;
        let hello: Hello = match (first.kind, first.header_as::<Hello>()) {
            (FrameKind::Hello, Ok(hello)) => hello,
            _ => return Err("engine worker: the first frame was not a hello".to_string()),
        };
        if hello.version != VERSION {
            let err = WireError {
                code: codes::UNSUPPORTED.to_string(),
                message: format!(
                    "the engine worker speaks version {VERSION}, not {}",
                    hello.version
                ),
            };
            let refusal = Frame::json(
                FrameKind::Reply,
                0,
                &ReplyHeader { ok: None, err: Some(err.clone()) },
                Vec::new(),
            );
            let _ = wire::write_frame(&mut greeting, &refusal);
            return Err(err.message);
        }
        if hello.host_multi_user {
            jatayu_core::host::set_host_mode(jatayu_core::host::HostMode::MultiUser);
        }
        if hello.kind == Kind::Parse {
            // Reads documents and runs no engine: no models, no threads to
            // budget -- and a limit on what a hostile file can make it take.
            limit_memory();
        } else {
            crate::local::files::set_models_dir_override(hello.models_dir.clone());
            dispatch::apply_threads(hello.threads);
        }

        let ok = HelloOk {
            pid: std::process::id(),
            speech: cfg!(feature = "speech"),
            decisions: cfg!(feature = "decisions"),
        };
        wire::write_frame(&mut greeting, &Frame::json(FrameKind::HelloOk, 0, &ok, Vec::new()))
            .map_err(|e| format!("engine worker: {e}"))?;

        let shared = Arc::new(Shared {
            kind: hello.kind,
            writer: Mutex::new(stream.try_clone().map_err(|e| format!("engine worker: {e}"))?),
            state: State::new(),
            running: Mutex::new(HashMap::new()),
            jobs: AtomicU64::new(0),
            cancelled: Mutex::new(HashSet::new()),
        });
        start_pulse(&shared);

        loop {
            let frame = match wire::read_frame(&mut reader) {
                Ok(frame) => frame,
                // The server went away: so do we.
                Err(_) => return Ok(()),
            };
            match frame.kind {
                FrameKind::Request => start_job(&shared, frame),
                FrameKind::Cancel => {
                    lock(&shared.cancelled).insert(frame.id);
                }
                FrameKind::Bye => return Ok(()),
                _ => {}
            }
        }
    }

    fn start_job(shared: &Arc<Shared>, frame: Frame) {
        let id = frame.id;
        if lock(&shared.running).len() >= MAX_RUNNING {
            if id != 0 {
                shared.fail(id, codes::BUSY, "the engine is busy; try again in a moment");
            }
            return;
        }
        let for_thread = shared.clone();
        let spawned = std::thread::Builder::new()
            .name("infer-job".into())
            .spawn(move || job(&for_thread, frame));
        if spawned.is_err() && id != 0 {
            shared.fail(id, codes::INTERNAL, "the engine could not start work on this");
        }
    }

    /// One request, start to finish.
    fn job(shared: &Arc<Shared>, frame: Frame) {
        let id = frame.id;
        let answered = id != 0;
        if answered && lock(&shared.cancelled).remove(&id) {
            shared.fail(id, codes::CANCELLED, "cancelled before it began");
            return;
        }
        let req: Req = match frame.header_as() {
            Ok(req) => req,
            Err(_) => {
                if answered {
                    shared.fail(id, codes::INVALID, "the engine did not understand the request");
                }
                return;
            }
        };
        if answered {
            // A request that queues for its engine says it has started once
            // it has the engine ([`engine_entered`]), so the limit does not
            // count the wait. A crash while it is still queued then does not
            // blame it either, which it did not cause.
            if matches!(req, Req::DecideChoose { .. } | Req::RecTranscribe { .. }) {
                let queued = shared.clone();
                super::ENTERED.with(|e| {
                    *e.borrow_mut() = Some(Box::new(move || {
                        queued.send(&Frame::bare(FrameKind::Started, id));
                    }));
                });
            } else {
                shared.send(&Frame::bare(FrameKind::Started, id));
            }
        }
        let number = shared.jobs.fetch_add(1, Ordering::Relaxed);
        lock(&shared.running).insert(number, Instant::now());

        let payload = frame.payload;
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            dispatch::handle(&shared.state, shared.kind, id, req, payload)
        }));
        lock(&shared.running).remove(&number);
        // An engine that never took its lock (a refusal, a stale handle)
        // leaves the hook behind; this thread ends here, but be tidy.
        super::ENTERED.with(|e| e.borrow_mut().take());

        if !answered {
            return;
        }
        match outcome {
            Ok(answer) => shared.reply(id, answer),
            // Nothing of the panic is passed on: its message may quote what
            // the request held.
            Err(_) => shared.fail(id, codes::PANIC, "the engine hit an internal error on this"),
        }
    }

    /// The heartbeat, and the status when it changes.
    fn start_pulse(shared: &Arc<Shared>) {
        let shared = shared.clone();
        let spawned = std::thread::Builder::new().name("infer-pulse".into()).spawn(move || {
            let mut last: Option<(Status, Instant)> = None;
            loop {
                let (busy, oldest) = {
                    let running = lock(&shared.running);
                    let now = Instant::now();
                    let oldest = running
                        .values()
                        .map(|since| now.saturating_duration_since(*since).as_millis() as u64)
                        .max()
                        .unwrap_or(0);
                    (running.len() as u32, oldest)
                };
                shared.send(&Frame::json(
                    FrameKind::Pulse,
                    0,
                    &Pulse { busy, oldest_running_ms: oldest },
                    Vec::new(),
                ));
                let status = gather_status();
                let due = match &last {
                    Some((old, at)) => *old != status || at.elapsed() >= STATUS_EVERY,
                    None => true,
                };
                if due {
                    shared.send(&Frame::json(FrameKind::Status, 0, &status, Vec::new()));
                    last = Some((status, Instant::now()));
                }
                std::thread::sleep(Duration::from_secs(1));
            }
        });
        if let Err(e) = spawned {
            eprintln!("the engine worker could not start its heartbeat: {e}");
        }
    }

    /// What this worker has in memory, as the server reads it.
    fn gather_status() -> Status {
        #[allow(unused_mut)]
        let mut status = Status {
            speech_built: Some(cfg!(feature = "speech")),
            decisions_built: Some(cfg!(feature = "decisions")),
            ..Status::default()
        };
        #[cfg(feature = "decisions")]
        for model in jatayu_core::llm::LocalDecisionModel::ALL {
            use crate::local::decide::{self, run};
            status.decide.push(crate::infer::status::DecideStatus {
                model: model.id().to_string(),
                resident: run::resident(model),
                idle: run::idle(model),
                failed: run::failed_to_load(model).map(|e| e.message),
                ms_per_message: decide::ms_per_message(model),
            });
        }
        #[cfg(feature = "speech")]
        {
            for model in jatayu_core::meeting::LocalModel::ALL {
                status.recognisers.push(crate::infer::status::RecogniserStatus {
                    model,
                    loaded: crate::speech::local::recogniser_loaded(model),
                });
            }
            status.kit_loaded = crate::speech::local::kit_loaded();
        }
        status
    }
}
