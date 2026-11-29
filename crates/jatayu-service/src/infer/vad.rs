//! The streaming voice detector, with Silero in a worker.
//!
//! `speech::detect::Turns` decides what a start and an end of speech are, from
//! four things a [`RawVad`] can say. On a server holding several people the
//! `RawVad` is [`RemoteVad`]: Silero runs in the ONNX worker, one session per
//! stream, and this end gives it a window of audio at a time and keeps what it
//! answers. Everything that is policy -- the voicing gate, how soon a start
//! counts, what a segment must hold -- stays in `Turns`, in this process,
//! unchanged, so a stream is cut into utterances exactly as it is on a
//! personal installation.
//!
//! One round trip a window: about 31 a second a stream, microseconds of
//! socket against thirty-two milliseconds of audio. The windows go to
//! the worker as `f32`, and the segments come back as `f32`, so `Turns`' voicing
//! gate and the conversion to `i16` see bit for bit what they would in
//! process.
//!
//! # When the worker dies
//!
//! `RawVad`'s methods cannot fail, so a worker that dies under a stream cannot
//! be reported to it. [`RemoteVad`] opens a session on the restarted worker as
//! soon as one is there, treats it as a reset, and keeps counting samples on
//! the clock `Turns` reads segments against, so a later segment's start is
//! where it really was. What was half heard when the worker died is lost, and
//! the stream goes on; the windows given while no worker is up are dropped.
//! One warning is logged for the outage.

// Only a build with local speech asks for a detector.
#![cfg_attr(not(feature = "speech"), allow(dead_code))]

use super::wire::{self, Req, VadAnswer, WireSegment, WireTuning};
use super::{Kind, Pool, Stream, is_stale};
use crate::error::CommandResult;
use crate::speech::detect::{RawVad, Segment, SpeechDetector, Tuning, detector_over};
use std::collections::VecDeque;

/// A [`RawVad`] over a session in the ONNX worker.
pub(crate) struct RemoteVad {
    pool: &'static Pool,
    tuning: WireTuning,
    stream: Option<Stream>,
    speaking: bool,
    ready: VecDeque<Segment>,
    /// Samples given since the detector was made or last reset: the clock
    /// `Turns` counts segments' starts on.
    fed: u64,
    /// Where on that clock the current session's own count began.
    offset: u64,
    /// Whether an outage has already been logged.
    warned: bool,
}

/// A stream's detector: Silero in the ONNX worker, inside the same `Turns` a
/// personal installation uses. Fails as `speech::detect::build_detector`
/// does when the speech kit is not downloaded.
pub fn build(pool: &'static Pool, tuning: Tuning) -> CommandResult<Box<dyn SpeechDetector>> {
    let wire = WireTuning {
        end_of_turn_seconds: tuning.end_of_turn_seconds,
        min_speech_seconds: tuning.min_speech_seconds,
        max_turn_seconds: tuning.max_turn_seconds,
        min_voiced_seconds: tuning.min_voiced_seconds,
    };
    let stream = pool.open_stream(Kind::Onnx, &Req::VadOpen { tuning: wire })?;
    let vad = RemoteVad {
        pool,
        tuning: wire,
        stream: Some(stream),
        speaking: false,
        ready: VecDeque::new(),
        fed: 0,
        offset: 0,
        warned: false,
    };
    Ok(detector_over(vad, tuning))
}

/// The segments of an answer: `answer`'s list cut out of `payload` (`f32`
/// samples one after another), each start moved onto the clock `offset` is
/// the session's zero on. A list that runs past the payload ends there.
pub(crate) fn decode_segments(
    offset: u64,
    segments: &[WireSegment],
    payload: &[u8],
) -> Vec<Segment> {
    let Some(samples) = wire::bytes_to_f32s(payload) else { return Vec::new() };
    let mut out = Vec::with_capacity(segments.len());
    let mut at = 0usize;
    for seg in segments {
        let Ok(len) = usize::try_from(seg.len) else { break };
        let Some(end) = at.checked_add(len) else { break };
        if end > samples.len() {
            break;
        }
        out.push(Segment { start: offset + seg.start, samples: samples[at..end].to_vec() });
        at = end;
    }
    out
}

