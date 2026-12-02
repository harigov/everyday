//! Recently deleted, for the assistant: seeing what was deleted lately and
//! putting a record back. See [`crate::trash`] and `docs/plans/trash.md`.
//!
//! Deleting for good is deliberately not here. Letting something go from
//! Recently deleted, or emptying it, is the person's own act in the app: a
//! delete the assistant makes can then always be undone from here, and what a
//! stranger's words talk it into is never past recall.
//!
//! `restore_deleted` is [`NOT_OVER_MCP`](super::NOT_OVER_MCP): it revives
//! entries of every domain, which an outside client has no business doing
//! through a token scoped to one. `list_deleted` is a read, so a token is
//! instead not offered it once withheld any domain (see its `draws_from`).

use serde_json::{Value, json};

use super::{Args, Domain, Hears, Keeps, Tool, ToolContext, empty_schema, schema, text};
use crate::error::{Error, Result};
use crate::id::TrashId;
use crate::task::Task;
use crate::trash::{TrashKind, TrashSummary, Trashed};

/// Every domain: a deleted thing's title and detail can come from any of them
/// (a note's title, a memory's first words), so a caller withheld one is not
/// offered the list. See [`Tool::draws_from`].
const EVERY_DOMAIN: &[Domain] = &[
    Domain::Journals,
    Domain::Notes,
    Domain::Tasks,
    Domain::Calendars,
    Domain::Library,
    Domain::Trackers,
    Domain::Purpose,
    Domain::Routines,
    Domain::Jobs,
    Domain::Agent,
    Domain::Mail,
    Domain::Meetings,
    Domain::News,
    Domain::Money,
    Domain::ScreenTime,
    Domain::Files,
    Domain::Health,
];

/// What `restore_deleted` says of an event, which has to be made again on its
/// calendar's server and so cannot be put back from here.
const EVENT_IN_THE_APP: &str = "events are put back from Recently deleted in the app: the \
     calendar's server has to be told too. Ask the person to restore it there.";

pub(super) static TOOLS: &[Tool] = &[
    Tool {
        hears: Some(Hears::Saved),
        draws_from: EVERY_DOMAIN,
        ..tool!(
            "list_deleted",
            Read,
            Agent,
            empty_schema(),
            "What was deleted lately and can still be put back, newest first: each with an id, \
             what kind of thing it was, what it was called, what went with it, and when it will \
             be let go for good. Use this to find the id restore_deleted needs, or to check \
             whether something the person says is gone can come back. Mail and files have their \
             own trash and are not here.",
            run_list_deleted
        )
    },
    Tool {
        keeps: Some(Keeps::When(restores_what_steers)),
        ..tool!(
            "restore_deleted",
            Write,
            Agent,
            schema(vec![("id", text("Id of the entry, from list_deleted."))], &["id"]),
            "Put one deleted thing back, with what went with it (a project's tasks, a note's \
             transcript), under the ids it had so whatever linked to it links again. Not for \
             events, which are put back from Recently deleted in the app. It is not a way to \
             undo a change: only a delete is kept.",
            run_restore_deleted
        )
    },
];

/// Whether putting this entry back brings back words later turns read as the
/// person's wishes or the assistant's instructions -- a memory, a skill, a
/// routine, a goal, an area, a tracker's name and target, and a task given to
/// the assistant or with a reminder set (alone or anywhere in a project). Such a restore is a
/// [keep](Keeps): after a stranger's words it is put to the person with what
/// would come back, as making one new would be, so a mail cannot have the
/// assistant revive a memory the person deleted on purpose.
fn restores_what_steers(ctx: &ToolContext<'_>, args: &Args<'_>) -> bool {
    let Ok(id) = args.id::<TrashId>("id", "deleted item") else { return false };
    ctx.vault.trash_entry(id).is_ok_and(|e| {
        // A task the assistant is to do, or that will remind, acts on its own
        // when put back: its reminder comes round and the assistant starts on it.
        let acts = |t: &Task| !t.assignee.is_owner() || t.remind_at.is_some();
        match &e.payload {
            Trashed::Task(t) => acts(&t.task) || t.subtasks.iter().any(acts),
            Trashed::Project(p) => p.tasks.iter().any(acts),
            _ => matches!(
                e.summary.kind,
                TrashKind::Memory
                    | TrashKind::Skill
                    | TrashKind::Routine
                    | TrashKind::Goal
                    | TrashKind::Area
                    | TrashKind::Tracker
            ),
        }
    })
}

/// The entries this caller may see: those of a domain it is not withheld.
fn visible(ctx: &ToolContext<'_>) -> Result<Vec<TrashSummary>> {
    Ok(ctx.vault.trashed()?.into_iter().filter(|s| !ctx.withholds(s.kind.domain())).collect())
}

fn summary_json(s: &TrashSummary) -> Value {
    json!({
        "id": s.id.to_string(),
        "kind": s.kind.label(),
        "title": s.title,
        "detail": s.detail,
        "deleted_at": s.deleted_at.to_string(),
        "let_go_at": s.purge_at.map(|t| t.to_string()),
    })
}

fn run_list_deleted(ctx: &ToolContext<'_>, _args: &Args<'_>) -> Result<Value> {
    if !ctx.vault.keeps_trash() {
        return Ok(json!({
            "count": 0,
            "deleted": [],
            "note": "this vault keeps no Recently deleted; what is deleted is gone",
        }));
    }
    let list = visible(ctx)?;
    Ok(json!({
        "count": list.len(),
        "deleted": list.iter().map(summary_json).collect::<Vec<_>>(),
    }))
}

fn run_restore_deleted(ctx: &ToolContext<'_>, args: &Args<'_>) -> Result<Value> {
    if ctx.unattended {
        return Err(Error::Invalid(
            "a scheduled run may not put deleted things back unwatched. Tell the person what \
             could be restored instead."
                .into(),
        ));
    }
    let id: TrashId = args.id("id", "deleted item")?;
    let entry = ctx.vault.trash_entry(id)?;
    // A caller kept from a domain is kept from its deleted records too.
    if ctx.withholds(entry.summary.kind.domain()) {
        return Err(Error::NotFound { kind: "deleted item", id: id.to_string() });
    }
    if entry.summary.kind == TrashKind::Event {
        return Err(Error::Invalid(EVENT_IN_THE_APP.into()));
    }
    let restored = ctx.vault.restore_trashed(id)?;
    Ok(json!({
        "ok": true,
        "action": "restored",
        "kind": restored.kind.label(),
        "name": restored.title,
        "id": restored.record_id,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_write_stays_out_of_mcp() {
        for tool in TOOLS {
            assert_eq!(
                super::super::is_not_over_mcp(tool.name),
                tool.effect == super::super::Effect::Write,
                "{}: NOT_OVER_MCP holds writes only",
                tool.name
            );
        }
    }

    /// A caller withheld the domain of any entry may not see the list at all.
    #[test]
    fn the_list_is_offered_to_nobody_withheld_a_domain() {
        let list = TOOLS.iter().find(|t| t.name == "list_deleted").unwrap();
        assert!(!super::super::offered_despite(list, &[Domain::Health]));
        assert!(super::super::offered_despite(list, &[]));
    }
}
