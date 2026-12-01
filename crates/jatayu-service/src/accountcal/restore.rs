//! Putting a deleted event back.
//!
//! An event on a calendar of the vault's own is the vault's alone to restore.
//! One on a synced calendar was deleted on its server too, so it has to be
//! made again there first -- through the same server-first write a new event
//! takes -- and the vault's copy follows from that. Only an event without
//! guests is ever in Recently deleted on a synced calendar (see
//! `jatayu_core::trash`), so making it again tells nobody anything.

use crate::error::CommandResult;
use crate::service::Service;
use jatayu_core::TrashId;
use jatayu_core::trash::TrashSummary;
use std::sync::Arc;

/// Put the event in entry `id` back, on its server first when its calendar
/// is synced. Returns what came back.
pub(crate) async fn restore_trashed_event(svc: &Arc<Service>, id: TrashId) -> CommandResult<TrashSummary> {
    svc.on_vault(move |vault| vault.restore_trashed(id)).await
}
