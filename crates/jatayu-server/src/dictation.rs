//! Dictating from a desktop connected from another computer.
//!
//! The desktop has the microphone; this computer has the speech models and
//! the person's word lists. The session runs here
//! ([`jatayu_service::Service::dictation_open_from`]) and its audio and events
//! cross one WebSocket, `/v1/dictation` -- the same shape as `/v1/voice`
//! (`crate::voice`). The desktop's half is
//! `RemoteClient::dictation_open`, which hands its caller the same
//! [`jatayu_service::speech::dictate::DictationLink`] a session on its own
//! computer would.
//!
//! CONTRACT STUB (multi-user, wave 1b): the streams owner writes the wire
//! messages, `serve`, `relay` and `link_over`.

use crate::voice::Frame;
use jatayu_service::{Ctx, Service};
use std::sync::Arc;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};

/// Run one dictation session for a client on this socket. Called by the route
/// after authentication, with the person's own `Service`.
pub async fn serve(
    service: Arc<Service>,
    ctx: Ctx,
    frames: UnboundedReceiver<Frame>,
    out: UnboundedSender<Frame>,
) {
    let _ = (service, ctx, frames, out);
}
