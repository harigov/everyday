//! The ways a notice reaches the person, built on the paths that already
//! exist: the event sink for the desktop, the voice sessions `reach` keeps,
//! the chat outlets, the panel's question cards.
//!
//! Each answers whether it took the notice, and a few words on what came of
//! it, for the log. None of these is used for a notice its own path already
//! delivered on the same channel: [`jatayu_core::notice::plan`] leaves those
//! out.
//!
//! # Things decided here
//!
//! - **A lock screen is shown no private words.** The desktop notification
//!   carries the notice's line only when its domain is not private: mail,
//!   health, money and accounts are not, and neither is a notice nobody
//!   classified (or one that mixes several, like a batch or "while you were
//!   out") -- the rule `reach` and `scheduler::announce` keep for theirs.
//! - **The panel only takes a notice with answers**: a card with nothing to
//!   press is a notification, and the desktop has those. A desk that does
//!   not put the question (the person sends questions elsewhere) leaves it
//!   to the chat; no desk at all -- gone since the plan, which picks the
//!   panel only while there is one ([`jatayu_core::notice::PersonNow::panel`])
//!   -- leaves it to the desktop.
//! - **What is posted carries the job**, so a reply to it in the chat is a
//!   turn about that job, as an update's is.

use std::sync::Arc;

use jatayu_core::Message;
use jatayu_core::notice::{Channel, Notice, chat_line, spoken_line};

use crate::asking::DeskAsk;
use crate::chat::{CallDelivered, FromRun};
use crate::ctx::Scope;
use crate::events::{Change, Kind, Level, Notification, Op};
use crate::service::{Service, blocking};

/// What the log says of a notice put on the panel; how [`super::run::answer`]
/// knows there is a card to take down when it is answered elsewhere.
pub(crate) const PUT_ON_PANEL: &str = "put on the panel";

/// The domains whose words never go on a lock screen.
///
/// The assistant's own (`agent`) is among them: a job's update and a
/// routine's announcement keep their words off a lock screen today, and a
/// helper's news -- what it built, for whom -- is the same kind of thing.
const PRIVATE_DOMAINS: &[&str] = &["mail", "health", "money", "accounts", "agent"];

/// Deliver `notice` on `channel`. `(took it, what came of it)`.
pub(crate) async fn deliver(
    service: &Arc<Service>,
    notice: &Notice,
    channel: Channel,
) -> (bool, String) {
    match channel {
        Channel::Desktop => desktop(service, notice),
        Channel::Panel => panel(service, notice),
        Channel::Chat => chat(service, notice).await,
        Channel::Voice => voice(service, notice),
        Channel::Call => call(service, notice).await,
        Channel::Thread => thread(service, notice).await,
        Channel::Push => push(service, notice).await,
        Channel::Email => (false, "email is not used for notices".into()),
        Channel::Brief => {
            service.router().shared.update(notice.id, |n| n.held = true);
            (true, "kept for the brief".into())
        }
    }
}

/// Whether a notice in `domain` may show its words on a lock screen.
pub(crate) fn may_show_words(domain: Option<&str>) -> bool {
    match domain {
        Some(domain) => domain != "all" && !PRIVATE_DOMAINS.contains(&domain),
        None => false,
    }
}

/// The router's own desktop notification for `notice`, keyed `notice:{id}`
/// so the sink hands it on without recording it again.
pub(crate) fn notification_for(notice: &Notice) -> Notification {
    let mut notification = Notification::new(Level::Info, notice.title.clone())
        .for_user()
        .key(format!("{}{}", super::sink::OWN_KEY_PREFIX, notice.id));
    if may_show_words(notice.domain.as_deref()) {
        notification = notification.body(notice.text.clone());
    }
    if let Some(scope) = notice.domain.as_deref().and_then(Scope::parse) {
        notification = notification.domain(scope);
    }
    notification
}

fn desktop(service: &Arc<Service>, notice: &Notice) -> (bool, String) {
    service.events().notify(notification_for(notice));
    (true, "shown on the desktop".into())
}

