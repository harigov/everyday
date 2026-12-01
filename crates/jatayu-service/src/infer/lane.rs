//! One worker's life, from the server's side.
//!
//! A [`Lane`] is a worker that may or may not be running. It is started the
//! first time something is asked of it and watched from then on:
//!
//! ```text
//!   Stopped --first call--> Ready --crash--> Backoff --next call--> Ready ...
//!                                       \--too many--> Broken --pause over--> Stopped
//! ```
//!
//! # When a worker dies
//!
//! Whatever the reader sees -- the socket closing, a frame that makes no
//! sense -- every call waiting on that worker is answered at once, never with
//! a made-up value:
//!
//! - A request the worker had **started** is the likeliest cause. It fails
//!   with a sentence that says the engine stopped and is starting again, and
//!   is **not** retried: an input that kills an engine must not be able to
//!   keep killing it.
//! - A request it had only **read** is sent again, once, to the next worker.
//!
//! A restart waits half a second, then a second, doubling to thirty. Four
//! crashes in ten minutes stop it altogether for ten minutes: calls fail at
//! once and say to ask the administrator, and [`Lane::restart`] clears that.
//!
//! # A worker that is stuck, not dead
//!
//! The worker's heartbeat comes from a thread of its own, so a deadlocked
//! engine does not silence it. The watchdog therefore also kills a worker
//! that has gone quiet altogether, and one with a request that has run past
//! the limit for its kind of work. The call that was waiting gets the same
//! answer a crash gives.
//!
//! # Never takes the server down
//!
//! Every failure here is a value. The reader and watchdog threads are plain
//! threads whose panics are caught; the child is asked to die with its parent.

use super::spawn::{Spawned, Spawner};
use super::status::Mirror;
use super::wire::{self, Frame, FrameKind, Hello, HelloOk, Pulse, ReplyHeader, Req, VERSION};
use super::{Config, Kind, LaneHealth, Limits, Reply, stale};
use crate::error::{CommandError, CommandResult, codes};
use std::collections::{HashMap, VecDeque};
use std::io::Read;
use std::os::unix::net::UnixStream;
use std::os::unix::process::ExitStatusExt;
use std::process::Child;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Weak, mpsc};
use std::time::{Duration, Instant};

/// How much of a worker's standard error is kept to say how it died.
const STDERR_TAIL: usize = 8 * 1024;

/// How much of that is written to the log when a worker dies.
const STDERR_LOGGED: usize = 2 * 1024;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

// ---------------------------------------------------------------------------
// The breaker and the backoff: pure
// ---------------------------------------------------------------------------

/// Counts crashes, so that a worker that keeps dying is left alone.
pub(crate) struct Breaker {
    crashes: VecDeque<Instant>,
    max: usize,
    window: Duration,
    pause: Duration,
}

impl Breaker {
    pub fn new(limits: &Limits) -> Self {
        Self {
            crashes: VecDeque::new(),
            max: limits.breaker_crashes.max(1),
            window: limits.breaker_window,
            pause: limits.breaker_pause,
        }
    }

    fn forget_old(&mut self, now: Instant) {
        while let Some(first) = self.crashes.front() {
            if now.saturating_duration_since(*first) >= self.window {
                self.crashes.pop_front();
            } else {
                break;
            }
        }
    }

    /// Note a crash at `now`. `Some(until)` when it is the one that trips the
    /// breaker: the worker is not to be started before then.
    pub fn record(&mut self, now: Instant) -> Option<Instant> {
        self.forget_old(now);
        self.crashes.push_back(now);
        (self.crashes.len() >= self.max).then(|| now + self.pause)
    }

    /// Crashes within the window as of `now`.
    pub fn recent(&mut self, now: Instant) -> usize {
        self.forget_old(now);
        self.crashes.len()
    }

    pub fn clear(&mut self) {
        self.crashes.clear();
    }
}

/// How long to wait before restarting after the `recent`th crash in a row:
/// the base, doubling each time, up to the cap.
pub(crate) fn backoff(recent: usize, limits: &Limits) -> Duration {
    let doublings = recent.saturating_sub(1).min(20) as u32;
    limits.backoff_base.saturating_mul(1u32 << doublings).min(limits.backoff_max)
}

