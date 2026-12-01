//! What the server knows of the engines without asking them.
//!
//! Some questions about a local model are asked in the middle of other work
//! and cannot wait for a round trip, or for a worker to be started to answer
//! them: is the decision model in memory, is anybody using it, has it just
//! failed to load, is a recogniser loaded. Each worker publishes a
//! [`Status`] on a pulse of its own -- when it changes, and every few seconds
//! anyway -- and the server keeps the latest of each in a [`Mirror`], which
//! the synchronous readers in `local::decide` and `speech::local` consult.
//!
//! A mirror can be a second behind. Every reader of it already treats what it
//! reads as a guess (`agent::kits` skips the decision model when it is not
//! idle, and asks it anyway if it is wrong), and a worker that has died, or
//! has not been started, reads as nothing loaded: which is true.

use super::Kind;
use jatayu_core::meeting::LocalModel;
use serde::{Deserialize, Serialize};
use std::sync::{Arc, Mutex, RwLock};

/// One decision model, as its worker last said.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DecideStatus {
    /// A `LocalDecisionModel::id()`.
    pub model: String,
    pub resident: bool,
    /// In memory and, on a shared server, with nobody's interactive question
    /// holding it or waiting for it.
    pub idle: bool,
    /// Why it failed to load, if it did lately.
    #[serde(default)]
    pub failed: Option<String>,
    #[serde(default)]
    pub ms_per_message: Option<u64>,
}

/// One recogniser, as its worker last said.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecogniserStatus {
    pub model: LocalModel,
    pub loaded: bool,
}

/// What the workers have said, all of them together.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Status {
    #[serde(default)]
    pub decide: Vec<DecideStatus>,
    #[serde(default)]
    pub recognisers: Vec<RecogniserStatus>,
    #[serde(default)]
    pub kit_loaded: bool,
    /// Whether the worker binary was built with local speech, once a worker
    /// has said. `None` until then.
    #[serde(default)]
    pub speech_built: Option<bool>,
    /// The same for local decision models.
    #[serde(default)]
    pub decisions_built: Option<bool>,
}

impl Status {
    /// What is known of the decision model with this `id`.
    pub fn decide_for(&self, id: &str) -> Option<&DecideStatus> {
        self.decide.iter().find(|d| d.model == id)
    }

    /// Whether `model` was in memory at the last word.
    pub fn recogniser_loaded(&self, model: LocalModel) -> bool {
        self.recognisers.iter().any(|r| r.model == model && r.loaded)
    }

    /// Whether any recogniser was.
    pub fn any_recogniser_loaded(&self) -> bool {
        self.recognisers.iter().any(|r| r.loaded)
    }

    /// One status out of the parts each worker published. The lists are
    /// joined (a model is only ever in one worker); a flag is set if any part
    /// says so; a built-in answer is the first anybody gave. A decision
    /// model is counted from the first worker that lists it.
    pub fn merge(parts: &[Arc<Status>]) -> Status {
        let mut merged = Status::default();
        for part in parts {
            for d in &part.decide {
                if merged.decide_for(&d.model).is_none() {
                    merged.decide.push(d.clone());
                }
            }
            for r in &part.recognisers {
                match merged.recognisers.iter_mut().find(|m| m.model == r.model) {
                    Some(m) => m.loaded |= r.loaded,
                    None => merged.recognisers.push(r.clone()),
                }
            }
            merged.kit_loaded |= part.kit_loaded;
            merged.speech_built = merged.speech_built.or(part.speech_built);
            merged.decisions_built = merged.decisions_built.or(part.decisions_built);
        }
        merged
    }
}

/// The latest [`Status`] of each worker, and the whole of them.
pub struct Mirror {
    parts: Mutex<[Arc<Status>; 4]>,
    merged: RwLock<Arc<Status>>,
}

impl Default for Mirror {
    fn default() -> Self {
        Self::new()
    }
}

impl Mirror {
    pub fn new() -> Self {
        Self {
            parts: Mutex::new([
                Arc::new(Status::default()),
                Arc::new(Status::default()),
                Arc::new(Status::default()),
                Arc::new(Status::default()),
            ]),
            merged: RwLock::new(Arc::new(Status::default())),
        }
    }

