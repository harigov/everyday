//! The decision models, run for the server.
//!
//! Calls `local::decide::run` -- the same code a personal installation runs in
//! its own process -- so the model's one-at-a-time lock, the turnstile that
//! puts a question somebody is waiting on ahead of background ones, and the
//! graphics-card fallback all work here as they do there. The answer's pace is
//! recorded here, and read back through the status.

use super::dispatch::Answer;
use crate::infer::wire::Req;

#[cfg(not(feature = "decisions"))]
pub(super) fn handle(_req: Req) -> Answer {
    let e = crate::local::decide::unsupported();
    super::dispatch::err(&e.code, e.message)
}

/// Give the decision models the thread budget the server set, if it set one.
pub(super) fn apply_threads(threads: u32) {
    #[cfg(feature = "decisions")]
    crate::local::decide::run::set_threads(threads);
    #[cfg(not(feature = "decisions"))]
    let _ = threads;
}

#[cfg(feature = "decisions")]
pub(super) fn handle(req: Req) -> Answer {
    use super::dispatch::{done, err, ok};
    use crate::decision::ChoiceOption;
    use crate::error::codes;
    use crate::infer::wire::{Class, WireBenchmark, WireChoice};
    use crate::local::decide::{self, run};
    use jatayu_core::llm::LocalDecisionModel;

    let model = |id: &str| {
        LocalDecisionModel::from_id(id).ok_or_else(|| crate::infer::wire::WireError {
            code: codes::INVALID.to_string(),
            message: "that is not a decision model this build can run".to_string(),
        })
    };
    match req {
        Req::DecideChoose { model: id, instructions, state, options, class } => {
            let model = model(&id)?;
            let options: Vec<ChoiceOption> = options
                .into_iter()
                .map(|o| ChoiceOption { name: o.name, description: o.description })
                .collect();
            let class = match class {
                Class::Interactive => decide::Class::Interactive,
                Class::Background => decide::Class::Background,
            };
            let choice = run::choose(model, &instructions, &state, &options, class)?;
            ok(serde_json::to_value(WireChoice {
                name: choice.name,
                confidence: choice.confidence,
                probability: choice.probability,
            })
            .unwrap_or_default())
        }
        Req::DecideWarm { model: id } => {
            run::warm(model(&id)?)?;
            done()
        }
        Req::DecideUnload { model: id } => {
            let freed = run::unload(model(&id)?);
            ok(serde_json::json!({ "freed": freed }))
        }
        Req::DecideBenchmark { model: id } => {
            let b = run::benchmark(model(&id)?)?;
            ok(serde_json::to_value(WireBenchmark {
                load_ms: b.load_ms,
                ms_per_message: b.ms_per_message,
                gpu: b.gpu,
            })
            .unwrap_or_default())
        }
        _ => err(codes::INVALID, "that is not a decision request"),
    }
}