/// How a worker's end reads in a sentence, from its exit code or the signal
/// that ended it.
pub(crate) fn describe_exit(code: Option<i32>, signal: Option<i32>) -> String {
    match (signal, code) {
        (Some(4), _) => "crashed (signal 4, an instruction the processor does not have)".into(),
        (Some(6), _) => "stopped by an abort in the engine (signal 6)".into(),
        (Some(7), _) => "crashed (signal 7, a bad memory access)".into(),
        (Some(9), _) => "killed by signal 9 (the system may have run out of memory)".into(),
        (Some(11), _) => "crashed (signal 11, a bad memory access)".into(),
        (Some(15), _) => "ended by signal 15".into(),
        (Some(s), _) => format!("ended by signal {s}"),
        (None, Some(0)) => "exited".into(),
        (None, Some(c)) => format!("exited with status {c}"),
        (None, None) => "ended".into(),
    }
}

/// How long a started request of this kind may run before the worker is
/// killed.
pub(crate) fn hard_limit(req: &Req, limits: &Limits) -> Duration {
    match req {
        Req::DecideChoose { .. } => limits.decide_hard,
        Req::Parse { .. } | Req::ParseResource { .. } => limits.parse_hard,
        _ => limits.long_hard,
    }
}

// ---------------------------------------------------------------------------
// One connection to one running worker
// ---------------------------------------------------------------------------

/// What a waiting call is told.
enum Outcome {
    Reply(Frame),
    /// The worker is gone. `suspect` is whether it had started this request.
    Lost {
        suspect: bool,
    },
}

struct Pending {
    tx: mpsc::Sender<Outcome>,
    /// When the worker said it began; `None` while it has only been read.
    started_at: Option<Instant>,
    /// How long it may run from then.
    hard: Duration,
}

/// A running worker and the socket to it.
pub(crate) struct Conn {
    /// Which start of this lane's worker this is. A handle or session names
    /// one, and means nothing on the next.
    pub epoch: u64,
    pub pid: u32,
    writer: Mutex<UnixStream>,
    pending: Mutex<HashMap<u64, Pending>>,
    dead: AtomicBool,
    child: Mutex<Child>,
    /// Why the supervisor ended it, when it did.
    killed_for: Mutex<Option<String>>,
    last_heard: Mutex<Instant>,
    stderr_tail: Mutex<VecDeque<u8>>,
    stderr_thread: Mutex<Option<std::thread::JoinHandle<()>>>,
}

impl Conn {
    pub fn is_dead(&self) -> bool {
        self.dead.load(Ordering::SeqCst)
    }

    /// Wait for the answer to `id`. `None` if the worker is already gone.
    fn register(&self, id: u64, hard: Duration) -> Option<mpsc::Receiver<Outcome>> {
        let mut pending = lock(&self.pending);
        if self.is_dead() {
            return None;
        }
        let (tx, rx) = mpsc::channel();
        pending.insert(id, Pending { tx, started_at: None, hard });
        Some(rx)
    }

    fn unregister(&self, id: u64) {
        lock(&self.pending).remove(&id);
    }

    pub fn in_flight(&self) -> u32 {
        lock(&self.pending).len() as u32
    }

    pub fn send(&self, frame: &Frame) -> std::io::Result<()> {
        let mut writer = lock(&self.writer);
        wire::write_frame(&mut *writer, frame)
    }

    /// Answer everything waiting: the worker is gone.
    fn lost(&self) {
        let mut pending = lock(&self.pending);
        self.dead.store(true, Ordering::SeqCst);
        for (_, p) in pending.drain() {
            let _ = p.tx.send(Outcome::Lost { suspect: p.started_at.is_some() });
        }
    }

    fn on_frame(&self, frame: Frame, mirror: &Mirror, kind: Kind) {
        *lock(&self.last_heard) = Instant::now();
        match frame.kind {
            FrameKind::Started => {
                if let Some(p) = lock(&self.pending).get_mut(&frame.id) {
                    p.started_at = Some(Instant::now());
                }
            }
            FrameKind::Reply => {
                let waiting = lock(&self.pending).remove(&frame.id);
                if let Some(p) = waiting {
                    let _ = p.tx.send(Outcome::Reply(frame));
                }
            }
            FrameKind::Pulse => {
                // Only its arrival matters here; what it says is for health.
                let _ = frame.header_as::<Pulse>();
            }
            FrameKind::Status => match frame.header_as() {
                Ok(status) => mirror.set(kind, status),
                Err(e) => tracing::debug!(error = %e, "an engine's status was not understood"),
            },
            _ => {}
        }
    }

