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
use crate::asking::{DeskAsker, FanOutAsker};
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

/// One attached desk, with the attachment it belongs to and when it was last
/// used.
struct Slot {
    link: Arc<DeskLink>,
    /// Which attachment put it here: a socket that was replaced must not
    /// detach the one that replaced it when it finally drops.
    generation: u64,
    /// Higher is more recent: set when attached and each time the desktop is
    /// used ([`Service::note_desk_used`]).
    touched: u64,
}

#[derive(Default)]
struct Attached {
    slots: HashMap<String, Slot>,
    /// The counter `generation` and `touched` are drawn from.
    tick: u64,
}

impl Attached {
    fn next(&mut self) -> u64 {
        self.tick += 1;
        self.tick
    }

    /// The most recently used desktop's slot.
    fn latest(&self) -> Option<&Slot> {
        self.slots.values().max_by_key(|slot| slot.touched)
    }
}

/// The desktops attached to one [`Service`]. See the module docs.
#[derive(Default)]
pub struct DeskHub {
    attached: Mutex<Attached>,
}

impl DeskHub {
    fn lock(&self) -> std::sync::MutexGuard<'_, Attached> {
        self.attached.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The live sense of the desktop used last that has one.
    pub(crate) fn presence_any(&self) -> Option<Arc<dyn Presence>> {
        let attached = self.lock();
        attached
            .slots
            .values()
            .filter(|slot| slot.link.presence.is_some())
            .max_by_key(|slot| slot.touched)
            .and_then(|slot| slot.link.presence.clone())
    }

    /// Whether any desktop is attached.
    fn is_empty(&self) -> bool {
        self.lock().slots.is_empty()
    }

    /// The askers of the attached desktops that want the assistant's
    /// questions, the one used last first.
    fn wanting_askers(&self) -> Vec<Arc<dyn DeskAsker>> {
        let mut slots: Vec<(u64, Arc<dyn DeskAsker>)> = self
            .lock()
            .slots
            .values()
            .filter_map(|slot| slot.link.asker.clone().map(|asker| (slot.touched, asker)))
            .collect();
        slots.sort_by_key(|(touched, _)| std::cmp::Reverse(*touched));
        // `wanted()` may take its own locks: ask outside ours.
        slots.into_iter().map(|(_, asker)| asker).filter(|asker| asker.wanted()).collect()
    }
}

/// An attached desk, until this is dropped: the `/v1/desk` socket holds it
/// for as long as it is open.
pub struct DeskAttachment {
    service: std::sync::Weak<Service>,
    device_id: String,
    generation: u64,
}

impl Drop for DeskAttachment {
    fn drop(&mut self) {
        if let Some(service) = self.service.upgrade() {
            let mut attached = service.desk_hub.lock();
            // Only our own attachment: the desktop may have reconnected, and
            // its new socket's desk is not ours to take away.
            if attached.slots.get(&self.device_id).is_some_and(|s| s.generation == self.generation)
            {
                attached.slots.remove(&self.device_id);
            }
        }
    }
}

impl Service {
    /// Attach `link` as the desk of the paired desktop `device_id`, replacing
    /// any it had, until the answer is dropped.
    pub fn attach_desk(self: &Arc<Self>, device_id: String, link: DeskLink) -> DeskAttachment {
        let mut attached = self.desk_hub.lock();
        let generation = attached.next();
        attached.slots.insert(
            device_id.clone(),
            Slot { link: Arc::new(link), generation, touched: generation },
        );
        drop(attached);
        DeskAttachment { service: Arc::downgrade(self), device_id, generation }
    }

    /// The desk a turn by `caller` may use: this computer's for its own
    /// windows, the attached desk of a paired desktop for that desktop,
    /// nothing for anybody else -- a phone, a browser, the assistant itself.
    pub fn desk_for(&self, caller: &Caller) -> Option<Arc<dyn Desk>> {
        match caller {
            Caller::Local | Caller::Window(_) => self.desk(),
            Caller::Desktop(id) => {
                self.desk_hub.lock().slots.get(id).map(|slot| slot.link.desk.clone())
            }
            _ => None,
        }
    }