    fn index(kind: Kind) -> usize {
        match kind {
            Kind::Llama => 0,
            Kind::Onnx => 1,
            Kind::Voice => 2,
            Kind::Parse => 3,
        }
    }

    /// `kind`'s worker has said this.
    pub fn set(&self, kind: Kind, status: Status) {
        let mut parts = self.parts.lock().unwrap_or_else(|e| e.into_inner());
        parts[Self::index(kind)] = Arc::new(status);
        let merged = Arc::new(Status::merge(&parts[..]));
        *self.merged.write().unwrap_or_else(|e| e.into_inner()) = merged;
    }

    /// `kind`'s worker is gone: nothing of it is in memory. What it was built
    /// with is remembered, since the next one is the same binary.
    pub fn lost(&self, kind: Kind) {
        let (speech_built, decisions_built) = {
            let parts = self.parts.lock().unwrap_or_else(|e| e.into_inner());
            let old = &parts[Self::index(kind)];
            (old.speech_built, old.decisions_built)
        };
        self.set(kind, Status { speech_built, decisions_built, ..Status::default() });
    }

    /// Everything known now.
    pub fn status(&self) -> Arc<Status> {
        self.merged.read().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decide(model: &str, resident: bool) -> DecideStatus {
        DecideStatus {
            model: model.into(),
            resident,
            idle: resident,
            failed: None,
            ms_per_message: resident.then_some(12),
        }
    }

    #[test]
    fn nothing_known_reads_as_nothing_loaded() {
        let status = Status::default();
        assert!(status.decide_for("d3Nano").is_none());
        assert!(!status.recogniser_loaded(LocalModel::ParakeetV3));
        assert!(!status.any_recogniser_loaded());
        assert_eq!(status.speech_built, None);
    }

    #[test]
    fn the_workers_statuses_are_joined() {
        let llama = Status {
            decide: vec![decide("d3Nano", true), decide("d3Lite", false)],
            recognisers: vec![RecogniserStatus { model: LocalModel::Qwen3Asr17b, loaded: true }],
            decisions_built: Some(true),
            ..Status::default()
        };
        let onnx = Status {
            recognisers: vec![
                RecogniserStatus { model: LocalModel::ParakeetV3, loaded: false },
                RecogniserStatus { model: LocalModel::WhisperTurbo, loaded: true },
            ],
            kit_loaded: true,
            speech_built: Some(true),
            ..Status::default()
        };
        let merged = Status::merge(&[Arc::new(llama), Arc::new(onnx)]);
        assert!(merged.decide_for("d3Nano").unwrap().resident);
        assert!(!merged.decide_for("d3Lite").unwrap().resident);
        assert!(merged.recogniser_loaded(LocalModel::Qwen3Asr17b));
        assert!(merged.recogniser_loaded(LocalModel::WhisperTurbo));
        assert!(!merged.recogniser_loaded(LocalModel::ParakeetV3));
        assert!(merged.any_recogniser_loaded());
        assert!(merged.kit_loaded);
        assert_eq!(merged.speech_built, Some(true));
        assert_eq!(merged.decisions_built, Some(true));
    }

    #[test]
    fn the_mirror_follows_a_worker_and_forgets_it_when_it_dies() {
        let mirror = Mirror::new();
        assert!(!mirror.status().any_recogniser_loaded());
        mirror.set(
            Kind::Onnx,
            Status {
                recognisers: vec![RecogniserStatus { model: LocalModel::ParakeetV3, loaded: true }],
                kit_loaded: true,
                speech_built: Some(true),
                ..Status::default()
            },
        );
        mirror
            .set(Kind::Llama, Status { decide: vec![decide("d3Nano", true)], ..Status::default() });
        let status = mirror.status();
        assert!(status.recogniser_loaded(LocalModel::ParakeetV3));
        assert!(status.decide_for("d3Nano").unwrap().resident);

        mirror.lost(Kind::Onnx);
        let status = mirror.status();
        assert!(!status.any_recogniser_loaded());
        assert!(!status.kit_loaded);
        assert_eq!(status.speech_built, Some(true), "what it was built with is kept");
        assert!(status.decide_for("d3Nano").unwrap().resident, "the other worker is unaffected");
    }
}