    fn quiet_for(&self) -> Duration {
        lock(&self.last_heard).elapsed()
    }

    /// A started request that has run past its limit, and for how long.
    fn overdue(&self) -> Option<Duration> {
        let now = Instant::now();
        lock(&self.pending)
            .values()
            .filter_map(|p| {
                let ran = now.saturating_duration_since(p.started_at?);
                (ran > p.hard).then_some(p.hard)
            })
            .max()
    }

    /// End the worker's whole process group, if it is still running, and say
    /// why. Done under the child's lock, which is also where it is reaped, so
    /// a process id that has been given to somebody else is never signalled.
    pub fn kill(&self, why: &str) {
        let mut child = lock(&self.child);
        if matches!(child.try_wait(), Ok(None)) {
            *lock(&self.killed_for) = Some(why.to_string());
            // SAFETY: `kill` with a process-group id of a child we started
            // and have not yet reaped.
            unsafe {
                libc::kill(-(self.pid as i32), libc::SIGKILL);
            }
            let _ = child.kill();
        }
    }

    /// Wait up to `patience` for the process to be gone, ending it if it is
    /// not, and say how it went.
    fn reap(&self, patience: Duration) -> String {
        let deadline = Instant::now() + patience;
        let status = loop {
            {
                let mut child = lock(&self.child);
                match child.try_wait() {
                    Ok(Some(status)) => break Some(status),
                    Ok(None) => {}
                    Err(_) => break None,
                }
                if Instant::now() >= deadline {
                    let mut why = lock(&self.killed_for);
                    why.get_or_insert_with(|| "did not end when its connection did".to_string());
                    drop(why);
                    // SAFETY: as in `kill`.
                    unsafe {
                        libc::kill(-(self.pid as i32), libc::SIGKILL);
                    }
                    let _ = child.kill();
                    break child.wait().ok();
                }
            }
            std::thread::sleep(Duration::from_millis(10));
        };
        if let Some(why) = lock(&self.killed_for).clone() {
            return why;
        }
        match status {
            Some(s) => describe_exit(s.code(), s.signal()),
            None => describe_exit(None, None),
        }
    }

    /// Close the socket, which a worker reads as its parent going.
    fn shutdown(&self) {
        let _ = lock(&self.writer).shutdown(std::net::Shutdown::Both);
    }

    fn take_stderr(&self) -> String {
        if let Some(thread) = lock(&self.stderr_thread).take() {
            let _ = thread.join();
        }
        let tail = std::mem::take(&mut *lock(&self.stderr_tail));
        let bytes: Vec<u8> = tail.into_iter().collect();
        let text = String::from_utf8_lossy(&bytes);
        let text = text.trim();
        let start = text.len().saturating_sub(STDERR_LOGGED);
        // Not in the middle of a character.
        let start = (start..=text.len()).find(|i| text.is_char_boundary(*i)).unwrap_or(text.len());
        text[start..].to_string()
    }
}

fn keep_stderr(conn: &Arc<Conn>, mut stderr: std::process::ChildStderr) {
    let for_thread = conn.clone();
    let spawned = std::thread::Builder::new().name("infer-stderr".into()).spawn(move || {
        let mut buf = [0u8; 1024];
        loop {
            match stderr.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    let mut tail = lock(&for_thread.stderr_tail);
                    tail.extend(&buf[..n]);
                    while tail.len() > STDERR_TAIL {
                        tail.pop_front();
                    }
                }
            }
        }
    });
    match spawned {
        Ok(handle) => *lock(&conn.stderr_thread) = Some(handle),
        Err(e) => tracing::warn!(error = %e, "could not watch an engine worker's error output"),
    }
}

// ---------------------------------------------------------------------------
// The lane
// ---------------------------------------------------------------------------

enum State {
    /// Not running, and nothing wrong: not asked for yet, or restarted by
    /// hand, or a pause is over.
    Stopped,
    Ready(Arc<Conn>),
    /// It stopped; the next start waits until then.
    Backoff {
        until: Instant,
    },
    /// Too many crashes: not started before then.
    Broken {
        until: Instant,
    },
}

