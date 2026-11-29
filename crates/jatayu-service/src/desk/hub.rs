//! The desks of the person's other computers.
//!
//! This computer's own desk -- the app in this process -- is handed over once
//! with [`Service::set_desk`] and friends. A paired desktop the person sits at
//! ([`Caller::Desktop`]) lends its desk over the wire instead: the server's
//! `/v1/desk` socket wraps it in a [`DeskLink`] and attaches it here, for as
//! long as the socket is up. A turn from that desktop gets that desktop's desk
//! and nobody else's ([`Service::desk_for`]); background work -- a timer
//! ringing, a routine asking a question -- uses this computer's desk, else the
//! desktop the person touched last ([`Service::desk_any`],
//! [`Service::desk_asker_any`]).
//!
//! One `DeskHub` per [`Service`], so on a server with several people a desk
//! never crosses from one person to another.

use crate::agent::Typist;
use crate::agent::proactive::Presence;
use crate::asking::DeskAsker;
use crate::ctx::Caller;
use crate::desk::Desk;
use crate::service::Service;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

/// What a connected desktop lends this vault's assistant. Built by the
/// server's `/v1/desk` socket from the desktop's opening message.
pub struct DeskLink {
    /// Opening, media, volume, copying, ringing -- on that desktop.
    pub desk: Arc<dyn Desk>,
    /// Typing into whatever has focus on that desktop. Offered only to a
    /// voice session the talk key or the wake word began there.
    pub typist: Option<Arc<dyn Typist>>,
    /// Putting the assistant's questions on that desktop's panel.
    pub asker: Option<Arc<dyn DeskAsker>>,
    /// Whether the person is at that desktop, and what it is doing.
    pub presence: Option<Arc<dyn Presence>>,
}

/// The desktops attached to one [`Service`]. See the module docs.
#[derive(Default)]
pub struct DeskHub {
    // CONTRACT STUB (multi-user, wave 1b): the desk owner fills this in --
    // the attached links by device id, which was touched last, and a
    // generation per attachment so a replaced socket's drop does not detach
    // its successor.
    attached: Mutex<HashMap<String, Arc<DeskLink>>>,
}

/// An attached desk, until this is dropped: the `/v1/desk` socket holds it
/// for as long as it is open.
pub struct DeskAttachment {
    service: std::sync::Weak<Service>,
    device_id: String,
}

impl Drop for DeskAttachment {
    fn drop(&mut self) {
        if let Some(service) = self.service.upgrade() {
            service
                .desk_hub
                .attached
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&self.device_id);
        }
    }
}

impl Service {
    /// Attach `link` as the desk of the paired desktop `device_id`, replacing
    /// any it had, until the answer is dropped.
    pub fn attach_desk(self: &Arc<Self>, device_id: String, link: DeskLink) -> DeskAttachment {
        self.desk_hub
            .attached
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(device_id.clone(), Arc::new(link));
        DeskAttachment { service: Arc::downgrade(self), device_id }
    }

    /// The desk a turn by `caller` may use: this computer's for its own
    /// windows, the attached desk of a paired desktop for that desktop,
    /// nothing for anybody else -- a phone, a browser, the assistant itself.
    pub fn desk_for(&self, caller: &Caller) -> Option<Arc<dyn Desk>> {
        match caller {
            Caller::Local | Caller::Window(_) => self.desk(),
            Caller::Desktop(id) => self
                .desk_hub
                .attached
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .get(id)
                .map(|link| link.desk.clone()),
            _ => None,
        }
    }

    /// The typist a voice session begun by the talk key or the wake word on
    /// `caller`'s desktop may type with, when that desktop lent one.
    pub fn typist_for(&self, caller: &Caller) -> Option<Arc<dyn Typist>> {
        match caller {
            Caller::Desktop(id) => self
                .desk_hub
                .attached
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .get(id)
                .and_then(|link| link.typist.clone()),
            _ => None,
        }
    }

    /// The desk background work uses -- a timer ringing, the assistant
    /// reaching out at the desk: this computer's, else the attached desktop
    /// the person used last.
    pub fn desk_any(&self) -> Option<Arc<dyn Desk>> {
        // CONTRACT STUB: "used last" lands with the hub's real body.
        self.desk()
    }

    /// The way background work asks the person a question at a desk: this
    /// computer's panel and every attached desktop that wants them, the
    /// first answer winning. Exactly [`Service::desk_asker`] when no desktop
    /// is attached.
    pub fn desk_asker_any(&self) -> Option<Arc<dyn DeskAsker>> {
        // CONTRACT STUB: the fan-out over attached askers lands with the
        // hub's real body.
        self.desk_asker()
    }

    /// The paired desktop `device_id` was just used: it is the desk
    /// background work should prefer.
    pub fn note_desk_used(&self, device_id: &str) {
        let _ = device_id;
    }
}
