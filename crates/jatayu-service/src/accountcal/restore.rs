//! Keeping a deleted event, and putting it back.
//!
//! An event on a calendar of the vault's own is the vault's alone to restore
//! (`jatayu_core::vault::trash`). One on a synced calendar is deleted on its
//! server, so it is kept here before that delete, and put back by making it
//! again there first -- through the same server-first write a new event takes
//! -- with the vault's copy following from the sync. Only an event without
//! guests is ever in Recently deleted on a synced calendar (see
//! `jatayu_core::trash`): deleting one with guests tells them, and making it
//! again would send them a second invitation, not undo the first notice.
//!
//! Only one occurrence, or an event that does not repeat, is kept. A whole
//! series is not: the stored copy has no recurrence rule to make it again
//! from, and a guess would put back something else.

use crate::error::{CommandError, CommandResult, codes};
use crate::events::{Change, Kind, Op};
use crate::service::{Service, blocking};
use jatayu_core::TrashId;
use jatayu_core::Vault;
use jatayu_core::calendar::{CalendarOrigin, Event, EventDraft, EventScope};
use jatayu_core::trash::{TrashSummary, Trashed, events::TrashedEvent};
use std::sync::Arc;

/// Whether deleting `event` this way is one that Recently deleted keeps.
fn is_kept(event: &Event, scope: EventScope) -> bool {
    let whole_series = scope == EventScope::Series && event.series.is_some();
    let told_to_guests = !event.guests.is_empty() || !event.attendees.is_empty();
    !whole_series && !told_to_guests
}

/// Keep `event` in Recently deleted ahead of the server delete that removes
/// it, when it is one that is kept. `None` when it is not, or when the vault
/// keeps no trash; an error means it could not be kept, and the caller must
/// not delete.
async fn keep(
    svc: &Arc<Service>,
    vault: &Arc<Vault>,
    event: &Event,
    scope: EventScope,
) -> CommandResult<Option<TrashId>> {
    if !is_kept(event, scope) {
        return Ok(None);
    }
    let vault = vault.clone();
    let event = event.clone();
    let kept = blocking(move || {
        let calendar = vault.calendar(event.calendar_id)?;
        if !matches!(calendar.origin, CalendarOrigin::Account { .. }) {
            return Ok(None);
        }
        let payload = TrashedEvent { event };
        let (title, detail) = (payload.title(), payload.detail());
        let record_id = payload.event.id.to_string();
        Ok(vault.keep_deleted(record_id, title, Some(detail), Trashed::Event(payload))?)
    })
    .await?;
    if let Some(id) = kept {
        let mut change = Change::new(Kind::Trash, Op::Created);
        change.id = Some(id.to_string());
        svc.events().changed(change);
    }
    Ok(kept)
}

/// Delete an event on its server the way [`super::delete_event`] does, but
/// keep it in Recently deleted first. If the server refuses, the copy is
/// dropped again: the event is still there, and a copy of it would put a
/// second one back.
pub(crate) async fn delete_event_keeping(
    svc: &Arc<Service>,
    vault: &Arc<Vault>,
    event: &Event,
    scope: EventScope,
) -> CommandResult<()> {
    let kept = keep(svc, vault, event, scope).await?;
    let result = super::delete_event(svc, vault, event, scope).await;
    if let (Err(_), Some(id)) = (&result, kept) {
        let vault = vault.clone();
        let _ = blocking(move || Ok(vault.delete_trashed(id)?)).await;
        let mut change = Change::new(Kind::Trash, Op::Deleted);
        change.id = Some(id.to_string());
        svc.events().changed(change);
    }
    result
}

/// The draft that makes `event` again: what it said, with no guests and no
/// repeat, as one event of its own.
fn draft_of(event: &Event) -> EventDraft {
    EventDraft {
        title: event.title.clone(),
        description: event.description.clone(),
        location: event.location.clone(),
        start: event.start,
        end: event.end,
        all_day: event.all_day,
        tz: event.tz.clone(),
        attendees: Vec::new(),
        recurrence: None,
    }
}

/// Put the event in entry `id` back, on its server first when its calendar
/// is synced. Returns what came back.
pub(crate) async fn restore_trashed_event(
    svc: &Arc<Service>,
    id: TrashId,
) -> CommandResult<TrashSummary> {
    let vault = svc.require()?;
    let entry = {
        let vault = vault.clone();
        blocking(move || Ok(vault.trash_entry(id)?)).await?
    };
    let Trashed::Event(kept) = entry.payload else {
        return Err(CommandError::new(codes::INVALID, "that is not an event"));
    };
    let calendar_id = kept.event.calendar_id;
    let on_account = {
        let vault = vault.clone();
        blocking(move || {
            Ok(matches!(vault.calendar(calendar_id)?.origin, CalendarOrigin::Account { .. }))
        })
        .await?
    };
    if !on_account {
        return svc.on_vault(move |vault| vault.restore_trashed(id)).await;
    }
    // The server first: a copy written only here would be swept away by the
    // next sync. The entry stays until it has been made there.
    super::create_event(svc, &vault, calendar_id, &draft_of(&kept.event)).await?;
    let summary = entry.summary;
    svc.on_vault(move |vault| vault.delete_trashed(id)).await?;
    Ok(summary)
}
