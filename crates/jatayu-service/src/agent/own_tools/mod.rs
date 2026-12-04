//! The tools this harness declares itself, grouped by subject.

use super::*;

mod ask;
mod briefs;
mod desk;
mod proactive;
mod voice;
mod web;

pub(in crate::agent) use ask::*;
pub(in crate::agent) use briefs::*;
pub(in crate::agent) use desk::*;
pub(in crate::agent) use proactive::*;
pub(in crate::agent) use voice::*;
pub(in crate::agent) use web::*;

/// Whether a tool declared by this harness, rather than the core's catalogue
/// (whose tools say so themselves: [`tools::keeps`]), saves what later turns
/// read as the person's own wishes. Today that is how a word is pronounced,
/// which every later spoken turn applies; and, of the notices' tools, a
/// standing request, being away, the end of a standing request and following
/// a connection's helpers -- each changes how and when the person is reached
/// until they notice and undo it, and a standing request's words ride in
/// every later turn's note. The others declared here read, ask or reach the
/// person and keep nothing of that kind. A new one that does goes here,
/// beside the question the gate asks about it
/// ([`ConfirmGate::keeps_what_strangers_may_have_written`]).
pub(in crate::agent) fn own_tool_keeps(name: &str) -> bool {
    use crate::notices::tools::{FOLLOW_HELPERS, KEEP_INFORMED, SET_AWAY, STOP_STANDING_REQUEST};
    matches!(
        name,
        REMEMBER_PRONUNCIATION | KEEP_INFORMED | SET_AWAY | STOP_STANDING_REQUEST | FOLLOW_HELPERS
    )
}
