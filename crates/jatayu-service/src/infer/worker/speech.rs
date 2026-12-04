//! The recognisers and the speech kit, run for the server.
//!
//! A recogniser is opened once and held under a handle: the worker keeps the
//! `Arc<Recogniser>` for as long as the server's copy of the handle lives, so
//! the idle sweep never lets go of a model somebody is holding warm
//! (`speech::ready` keeps one loaded by holding it), exactly as it does when
//! the engine is in the server's own process.

use super::dispatch::{Answer, State};
use crate::infer::Kind;
use crate::infer::wire::Req;

/// Give the speech engines the thread budget the server set, if it set one.
pub(super) fn apply_threads(threads: u32) {
    #[cfg(feature = "speech")]
    crate::speech::local::set_worker_threads(threads);
    #[cfg(not(feature = "speech"))]
    let _ = threads;
}

#[cfg(not(feature = "speech"))]
#[derive(Default)]
pub(super) struct Recs;

#[cfg(not(feature = "speech"))]
impl Recs {
    pub(super) fn close(&self, _handle: u64) {}
}

#[cfg(not(feature = "speech"))]
pub(super) fn handle(_state: &State, _kind: Kind, _req: Req, _payload: &[u8]) -> Answer {
    super::dispatch::err(
        crate::error::codes::UNSUPPORTED,
        "this build does not include local speech",
    )
}

/// The recognisers a worker holds for the server, by handle.
#[cfg(feature = "speech")]
#[derive(Default)]
pub(super) struct Recs {
    held: std::sync::Mutex<
        std::collections::HashMap<
            u64,
            (jatayu_core::meeting::LocalModel, std::sync::Arc<crate::speech::local::Recogniser>),
        >,
    >,
}

#[cfg(feature = "speech")]
impl Recs {
    fn held(
        &self,
    ) -> std::sync::MutexGuard<
        '_,
        std::collections::HashMap<
            u64,
            (jatayu_core::meeting::LocalModel, std::sync::Arc<crate::speech::local::Recogniser>),
        >,
    > {
        self.held.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn get(&self, handle: u64) -> Option<std::sync::Arc<crate::speech::local::Recogniser>> {
        self.held().get(&handle).map(|(_, r)| r.clone())
    }

    pub(super) fn close(&self, handle: u64) {
        self.held().remove(&handle);
    }

    /// Let go of every handle on `model`, so that it can be forgotten.
    fn close_model(&self, model: jatayu_core::meeting::LocalModel) {
        self.held().retain(|_, (m, _)| *m != model);
    }
}

#[cfg(feature = "speech")]
pub(super) fn handle(state: &State, kind: Kind, req: Req, payload: &[u8]) -> Answer {
    use super::dispatch::{err, ok, stale};
    use crate::error::codes;
    use crate::infer::wire::{self, RecMode};
    use crate::local::files;
    use crate::speech::local;
    use jatayu_core::meeting::LocalModel;
    use jatayu_core::speech::words::Expected;

    let samples = || {
        wire::bytes_to_i16s(payload).ok_or_else(|| crate::infer::wire::WireError {
            code: codes::INVALID.to_string(),
            message: "the audio was not whole samples".to_string(),
        })
    };

    match req {
        Req::RecOpen { model } => {
            // llama.cpp and ONNX runtime must not share a process again.
            if model.on_llama() != (kind == Kind::Llama) {
                return err(codes::INVALID, "that recogniser belongs to the other engine");
            }
            let recogniser = local::recogniser(model)?;
            let gpu = recogniser.gpu();
            let handle = state.new_handle();
            state.recs.held().insert(handle, (model, recogniser));
            ok(serde_json::json!({ "handle": handle, "gpu": gpu }))
        }
        Req::RecTranscribe { handle, language, expected, mode } => {
            let Some(recogniser) = state.recs.get(handle) else { return Err(stale()) };
            let samples = samples()?;
            let expected: Expected = expected.into();
            let heard = match mode {
                RecMode::Timed => {
                    recogniser.transcribe_timed(&samples)?;
                    return ok(serde_json::json!({}));
                }
                RecMode::Plain => {
                    recogniser.transcribe_expecting(&samples, language.as_deref(), &expected)?
                }
                RecMode::Utterance => {
                    recogniser.transcribe_utterance(&samples, language.as_deref(), &expected)?
                }
            };
            ok(serde_json::json!({
                "text": heard.text,
                "token_timestamps_ms": heard.token_timestamps_ms,
                "confidence": heard.confidence,
            }))
        }
        Req::KitVad => {
            let samples = samples()?;
            let turns = local::speech_kit()?.vad(&samples);
            ok(serde_json::to_value(turns).unwrap_or_default())
        }
        Req::KitEmbed => {
            let samples = samples()?;
            let embedding = local::speech_kit()?.embed(&samples);
            let found = embedding.is_some();
            let bytes = embedding.map(|e| wire::f32s_to_bytes(&e)).unwrap_or_default();
            Ok((serde_json::json!({ "found": found }), bytes))
        }
        Req::KitDiarise => {
            let samples = samples()?;
            let spans = local::speech_kit()?.diarise(&samples);
            ok(serde_json::to_value(spans).unwrap_or_default())
        }
        Req::UnloadAll { what } => {
            let freed = if what == files::SPEECH_KIT_ID {
                local::unload_kit()
            } else if let Some(model) =
                LocalModel::ALL.into_iter().find(|m| files::local_model_id(*m) == what)
            {
                state.recs.close_model(model);
                local::unload_recogniser(model)
            } else {
                true
            };
            ok(serde_json::json!({ "freed": freed }))
        }
        _ => err(codes::INVALID, "that is not a speech request"),
    }
}
