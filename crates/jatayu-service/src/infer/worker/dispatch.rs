//! Which engine answers which request.
//!
//! A table over [`Req`]: decisions to [`super::decide`], recognisers and the
//! speech kit to [`super::speech`], voices to [`super::synth`], streaming
//! detector sessions to [`super::vad`], and the test operations to
//! [`super::fake`]. Everything it calls is the crate's own engine code,
//! unchanged.

use super::{decide, fake, parse, speech, synth, vad};
use crate::error::codes;
use crate::infer::wire::{Req, Threads, WireError};
use crate::infer::{Kind, STALE_HANDLE};
use serde_json::Value;
use std::sync::atomic::{AtomicU64, Ordering};

/// An answer: the header's value and a payload, or an error.
pub(super) type Answer = Result<(Value, Vec<u8>), WireError>;

/// An answer with no payload.
pub(super) fn ok(value: Value) -> Answer {
    Ok((value, Vec::new()))
}

/// An answer that is nothing but a payload's length: `{}`.
pub(super) fn done() -> Answer {
    ok(serde_json::json!({}))
}

/// An error answer.
pub(super) fn err(code: &str, message: impl Into<String>) -> Answer {
    Err(WireError { code: code.to_string(), message: message.into() })
}

/// The error for a handle or session that this worker does not have: it was
/// opened on a worker that has since been restarted, or let go of.
pub(super) fn stale() -> WireError {
    WireError {
        code: STALE_HANDLE.to_string(),
        message: "the engine was restarted since this was opened".to_string(),
    }
}

/// What a worker holds between requests.
pub(super) struct State {
    /// Whether the test operations are honoured (`JATAYU_INFER_FAKE=1`).
    pub(super) fake: bool,
    // Given out by the engines, which a build without them has not.
    #[cfg_attr(not(any(feature = "speech", feature = "decisions")), allow(dead_code))]
    handles: AtomicU64,
    pub(super) recs: speech::Recs,
    pub(super) voices: synth::Voices,
    pub(super) vads: vad::Sessions,
}

impl State {
    // `Recs` and `Voices` hold their models only in a build with local speech;
    // without it they are empty structs, and `default()` is the one way to
    // make them that compiles either way.
    #[allow(clippy::default_constructed_unit_structs)]
    pub(super) fn new() -> Self {
        Self {
            fake: fake::enabled(),
            handles: AtomicU64::new(0),
            recs: speech::Recs::default(),
            voices: synth::Voices::default(),
            vads: vad::Sessions::default(),
        }
    }

    /// A handle no other this worker gives, and none that an earlier worker
    /// gave: the process id is in the top half, so a handle kept across a
    /// restart is found missing rather than found to mean something else.
    #[cfg_attr(not(any(feature = "speech", feature = "decisions")), allow(dead_code))]
    pub(super) fn new_handle(&self) -> u64 {
        let n = self.handles.fetch_add(1, Ordering::Relaxed) + 1;
        (u64::from(std::process::id()) << 32) | (n & 0xFFFF_FFFF)
    }
}

/// Apply the server's thread budget to the engines that read it.
pub(super) fn apply_threads(threads: Threads) {
    speech::apply_threads(threads.speech);
    decide::apply_threads(threads.decisions);
}

/// Answer one request. `id` is its request id, which a streaming detector's
/// session takes for its own.
pub(super) fn handle(state: &State, kind: Kind, id: u64, req: Req, payload: Vec<u8>) -> Answer {
    // The parse worker reads documents and nothing else, and the engines do
    // not read them: each kind of worker answers its own requests only, so a
    // worker that was handed something it was not made for says so.
    let for_parse = matches!(req, Req::Parse { .. } | Req::ParseResource { .. });
    if !is_test_operation(&req) && for_parse != (kind == Kind::Parse) {
        return err(codes::UNSUPPORTED, "this worker does not answer that kind of request");
    }
    match req {
        Req::DecideChoose { .. }
        | Req::DecideWarm { .. }
        | Req::DecideUnload { .. }
        | Req::DecideBenchmark { .. } => decide::handle(req),

        Req::RecOpen { .. }
        | Req::RecTranscribe { .. }
        | Req::KitVad
        | Req::KitEmbed
        | Req::KitDiarise
        | Req::UnloadAll { .. } => speech::handle(state, kind, req, &payload),

        Req::Close { handle } => {
            state.recs.close(handle);
            state.voices.close(handle);
            done()
        }

        Req::SayOpen { .. } | Req::Say { .. } => synth::handle(state, req),

        Req::Parse { .. } | Req::ParseResource { .. } => parse::handle(req, &payload),

        Req::VadOpen { .. }
        | Req::VadAccept { .. }
        | Req::VadReset { .. }
        | Req::VadClose { .. } => vad::handle(state, id, req, &payload),

        Req::Echo { .. }
        | Req::Slow { .. }
        | Req::Abort
        | Req::Segv
        | Req::Hang
        | Req::Panic
        | Req::Big { .. }
        | Req::EnvHas { .. } => {
            if state.fake {
                fake::handle(req)
            } else {
                err(codes::UNSUPPORTED, "that is a test operation, and this is not a test")
            }
        }
    }
}