struct HealthLog {
    breaker: Breaker,
    total: u64,
    last_exit: Option<(String, Instant)>,
}

/// How one call is to go.
#[derive(Clone, Copy)]
pub(crate) struct CallSpec {
    /// How long the worker may run it once begun.
    pub hard: Duration,
    /// How long the caller will wait in all; the worker is told to stop and
    /// the caller gets `timed_out`.
    pub within: Option<Duration>,
    /// The start of the worker a handle belongs to: a call on a different
    /// one is [`stale`] rather than sent.
    pub generation: Option<u64>,
    /// Whether to wait out a restart's backoff. A stream that can drop a
    /// window and try again does not.
    pub wait: bool,
}

pub(crate) struct Lane {
    kind: Kind,
    config: Arc<Config>,
    spawner: Arc<Spawner>,
    mirror: Arc<Mirror>,
    state: Mutex<State>,
    generation: AtomicU64,
    health: Mutex<HealthLog>,
}

fn restarting() -> CommandError {
    CommandError::new(codes::UNREACHABLE, "the local model engine is starting again")
}

fn paused() -> CommandError {
    CommandError::new(
        codes::UNREACHABLE,
        "local models are paused after repeated crashes; ask the administrator",
    )
}

fn stopped_on_this() -> CommandError {
    CommandError::new(
        codes::INTERNAL,
        "the local model engine stopped while working on this; it is starting again",
    )
}

/// Which step a caller takes after looking at a lane's state.
enum Step {
    Use(Arc<Conn>),
    Sleep(Duration),
    Fail(CommandError),
    Start,
    Reset,
}

impl Lane {
    /// A lane, and the thread that watches it.
    pub fn new(
        kind: Kind,
        config: Arc<Config>,
        spawner: Arc<Spawner>,
        mirror: Arc<Mirror>,
    ) -> Arc<Self> {
        let limits = config.limits;
        let lane = Arc::new(Self {
            kind,
            config,
            spawner,
            mirror,
            state: Mutex::new(State::Stopped),
            generation: AtomicU64::new(0),
            health: Mutex::new(HealthLog {
                breaker: Breaker::new(&limits),
                total: 0,
                last_exit: None,
            }),
        });
        let weak = Arc::downgrade(&lane);
        let tick = limits.tick;
        let spawned = std::thread::Builder::new()
            .name(format!("infer-{}-watchdog", kind.as_str()))
            .spawn(move || watch(weak, tick));
        if let Err(e) = spawned {
            tracing::warn!(error = %e, "could not start the watchdog of an engine worker");
        }
        lane
    }

    /// The running worker, starting one if need be.
    fn conn(self: &Arc<Self>, wait: bool) -> CommandResult<Arc<Conn>> {
        loop {
            let mut state = lock(&self.state);
            let now = Instant::now();
            let step = match &*state {
                State::Ready(conn) if !conn.is_dead() => Step::Use(conn.clone()),
                // The reader has seen it die and is about to say so.
                State::Ready(_) if wait => Step::Sleep(Duration::from_millis(20)),
                State::Ready(_) => Step::Fail(restarting()),
                State::Broken { until } if now < *until => Step::Fail(paused()),
                State::Broken { .. } => Step::Reset,
                State::Backoff { until } if now < *until && wait => Step::Sleep(*until - now),
                State::Backoff { until } if now < *until => Step::Fail(restarting()),
                State::Backoff { .. } | State::Stopped => Step::Start,
            };
            match step {
                Step::Use(conn) => return Ok(conn),
                Step::Fail(e) => return Err(e),
                Step::Sleep(d) => {
                    drop(state);
                    std::thread::sleep(d);
                }
                Step::Reset => {
                    lock(&self.health).breaker.clear();
                    *state = State::Stopped;
                }
                Step::Start => match self.start() {
                    Ok(conn) => {
                        *state = State::Ready(conn.clone());
                        return Ok(conn);
                    }
                    Err(e) => {
                        self.note_crash(&mut state, format!("could not be started: {}", e.message));
                        return Err(e);
                    }
                },
            }
        }
    }