impl RemoteVad {
    /// Open a session on whatever worker is up. The new session's clock
    /// starts at the next sample given.
    fn reopen(&mut self) -> bool {
        match self.pool.open_stream(Kind::Onnx, &Req::VadOpen { tuning: self.tuning }) {
            Ok(stream) => {
                self.stream = Some(stream);
                self.offset = self.fed;
                self.warned = false;
                true
            }
            Err(e) => {
                if !self.warned {
                    self.warned = true;
                    tracing::warn!(error = %e.message, "the voice detector is down; dropping audio until it is back");
                }
                false
            }
        }
    }

    /// One window to the worker, and its answer; `None` when the worker could
    /// not be reached, and the session is dropped so the next window opens
    /// another.
    fn ask(&mut self, window: &[f32]) -> Option<(VadAnswer, Vec<u8>)> {
        let payload = wire::f32s_to_bytes(window);
        for attempt in 0..2 {
            if self.stream.is_none() && !self.reopen() {
                return None;
            }
            let stream = self.stream.as_ref()?;
            let req = Req::VadAccept { session: stream.session() };
            match stream.call(&req, &payload).and_then(|reply| {
                let answer: VadAnswer = reply.parse()?;
                Ok((answer, reply.payload))
            }) {
                Ok(answer) => return Some(answer),
                Err(e) => {
                    self.stream = None;
                    // A restarted worker is already there: open on it now and
                    // give it this window. Any other failure is the worker
                    // dying under it, and waits for the next window.
                    if !(is_stale(&e) && attempt == 0) {
                        if !self.warned {
                            self.warned = true;
                            tracing::warn!(error = %e.message, "the voice detector stopped; starting it again");
                        }
                        return None;
                    }
                }
            }
        }
        None
    }
}

impl RawVad for RemoteVad {
    fn accept(&mut self, window: &[f32]) {
        match self.ask(window) {
            Some((answer, payload)) => {
                self.speaking = answer.speaking;
                self.ready.extend(decode_segments(self.offset, &answer.segments, &payload));
            }
            None => self.speaking = false,
        }
        self.fed += window.len() as u64;
    }

    fn speaking(&self) -> bool {
        self.speaking
    }

    fn pop(&mut self) -> Option<Segment> {
        self.ready.pop_front()
    }

    fn reset(&mut self) {
        self.speaking = false;
        self.ready.clear();
        self.fed = 0;
        self.offset = 0;
        if let Some(stream) = &self.stream {
            let req = Req::VadReset { session: stream.session() };
            if stream.call(&req, &[]).is_err() {
                // Gone with its worker; the next window opens another, which
                // counts from zero as a reset does.
                self.stream = None;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn floats(values: &[f32]) -> Vec<u8> {
        wire::f32s_to_bytes(values)
    }

    #[test]
    fn segments_are_cut_out_of_the_payload_in_order() {
        let payload = floats(&[0.1, 0.2, 0.3, 0.4, 0.5]);
        let segments = [WireSegment { start: 100, len: 2 }, WireSegment { start: 900, len: 3 }];
        let out = decode_segments(0, &segments, &payload);
        assert_eq!(out.len(), 2);
        assert_eq!((out[0].start, out[0].samples.clone()), (100, vec![0.1, 0.2]));
        assert_eq!((out[1].start, out[1].samples.clone()), (900, vec![0.3, 0.4, 0.5]));
    }

    #[test]
    fn a_new_session_keeps_starts_on_the_old_clock() {
        // The worker died after 16,000 samples had been given: its successor
        // counts from zero, so a start of 640 there is 16,640 here.
        let payload = floats(&[0.5; 4]);
        let out = decode_segments(16_000, &[WireSegment { start: 640, len: 4 }], &payload);
        assert_eq!(out[0].start, 16_640);
    }

    #[test]
    fn a_list_that_runs_past_its_payload_ends_there() {
        let payload = floats(&[0.1, 0.2, 0.3]);
        let segments = [WireSegment { start: 0, len: 2 }, WireSegment { start: 10, len: 5 }];
        let out = decode_segments(0, &segments, &payload);
        assert_eq!(out.len(), 1);
        assert!(decode_segments(0, &segments, &payload[..5]).is_empty(), "not whole floats");
    }

    #[test]
    fn no_segments_and_no_payload_is_nothing() {
        assert!(decode_segments(0, &[], &[]).is_empty());
        let huge = [WireSegment { start: 0, len: u64::MAX }];
        assert!(decode_segments(0, &huge, &floats(&[0.0])).is_empty());
    }
}
