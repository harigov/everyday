//! Setting Jatayu up: the wizard's record, the interview's draft, the models
//! a provider offers and what this machine can run. See
//! `docs/plans/onboarding.md` and [`jatayu_core::setup`].
//!
//! Scoped `Agent`, as the models and the assistant's settings are: the wizard
//! configures the assistant above all, and a client without the assistant
//! has no business reading what the interview was told.

use crate::command;
use crate::ctx::Ctx;
use crate::domains::Nothing;
use crate::error::CommandResult;
use crate::interview;
use crate::modellist::{self, MachineInfo, ModelChoice, ModelKind};
use crate::service::{Service, blocking};
use jatayu_core::setup::{InterviewAnswers, InterviewDraft, SetupProgress};
use serde::Deserialize;
use std::sync::Arc;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveSetupProgress {
    pub progress: SetupProgress,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DraftInterview {
    pub answers: InterviewAnswers,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListModels {
    pub kind: ModelKind,
    /// The provider's base URL (`https://api.openai.com/v1`,
    /// `https://generativelanguage.googleapis.com/v1beta`, ...).
    pub endpoint: String,
    /// A key just typed and not saved yet. Never stored by this command.
    #[serde(default)]
    pub key: Option<String>,
}

async fn setup_progress(
    svc: Arc<Service>,
    _ctx: Ctx,
    _args: Nothing,
) -> CommandResult<Option<SetupProgress>> {
    svc.on_vault(move |vault| vault.setup_progress()).await
}

async fn save_setup_progress(
    svc: Arc<Service>,
    _ctx: Ctx,
    args: SaveSetupProgress,
) -> CommandResult<SetupProgress> {
    let vault = svc.require()?;
    let saved = blocking(move || Ok(vault.save_setup_progress(&args.progress)?)).await?;
    // Notifications about an app just switched off stop now, not at the
    // next unlock.
    svc.router().apps_changed(saved.apps_off.iter().filter(|a| *a != "journal").cloned().collect());
    Ok(saved)
}

async fn draft_interview(
    svc: Arc<Service>,
    _ctx: Ctx,
    args: DraftInterview,
) -> CommandResult<InterviewDraft> {
    args.answers.validate()?;
    interview::draft(&svc, &args.answers).await
}

async fn list_models(
    svc: Arc<Service>,
    _ctx: Ctx,
    args: ListModels,
) -> CommandResult<Vec<ModelChoice>> {
    modellist::list_models(&svc, args.kind, &args.endpoint, args.key).await
}

async fn machine_info(_svc: Arc<Service>, _ctx: Ctx, _args: Nothing) -> CommandResult<MachineInfo> {
    blocking(|| Ok(modellist::machine_info())).await
}

pub static COMMANDS: &[crate::command::Command] = &[
    command! {
        name: "setup_progress", scope: Agent, effect: Read,
        args: Nothing, returns: "SetupProgress | null", signature: &[],
        run: setup_progress,
    },
    command! {
        name: "save_setup_progress", scope: Agent, effect: Write,
        change: Settings / Updated,
        args: SaveSetupProgress, returns: "SetupProgress",
        signature: &[("progress", "SetupProgress", true)],
        run: save_setup_progress,
    },
    command! {
        name: "draft_interview", scope: Agent, effect: Read,
        args: DraftInterview, returns: "InterviewDraft",
        signature: &[("answers", "InterviewAnswers", true)],
        run: draft_interview,
    },
    command! {
        name: "list_models", scope: Agent, effect: Read,
        args: ListModels, returns: "ModelChoice[]",
        signature: &[("kind", "ModelKind", true), ("endpoint", "string", true), ("key", "string | null", false)],
        run: list_models,
    },
    command! {
        name: "machine_info", scope: Agent, effect: Read,
        args: Nothing, returns: "MachineInfo", signature: &[],
        run: machine_info,
    },
];