    /// Count a crash and decide when the next start may be. The caller holds
    /// the state lock.
    fn note_crash(&self, state: &mut State, how: String) {
        let now = Instant::now();
        let mut log = lock(&self.health);
        log.total += 1;
        log.last_exit = Some((how, now));
        let limits = &self.config.limits;
        *state = match log.breaker.record(now) {
            Some(until) => State::Broken { until },
            None => State::Backoff { until: now + backoff(log.breaker.recent(now), limits) },
        };
    }

    /// Start a worker and say hello to it. The caller holds the state lock,
    /// so a second caller waits for this one rather than starting another.
    fn start(self: &Arc<Self>) -> CommandResult<Arc<Conn>> {
        let kind = self.kind;
        let could_not = |what: String| {
            CommandError::new(
                codes::UNREACHABLE,
                format!("could not start the {} engine: {what}", kind.as_str()),
            )
        };
        let Spawned { mut child, stream, stderr } =
            self.spawner.start(&self.config, kind).map_err(|e| could_not(e.to_string()))?;
        let pid = child.id();

        let hello = Hello {
            version: VERSION,
            kind,
            host_multi_user: jatayu_core::host::is_multi_user(),
            models_dir: self.config.models_dir.clone(),
            threads: self.config.threads,
        };
        let shaken = (|| -> Result<HelloOk, String> {
            let mut socket = &stream;
            stream
                .set_read_timeout(Some(self.config.limits.handshake))
                .map_err(|e| e.to_string())?;
            wire::write_frame(&mut socket, &Frame::json(FrameKind::Hello, 0, &hello, Vec::new()))
                .map_err(|e| e.to_string())?;
            let answer = wire::read_frame(&mut socket).map_err(|e| e.to_string())?;
            match answer.kind {
                FrameKind::HelloOk => answer.header_as::<HelloOk>().map_err(|e| e.to_string()),
                FrameKind::Reply => match answer.header_as::<ReplyHeader>() {
                    Ok(ReplyHeader { err: Some(e), .. }) => Err(e.message),
                    _ => Err("it answered something else".to_string()),
                },
                _ => Err("it answered something else".to_string()),
            }
        })();
        let ok = match shaken {
            Ok(ok) => ok,
            Err(why) => {
                // Just started, so not yet reaped: safe to signal.
                // SAFETY: as in `Conn::kill`.
                unsafe {
                    libc::kill(-(pid as i32), libc::SIGKILL);
                }
                let _ = child.kill();
                let _ = child.wait();
                return Err(could_not(why));
            }
        };
        let _ = stream.set_read_timeout(None);
        let reader = stream.try_clone().map_err(|e| {
            // SAFETY: as above; the child is not yet reaped.
            unsafe {
                libc::kill(-(pid as i32), libc::SIGKILL);
            }
            let _ = child.kill();
            let _ = child.wait();
            could_not(e.to_string())
        })?;

        let epoch = self.generation.fetch_add(1, Ordering::SeqCst) + 1;
        let conn = Arc::new(Conn {
            epoch,
            pid,
            writer: Mutex::new(stream),
            pending: Mutex::new(HashMap::new()),
            dead: AtomicBool::new(false),
            child: Mutex::new(child),
            killed_for: Mutex::new(None),
            last_heard: Mutex::new(Instant::now()),
            stderr_tail: Mutex::new(VecDeque::new()),
            stderr_thread: Mutex::new(None),
        });
        if let Some(stderr) = stderr {
            keep_stderr(&conn, stderr);
        }
        self.mirror.set(
            kind,
            super::status::Status {
                speech_built: Some(ok.speech),
                decisions_built: Some(ok.decisions),
                ..super::status::Status::default()
            },
        );
        spawn_reader(self, conn.clone(), reader);
        tracing::info!(kind = kind.as_str(), pid, "started an engine worker");
        Ok(conn)
    }

    /// The reader saw `conn` end. Say how, and settle the lane's state --
    /// unless it was already replaced (restarted by hand).
    fn worker_gone(self: &Arc<Self>, conn: &Arc<Conn>) {
        let exit = conn.reap(Duration::from_millis(500));
        let stderr = conn.take_stderr();
        self.mirror.lost(self.kind);
        let mut state = lock(&self.state);
        let current = matches!(&*state, State::Ready(c) if c.epoch == conn.epoch);
        if !current {
            return;
        }
        if stderr.is_empty() {
            tracing::warn!(kind = self.kind.as_str(), %exit, "an engine worker stopped");
        } else {
            tracing::warn!(kind = self.kind.as_str(), %exit, stderr = %stderr, "an engine worker stopped");
        }
        self.note_crash(&mut state, exit);
    }