    /// The typist a voice session begun by the talk key or the wake word on
    /// `caller`'s desktop may type with, when that desktop lent one.
    pub fn typist_for(&self, caller: &Caller) -> Option<Arc<dyn Typist>> {
        match caller {
            Caller::Desktop(id) => {
                self.desk_hub.lock().slots.get(id).and_then(|slot| slot.link.typist.clone())
            }
            _ => None,
        }
    }

    /// The desk background work uses -- a timer ringing, the assistant
    /// reaching out at the desk: this computer's, else the attached desktop
    /// the person used last.
    pub fn desk_any(&self) -> Option<Arc<dyn Desk>> {
        self.desk().or_else(|| self.desk_hub.lock().latest().map(|slot| slot.link.desk.clone()))
    }

    /// The way background work asks the person a question at a desk: this
    /// computer's panel and every attached desktop that wants them, the
    /// first answer winning. Exactly [`Service::desk_asker`] when no desktop
    /// is attached.
    pub fn desk_asker_any(&self) -> Option<Arc<dyn DeskAsker>> {
        if self.desk_hub.is_empty() {
            return self.desk_asker();
        }
        let mut askers: Vec<Arc<dyn DeskAsker>> = self.desk_asker().into_iter().collect();
        askers.extend(self.desk_hub.wanting_askers());
        match askers.len() {
            0 => None,
            1 => askers.pop(),
            _ => Some(Arc::new(FanOutAsker::new(askers))),
        }
    }

    /// The paired desktop `device_id` was just used: it is the desk
    /// background work should prefer.
    pub fn note_desk_used(&self, device_id: &str) {
        let mut attached = self.desk_hub.lock();
        let tick = attached.next();
        if let Some(slot) = attached.slots.get_mut(device_id) {
            slot.touched = tick;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::proactive::DeskNow;
    use crate::asking::{DeskAsk, DeskQuestion};
    use crate::desk::testing::FakeDesk;
    use futures::future::BoxFuture;

    /// An asker that is never answered, and is or is not wanted.
    struct Quiet(bool);

    impl DeskAsker for Quiet {
        fn confirm(
            &self,
            _: DeskQuestion,
        ) -> BoxFuture<'static, Option<crate::agent::ConfirmAnswer>> {
            Box::pin(futures::future::pending())
        }
        fn ask(&self, _: DeskAsk) -> BoxFuture<'static, Option<Option<String>>> {
            Box::pin(futures::future::pending())
        }
        fn withdraw(&self, _: &str) {}
        fn wanted(&self) -> bool {
            self.0
        }
    }

    struct Here(DeskNow);

    impl Presence for Here {
        fn desk(&self) -> DeskNow {
            self.0.clone()
        }
    }

    fn link(asker: Option<bool>, idle: Option<u64>) -> (DeskLink, Arc<FakeDesk>) {
        let desk = Arc::new(FakeDesk::able());
        let link = DeskLink {
            desk: desk.clone(),
            typist: None,
            asker: asker.map(|w| Arc::new(Quiet(w)) as Arc<dyn DeskAsker>),
            presence: idle.map(|i| {
                Arc::new(Here(DeskNow { idle_seconds: Some(i), ..Default::default() }))
                    as Arc<dyn Presence>
            }),
        };
        (link, desk)
    }

    fn same(a: &Option<Arc<dyn Desk>>, b: &Arc<FakeDesk>) -> bool {
        a.as_ref().is_some_and(|a| std::ptr::addr_eq(Arc::as_ptr(a), Arc::as_ptr(b)))
    }

    #[test]
    fn a_desktop_gets_its_own_desk_and_nobody_else_does() {
        let svc = Arc::new(Service::new());
        let (l, desk) = link(None, None);
        let _kept = svc.attach_desk("laptop".into(), l);
        assert!(same(&svc.desk_for(&Caller::Desktop("laptop".into())), &desk));
        assert!(svc.desk_for(&Caller::Desktop("other".into())).is_none());
        assert!(svc.desk_for(&Caller::Device("laptop".into())).is_none());
        assert!(svc.desk_for(&Caller::Local).is_none(), "no desk of this computer's own");
    }

