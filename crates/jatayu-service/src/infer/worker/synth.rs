//! Voices, run for the server.
//!
//! The server keeps everything that is the person's -- their pronunciations,
//! the pause after a sentence, the pace -- in its own `Delivery` wrapper, and
//! sends only the words. Here a voice is made with the crate's own local
//! builder and held under a handle; saying a sentence is that voice's own
//! `Synthesiser::synthesise`.
//!
//! The engine's `synthesise` is `async` (it hands the work to a blocking
//! thread), and a worker has no runtime of its own beyond the threads it
//! makes, so each request builds a small current-thread runtime to wait on it.

use super::dispatch::{Answer, State};
use crate::infer::wire::Req;

#[cfg(not(feature = "speech"))]
#[derive(Default)]
pub(super) struct Voices;

#[cfg(not(feature = "speech"))]
impl Voices {
    pub(super) fn close(&self, _handle: u64) {}
}

#[cfg(not(feature = "speech"))]
pub(super) fn handle(_state: &State, _req: Req) -> Answer {
    super::dispatch::err(
        crate::error::codes::UNSUPPORTED,
        "this copy of Jatayu was built without voices that run on this computer",
    )
}

/// The voices a worker holds for the server, by handle.
#[cfg(feature = "speech")]
#[derive(Default)]
pub(super) struct Voices {
    held: std::sync::Mutex<
        std::collections::HashMap<u64, std::sync::Arc<dyn crate::speech::synth::Synthesiser>>,
    >,
}

#[cfg(feature = "speech")]
impl Voices {
    fn held(
        &self,
    ) -> std::sync::MutexGuard<
        '_,
        std::collections::HashMap<u64, std::sync::Arc<dyn crate::speech::synth::Synthesiser>>,
    > {
        self.held.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(super) fn close(&self, handle: u64) {
        self.held().remove(&handle);
    }
}

/// Wait for `future` on a runtime made for it.
#[cfg(feature = "speech")]
fn wait_for<F: std::future::Future>(future: F) -> Result<F::Output, crate::infer::wire::WireError> {
    let runtime = tokio::runtime::Builder::new_current_thread().build().map_err(|e| {
        crate::infer::wire::WireError {
            code: crate::error::codes::INTERNAL.to_string(),
            message: format!("the engine could not make a runtime: {e}"),
        }
    })?;
    Ok(runtime.block_on(future))
}

#[cfg(feature = "speech")]
pub(super) fn handle(state: &State, req: Req) -> Answer {
    use super::dispatch::{err, ok, stale};
    use crate::error::codes;
    use crate::infer::wire;

    match req {
        Req::SayOpen { voice, speaker, speed } => {
            let synth = wait_for(crate::speech::synth::local::build_local(voice, speaker, speed))??;
            let handle = state.new_handle();
            state.voices.held().insert(handle, synth);
            ok(serde_json::json!({ "handle": handle }))
        }
        Req::Say { handle, text } => {
            let Some(synth) = state.voices.held().get(&handle).cloned() else {
                return Err(stale());
            };
            let speech = wait_for(async { synth.synthesise(&text).await })??;
            Ok((
                serde_json::json!({ "sample_rate": speech.sample_rate }),
                wire::i16s_to_bytes(&speech.samples),
            ))
        }
        _ => err(codes::INVALID, "that is not a voice request"),
    }
}