    /// One look by the watchdog.
    fn check(self: &Arc<Self>) {
        let conn = match &*lock(&self.state) {
            State::Ready(conn) if !conn.is_dead() => conn.clone(),
            _ => return,
        };
        let limits = &self.config.limits;
        if conn.quiet_for() > limits.silent_for {
            conn.kill("stopped answering");
        } else if conn.overdue().is_some() {
            conn.kill("took too long over a request");
        }
    }

    /// Send `frame` and wait for its answer, and which start of the worker
    /// gave it. See the module doc for what a worker's death does to the call.
    pub fn call(self: &Arc<Self>, frame: &Frame, spec: CallSpec) -> CommandResult<(Frame, u64)> {
        let mut resent = false;
        loop {
            let conn = self.conn(spec.wait)?;
            if spec.generation.is_some_and(|g| g != conn.epoch) {
                return Err(stale());
            }
            let Some(rx) = conn.register(frame.id, spec.hard) else {
                // It died between being found and being used.
                if spec.generation.is_some() {
                    return Err(stale());
                }
                continue;
            };
            if conn.send(frame).is_err() {
                // The reader will see the socket go and answer us.
                conn.kill("its connection failed");
            }
            let outcome = match spec.within {
                Some(within) => match rx.recv_timeout(within) {
                    Ok(outcome) => outcome,
                    Err(mpsc::RecvTimeoutError::Timeout) => {
                        conn.unregister(frame.id);
                        let _ = conn.send(&Frame::bare(FrameKind::Cancel, frame.id));
                        return Err(CommandError::new(
                            codes::TIMED_OUT,
                            "the local model engine did not answer in time",
                        ));
                    }
                    Err(mpsc::RecvTimeoutError::Disconnected) => Outcome::Lost { suspect: true },
                },
                None => rx.recv().unwrap_or(Outcome::Lost { suspect: true }),
            };
            match outcome {
                Outcome::Reply(reply) => return Ok((reply, conn.epoch)),
                Outcome::Lost { suspect: true } => return Err(stopped_on_this()),
                Outcome::Lost { suspect: false } => {
                    if spec.generation.is_some() {
                        return Err(stale());
                    }
                    if resent {
                        // It went before it began this one, twice: the
                        // machine's or the worker's trouble, not this
                        // request's, so it is not blamed on it (a document
                        // would be recorded as unreadable for good).
                        return Err(restarting());
                    }
                    resent = true;
                }
            }
        }
    }

    /// Send `frame` to the running worker, if there is one, and do not wait.
    pub fn notify(&self, frame: &Frame, generation: Option<u64>) {
        let conn = match &*lock(&self.state) {
            State::Ready(conn) if !conn.is_dead() => conn.clone(),
            _ => return,
        };
        if generation.is_some_and(|g| g != conn.epoch) {
            return;
        }
        let _ = conn.send(frame);
    }

    /// Whether a worker is running now.
    pub fn running(&self) -> bool {
        matches!(&*lock(&self.state), State::Ready(c) if !c.is_dead())
    }

    /// End the worker, if it is running, and clear a pause: the next call
    /// starts a fresh one. For the administrator.
    pub fn restart(&self) {
        let old = {
            let mut state = lock(&self.state);
            lock(&self.health).breaker.clear();
            std::mem::replace(&mut *state, State::Stopped)
        };
        if let State::Ready(conn) = old {
            conn.kill("restarted by the administrator");
        }
    }

    pub fn kind(&self) -> Kind {
        self.kind
    }