    #[test]
    fn dropping_a_replaced_attachment_keeps_its_successor() {
        let svc = Arc::new(Service::new());
        let (first, _) = link(None, None);
        let (second, second_desk) = link(None, None);
        let old = svc.attach_desk("laptop".into(), first);
        let new = svc.attach_desk("laptop".into(), second);
        drop(old);
        assert!(same(&svc.desk_for(&Caller::Desktop("laptop".into())), &second_desk));
        drop(new);
        assert!(svc.desk_for(&Caller::Desktop("laptop".into())).is_none());
    }

    #[test]
    fn background_work_prefers_the_desktop_used_last() {
        let svc = Arc::new(Service::new());
        let (a, _a_desk) = link(None, None);
        let (b, b_desk) = link(None, None);
        let _a = svc.attach_desk("a".into(), a);
        let _b = svc.attach_desk("b".into(), b);
        assert!(same(&svc.desk_any(), &b_desk), "attached last, so used last");
        svc.note_desk_used("a");
        assert!(!same(&svc.desk_any(), &b_desk));
        svc.note_desk_used("b");
        assert!(same(&svc.desk_any(), &b_desk));
        svc.note_desk_used("nobody");
    }

    #[test]
    fn this_computers_desk_comes_first() {
        let svc = Arc::new(Service::new());
        let own = Arc::new(FakeDesk::able());
        svc.set_desk(own.clone());
        let (l, _) = link(None, None);
        let _kept = svc.attach_desk("laptop".into(), l);
        assert!(same(&svc.desk_any(), &own));
    }

    #[test]
    fn asking_with_no_desktop_attached_is_this_computers_asker_alone() {
        let svc = Arc::new(Service::new());
        assert!(svc.desk_asker_any().is_none());
        let own: Arc<dyn DeskAsker> = Arc::new(Quiet(true));
        svc.set_desk_asker(own.clone());
        let got = svc.desk_asker_any().unwrap();
        assert!(std::ptr::addr_eq(Arc::as_ptr(&got), Arc::as_ptr(&own)), "no wrapper");
    }

    #[test]
    fn only_desktops_that_want_questions_are_asked() {
        let svc = Arc::new(Service::new());
        let (off, _) = link(Some(false), None);
        let (none, _) = link(None, None);
        let _a = svc.attach_desk("off".into(), off);
        let _b = svc.attach_desk("none".into(), none);
        assert!(svc.desk_asker_any().is_none());
        let (on, _) = link(Some(true), None);
        let _c = svc.attach_desk("on".into(), on);
        assert!(svc.desk_asker_any().is_some());
    }

    #[test]
    fn presence_is_this_computers_else_the_desktop_used_last() {
        let svc = Arc::new(Service::new());
        assert!(svc.presence().is_none());
        let (a, _) = link(None, Some(5));
        let (b, _) = link(None, Some(9));
        let _a = svc.attach_desk("a".into(), a);
        let _b = svc.attach_desk("b".into(), b);
        assert_eq!(svc.presence().unwrap().desk().idle_seconds, Some(9));
        svc.note_desk_used("a");
        assert_eq!(svc.presence().unwrap().desk().idle_seconds, Some(5));
        svc.set_presence(Arc::new(Here(DeskNow { idle_seconds: Some(1), ..Default::default() })));
        assert_eq!(svc.presence().unwrap().desk().idle_seconds, Some(1));
    }

    #[test]
    fn a_desk_now_round_trips_and_tolerates_missing_fields() {
        let now = DeskNow { window_focused: true, idle_seconds: Some(3), ..Default::default() };
        let json = serde_json::to_string(&now).unwrap();
        assert!(json.contains("windowFocused"));
        assert_eq!(serde_json::from_str::<DeskNow>(&json).unwrap(), now);
        assert_eq!(serde_json::from_str::<DeskNow>("{}").unwrap(), DeskNow::default());
    }
}