/// Whether `req` is one of the test operations, which a fake worker answers
/// whatever its kind.
fn is_test_operation(req: &Req) -> bool {
    matches!(
        req,
        Req::Echo { .. }
            | Req::Slow { .. }
            | Req::Abort
            | Req::Segv
            | Req::Hang
            | Req::Panic
            | Req::Big { .. }
            | Req::EnvHas { .. }
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn handles_carry_the_process_and_never_repeat() {
        let state = State::new();
        let a = state.new_handle();
        let b = state.new_handle();
        assert_ne!(a, b);
        assert_eq!(a >> 32, u64::from(std::process::id()));
        assert_eq!(b >> 32, u64::from(std::process::id()));
        assert_eq!(b & 0xFFFF_FFFF, (a & 0xFFFF_FFFF) + 1);
    }

    #[test]
    fn a_test_operation_is_refused_unless_the_worker_is_a_fake() {
        let mut state = State::new();
        state.fake = false;
        let refused = handle(&state, Kind::Llama, 1, Req::Echo { text: "x".into() }, Vec::new());
        assert_eq!(refused.unwrap_err().code, codes::UNSUPPORTED);
        state.fake = true;
        let (value, _) =
            handle(&state, Kind::Llama, 1, Req::Echo { text: "hi".into() }, Vec::new()).unwrap();
        assert_eq!(value["text"], "hi");
    }

    #[test]
    fn each_kind_of_worker_answers_only_its_own_requests() {
        let state = State::new();
        let parse = Req::Parse { format: jatayu_core::documents::DocFormat::Text };
        let on_engine = handle(&state, Kind::Onnx, 1, parse.clone(), b"hi".to_vec());
        assert_eq!(on_engine.unwrap_err().code, codes::UNSUPPORTED);
        assert!(handle(&state, Kind::Parse, 1, parse, b"hi".to_vec()).is_ok());
        let on_parse = handle(&state, Kind::Parse, 1, Req::KitVad, Vec::new());
        assert_eq!(on_parse.unwrap_err().code, codes::UNSUPPORTED);
    }

    #[test]
    fn closing_what_is_not_held_is_fine() {
        let state = State::new();
        assert!(handle(&state, Kind::Onnx, 0, Req::Close { handle: 99 }, Vec::new()).is_ok());
    }

    #[test]
    fn a_session_that_is_not_open_is_stale() {
        let mut state = State::new();
        state.fake = true;
        let missing = handle(
            &state,
            Kind::Onnx,
            2,
            Req::VadAccept { session: 12345 },
            vec![0; crate::speech::detect::WINDOW * 4],
        );
        assert_eq!(missing.unwrap_err().code, STALE_HANDLE);
    }

    #[test]
    fn the_fake_detector_opens_hears_and_closes() {
        let mut state = State::new();
        state.fake = true;
        let tuning = crate::infer::wire::WireTuning {
            end_of_turn_seconds: 1.2,
            min_speech_seconds: 0.15,
            max_turn_seconds: 30.0,
            min_voiced_seconds: 0.0,
        };
        handle(&state, Kind::Onnx, 7, Req::VadOpen { tuning }, Vec::new()).unwrap();
        let loud = crate::infer::wire::f32s_to_bytes(&vec![0.9; crate::speech::detect::WINDOW]);
        let quiet = crate::infer::wire::f32s_to_bytes(&vec![0.0; crate::speech::detect::WINDOW]);

        let (value, _) =
            handle(&state, Kind::Onnx, 8, Req::VadAccept { session: 7 }, loud.clone()).unwrap();
        let heard: crate::infer::wire::VadAnswer = serde_json::from_value(value).unwrap();
        assert!(heard.speaking);
        assert!(heard.segments.is_empty());

        let (value, payload) =
            handle(&state, Kind::Onnx, 9, Req::VadAccept { session: 7 }, quiet).unwrap();
        let heard: crate::infer::wire::VadAnswer = serde_json::from_value(value).unwrap();
        assert!(!heard.speaking);
        assert_eq!(heard.segments.len(), 1);
        assert_eq!(heard.segments[0].start, 0);
        assert_eq!(heard.segments[0].len as usize, crate::speech::detect::WINDOW);
        assert_eq!(payload.len(), crate::speech::detect::WINDOW * 4);

        handle(&state, Kind::Onnx, 0, Req::VadClose { session: 7 }, Vec::new()).unwrap();
        let after = handle(&state, Kind::Onnx, 10, Req::VadAccept { session: 7 }, loud);
        assert_eq!(after.unwrap_err().code, STALE_HANDLE);
    }

    #[test]
    fn a_window_of_the_wrong_size_is_refused_not_fed_to_the_engine() {
        let mut state = State::new();
        state.fake = true;
        let tuning = crate::infer::wire::WireTuning {
            end_of_turn_seconds: 1.2,
            min_speech_seconds: 0.15,
            max_turn_seconds: 30.0,
            min_voiced_seconds: 0.0,
        };
        handle(&state, Kind::Onnx, 3, Req::VadOpen { tuning }, Vec::new()).unwrap();
        let short = crate::infer::wire::f32s_to_bytes(&[0.5; 100]);
        let refused = handle(&state, Kind::Onnx, 4, Req::VadAccept { session: 3 }, short);
        assert_eq!(refused.unwrap_err().code, codes::INVALID);
    }
}