/// Put a notice with answers on the panel, and wait for the answer on a
/// task of its own: the person may take minutes, and the loop goes on.
fn panel(service: &Arc<Service>, notice: &Notice) -> (bool, String) {
    if notice.answers.is_empty() {
        return (false, "the panel takes only a notice with answers".into());
    }
    let Some(desk) = service.desk_asker_any() else {
        // The plan only picks the panel while there is one, so its desk
        // went in the moment since: shown on the desktop rather than
        // nowhere, and written down as such.
        let (ok, detail) = desktop(service, notice);
        let now = service.now();
        service
            .router()
            .shared
            .update(notice.id, |n| n.delivered(Channel::Desktop, ok, detail, now));
        return (false, "there is no panel to put it on".into());
    };
    let ask = DeskAsk {
        id: format!("{}{}", super::sink::OWN_KEY_PREFIX, notice.id),
        from: notice.title.clone(),
        question: notice.text.clone(),
        choices: notice.answers.iter().map(|a| a.label.clone()).collect(),
        conversation: None,
        ends: false,
    };
    let (service, notice) = (service.clone(), notice.clone());
    tokio::spawn(async move {
        match desk.ask(ask).await {
            Some(Some(answer)) => {
                if let Err(why) = service.answer_notice(notice.id, &answer, Channel::Panel).await {
                    tracing::info!(notice = %notice.id, %why, "an answer on the panel was not taken");
                }
            }
            // Taken down, or dismissed: answered elsewhere, or not wanted.
            Some(None) => {}
            // Not put after all: the chat, then.
            None => {
                let (ok, detail) = chat(&service, &notice).await;
                let now = service.now();
                service
                    .router()
                    .shared
                    .update(notice.id, |n| n.delivered(Channel::Chat, ok, detail, now));
                // Not counted against the hourly limit again: the panel
                // delivery this stands in for already was, if the router
                // chose it on its own account.
            }
        }
    });
    (true, PUT_ON_PANEL.into())
}

/// How long a push service holds a notice for a phone that is off: past
/// this it is old news, and the app has it anyway.
const PUSH_TTL_SECONDS: u32 = 6 * 60 * 60;

/// The push a notice is: its title, its line where a lock screen may show
/// it (the rule the desktop's own notification keeps), tagged with its key
/// so a newer one replaces it on the phone -- and so the page's own
/// notification for the same thing, when the app is open in the background,
/// is the same notification rather than a second.
pub(crate) fn push_payload(notice: &Notice) -> crate::push::Payload {
    let words = may_show_words(notice.domain.as_deref())
        && !notice.text.trim().is_empty()
        && notice.text.trim() != notice.title.trim();
    crate::push::Payload {
        kind: crate::push::PayloadKind::Notice,
        title: notice.title.clone(),
        body: words.then(|| notice.text.clone()),
        tag: notice.key.clone().unwrap_or_else(|| format!("notice-{}", notice.id)),
        url: "/".into(),
        call: None,
        token: None,
        conversation: notice.conversation,
    }
}

/// Push the notice to every phone with the web app's notifications on.
async fn push(service: &Arc<Service>, notice: &Notice) -> (bool, String) {
    let urgency = if notice.urgency >= jatayu_core::notice::Urgency::High {
        crate::push::Urgency::High
    } else {
        crate::push::Urgency::Normal
    };
    let payload = push_payload(notice);
    let (ok, detail) =
        match service.push_to_phones(&payload, PUSH_TTL_SECONDS, urgency, None, None).await {
            Ok(0) => (false, "no phone has notifications turned on".to_string()),
            Ok(1) => (true, "on your phone".to_string()),
            Ok(n) => (true, format!("on {n} of your phones and browsers")),
            Err(why) => (false, why),
        };
    // Not taken -- a push service refusing, a phone gone -- with a chat to
    // reach the same phone: the chat, then, rather than nowhere, written
    // down as such (as the panel falls back to the desktop).
    if !ok && service.first_outlet().is_some() {
        let (sent, said) = chat(service, notice).await;
        let now = service.now();
        service.router().shared.update(notice.id, |n| n.delivered(Channel::Chat, sent, said, now));
    }
    (ok, detail)
}

