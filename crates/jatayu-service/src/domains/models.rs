//! Which model each size of work runs on: Settings → Models.
//!
//! Application settings rather than the assistant's -- see
//! [`jatayu_core::llm`] for the three tiers and why a key belongs to an
//! endpoint, and [`jatayu_core::speech`] for the speech model, which is
//! saved and keyed here like every other card. Four commands: the settings,
//! a save, and the two halves of a key. There is no command that reads a key
//! back.
//!
//! And five for the decision models that run on this computer -- listing,
//! downloading, stopping a download, deleting, timing one -- the
//! counterparts of the speech card's `speech_*` commands in
//! `domains::speech`, over the same catalogue ([`crate::local::files`]).

use crate::command;
use crate::ctx::Ctx;
use crate::error::{CommandError, CommandResult, codes};
use crate::events::{Kind, Op};
use crate::local::decide;
use crate::local::files::{self, ModelKind};
use crate::service::{Service, blocking};
use jatayu_core::Vault;
use jatayu_core::llm::{LocalDecisionModel, ModelSettings, ModelSlot};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

use super::Nothing;
use super::speech::{LocalModelInfo, MODEL_REF_SIG, ModelRef, info};

/// What every command here answers: the settings, and what the pane needs to
/// know about them that the record itself does not say. Mirrors the TS
/// `ModelSettingsView`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelSettingsView {
    pub settings: ModelSettings,
    /// The endpoints, of those the settings name, that have a key stored --
    /// the speech model's among them. A card's key is the one for its
    /// endpoint, so this is what draws "a key is stored" beside each of them
    /// -- and the key itself never leaves the vault.
    pub keyed: Vec<String>,
    /// [`ModelSettings::acknowledgement_name`]: what an account's mail
    /// acknowledgement must say for its mail to reach these models. Sent
    /// rather than worked out again in the interface, so the string a tick
    /// stores and the string the gate compares are made in one place. Never
    /// the speech model's endpoint, which carries no mail.
    pub acknowledgement: String,
    /// Whether this copy of Jatayu can run a decision model itself --
    /// built with the `decisions` feature, as the desktop app and the
    /// server are.
    pub local_decisions: bool,
    /// Whether this copy can run a speech recogniser itself -- built with
    /// the `speech` feature. Without it the speech card offers only the
    /// providers.
    pub local_speech: bool,
    /// Whether this copy can speak with a voice on this computer: the same
    /// `speech` feature.
    pub local_voice: bool,
}

