//! The [`Pool`]: what the rest of the crate calls to use an engine that runs in
//! a worker.
//!
//! Every call blocks the calling thread until the worker answers, because every
//! caller already is on a blocking thread (`service::blocking`) -- an engine
//! call is never made on the async runtime. The reader thread of each worker
//! hands answers back to the thread that asked, by request id.
//!
//! This is the one choke point between the server and the engines. Anything
//! that later has to treat people fairly (a queue per person in front of the
//! shared models) goes in [`Pool::call`].

use super::lane::{CallSpec, Lane, hard_limit, reply_of};
use super::spawn::Spawner;
use super::status::{Mirror, Status};
use super::wire::{Frame, FrameKind, Req};
use super::{Config, Kind, LaneHealth, Limits, Reply};
use crate::error::CommandResult;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

/// The workers of one server.
pub struct Pool {
    lanes: [Arc<Lane>; 4],
    mirror: Arc<Mirror>,
    ids: Arc<AtomicU64>,
    limits: Limits,
    // Held so the thread that starts workers lives as long as they do.
    _spawner: Arc<Spawner>,
}

impl Pool {
    /// A pool that starts a worker of each kind the first time it is used.
    /// Starts nothing now beyond a watchdog thread per kind.
    pub fn new(config: Config) -> Pool {
        let limits = config.limits;
        let config = Arc::new(config);
        let spawner = Arc::new(Spawner::new());
        let mirror = Arc::new(Mirror::new());
        let lane = |kind| Lane::new(kind, config.clone(), spawner.clone(), mirror.clone());
        Pool {
            lanes: [lane(Kind::Llama), lane(Kind::Onnx), lane(Kind::Voice), lane(Kind::Parse)],
            mirror,
            ids: Arc::new(AtomicU64::new(0)),
            limits,
            _spawner: spawner,
        }
    }

    fn lane(&self, kind: Kind) -> &Arc<Lane> {
        &self.lanes[kind.index()]
    }

    /// A request id no other request of this pool has: never `0`, which means
    /// "no answer wanted".
    fn next_id(&self) -> u64 {
        self.ids.fetch_add(1, Ordering::Relaxed) + 1
    }

    /// Ask the `kind` worker, starting it if need be, and wait for the answer.
    ///
    /// A worker that dies while working on this fails it with
    /// `codes::INTERNAL` and a sentence saying the engine is starting again;
    /// one that had only been sent it is sent it once more to the next. A
    /// worker that has crashed too often answers `codes::UNREACHABLE` at once.
    /// An error the worker itself gave comes back as it gave it.
    pub fn call(&self, kind: Kind, req: &Req, payload: &[u8]) -> CommandResult<Reply> {
        self.run(kind, req, payload, None)
    }

    /// [`Self::call`], giving up after `within`: the caller gets
    /// `codes::TIMED_OUT` and the worker is told to drop the request if it has
    /// not begun it. The worker is not killed.
    pub fn call_within(
        &self,
        kind: Kind,
        req: &Req,
        payload: &[u8],
        within: Duration,
    ) -> CommandResult<Reply> {
        self.run(kind, req, payload, Some(within))
    }

    fn run(
        &self,
        kind: Kind,
        req: &Req,
        payload: &[u8],
        within: Option<Duration>,
    ) -> CommandResult<Reply> {
        let frame = Frame::json(FrameKind::Request, self.next_id(), req, payload.to_vec());
        let spec =
            CallSpec { hard: hard_limit(req, &self.limits), within, generation: None, wait: true };
        let (answer, _) = self.lane(kind).call(&frame, spec)?;
        reply_of(answer)
    }

    /// Send `req` to the `kind` worker if one is running and do not wait for
    /// anything. For letting go of a handle, which must not start a worker
    /// just to say so.
    pub fn notify(&self, kind: Kind, req: &Req) {
        // Id 0: the worker does not answer.
        let frame = Frame::json(FrameKind::Request, 0, req, Vec::new());
        self.lane(kind).notify(&frame, None);
    }

    /// Open something that lives on one worker for a while -- a voice-detector
    /// session -- by sending `req` (which must be a `Req::VadOpen`). Does not
    /// wait out a restart: a stream that cannot be opened now says so, and the
    /// caller tries again with its next window.
    pub fn open_stream(&self, kind: Kind, req: &Req) -> CommandResult<Stream> {
        let id = self.next_id();
        let frame = Frame::json(FrameKind::Request, id, req, Vec::new());
        let spec = CallSpec {
            hard: hard_limit(req, &self.limits),
            within: None,
            generation: None,
            wait: false,
        };
        let lane = self.lane(kind).clone();
        let (answer, epoch) = lane.call(&frame, spec)?;
        reply_of(answer)?;
        let close = match req {
            Req::VadOpen { .. } => Some(Req::VadClose { session: id }),
            _ => None,
        };
        Ok(Stream {
            lane,
            session: id,
            epoch,
            ids: self.ids.clone(),
            hard: self.limits.long_hard,
            close,
        })
    }

    /// What the workers last said of themselves. See [`Status`].
    pub fn status(&self) -> Arc<Status> {
        self.mirror.status()
    }

    /// Each engine worker's condition: state, crash counts, how it last
    /// ended. Nothing of what it was asked. The parse worker has a pool of
    /// its own and is not listed here.
    pub fn health(&self) -> Vec<LaneHealth> {
        self.lanes
            .iter()
            .filter(|lane| lane.kind() != Kind::Parse)
            .map(|lane| lane.health())
            .collect()
    }

    /// The parse worker's condition, for the pool [`super::parse`] keeps.
    pub fn parse_health(&self) -> LaneHealth {
        self.lane(Kind::Parse).health()
    }

    /// End the `kind` worker if it is running and clear a pause after repeated
    /// crashes: the next call starts a fresh one. For the administrator.
    pub fn restart(&self, kind: Kind) {
        self.lane(kind).restart();
    }

    /// Whether a `kind` worker is running now. Never starts one.
    pub fn running(&self, kind: Kind) -> bool {
        self.lane(kind).running()
    }
}

/// Something open on one start of one worker: a voice-detector session.
///
/// It means nothing to the worker that replaces a dead one, so a call on it
/// after a restart fails with the crate's stale marker
/// ([`super::is_stale`]) and the owner opens another. Dropping it closes the
/// session, if its worker is still the one running.
pub struct Stream {
    lane: Arc<Lane>,
    session: u64,
    epoch: u64,
    ids: Arc<AtomicU64>,
    hard: Duration,
    close: Option<Req>,
}

impl Stream {
    /// The id the requests on this stream name: that of the request that
    /// opened it.
    pub fn session(&self) -> u64 {
        self.session
    }

    /// Ask the worker something about this session. Does not wait out a
    /// restart.
    pub fn call(&self, req: &Req, payload: &[u8]) -> CommandResult<Reply> {
        let id = self.ids.fetch_add(1, Ordering::Relaxed) + 1;
        let frame = Frame::json(FrameKind::Request, id, req, payload.to_vec());
        let spec =
            CallSpec { hard: self.hard, within: None, generation: Some(self.epoch), wait: false };
        let (answer, _) = self.lane.call(&frame, spec)?;
        reply_of(answer)
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        if let Some(close) = &self.close {
            let frame = Frame::json(FrameKind::Request, 0, close, Vec::new());
            self.lane.notify(&frame, Some(self.epoch));
        }
    }
}