/// Post the notice in the person's chat on the first running link.
async fn chat(service: &Arc<Service>, notice: &Notice) -> (bool, String) {
    let Some(outlet) = service.first_outlet() else {
        return (false, "no chat link running".into());
    };
    let from = FromRun { routine: notice.title.clone(), conversation: None, job: notice.job };
    match Service::post_to_chat(outlet, from, chat_line(notice)).await {
        Ok(()) => (true, "posted in your chat".into()),
        Err(why) => (false, why),
    }
}

/// Say the notice in every open voice session. Quiet hours were weighed by
/// the plan already.
fn voice(service: &Arc<Service>, notice: &Notice) -> (bool, String) {
    if service.speak_in_open_voices(&spoken_line(notice)) {
        (true, "said in your voice session".into())
    } else {
        (false, "no voice session is open".into())
    }
}

/// Ring the person: their phone through its notifications first, then the
/// first running chat link ([`Service::call_owner`]). A call they do not
/// pick up is written in the chat instead, and counts as not reaching them
/// by a call: a must-reach notice tries again.
async fn call(service: &Arc<Service>, notice: &Notice) -> (bool, String) {
    let outlet = service.first_outlet();
    // The call carries on in the notice's conversation, as an update's
    // does, so what they ask on it is about what they were told.
    let from = FromRun {
        routine: notice.title.clone(),
        conversation: notice.conversation,
        job: notice.job,
    };
    let chat = outlet.is_some();
    match service.call_owner(outlet, from, chat_line(notice), spoken_line(notice)).await {
        Ok(CallDelivered::PickedUp) => (true, "they picked up".into()),
        Ok(CallDelivered::Messaged { why }) if chat => {
            (false, format!("written in your chat instead: {why}"))
        }
        Ok(CallDelivered::Messaged { why }) => (false, why),
        // Reached: they saw it ringing and said not now. Not rung again.
        Ok(CallDelivered::Declined { written: true }) => {
            (true, "they declined the call; written in your chat instead".into())
        }
        Ok(CallDelivered::Declined { written: false }) => (true, "they declined the call".into()),
        Err(why) => (false, why),
    }
}

/// A system line in the notice's conversation, for the model to read next
/// turn there; the conversation's change is raised as `reach` raises it.
async fn thread(service: &Arc<Service>, notice: &Notice) -> (bool, String) {
    let Some(conversation) = notice.conversation else {
        return (false, "it belongs to no conversation".into());
    };
    let Some(vault) = service.get() else {
        return (false, "no vault is open".into());
    };
    let line = crate::reach::thread_line(&notice.title, &notice.text);
    let saved = blocking(move || {
        vault.conversation(conversation)?;
        vault.save_message(&Message::system(conversation, line))?;
        Ok(())
    })
    .await;
    match saved {
        Ok(()) => {
            service.events().changed(Change {
                kind: Kind::Conversation,
                op: Op::Updated,
                id: Some(conversation.to_string()),
                ids: Vec::new(),
                origin: Some("assistant".to_string()),
            });
            (true, "written in its conversation".into())
        }
        Err(e) => (false, e.message),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jatayu_core::notice::Urgency;

    fn notice(domain: &str, key: Option<&str>) -> Notice {
        let now = jiff::Timestamp::from_second(1_800_000_000).unwrap();
        let n = Notice::new("mail", "Ana Costa", "Lunch on Friday?", Urgency::Normal, now)
            .with_domain(Some(domain));
        match key {
            Some(key) => n.with_key(key.to_string()),
            None => n,
        }
    }

    #[test]
    fn a_push_keeps_private_words_off_the_lock_screen_as_the_desktop_does() {
        let mail = push_payload(&notice("mail", Some("mail:42")));
        assert_eq!(mail.title, "Ana Costa");
        assert_eq!(mail.body, None, "a mail's words never go on a lock screen");
        assert_eq!(mail.tag, "mail:42", "tagged by its key, as the page's own notification is");
        let calendar = push_payload(&notice("calendars", None));
        assert_eq!(calendar.body.as_deref(), Some("Lunch on Friday?"));
        assert!(calendar.tag.starts_with("notice-"));
        // Nobody classified it: no words either.
        assert_eq!(push_payload(&notice("all", None)).body, None);
    }
}