/// The settings of the models in `vault`, with what the pane needs beside
/// them.
///
/// Public because it is not only a person's own settings it answers for: the
/// administrator's page on a server holding several people reads and writes
/// the *server's* models, which live in the server's own vault and have no
/// [`Service`] of their own, so the admin routes call this directly with that
/// vault. Keys are never in the answer, only which endpoints have one.
pub fn model_settings_view(vault: &Vault) -> jatayu_core::Result<ModelSettingsView> {
    let (settings, keyed) = vault.model_settings_and_keyed()?;
    let acknowledgement = settings.acknowledgement_name();
    let local_decisions = cfg!(feature = "decisions");
    let local_speech = cfg!(feature = "speech");
    let local_voice = cfg!(feature = "speech");
    Ok(ModelSettingsView {
        settings,
        keyed,
        acknowledgement,
        local_decisions,
        local_speech,
        local_voice,
    })
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveModels {
    pub settings: ModelSettings,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetModelKey {
    /// A tier, `decision`, `speech` or `voice` -- the six cards. Named `tier` on the
    /// wire still, as it was when there were three.
    pub tier: ModelSlot,
    pub key: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TierRef {
    pub tier: ModelSlot,
}

async fn model_settings(
    svc: Arc<Service>,
    _ctx: Ctx,
    _args: Nothing,
) -> CommandResult<ModelSettingsView> {
    svc.on_vault(model_settings_view).await
}

/// Which model slots the server answers for, on a server holding several
/// people's vaults -- so Settings can say "the server's" beside them. On a
/// personal installation every slot is the person's own.
async fn model_sources(
    svc: Arc<Service>,
    _ctx: Ctx,
    _args: Nothing,
) -> CommandResult<jatayu_core::llm::ModelSources> {
    svc.on_vault(|vault| vault.model_sources()).await
}

/// What this person has used of the server's shared models this month, and
/// what their share is.
///
/// Counts only -- requests, tokens, seconds, characters, pictures -- never
/// what was asked. Taken from the person's own vault, which knows who it is
/// for, and never from an argument, so nobody can ask after somebody else.
/// On a personal installation, or for a person on their own keys, there is
/// no meter and the answer says `shared: false`, which the pane takes as
/// "show nothing".
async fn usage_this_month(
    svc: Arc<Service>,
    _ctx: Ctx,
    _args: Nothing,
) -> CommandResult<jatayu_core::usage::UsageSummary> {
    svc.on_vault(|vault| Ok(vault.usage_summary())).await
}

async fn save_model_settings(
    svc: Arc<Service>,
    ctx: Ctx,
    args: SaveModels,
) -> CommandResult<ModelSettingsView> {
    let vault = svc.require()?;
    let owner = ctx.require_owner_for_destination(svc.now());
    let saved = blocking(move || {
        // Where every model's requests -- and mail and key with them -- go is
        // the owner's to choose: a paired phone or a browser session that
        // could move an endpoint could have the next request, with its key,
        // sent to an address of its own.
        let before = vault.model_settings()?;
        let (mut was, mut will) = (before.all_endpoints(), args.settings.all_endpoints());
        was.sort_unstable();
        will.sort_unstable();
        if was != will {
            owner?;
        }
        // A change of endpoint *visibly* clears mail access, not merely
        // disables it: `Vault::save_model_settings` clears every account's
        // acknowledgement in the same save, so the ticked checkbox in
        // Settings → Accounts never goes on naming endpoints that are no
        // longer the ones configured.
        vault.save_model_settings(&args.settings)?;
        Ok(model_settings_view(&vault)?)
    })
    .await?;

    // One batch `Change` for every account that lost its acknowledgement --
    // the collector saw the vault's own writes, in order.
    let origin = ctx.origin();
    let touched = crate::touched::current();
    crate::events::emit_touched(
        svc.events().as_ref(),
        origin,
        &touched,
        Kind::Account,
        Op::Updated,
    );
    Ok(saved)
}

/// Store the key for the endpoint `tier` points at -- by tier, so where a
/// key goes is decided by the saved settings rather than by the caller.
async fn set_model_key(
    svc: Arc<Service>,
    ctx: Ctx,
    args: SetModelKey,
) -> CommandResult<ModelSettingsView> {
    // A key is sent to the endpoint its tier points at, so storing or
    // forgetting one is as much a change of where a secret goes as moving
    // the endpoint is.
    ctx.require_owner_for_destination(svc.now())?;
    svc.on_vault(move |vault| {
        vault.set_model_key(args.tier, &args.key)?;
        model_settings_view(vault)
    })
    .await
}

/// Forget the key for the endpoint `tier` points at, which every tier at
/// that endpoint shares.
async fn clear_model_key(
    svc: Arc<Service>,
    ctx: Ctx,
    args: TierRef,
) -> CommandResult<ModelSettingsView> {
    ctx.require_owner_for_destination(svc.now())?;
    svc.on_vault(move |vault| {
        vault.clear_model_key(args.tier)?;
        model_settings_view(vault)
    })
    .await
}

/// `id`, when it is one of the decision models that run on this computer.
fn decision_model(id: &str) -> CommandResult<LocalDecisionModel> {
    LocalDecisionModel::from_id(id).ok_or_else(|| {
        CommandError::new(codes::INVALID, format!("{id} is not a decision model that runs here"))
    })
}

async fn decision_models(
    _svc: Arc<Service>,
    _ctx: Ctx,
    _args: Nothing,
) -> CommandResult<Vec<LocalModelInfo>> {
    Ok(files::catalogue_of(ModelKind::Decision).map(info).collect())
}

async fn download_decision_model(
    _svc: Arc<Service>,
    ctx: Ctx,
    args: ModelRef,
) -> CommandResult<()> {
    crate::error::require_models_admin(&ctx)?;
    let model = decision_model(&args.id)?;
    files::start_download(model.id()).map_err(|e| CommandError::new(codes::INVALID, e))?;
    // A copy that failed to load is not held against the new one.
    blocking(move || {
        decide::unload(model);
        Ok(())
    })
    .await
}

async fn cancel_decision_model_download(
    _svc: Arc<Service>,
    ctx: Ctx,
    args: ModelRef,
) -> CommandResult<()> {
    crate::error::require_models_admin(&ctx)?;
    files::cancel_download(decision_model(&args.id)?.id());
    Ok(())
}

/// Delete a decision model's file, letting go of it in memory first. Mail
/// sorting set to use it then waits, as it would before it was downloaded.
/// Refused while a question is being put to it: its file is open until the
/// answer is in, and an open file cannot be deleted on Windows.
async fn delete_decision_model(_svc: Arc<Service>, ctx: Ctx, args: ModelRef) -> CommandResult<()> {
    crate::error::require_models_admin(&ctx)?;
    let model = decision_model(&args.id)?;
    blocking(move || {
        if !decide::unload(model) {
            return Err(CommandError::new(
                codes::BUSY,
                format!("{} is sorting mail right now; try again in a moment", model.name()),
            ));
        }
        files::delete(model.id()).map_err(|e| CommandError::new(codes::INVALID, e))
    })
    .await
}

/// How long a decision model takes over one message on this computer.
async fn benchmark_decision_model(
    _svc: Arc<Service>,
    ctx: Ctx,
    args: ModelRef,
) -> CommandResult<decide::DecisionBenchmark> {
    crate::error::require_models_admin(&ctx)?;
    decide::benchmark(decision_model(&args.id)?).await
}

// `Agent` rather than a scope of their own: configuring where a model is and
// storing the key that pays for it is what `set_agent_key` was, and a client
// granted the assistant could already do both.
pub static COMMANDS: &[crate::command::Command] = &[
    command! {
        name: "model_settings", scope: Agent, effect: Read,
        args: Nothing, returns: "ModelSettingsView", signature: &[],
        run: model_settings,
    },
    command! {
        name: "model_sources", scope: Agent, effect: Read,
        args: Nothing, returns: "ModelSources", signature: &[],
        run: model_sources,
    },
    command! {
        name: "usage_this_month", scope: Agent, effect: Read,
        args: Nothing, returns: "UsageSummary", signature: &[],
        run: usage_this_month,
    },
    command! {
        name: "save_model_settings", scope: Agent, effect: Write,
        change: Settings / Updated,
        args: SaveModels, returns: "ModelSettingsView",
        signature: &[("settings", "ModelSettings", true)],
        run: save_model_settings,
    },
    command! {
        name: "set_model_key", scope: Agent, effect: Write,
        change: Settings / Updated,
        args: SetModelKey, returns: "ModelSettingsView",
        signature: &[("tier", "ModelSlot", true), ("key", "string", true)],
        run: set_model_key,
    },
    command! {
        name: "clear_model_key", scope: Agent, effect: Write,
        change: Settings / Updated,
        args: TierRef, returns: "ModelSettingsView",
        signature: &[("tier", "ModelSlot", true)],
        run: clear_model_key,
    },
    command! {
        name: "decision_models", scope: Agent, effect: Read,
        args: Nothing, returns: "LocalModelInfo[]", signature: &[],
        run: decision_models,
    },
    command! {
        name: "download_decision_model", scope: Agent, effect: Write,
        change: Settings / Updated,
        args: ModelRef, returns: "void", signature: MODEL_REF_SIG,
        run: download_decision_model,
    },
    command! {
        name: "cancel_decision_model_download", scope: Agent, effect: Write,
        change: Settings / Updated,
        args: ModelRef, returns: "void", signature: MODEL_REF_SIG,
        run: cancel_decision_model_download,
    },
    command! {
        name: "delete_decision_model", scope: Agent, effect: Destructive,
        change: Settings / Deleted,
        args: ModelRef, returns: "void", signature: MODEL_REF_SIG,
        run: delete_decision_model,
    },
    command! {
        name: "benchmark_decision_model", scope: Agent, effect: Read,
        args: ModelRef, returns: "DecisionBenchmark", signature: MODEL_REF_SIG,
        run: benchmark_decision_model,
    },
];
