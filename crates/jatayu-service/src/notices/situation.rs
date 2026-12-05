//! Where the person is, for the router: at the desk, on a voice session,
//! reachable in their chat, in quiet hours, in a meeting.
//!
//! Built from what the service already senses, with the same rules the
//! proactive assistant uses, so the two never disagree about whether the
//! person is at their desk or may be rung: the desk's live sense and the
//! last sightings ([`crate::agent::proactive::situation::desk_seen`]),
//! quiet hours as `reach` reads them ([`crate::reach::is_quiet`]), and the
//! night calls are never made in.

use std::sync::Arc;

use jatayu_core::agent::proactive::Place;
use jatayu_core::notice::PersonNow;
use jatayu_core::{AgentSettings, Vault};
use jiff::Timestamp;

use crate::agent::proactive::situation::{desk_seen, events_on, pick_events};
use crate::service::{Service, blocking};

/// How recently the person must have used the computer to count as at it.
pub(crate) const AT_DESK_MINUTES: u32 = 10;

/// How recently they must have touched the app on a phone or in a browser
/// for what reaches the desktop not to be pushed to their phone as well.
pub(crate) const ON_PHONE_MINUTES: i64 = 2;

/// What the router knows of the person now. Reads the assistant's settings
/// (quiet hours, calls, the night) and today's calendar when a vault is
/// open; without one, only what needs none.
pub(crate) async fn person_now(service: &Arc<Service>) -> PersonNow {
    match service.get() {
        Some(vault) if vault.is_unlocked() => person_now_for(service, &vault, true).await,
        _ => sensed(service, service.now()),
    }
}

/// What the router knows of the person without a vault: a voice session,
/// a chat link, a panel to put a card on, and the desk.
fn sensed(service: &Service, now: Timestamp) -> PersonNow {
    let mut person = PersonNow::nowhere(now);
    person.voice_open = service.voice_session_open();
    person.chat_ready = service.first_outlet().is_some();
    // A card goes on the panel through a desk's asker, as
    // `channels::panel` puts it; with none -- a headless server, no
    // desktop paired -- there is no panel, and a notice with answers goes
    // to the desktop or the chat instead.
    person.panel = service.desk_asker_any().is_some();
    person.at_desk = person.panel && used_lately(service, now);
    person.on_phone = on_phone_lately(service, now);
    person
}

/// Whether the app was touched on a phone or in a browser -- a paired
/// device, or the web app -- in the last [`ON_PHONE_MINUTES`]. Kept by the
/// phones' own record (`push::Phones::touched_at`), which nothing drains.
fn on_phone_lately(service: &Service, now: Timestamp) -> bool {
    service.phones.last_touched().is_some_and(|at| {
        now.duration_since(at) < jiff::SignedDuration::from_mins(ON_PHONE_MINUTES)
    })
}

/// [`person_now`] for the open `vault`. `calendar`: look up whether an
/// event is under way, which nothing in the router's own loop reads, so the
/// loop passes `false` and keeps its pass to one small settings read.
pub(crate) async fn person_now_for(
    service: &Arc<Service>,
    vault: &Arc<Vault>,
    calendar: bool,
) -> PersonNow {
    let now = service.now();
    let mut person = sensed(service, now);
    let read = {
        let vault = vault.clone();
        let service = service.clone();
        blocking(move || {
            let phones = service.phone_count(&vault);
            let settings = vault.agent_settings().ok();
            let in_event = calendar
                && settings.as_ref().is_some_and(|s| {
                    let today = now.to_zoned(s.zone()).date();
                    let events: Vec<_> =
                        events_on(&vault, today).into_iter().map(|(e, _)| e).collect();
                    pick_events(&events, now).0.is_some()
                });
            Ok((settings, in_event, phones))
        })
        .await
    };
    let (settings, in_event, phones) = read.unwrap_or_else(|e| {
        tracing::debug!(error = %e.message, "the router could not read the assistant's settings");
        (None, false, 0)
    });
    person.in_event = in_event;
    person.phone = phones > 0;
    if let Some(settings) = settings {
        apply_settings(&mut person, &settings);
    }
    person
}

/// What the assistant's settings say about the person now: quiet hours,
/// whether a call may be made, and when their day ends.
pub(crate) fn apply_settings(person: &mut PersonNow, settings: &AgentSettings) {
    let now = person.now;
    person.quiet = crate::reach::is_quiet(Some(settings), now);
    // The proactive assistant's rule (`agent::proactive::situation`): never
    // in their night -- quiet hours, or 22:00 to 07:00 while those are off
    // -- and only when they allow calls and a chat or a phone's
    // notifications can ring them.
    let zoned = now.to_zoned(settings.zone());
    person.calls_allowed =
        settings.calls && !settings.night().contains(&zoned) && (person.chat_ready || person.phone);
    // The start of the night that closes their day: the one they are in,
    // or else the next.
    person.end_of_day = jatayu_core::notice::tonight(settings, now);
}

/// Whether the person used this computer, or a desktop they lent their
/// desk from, in the last [`AT_DESK_MINUTES`] with the screen unlocked --
/// by the proactive assistant's own reading of the desk's live sense and
/// the last sightings it keeps in memory. At the desk is this and a desk
/// that can be asked ([`PersonNow::panel`]).
fn used_lately(service: &Service, now: Timestamp) -> bool {
    let presence = service.presence().map(|p| p.desk());
    let seen_here = service
        .proactive
        .seen
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .iter()
        .filter(|(place, _)| matches!(place, Place::Desk | Place::App))
        .map(|(_, at)| *at)
        .max();
    let active_at = service
        .proactive
        .last
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .desk_active_at;
    let kept = seen_here.max(active_at);
    let seen = desk_seen(presence.as_ref(), None, kept, now);
    !seen.locked && seen.idle_minutes.is_some_and(|m| m < AT_DESK_MINUTES)
}
