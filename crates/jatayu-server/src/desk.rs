//! A paired desktop lending its desk over the wire.
//!
//! A desktop the person paired *as a desk* ([`jatayu_service::ctx::Caller::Desktop`])
//! keeps one WebSocket open on `/v1/desk` while it is connected. Over it, this
//! computer's assistant asks that desktop to do what only a desktop can --
//! open a page or a file, pause the music, type into the focused field, put a
//! question on the panel -- and the desktop says what it can do and whether
//! the person is at it. Here those requests are wrapped as the service's own
//! traits (`Desk`, `Typist`, `DeskAsker`, `Presence`) and attached to the
//! person's `Service` ([`jatayu_service::Service::attach_desk`]) for as long as
//! the socket is open.
//!
//! CONTRACT STUB (multi-user, wave 1b): the desk owner writes the wire
//! messages, `serve` and the remote trait implementations.

use crate::voice::Frame;
use jatayu_service::Service;
use std::sync::Arc;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};

/// Lend the desk of paired desktop `device_id` to `service` for as long as
/// this socket is open. Called by the route after authentication.
pub async fn serve(
    service: Arc<Service>,
    device_id: String,
    frames: UnboundedReceiver<Frame>,
    out: UnboundedSender<Frame>,
) {
    let _ = (service, device_id, frames, out);
}