    pub fn health(&self) -> LaneHealth {
        let state = lock(&self.state);
        let mut log = lock(&self.health);
        let now = Instant::now();
        let (name, pid, in_flight, paused_for) = match &*state {
            State::Stopped => ("stopped", None, 0, None),
            State::Ready(c) if !c.is_dead() => ("ready", Some(c.pid), c.in_flight(), None),
            State::Ready(_) => ("restarting", None, 0, None),
            State::Backoff { .. } => ("restarting", None, 0, None),
            State::Broken { until } => {
                ("paused", None, 0, Some(until.saturating_duration_since(now).as_secs()))
            }
        };
        LaneHealth {
            kind: self.kind.as_str().to_string(),
            state: name.to_string(),
            pid,
            in_flight,
            crashes_total: log.total,
            crashes_recent: log.breaker.recent(now) as u32,
            last_exit: log.last_exit.as_ref().map(|(how, _)| how.clone()),
            last_exit_secs_ago: log.last_exit.as_ref().map(|(_, at)| at.elapsed().as_secs()),
            paused_for_secs: paused_for,
        }
    }
}

impl Drop for Lane {
    /// The pool is gone: let the worker know by closing its socket, and make
    /// sure of it.
    fn drop(&mut self) {
        let state = std::mem::replace(
            self.state.get_mut().unwrap_or_else(|e| e.into_inner()),
            State::Stopped,
        );
        if let State::Ready(conn) = state {
            conn.shutdown();
            conn.kill("the server stopped");
        }
    }
}

/// The watchdog: look once a tick until the lane is gone.
fn watch(lane: Weak<Lane>, tick: Duration) {
    loop {
        std::thread::sleep(tick);
        let Some(lane) = lane.upgrade() else { return };
        let looked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| lane.check()));
        if looked.is_err() {
            tracing::error!("an engine watchdog panicked; it carries on");
        }
    }
}

/// Read `conn`'s socket until it ends, then settle what that means.
fn spawn_reader(lane: &Arc<Lane>, conn: Arc<Conn>, mut reader: UnixStream) {
    let weak = Arc::downgrade(lane);
    let mirror = lane.mirror.clone();
    let kind = lane.kind;
    let for_thread = conn.clone();
    let spawned = std::thread::Builder::new()
        .name(format!("infer-{}-reader", kind.as_str()))
        .spawn(move || {
            let read = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                while let Ok(frame) = wire::read_frame(&mut reader) {
                    if frame.kind == FrameKind::Bye {
                        break;
                    }
                    for_thread.on_frame(frame, &mirror, kind);
                }
            }));
            if read.is_err() {
                tracing::error!("an engine worker's reader panicked");
            }
            for_thread.lost();
            match weak.upgrade() {
                Some(lane) => lane.worker_gone(&for_thread),
                // The pool is gone: nobody is left to restart it, but it must
                // not be left a zombie.
                None => {
                    for_thread.reap(Duration::from_millis(500));
                }
            }
        });
    if let Err(e) = spawned {
        tracing::error!(error = %e, "could not start the reader of an engine worker");
        conn.kill("its reader could not be started");
        conn.lost();
    }
}

