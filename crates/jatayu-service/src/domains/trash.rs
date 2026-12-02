//! Recently deleted: listing it, putting things back, and deleting them for
//! good. See `jatayu_core::trash` and `docs/plans/trash.md`.
//!
//! Every command here is [`Scope::All`](crate::ctx::Scope::All): the list
//! holds entries of every domain, so only a whole copy of the app (the
//! window, a paired desktop or phone) reaches it, and an MCP client never
//! does. Deleting for good is `Destructive`; nothing here is offered to a
//! model as a command.

use super::Nothing;
use crate::command;
use crate::ctx::Ctx;
use crate::error::CommandResult;
use crate::events::{Change, Kind, Op};
use crate::service::Service;
use jatayu_core::TrashId;
use jatayu_core::trash::{TrashKind, TrashSummary};
use serde::Deserialize;
use std::sync::Arc;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrashRef {
    pub id: TrashId,
}

async fn list_trash(
    svc: Arc<Service>,
    _ctx: Ctx,
    _args: Nothing,
) -> CommandResult<Vec<TrashSummary>> {
    svc.on_vault(move |vault| vault.trashed()).await
}

/// Put one entry back. An event goes through its calendar's server first --
/// see [`crate::accountcal::restore`]; everything else is the vault's alone.
async fn restore_trash(
    svc: Arc<Service>,
    _ctx: Ctx,
    args: TrashRef,
) -> CommandResult<TrashSummary> {
    let id = args.id;
    let kind = svc.on_vault(move |vault| vault.trash_entry(id).map(|e| e.summary.kind)).await?;
    let restored = if kind == TrashKind::Event {
        crate::accountcal::restore::restore_trashed_event(&svc, id).await?
    } else {
        svc.on_vault(move |vault| vault.restore_trashed(id)).await?
    };
    if let Some(kind) = changed_kind(restored.kind) {
        let mut change = Change::new(kind, Op::Created);
        change.id = Some(restored.record_id.clone());
        svc.events().changed(change);
    }
    svc.events().changed(trash_change(id));
    Ok(restored)
}

async fn delete_trash(svc: Arc<Service>, _ctx: Ctx, args: TrashRef) -> CommandResult<()> {
    let id = args.id;
    svc.on_vault(move |vault| vault.delete_trashed(id)).await?;
    svc.events().changed(trash_change(id));
    Ok(())
}

async fn empty_trash(svc: Arc<Service>, _ctx: Ctx, _args: Nothing) -> CommandResult<u64> {
    let count = svc.on_vault(move |vault| vault.empty_trash()).await?;
    svc.events().changed(Change::new(Kind::Trash, Op::Deleted));
    Ok(count)
}

fn trash_change(id: TrashId) -> Change {
    let mut change = Change::new(Kind::Trash, Op::Deleted);
    change.id = Some(id.to_string());
    change
}

/// The change a restored record of `kind` raises, so the app showing it
/// reloads. `None` for a kind with no change of its own.
pub(crate) fn changed_kind(kind: TrashKind) -> Option<Kind> {
    Some(match kind {
        TrashKind::Note => Kind::Note,
        TrashKind::Template => Kind::Template,
        TrashKind::WritingAssist => return None,
        TrashKind::Entry => Kind::Entry,
        TrashKind::Journal => Kind::Journal,
        TrashKind::Project => Kind::Project,
        TrashKind::Task => Kind::Task,
        TrashKind::Block => Kind::Block,
        TrashKind::Goal => Kind::Goal,
        TrashKind::Area => Kind::Area,
        TrashKind::Tracker => Kind::Tracker,
        TrashKind::Reading => Kind::Reading,
        TrashKind::Memory => Kind::Memory,
        TrashKind::Skill => Kind::Skill,
        TrashKind::Routine => Kind::Routine,
        TrashKind::Conversation => Kind::Conversation,
        TrashKind::Shelf => Kind::Shelf,
        TrashKind::Item => Kind::Item,
        TrashKind::Log => Kind::Log,
        TrashKind::Album => Kind::Album,
        TrashKind::Medication => Kind::Medication,
        TrashKind::Dose => Kind::Dose,
        TrashKind::Allergy => Kind::Allergy,
        TrashKind::Condition => Kind::Condition,
        TrashKind::Lab => Kind::LabResult,
        TrashKind::Meal => Kind::Meal,
        TrashKind::Food => Kind::Food,
        TrashKind::Workout => Kind::Workout,
        TrashKind::MoneyCategory => Kind::MoneyCategory,
        TrashKind::MoneyRule => Kind::MoneyRule,
        TrashKind::Event => Kind::Event,
    })
}

pub static COMMANDS: &[crate::command::Command] = &[
    command! {
        name: "list_trash", scope: All, effect: Read,
        args: Nothing, returns: "TrashSummary[]", signature: &[],
        run: list_trash,
    },
    command! {
        name: "restore_trash", scope: All, effect: Write,
        change: Trash / Deleted,
        id: |a: &TrashRef| Some(a.id.to_string()),
        args: TrashRef, returns: "TrashSummary",
        signature: &[("id", "TrashId", true)],
        run: restore_trash,
    },
    command! {
        name: "delete_trash", scope: All, effect: Destructive,
        change: Trash / Deleted,
        id: |a: &TrashRef| Some(a.id.to_string()),
        args: TrashRef, returns: "void",
        signature: &[("id", "TrashId", true)],
        run: delete_trash,
    },
    command! {
        name: "empty_trash", scope: All, effect: Destructive,
        change: Trash / Deleted,
        args: Nothing, returns: "number", signature: &[],
        run: empty_trash,
    },
];
