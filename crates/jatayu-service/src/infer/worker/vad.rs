//! Streaming voice-detector sessions, run for the server.
//!
//! One session per stream, addressed by the id of the request that opened it.
//! A session is a `RawVad` -- Silero in a real worker, a scripted stand-in in a
//! test one -- and is fed one window at a time exactly as `Turns` would feed
//! it in process. The server never sends two windows of one session at once,
//! so the lock around a session is only ever taken by one request; it is there
//! because the sessions share a table.

use super::dispatch::{Answer, State, done, err, ok, stale};
use crate::error::codes;
use crate::infer::wire::{self, Req, VadAnswer, WireSegment};
use crate::speech::detect::{RawVad, WINDOW};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

/// One open detector, shared by the requests of its session.
type Session = Arc<Mutex<Box<dyn RawVad>>>;

/// The open sessions of a worker.
#[derive(Default)]
pub(super) struct Sessions {
    open: Mutex<HashMap<u64, Session>>,
}

impl Sessions {
    fn table(&self) -> std::sync::MutexGuard<'_, HashMap<u64, Session>> {
        self.open.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// A session's detector: the real one, or the test worker's.
fn make(state: &State, tuning: wire::WireTuning) -> Result<Box<dyn RawVad>, wire::WireError> {
    if state.fake {
        return Ok(Box::new(super::fake::FakeVad::default()));
    }
    real(tuning)
}

#[cfg(feature = "speech")]
fn real(tuning: wire::WireTuning) -> Result<Box<dyn RawVad>, wire::WireError> {
    let tuning = crate::speech::detect::Tuning {
        end_of_turn_seconds: tuning.end_of_turn_seconds,
        min_speech_seconds: tuning.min_speech_seconds,
        max_turn_seconds: tuning.max_turn_seconds,
        min_voiced_seconds: tuning.min_voiced_seconds,
    };
    Ok(Box::new(crate::speech::detect::silero(tuning)?))
}

#[cfg(not(feature = "speech"))]
fn real(_tuning: wire::WireTuning) -> Result<Box<dyn RawVad>, wire::WireError> {
    Err(wire::WireError {
        code: codes::UNSUPPORTED.to_string(),
        message: "this build does not include local speech".to_string(),
    })
}

pub(super) fn handle(state: &State, id: u64, req: Req, payload: &[u8]) -> Answer {
    match req {
        Req::VadOpen { tuning } => {
            let vad = make(state, tuning)?;
            state.vads.table().insert(id, Arc::new(Mutex::new(vad)));
            done()
        }
        Req::VadAccept { session } => {
            let Some(vad) = state.vads.table().get(&session).cloned() else {
                return Err(stale());
            };
            let Some(window) = wire::bytes_to_f32s(payload) else {
                return err(codes::INVALID, "the audio was not whole samples");
            };
            // Silero takes one size and stops the process on any other. The
            // test worker's stand-in is held to it too, so a caller sending
            // the wrong size fails in tests rather than in a real worker.
            if window.len() != WINDOW {
                return err(codes::INVALID, "a window of audio is exactly 512 samples");
            }
            let mut vad = vad.lock().unwrap_or_else(|e| e.into_inner());
            vad.accept(&window);
            // Read before anything is taken, as `Turns` reads it.
            let speaking = vad.speaking();
            let mut segments = Vec::new();
            let mut samples = Vec::new();
            while let Some(segment) = vad.pop() {
                segments
                    .push(WireSegment { start: segment.start, len: segment.samples.len() as u64 });
                samples.extend_from_slice(&segment.samples);
            }
            let answer = serde_json::to_value(VadAnswer { speaking, segments }).unwrap_or_default();
            Ok((answer, wire::f32s_to_bytes(&samples)))
        }
        Req::VadReset { session } => {
            let Some(vad) = state.vads.table().get(&session).cloned() else {
                return Err(stale());
            };
            vad.lock().unwrap_or_else(|e| e.into_inner()).reset();
            ok(serde_json::json!({}))
        }
        Req::VadClose { session } => {
            state.vads.table().remove(&session);
            done()
        }
        _ => err(codes::INVALID, "that is not a detector request"),
    }
}