/// A [`Reply`] out of a reply frame, or the error it carries.
pub(crate) fn reply_of(frame: Frame) -> CommandResult<Reply> {
    let header: ReplyHeader = frame.header_as().map_err(|e| {
        CommandError::new(codes::INTERNAL, format!("the engine's answer was not understood: {e}"))
    })?;
    match header {
        ReplyHeader { err: Some(e), .. } => Err(e.into()),
        ReplyHeader { ok, .. } => {
            Ok(Reply { header: ok.unwrap_or(serde_json::Value::Null), payload: frame.payload })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn limits() -> Limits {
        Limits::default()
    }

    #[test]
    fn the_fourth_crash_in_ten_minutes_trips_the_breaker() {
        let mut breaker = Breaker::new(&limits());
        let t0 = Instant::now();
        assert_eq!(breaker.record(t0), None);
        assert_eq!(breaker.record(t0 + Duration::from_secs(60)), None);
        assert_eq!(breaker.record(t0 + Duration::from_secs(120)), None);
        let at = t0 + Duration::from_secs(180);
        assert_eq!(breaker.record(at), Some(at + Duration::from_secs(600)));
    }

    #[test]
    fn crashes_that_are_old_enough_do_not_count() {
        let mut breaker = Breaker::new(&limits());
        let t0 = Instant::now();
        for i in 0..3 {
            assert_eq!(breaker.record(t0 + Duration::from_secs(i)), None);
        }
        // Eleven minutes on, those three are forgotten.
        let later = t0 + Duration::from_secs(11 * 60);
        assert_eq!(breaker.recent(later), 0);
        assert_eq!(breaker.record(later), None);
        assert_eq!(breaker.recent(later), 1);
    }

    #[test]
    fn clearing_the_breaker_forgets_everything() {
        let mut breaker = Breaker::new(&limits());
        let t0 = Instant::now();
        for i in 0..4 {
            breaker.record(t0 + Duration::from_secs(i));
        }
        breaker.clear();
        assert_eq!(breaker.recent(t0 + Duration::from_secs(5)), 0);
        assert_eq!(breaker.record(t0 + Duration::from_secs(6)), None);
    }

    #[test]
    fn a_breaker_of_one_trips_at_once() {
        let mut one = limits();
        one.breaker_crashes = 1;
        let mut breaker = Breaker::new(&one);
        let now = Instant::now();
        assert!(breaker.record(now).is_some());
    }

    #[test]
    fn the_backoff_doubles_from_half_a_second_to_thirty() {
        let l = limits();
        let secs: Vec<f64> = (1..=9).map(|n| backoff(n, &l).as_secs_f64()).collect();
        assert_eq!(secs, vec![0.5, 1.0, 2.0, 4.0, 8.0, 16.0, 30.0, 30.0, 30.0]);
        // No crashes recorded still waits the base, never zero or overflow.
        assert_eq!(backoff(0, &l), Duration::from_millis(500));
        assert_eq!(backoff(usize::MAX, &l), Duration::from_secs(30));
    }

    #[test]
    fn exits_are_described_by_what_ended_them() {
        assert!(describe_exit(None, Some(6)).contains("abort"));
        assert!(describe_exit(None, Some(9)).contains("signal 9"));
        assert!(describe_exit(None, Some(9)).contains("memory"));
        assert!(describe_exit(None, Some(11)).contains("signal 11"));
        assert_eq!(describe_exit(None, Some(31)), "ended by signal 31");
        assert_eq!(describe_exit(Some(0), None), "exited");
        assert_eq!(describe_exit(Some(3), None), "exited with status 3");
        assert_eq!(describe_exit(None, None), "ended");
    }

    #[test]
    fn a_decision_has_a_shorter_leash_than_a_long_recognition() {
        let l = limits();
        let choose = Req::DecideChoose {
            model: "d3Nano".into(),
            instructions: String::new(),
            state: String::new(),
            options: Vec::new(),
            class: super::super::wire::Class::Background,
        };
        assert_eq!(hard_limit(&choose, &l), Duration::from_secs(600));
        assert_eq!(hard_limit(&Req::KitVad, &l), Duration::from_secs(1800));
        assert_eq!(hard_limit(&Req::Hang, &l), Duration::from_secs(1800));
    }

    #[test]
    fn a_reply_frame_is_an_answer_or_an_error() {
        let ok = Frame::json(
            FrameKind::Reply,
            1,
            &ReplyHeader { ok: Some(serde_json::json!({"n": 3})), err: None },
            vec![1, 2],
        );
        let reply = reply_of(ok).unwrap();
        assert_eq!(reply.header["n"], 3);
        assert_eq!(reply.payload, vec![1, 2]);

        let none = Frame::json(FrameKind::Reply, 1, &ReplyHeader::default(), Vec::new());
        assert_eq!(reply_of(none).unwrap().header, serde_json::Value::Null);

        let bad = Frame::json(
            FrameKind::Reply,
            1,
            &ReplyHeader {
                ok: None,
                err: Some(wire::WireError { code: "invalid".into(), message: "too long".into() }),
            },
            Vec::new(),
        );
        let e = reply_of(bad).unwrap_err();
        assert_eq!((e.code.as_str(), e.message.as_str()), ("invalid", "too long"));

        let garbled = Frame { header: b"not json".to_vec(), ..Frame::bare(FrameKind::Reply, 1) };
        assert_eq!(reply_of(garbled).unwrap_err().code, codes::INTERNAL);
    }

    #[test]
    fn the_messages_a_person_may_read_say_what_to_do() {
        assert_eq!(paused().code, codes::UNREACHABLE);
        assert!(paused().message.contains("administrator"));
        assert_eq!(stopped_on_this().code, codes::INTERNAL);
        assert!(stopped_on_this().message.contains("starting again"));
        assert_eq!(restarting().code, codes::UNREACHABLE);
    }
}
