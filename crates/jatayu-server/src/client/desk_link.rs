//! This desktop's desk, lent to the computer holding its vault while it is
//! connected (`/v1/desk`) -- the client half of `crate::desk`.
//!
//! CONTRACT STUB (multi-user, wave 1b): the desk owner writes the socket, the
//! reconnect loop and the answering of each request with `offer`'s own traits.

use super::RemoteClient;
use jatayu_service::agent::Typist;
use jatayu_service::agent::proactive::Presence;
use jatayu_service::asking::DeskAsker;
use jatayu_service::desk::Desk;
use std::sync::Arc;

/// What this desktop lends: its desk, its panel, its talk key's typist (a
/// getter, since the typist is the talk-key session's and comes and goes) and
/// whether the person is at it.
#[derive(Clone)]
pub struct DeskOffer {
    pub desk: Arc<dyn Desk>,
    pub asker: Option<Arc<dyn DeskAsker>>,
    pub typist: Option<Arc<dyn Fn() -> Option<Arc<dyn Typist>> + Send + Sync>>,
    pub presence: Option<Arc<dyn Presence>>,
}

impl RemoteClient {
    /// Keep this desktop's desk lent to the other end until `stop` turns
    /// true, reconnecting with backoff. A server that does not know `/v1/desk`
    /// (older), or a device not paired as a desk, simply gets no desk: never
    /// an error for the rest of the connection.
    pub fn start_desk_link(
        self: &Arc<Self>,
        offer: DeskOffer,
        stop: tokio::sync::watch::Receiver<bool>,
    ) -> tokio::task::JoinHandle<()> {
        let _ = (offer, stop);
        tokio::spawn(async {})
    }
}
