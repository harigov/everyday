//! Listening on a desktop connected from another computer.
//!
//! The words are read aloud by this computer's voice
//! ([`jatayu_service::Service::listen_open`]) and played on the desktop's
//! speakers: one WebSocket, `/v1/listen`, carrying the same play frames as
//! `/v1/voice`. The desktop's half is `RemoteClient::listen_open`, which hands
//! its caller the same [`jatayu_service::listen::ListenOpened`] a session on
//! its own computer would.
//!
//! CONTRACT STUB (multi-user, wave 1b): the streams owner writes the wire
//! messages, `serve`, `relay` and `link_over`.

use crate::voice::Frame;
use jatayu_service::{Ctx, Service};
use std::sync::Arc;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};

/// Run one Listen session for a client on this socket. Called by the route
/// after authentication, with the person's own `Service`.
pub async fn serve(
    service: Arc<Service>,
    ctx: Ctx,
    frames: UnboundedReceiver<Frame>,
    out: UnboundedSender<Frame>,
) {
    let _ = (service, ctx, frames, out);
}
