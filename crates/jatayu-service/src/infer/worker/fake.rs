//! A worker with no engines in it, for the tests.
//!
//! A worker started with `JATAYU_INFER_FAKE=1` in its environment answers the
//! test operations of [`Req`] -- an echo, a wait, an abort, a null write, a
//! hang, a panic, a large answer -- and runs a scripted voice detector instead
//! of Silero. That is enough to test the supervision (what a crash, a hang, an
//! outside kill and a restart do to the calls that were waiting) without a
//! model on the machine. The server never sets the variable, and the worker's
//! environment is cleared of everything it does not list, so none of this does
//! anything on a real one.

use super::dispatch::{Answer, err, ok};
use crate::error::codes;
use crate::infer::wire::Req;
use crate::speech::detect::{RawVad, Segment};
use std::collections::VecDeque;

/// Whether this worker is the test one.
pub(super) fn enabled() -> bool {
    std::env::var_os("JATAYU_INFER_FAKE").is_some_and(|v| v == "1")
}

/// Run one of the test operations.
pub(super) fn handle(req: Req) -> Answer {
    match req {
        Req::Echo { text } => ok(serde_json::json!({ "text": text })),
        Req::Slow { ms } => {
            std::thread::sleep(std::time::Duration::from_millis(ms));
            ok(serde_json::json!({}))
        }
        Req::Abort => std::process::abort(),
        Req::Segv => {
            // SAFETY: not safe, on purpose: this is the native crash the
            // supervision is tested against.
            unsafe { std::ptr::null_mut::<u8>().write_volatile(1) };
            ok(serde_json::json!({}))
        }
        Req::Hang => loop {
            std::thread::sleep(std::time::Duration::from_secs(1));
        },
        Req::Panic => panic!("the fake engine was told to panic"),
        Req::Big { mb } => {
            Ok((serde_json::json!({ "mb": mb }), vec![0xAB; mb as usize * 1024 * 1024]))
        }
        Req::EnvHas { name } => ok(serde_json::json!({ "set": std::env::var_os(name).is_some() })),
        _ => err(codes::INVALID, "that is not a test operation"),
    }
}

/// A voice detector with a script instead of a model: a window whose samples
/// average louder than a half is speech, and quiet after speech ends it. Its
/// segment starts where the speech did, on the count of samples fed since
/// the last reset, as Silero's does.
#[derive(Default)]
pub(super) struct FakeVad {
    fed: u64,
    began: u64,
    in_speech: bool,
    heard: Vec<f32>,
    speaking: bool,
    done: VecDeque<Segment>,
}

impl RawVad for FakeVad {
    fn accept(&mut self, window: &[f32]) {
        let loud = !window.is_empty()
            && window.iter().map(|x| x.abs()).sum::<f32>() / window.len() as f32 > 0.5;
        if loud {
            if !self.in_speech {
                self.in_speech = true;
                self.began = self.fed;
                self.heard.clear();
            }
            self.heard.extend_from_slice(window);
            self.speaking = true;
        } else {
            if self.in_speech {
                self.in_speech = false;
                self.done.push_back(Segment {
                    start: self.began,
                    samples: std::mem::take(&mut self.heard),
                });
            }
            self.speaking = false;
        }
        self.fed += window.len() as u64;
    }

    fn speaking(&self) -> bool {
        self.speaking
    }

    fn pop(&mut self) -> Option<Segment> {
        self.done.pop_front()
    }

    fn reset(&mut self) {
        *self = Self::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speech_is_a_loud_run_that_ends_with_quiet() {
        let mut vad = FakeVad::default();
        vad.accept(&[0.0; 4]);
        assert!(!vad.speaking());
        vad.accept(&[0.9; 4]);
        vad.accept(&[0.8; 4]);
        assert!(vad.speaking());
        assert!(vad.pop().is_none(), "not finished until the quiet");
        vad.accept(&[0.0; 4]);
        assert!(!vad.speaking());
        let seg = vad.pop().unwrap();
        assert_eq!(seg.start, 4, "it began after the first quiet window");
        assert_eq!(seg.samples.len(), 8);
        assert!(vad.pop().is_none());
    }

    #[test]
    fn a_reset_forgets_everything_and_counts_from_zero() {
        let mut vad = FakeVad::default();
        vad.accept(&[0.9; 4]);
        vad.reset();
        assert!(!vad.speaking());
        vad.accept(&[0.9; 4]);
        vad.accept(&[0.0; 4]);
        assert_eq!(vad.pop().unwrap().start, 0);
    }

    #[test]
    fn the_test_operations_answer_without_an_engine() {
        let (value, _) = handle(Req::Echo { text: "hello".into() }).unwrap();
        assert_eq!(value["text"], "hello");
        let (value, payload) = handle(Req::Big { mb: 1 }).unwrap();
        assert_eq!(value["mb"], 1);
        assert_eq!(payload.len(), 1024 * 1024);
        let (value, _) =
            handle(Req::EnvHas { name: "PATH_THAT_IS_NOT_SET_ANYWHERE_X".into() }).unwrap();
        assert_eq!(value["set"], false);
        assert_eq!(handle(Req::KitVad).unwrap_err().code, codes::INVALID);
    }
}
