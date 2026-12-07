//! Reaching the owner where the assistant chose, and hearing what came of it.

use std::sync::{Arc, Mutex};

use jatayu_core::agent::proactive::{
    AssistantBook, Channel, Contact, ContactOutcome, ContactRequest, DayThread, Floor,
    PHONE_REPLY_HOURS, Place, Situation,
};
use jatayu_core::notice::{
    Channel as NoticeChannel, MAX_TEXT_CHARS, Notice, NoticeAnswer, NoticeState, Reply, Urgency,
    plain,
};
use jatayu_core::{Conversation, ConversationId, Message, Vault};
use jiff::Timestamp;
use jiff::tz::TimeZone;

use crate::asking::{DeskAsk, DeskAsker};
use crate::chat::{CallDelivered, FromRun};
use crate::ctx::Scope;
use crate::events::{Change, Kind, Op};
use crate::service::{Service, blocking};

/// A card on the panel nobody answered for this long is lost: a restart took
/// the question that was waiting for it.
const DESK_LOST_HOURS: i64 = 1;
/// How much of a reply is kept as the answer to a contact.
const ANSWER_CHARS: usize = 300;
/// The most turns a panel conversation runs on from one contact: the answer,
/// the reply, the answer to that, and so on.
const DESK_ROUNDS: usize = 4;
/// The desktop counts as where the owner is when they were active this
/// recently.
const DESK_RECENT_SECONDS: i64 = 10 * 60;

/// Make the contact `request` asks for.
///
/// The code keeps only promises and hard limits; everything else was the
/// model's choice:
/// - not reaching out yet ([`jatayu_core::AgentSettings::reach_out`] off): kept as held, nothing sent;
/// - over the day's limit of contacts (the two daily conversations are not
///   counted): refused;
/// - a call outside what [`jatayu_core::agent::proactive::Situation::calls_allowed_now`]
///   allows becomes a message to the phone; voice with no session open, or
///   the desktop with nobody at it or no panel to ask on, likewise falls back
///   to the phone; no channel named picks by the situation.
///
/// Every contact is written to the day's thread (made on the first contact
/// of the day), to the book, and as a line in the assistant's own journal
/// with its why-now; and recorded with the notices router, with where it
/// went, which changes none of that. What comes back -- an answer on the
/// panel, a reply in the chat, a call picked up -- settles it; a panel answer
/// then runs a turn in the thread and puts its reply back on the panel.
pub async fn reach(
    service: &Arc<Service>,
    vault: &Arc<Vault>,
    request: ContactRequest,
) -> Result<Contact, String> {
    request.validate().map_err(|e| e.to_string())?;
    let asker = service.desk_asker_any();
    let prepared = {
        let (service, vault, request, has_desk) =
            (service.clone(), vault.clone(), request.clone(), asker.is_some());
        blocking(move || Ok(prepare(&service, &vault, &request, has_desk)))
            .await
            .map_err(|e| e.message)??
    };
    let Prepared { contact, thread, name, send } = prepared;
    // The hours the thread and the book were written, said once.
    service.events().changed(Change::new(Kind::AssistantBook, Op::Updated));
    let Some(thread) = thread.filter(|_| send) else {
        record_unsent(service, &contact);
        return Ok(contact);
    };
    announce(service, thread);
    let outcome = match contact.channel {
        Channel::Desktop => {
            // Waits for an answer, which may be half an hour away: beside
            // the look, not in it.
            if let Some(asker) = asker {
                // Recorded before the card goes up: a panel that turns it
                // down at once sends it to the phone, and that record must
                // be the newer one.
                record_contact(service, &contact, thread, ContactOutcome::Sent);
                let (service, vault, contact) = (service.clone(), vault.clone(), contact.clone());
                tokio::spawn(desk_conversation(service, vault, asker, contact, thread, name));
            }
            None
        }
        Channel::Phone => Some(send_to_phone(service, &contact, thread, &name).await),
        Channel::Voice => {
            let words = contact.spoken.clone().unwrap_or_else(|| contact.text.clone());
            Some(if service.speak_in_open_voices(&words) {
                (ContactOutcome::Sent, None)
            } else {
                (ContactOutcome::Failed, None)
            })
        }
        Channel::Call => Some(ring(service, &contact, thread, &name).await),
        Channel::Silent => None,
    };
    let came_of_it = outcome.as_ref().map(|(outcome, _)| *outcome);
    let mut contact = contact;
    if let Some((outcome, answer)) = outcome
        && outcome != ContactOutcome::Sent
    {
        let (id, now) = (contact.id.clone(), service.now());
        let (v, a) = (vault.clone(), answer.clone());
        let settled = blocking(move || {
            let (_, _) = v.update_assistant_book(|book| Ok(book.settle(&id, outcome, a, now)))?;
            Ok(())
        })
        .await;
        if let Err(e) = settled {
            tracing::warn!(error = %e.message, "could not settle a contact");
        }
        contact.outcome = outcome;
        contact.answer = answer;
        contact.settled_at = Some(now);
        service.events().changed(Change::new(Kind::AssistantBook, Op::Updated));
    }
    // The phone, a voice or a call: recorded once it is known how it went.
    // A card on the panel was recorded as it went up.
    if let Some(outcome) = came_of_it {
        record_contact(service, &contact, thread, outcome);
    }
    Ok(contact)
}

// ---- recorded as notices -----------------------------------------------------
//
// Every contact is also recorded with the notices router (`crate::notices`),
// as the assistant's source, beside the book, the journal and the thread and
// changing none of them. A notice that went nowhere is closed as it is
// recorded, so the router never takes it as something it should send.

/// The router's key for contact `id`: a newer record of the same contact --
/// the card that went to the phone instead -- replaces the older, and
/// settling the contact finds it. Read back as the `assistant` source.
fn notice_key(id: &str) -> String {
    format!("contact:{id}")
}

/// `contact` as the router records it: from the assistant, in the day's
/// thread, with the answers it offered when it waits for one. An answer
/// given through the router is the person's next message in that thread,
/// which is what a reply on the phone is.
fn contact_notice(contact: &Contact, thread: Option<ConversationId>, now: Timestamp) -> Notice {
    let text = plain(&contact.text);
    let clipped = text.chars().count() > MAX_TEXT_CHARS;
    let name = jatayu_core::agent::ASSISTANT_NAME;
    let mut notice = Notice::new("assistant", name, text, Urgency::Normal, now)
        .with_key(notice_key(&contact.id))
        .with_conversation(thread)
        .with_domain(Some(Scope::Agent.as_str()));
    if let Some(about) = contact.about.as_deref() {
        notice = notice.with_about(about);
    }
    if clipped {
        // The line is cut to fit; "tell me more" has the whole of it.
        notice = notice.with_detail(contact.text.clone());
    }
    if contact.expects_reply {
        let answers =
            contact.choices.iter().map(|c| NoticeAnswer::new(c.trim(), c.trim())).collect();
        notice = notice.with_answers(answers, None);
        if let Some(conversation) = thread {
            notice = notice.with_reply(Reply::Conversation { conversation });
        }
    }
    notice
}

/// The router's channel for where a contact went: a card is the panel, and
/// a call nobody picked up was written to the chat instead. Without a chat
/// (`chat` false), the phone is reached by the web app's notifications.
fn notice_channel(channel: Channel, outcome: ContactOutcome, chat: bool) -> Option<NoticeChannel> {
    let phone = if chat { NoticeChannel::Chat } else { NoticeChannel::Push };
    match channel {
        Channel::Desktop => Some(NoticeChannel::Panel),
        Channel::Phone => Some(phone),
        Channel::Voice => Some(NoticeChannel::Voice),
        Channel::Call if outcome == ContactOutcome::Sent => Some(phone),
        Channel::Call => Some(NoticeChannel::Call),
        Channel::Silent => None,
    }
}

/// Record a contact that went out, or tried to. Sent: delivered where it
/// went. Picked up: delivered and over, since the call was the conversation.
/// Failed: the attempt written down and closed, as the book settles it.
fn record_contact(
    service: &Arc<Service>,
    contact: &Contact,
    thread: ConversationId,
    outcome: ContactOutcome,
) {
    let chat = service.first_outlet().is_some();
    let Some(channel) = notice_channel(contact.channel, outcome, chat) else { return };
    let now = service.now();
    let mut notice = contact_notice(contact, Some(thread), now);
    match outcome {
        ContactOutcome::Sent => {
            service.notice_delivered(notice, &[channel]);
        }
        ContactOutcome::Answered => {
            notice.state = NoticeState::Resolved;
            service.notice_delivered(notice, &[channel]);
        }
        _ => {
            notice.delivered(channel, false, "it did not go through", now);
            notice.state = NoticeState::Withdrawn;
            service.notice_delivered(notice, &[]);
        }
    }
}

/// Record a contact that was not sent: held while reaching out is off, or
/// silent. Nobody saw it, so nothing waits on an answer to it.
fn record_unsent(service: &Arc<Service>, contact: &Contact) {
    let now = service.now();
    let why = if contact.outcome == ContactOutcome::Held {
        "held: reaching out is off, so nothing was sent"
    } else {
        "silent: nothing was sent"
    };
    let mut notice = contact_notice(contact, None, now);
    notice.delivered(NoticeChannel::Thread, false, why, now);
    notice.state = NoticeState::Withdrawn;
    service.notice_delivered(notice, &[]);
}

/// What [`prepare`] decided and wrote.
struct Prepared {
    contact: Contact,
    /// The day's thread, for a contact that is sent; a held or silent one
    /// makes none.
    thread: Option<ConversationId>,
    name: String,
    /// Whether anything is to be sent: false for a held or silent contact.
    send: bool,
}

/// The vault half of a contact: check the limits, choose the channel, make
/// the day's thread, write the message to it, the contact to the book and a
/// line to the journal. On the blocking pool.
fn prepare(
    service: &Arc<Service>,
    vault: &Vault,
    request: &ContactRequest,
    has_desk: bool,
) -> Result<Prepared, String> {
    let settings = vault.agent_settings().map_err(|e| e.to_string())?;
    let tz = settings.zone();
    let now = service.now();
    let today = jatayu_core::agent::proactive::owner_day(now, &tz);
    let book = vault.assistant_book().map_err(|e| e.to_string())?;
    let situation = super::situation::situation(service, vault, &book);
    let channel = resolve_channel(request.channel, &situation, has_desk);
    let held = !settings.reach_out;
    // One of the day's two conversations is free of the daily limit -- once
    // each. A second "start of the day" is an ordinary contact.
    let floor_free = request.floor.is_some_and(|f| match f {
        Floor::Start => !situation.floor.start,
        Floor::End => !situation.floor.end,
    });
    if channel != Channel::Silent
        && asleep(&settings, &book, &situation, &now.to_zoned(tz.clone()), now)
    {
        return Err("it is their night and they have not been seen for a while -- they are \
                    likely asleep; keep this for the morning"
            .into());
    }
    if !held && !floor_free && channel != Channel::Silent && situation.budget.contacts_left == 0 {
        return Err(format!(
            "that is already {} contacts today, the most the settings allow besides the two daily \
             conversations; keep this for tomorrow or fold it into the next one",
            settings.max_contacts
        ));
    }
    let name = jatayu_core::agent::ASSISTANT_NAME.to_string();
    let will_send = !held && channel != Channel::Silent;
    let contact = Contact {
        id: uuid::Uuid::now_v7().to_string(),
        at: now,
        channel,
        text: request.text.trim().to_string(),
        spoken: request.spoken.clone(),
        choices: request.choices.clone(),
        why_now: request.why_now.trim().to_string(),
        about: request.about.clone(),
        floor: request.floor,
        expects_reply: request.expects_reply,
        outcome: if held { ContactOutcome::Held } else { ContactOutcome::Sent },
        answer: None,
        settled_at: None,
    };
    let charged = will_send && !floor_free;
    let title = format!("{name} \u{b7} {}", today.strftime("%a %-d %b"));
    let (_, thread) = vault
        .update_assistant_book(|book| {
            // Only a contact that is sent makes the day's thread: an
            // assistant that is practising (or chose silence) leaves no empty
            // conversation behind it every day.
            let thread = if will_send {
                let thread = ensure_thread(vault, book, today, &title)?;
                vault.save_message(&Message::assistant(thread, contact.text.clone()))?;
                Some(thread)
            } else {
                None
            };
            book.record_contact(contact.clone());
            if charged {
                book.spent_today(today).contacts += 1;
            }
            Ok(thread)
        })
        .map_err(|e| e.to_string())?;
    let line = journal_line(&contact, &tz, held);
    // Named after the *stored* name, not the one now always used: a vault
    // that already has a journal under that name must not get a second.
    let journal = match settings.name.trim() {
        "" => "The assistant's journal".to_string(),
        stored => format!("{stored}'s journal"),
    };
    if let Err(e) = vault.append_assistant_journal(&journal, today, &line) {
        tracing::warn!(error = %e, "could not note a contact in the assistant's journal");
    }
    Ok(Prepared { contact, thread, name, send: will_send })
}

/// How recently the owner must have been seen for a contact in their night
/// to go: twenty minutes.
const AWAKE_WITHIN_MINUTES: i64 = 20;

/// Whether it is the owner's night -- [`jatayu_core::AgentSettings::night`]:
/// their quiet hours, or 22:00 to 07:00 while those are off -- and nothing has
/// been seen of them for [`AWAKE_WITHIN_MINUTES`]. A hard limit, not a judgement:
/// a model that misjudged three in the morning must not buzz a phone on a
/// nightstand. Somebody still at their desk at eleven is awake, and is asked.
pub(crate) fn asleep(
    settings: &jatayu_core::AgentSettings,
    book: &AssistantBook,
    situation: &Situation,
    local: &jiff::Zoned,
    now: jiff::Timestamp,
) -> bool {
    settings.night().contains(local) && !awake(book, situation, now)
}

/// Whether the owner is plainly up: at the desk now, in a voice session, or
/// seen anywhere in the last [`AWAKE_WITHIN_MINUTES`]. What [`asleep`] and
/// the loop's own night rule (`detect`) both go by, so they never disagree.
pub(crate) fn awake(book: &AssistantBook, situation: &Situation, now: jiff::Timestamp) -> bool {
    let seen = [
        book.last_seen.desk,
        book.last_seen.app,
        book.last_seen.chat,
        book.last_seen.remote,
        book.last_seen.voice,
        situation.desk.last_active,
    ]
    .into_iter()
    .flatten()
    .max();
    situation.desk.active_now
        || situation.voice_open
        || seen.is_some_and(|at| now.duration_since(at).as_mins() < AWAKE_WITHIN_MINUTES)
}

/// Today's thread: the one in the book if it is today's and still there,
/// else a new conversation titled for the day, kept in the book.
fn ensure_thread(
    vault: &Vault,
    book: &mut AssistantBook,
    today: jiff::civil::Date,
    title: &str,
) -> jatayu_core::Result<ConversationId> {
    if let Some(thread) = &book.thread
        && thread.date == today
        && vault.conversation(thread.conversation).is_ok()
    {
        return Ok(thread.conversation);
    }
    let mut conversation = Conversation::new();
    conversation.title = title.to_string();
    vault.save_conversation(&conversation)?;
    book.thread = Some(DayThread { date: today, conversation: conversation.id });
    Ok(conversation.id)
}

/// What the journal keeps of a contact.
fn journal_line(contact: &Contact, tz: &TimeZone, held: bool) -> String {
    let at = contact.at.to_zoned(tz.clone()).strftime("%H:%M").to_string();
    let channel = match contact.channel {
        Channel::Desktop => "desktop",
        Channel::Phone => "phone",
        Channel::Voice => "voice",
        Channel::Call => "call",
        Channel::Silent => "silent",
    };
    let held = if held { ", held: not sent" } else { "" };
    format!(
        "**{at} \u{b7} {channel}{held}** \u{2014} {}\n*Why now:* {}",
        contact.text.trim(),
        contact.why_now.trim()
    )
}

fn announce(service: &Arc<Service>, thread: ConversationId) {
    service.events().changed(Change {
        kind: Kind::Conversation,
        op: Op::Updated,
        id: Some(thread.to_string()),
        ids: Vec::new(),
        origin: Some("assistant".to_string()),
    });
}

/// Where a contact goes, from where it was asked to and what is possible.
/// Pure: the situation and settings are the whole of it.
///
/// - a named channel is honoured when it can be: a call only when
///   [`Situation::calls_allowed_now`], else the phone; voice only with a
///   session open; the desktop only when the owner was at it in the last ten
///   minutes and there is a panel to ask on; the phone only with a chat
///   running;
/// - what cannot be done falls back to the owner's most likely place, then
///   to the phone, then to nothing sent (silent);
/// - no channel named: voice if one is open, else the desktop if they are at
///   it, else the phone, else silent.
pub fn resolve_channel(
    requested: Option<Channel>,
    situation: &Situation,
    has_desk_asker: bool,
) -> Channel {
    let now = situation.at;
    let at_desk = has_desk_asker
        && situation.desk.last_active.is_some_and(|t| {
            now.is_none_or(|now| now.as_second() - t.as_second() <= DESK_RECENT_SECONDS)
        })
        && !situation.desk.locked;
    let phone = situation.chat_ready;
    // The place to land when the named one is out of reach.
    let elsewhere = |skip: Channel| {
        if skip != Channel::Desktop && at_desk {
            Channel::Desktop
        } else if skip != Channel::Phone && phone {
            Channel::Phone
        } else {
            Channel::Silent
        }
    };
    match requested {
        Some(Channel::Silent) => Channel::Silent,
        Some(Channel::Call) => {
            if situation.calls_allowed_now {
                Channel::Call
            } else if phone {
                Channel::Phone
            } else {
                elsewhere(Channel::Call)
            }
        }
        Some(Channel::Voice) => {
            if situation.voice_open {
                Channel::Voice
            } else {
                elsewhere(Channel::Voice)
            }
        }
        Some(Channel::Desktop) => {
            if at_desk {
                Channel::Desktop
            } else {
                // Nobody at the desk: the phone first, as the contract says.
                if phone { Channel::Phone } else { Channel::Silent }
            }
        }
        Some(Channel::Phone) => {
            if phone {
                Channel::Phone
            } else if at_desk {
                Channel::Desktop
            } else {
                Channel::Silent
            }
        }
        None => {
            if situation.voice_open {
                Channel::Voice
            } else if at_desk {
                Channel::Desktop
            } else if phone {
                Channel::Phone
            } else {
                Channel::Silent
            }
        }
    }
}

/// Write the contact to the owner's chat, in today's thread so a reply
/// carries on there.
async fn send_to_phone(
    service: &Arc<Service>,
    contact: &Contact,
    thread: ConversationId,
    name: &str,
) -> (ContactOutcome, Option<String>) {
    let Some(outlet) = service.first_outlet() else {
        // No chat: a notification from the web app on their phone, which
        // opens on today's thread. Its words stay off the lock screen, as an
        // update's do.
        let payload = crate::push::Payload {
            kind: crate::push::PayloadKind::Notice,
            title: name.to_string(),
            body: Some("Open to read.".into()),
            tag: format!("contact-{thread}"),
            url: "/".into(),
            call: None,
            token: None,
            conversation: Some(thread),
        };
        return match service
            .push_to_phones(&payload, 6 * 60 * 60, crate::push::Urgency::Normal, None, None)
            .await
        {
            Ok(n) if n > 0 => (ContactOutcome::Sent, None),
            Ok(_) => (ContactOutcome::Failed, None),
            Err(why) => {
                tracing::warn!(%why, "the assistant could not reach the owner's phone");
                (ContactOutcome::Failed, None)
            }
        };
    };
    let from = FromRun { routine: name.to_string(), conversation: Some(thread), job: None };
    match Service::post_to_chat(outlet, from, chat_text(contact)).await {
        Ok(()) => (ContactOutcome::Sent, None),
        Err(why) => {
            tracing::warn!(%why, "the assistant could not write to the owner's chat");
            (ContactOutcome::Failed, None)
        }
    }
}

/// Ring the owner. Picking up is the answer; a message in its place is a
/// contact sent like any other.
async fn ring(
    service: &Arc<Service>,
    contact: &Contact,
    thread: ConversationId,
    name: &str,
) -> (ContactOutcome, Option<String>) {
    // Their phone first, through its notifications, then the chat.
    let outlet = service.first_outlet();
    let from = FromRun { routine: name.to_string(), conversation: Some(thread), job: None };
    let spoken = contact.spoken.clone().unwrap_or_else(|| contact.text.clone());
    match service.call_owner(outlet, from, chat_text(contact), spoken).await {
        Ok(CallDelivered::PickedUp) => (ContactOutcome::Answered, Some("picked up".into())),
        Ok(CallDelivered::Messaged { why }) => {
            tracing::info!(%why, "the assistant wrote instead of calling");
            (ContactOutcome::Sent, None)
        }
        Ok(CallDelivered::Declined { .. }) => {
            (ContactOutcome::Sent, Some("declined the call".into()))
        }
        Err(why) => {
            tracing::warn!(%why, "the assistant could not call or write");
            (ContactOutcome::Failed, None)
        }
    }
}

/// The chat message: the words, then any answers offered, in a line.
fn chat_text(contact: &Contact) -> String {
    if contact.choices.is_empty() {
        return contact.text.clone();
    }
    format!("{}\n\n_{}_", contact.text, contact.choices.join(" \u{b7} "))
}

/// A card on the panel, and what follows an answer to it: a turn in the
/// day's thread, whose reply -- when it says anything -- is put on the panel
/// as the next card, up to [`DESK_ROUNDS`] times.
async fn desk_conversation(
    service: Arc<Service>,
    vault: Arc<Vault>,
    asker: Arc<dyn DeskAsker>,
    first: Contact,
    thread: ConversationId,
    name: String,
) {
    let mut card = first;
    for round in 0..DESK_ROUNDS {
        let last = round + 1 == DESK_ROUNDS;
        let asked = asker
            .ask(DeskAsk {
                id: card.id.clone(),
                from: name.clone(),
                question: card.text.clone(),
                choices: card.choices.clone(),
                // The panel stays up between the answer and the reply, which
                // comes back as the next card in the same conversation. Not
                // after the last answer, whose reply is left in the thread --
                // but the last card still takes the place of the one before.
                conversation: Some(thread.to_string()),
                ends: last,
            })
            .await;
        let answer = match asked {
            // The panel would not take it: the phone instead, and settled as
            // a phone contact is.
            None => {
                move_to_phone(&service, &vault, &card, thread, &name).await;
                return;
            }
            Some(None) => {
                settle(&service, &vault, &card.id, ContactOutcome::Ignored, None).await;
                service.settle_notice(
                    &notice_key(&card.id),
                    NoticeState::Withdrawn,
                    "no answer on the panel",
                );
                return;
            }
            Some(Some(answer)) => answer,
        };
        settle(&service, &vault, &card.id, ContactOutcome::Answered, Some(cut(&answer))).await;
        service.settle_notice(
            &notice_key(&card.id),
            NoticeState::Resolved,
            "answered on the panel",
        );
        service.saw_owner(Place::Desk);
        service
            .proactive
            .last
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .answered
            .push(card.id.clone());
        if last {
            // The last turn still runs; its reply stays in the thread.
            let _ = answer_turn(&service, &vault, &asker, &card.id, thread, answer, &name).await;
            return;
        }
        let reply =
            match answer_turn(&service, &vault, &asker, &card.id, thread, answer, &name).await {
                Ok(Some(reply)) => reply,
                // Nothing was said: the card kept up for a reply goes.
                Ok(None) => {
                    asker.withdraw(&card.id);
                    return;
                }
                Err(why) => {
                    tracing::warn!(error = %why, "the assistant's turn on an answer failed");
                    asker.reply_failed(&card.id, &why);
                    return;
                }
            };
        // The reply is already in the thread (the turn wrote it); the card
        // and the book keep it as the contact it is, not charged.
        let follow = Contact {
            id: uuid::Uuid::now_v7().to_string(),
            at: service.now(),
            channel: Channel::Desktop,
            text: reply,
            spoken: None,
            choices: Vec::new(),
            why_now: "reply to your answer".into(),
            about: card.about.clone(),
            floor: None,
            expects_reply: true,
            outcome: ContactOutcome::Sent,
            answer: None,
            settled_at: None,
        };
        let recorded = {
            let (vault, follow) = (vault.clone(), follow.clone());
            blocking(move || {
                vault.update_assistant_book(|book| {
                    book.record_contact(follow);
                    Ok(())
                })?;
                Ok(())
            })
            .await
        };
        if recorded.is_err() {
            asker.withdraw(&card.id);
            return;
        }
        service.events().changed(Change::new(Kind::AssistantBook, Op::Updated));
        // Recorded before it goes up, as the first card was.
        record_contact(&service, &follow, thread, ContactOutcome::Sent);
        card = follow;
    }
}

/// The panel did not take the card: write it to the phone instead and keep
/// it in the book as the phone contact it became.
async fn move_to_phone(
    service: &Arc<Service>,
    vault: &Arc<Vault>,
    card: &Contact,
    thread: ConversationId,
    name: &str,
) {
    let (outcome, _) = send_to_phone(service, card, thread, name).await;
    let (vault, id, now) = (vault.clone(), card.id.clone(), service.now());
    let _ = blocking(move || {
        vault.update_assistant_book(|book| {
            if let Some(c) = book.contacts.iter_mut().find(|c| c.id == id) {
                c.channel = Channel::Phone;
                if outcome == ContactOutcome::Failed {
                    c.outcome = ContactOutcome::Failed;
                    c.settled_at = Some(now);
                }
            }
            Ok(())
        })?;
        Ok(())
    })
    .await;
    service.events().changed(Change::new(Kind::AssistantBook, Op::Updated));
    // Recorded again as the phone contact it became; under the same key, so
    // this replaces the card's record.
    let moved = Contact { channel: Channel::Phone, ..card.clone() };
    record_contact(service, &moved, thread, outcome);
}

async fn settle(
    service: &Arc<Service>,
    vault: &Arc<Vault>,
    id: &str,
    outcome: ContactOutcome,
    answer: Option<String>,
) {
    let (vault, id, now) = (vault.clone(), id.to_string(), service.now());
    let done = blocking(move || {
        vault.update_assistant_book(|book| Ok(book.settle(&id, outcome, answer, now)))?;
        Ok(())
    })
    .await;
    if let Err(e) = done {
        tracing::warn!(error = %e.message, "could not settle a contact");
    }
    service.events().changed(Change::new(Kind::AssistantBook, Op::Updated));
}

/// Run an attended assistant turn in the thread with the owner's answer as
/// what they said -- as a message typed at the panel would -- and answer
/// what it said, if anything.
///
/// `asker` is the desk the question was put on. The reply is drawn there as
/// it is written ([`DeskAsker::preview`]); a turn that fails is said there
/// too ([`DeskAsker::reply_failed`]) rather than leaving the card on
/// "replying". The error is the words to say.
async fn answer_turn(
    service: &Arc<Service>,
    vault: &Arc<Vault>,
    asker: &Arc<dyn DeskAsker>,
    question: &str,
    thread: ConversationId,
    answer: String,
    name: &str,
) -> Result<Option<String>, String> {
    // A call that needs a yes -- a delete, a send -- is put to them the way
    // a routine's is: on the panel, or in their chat. The channel draws the
    // reply onto the card that is waiting for it; it is not where a question
    // goes, because nothing in the window is watching this turn.
    let owner = service.owner_asker(FromRun {
        routine: name.to_string(),
        conversation: Some(thread),
        job: None,
    });
    let turned = crate::agent::run_turn_routed(crate::agent::Turn {
        caller_withheld: Vec::new(),
        spoken_confidence: None,
        service: service.clone(),
        vault: vault.clone(),
        pending: service.pending(),
        conversation: thread,
        prompt: answer,
        pictures: Vec::new(),
        files: Vec::new(),
        on_screen: None,
        page: None,
        channel: reply_channel(asker.clone(), question.to_string()),
        // They are at the computer: a destructive call stops and asks.
        unattended: None,
        drafting: None,
        via: None,
        spoken: false,
        voice_approves: false,
        woken: false,
        reach: crate::agent::Reach {
            asker: owner,
            desk: service.desk_any(),
            // The card shows the reply and nothing else, so a turn that
            // stops after its tools is asked for the sentence, and a
            // question is put on the panel rather than dropped.
            reply_is_the_view: true,
            ..crate::agent::Reach::default()
        },
        job: None,
        follow_up: None,
        about_job: None,
        max_steps: None,
        tier: None,
        read_only: false,
        effort: None,
    })
    .await;
    match turned {
        Ok(turned) => {
            service.announce_turn(&turned, thread, Some("assistant".to_string()));
            // The last sentence is the reply. What was said on the way to it
            // is the reply when that sentence never came: the card would
            // otherwise go down with nothing on it.
            let last = turned.text.trim();
            let reply =
                if !last.is_empty() { last.to_string() } else { turned.prose.trim().to_string() };
            Ok((!reply.is_empty()).then_some(reply))
        }
        Err(e) => Err(e.message),
    }
}

/// What the reply has written so far, and the call at work, if one is.
struct SoFar {
    text: String,
    tool: Option<String>,
}

/// The turn's events, drawn on the card `question` as they arrive. The whole
/// reply is sent each time, so one that arrives before the card is up is
/// still there when the card is drawn.
fn reply_channel(asker: Arc<dyn DeskAsker>, question: String) -> crate::agent::Sink {
    let so_far = Arc::new(Mutex::new(SoFar { text: String::new(), tool: None }));
    Arc::new(move |event| {
        let mut so_far = so_far.lock().unwrap_or_else(|e| e.into_inner());
        match event {
            crate::agent::AgentEvent::Delta { text } => so_far.text.push_str(&text),
            crate::agent::AgentEvent::Retrying { text } => so_far.text = text,
            crate::agent::AgentEvent::ToolPreparing { name, .. }
            | crate::agent::AgentEvent::ToolStarted { name, .. } => so_far.tool = Some(name),
            crate::agent::AgentEvent::ToolFinished { .. } => so_far.tool = None,
            _ => return,
        }
        let text = so_far.text.clone();
        let tool = so_far.tool.clone();
        drop(so_far);
        asker.preview(&question, &text, tool.as_deref());
    })
}

fn cut(text: &str) -> String {
    text.chars().take(ANSWER_CHARS).collect()
}

// ---- hearing what came of it -------------------------------------------------

/// One message of the day's thread, as settling needs it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThreadLine {
    pub at: Timestamp,
    /// Written by the owner.
    pub from_owner: bool,
    pub text: String,
}

/// What came of the contacts still waiting: `(id, outcome, answer)` for each
/// that settles. Pure over the contacts, the day's thread and the time.
///
/// - a phone message (or a call that became one) is answered by the first
///   message the owner wrote in the thread after it -- its first 300
///   characters are the answer -- and ignored once [`PHONE_REPLY_HOURS`]
///   have passed;
/// - a card on the panel still waiting after an hour was lost with a
///   restart: ignored.
///
/// Voice contacts and silent ones are left as they are.
pub fn settle_decision(
    contacts: &[Contact],
    thread: &[ThreadLine],
    now: Timestamp,
) -> Vec<(String, ContactOutcome, Option<String>)> {
    // An answer given on a desktop card is written to the same thread as a
    // message of theirs; it answered that card, not a message on the phone.
    // Told apart by being that card's answer, within a few minutes of it.
    let desk_answer = |m: &ThreadLine| {
        contacts.iter().any(|d| {
            d.channel == Channel::Desktop
                && d.outcome == ContactOutcome::Answered
                && d.answer.as_deref() == Some(cut(&m.text).as_str())
                && d.settled_at.is_some_and(|t| (m.at.as_second() - t.as_second()).abs() <= 300)
        })
    };
    let mut out = Vec::new();
    for c in contacts.iter().filter(|c| c.outcome == ContactOutcome::Sent) {
        let age = now.as_second() - c.at.as_second();
        match c.channel {
            Channel::Phone | Channel::Call => {
                let reply = thread
                    .iter()
                    .filter(|m| m.from_owner && m.at > c.at && !desk_answer(m))
                    .min_by_key(|m| m.at);
                if let Some(reply) = reply {
                    out.push((c.id.clone(), ContactOutcome::Answered, Some(cut(&reply.text))));
                } else if age >= PHONE_REPLY_HOURS * 3600 {
                    out.push((c.id.clone(), ContactOutcome::Ignored, None));
                }
            }
            Channel::Desktop if age > DESK_LOST_HOURS * 3600 => {
                out.push((c.id.clone(), ContactOutcome::Ignored, None));
            }
            _ => {}
        }
    }
    out
}

/// Settle contacts whose answer came back in the thread (a chat reply) or
/// whose time ran out. Called on every tick.
pub fn settle_replies(service: &Arc<Service>, vault: &Vault) {
    let Ok(book) = vault.assistant_book() else { return };
    if !book.contacts.iter().any(|c| c.outcome == ContactOutcome::Sent) {
        return;
    }
    let now = service.now();
    let tz = vault.agent_settings().map(|s| s.zone()).unwrap_or(TimeZone::UTC);
    let today = jatayu_core::agent::proactive::owner_day(now, &tz);
    let day: Vec<Contact> = book.contacts_on(today, &tz).into_iter().cloned().collect();
    let lines = thread_lines(vault, &book, today);
    // A reply can only answer a contact of the thread's own day.
    let mut decided = settle_decision(&day, &lines, now);
    let older: Vec<Contact> =
        book.contacts.iter().filter(|c| !day.iter().any(|d| d.id == c.id)).cloned().collect();
    decided.extend(settle_decision(&older, &[], now));
    if decided.is_empty() {
        return;
    }
    let settled = vault.update_assistant_book(|book| {
        for (id, outcome, answer) in &decided {
            book.settle(id, *outcome, answer.clone(), now);
        }
        Ok(())
    });
    match settled {
        Ok(_) => {
            tracing::debug!(
                settled = decided.len(),
                "the assistant heard what came of its contacts"
            );
            service.events().changed(Change::new(Kind::AssistantBook, Op::Updated));
            for (id, outcome, _) in &decided {
                let (state, why) = match outcome {
                    ContactOutcome::Answered => (NoticeState::Resolved, "answered in the thread"),
                    _ => (NoticeState::Expired, "no answer came"),
                };
                service.settle_notice(&notice_key(id), state, why);
            }
        }
        Err(e) => tracing::warn!(error = %e, "could not settle the assistant's contacts"),
    }
}

/// Today's thread as settling reads it: the owner's messages and the
/// assistant's, with their times. Empty when there is no thread today.
fn thread_lines(vault: &Vault, book: &AssistantBook, today: jiff::civil::Date) -> Vec<ThreadLine> {
    let Some(thread) = book.thread.as_ref().filter(|t| t.date == today) else {
        return Vec::new();
    };
    vault
        .messages(thread.conversation)
        .unwrap_or_default()
        .into_iter()
        .filter(|m| m.role == jatayu_core::MessageRole::User)
        .map(|m| ThreadLine { at: m.created_at, from_owner: true, text: m.content })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use jatayu_core::agent::proactive::DeskSeen;

    fn at(s: i64) -> Timestamp {
        Timestamp::from_second(s).unwrap()
    }

    fn situation() -> Situation {
        Situation { at: Some(at(100_000)), ..Situation::default() }
    }

    fn at_desk(mut s: Situation) -> Situation {
        s.desk =
            DeskSeen { last_active: Some(at(99_900)), active_now: true, ..DeskSeen::default() };
        s
    }

    #[test]
    fn a_call_is_a_call_only_when_calls_are_allowed() {
        let mut s = situation();
        s.chat_ready = true;
        assert_eq!(resolve_channel(Some(Channel::Call), &s, false), Channel::Phone);
        s.calls_allowed_now = true;
        assert_eq!(resolve_channel(Some(Channel::Call), &s, false), Channel::Call);
        s.chat_ready = false;
        s.calls_allowed_now = false;
        assert_eq!(resolve_channel(Some(Channel::Call), &s, false), Channel::Silent);
        // With nobody on the phone but somebody at the desk: the desk.
        let s = at_desk(s);
        assert_eq!(resolve_channel(Some(Channel::Call), &s, true), Channel::Desktop);
    }

    #[test]
    fn voice_needs_a_session() {
        let mut s = at_desk(situation());
        s.chat_ready = true;
        assert_eq!(resolve_channel(Some(Channel::Voice), &s, true), Channel::Desktop);
        s.voice_open = true;
        assert_eq!(resolve_channel(Some(Channel::Voice), &s, true), Channel::Voice);
    }

    #[test]
    fn the_desktop_needs_somebody_at_it_and_a_panel() {
        let mut s = at_desk(situation());
        s.chat_ready = true;
        assert_eq!(resolve_channel(Some(Channel::Desktop), &s, true), Channel::Desktop);
        // No panel to ask on.
        assert_eq!(resolve_channel(Some(Channel::Desktop), &s, false), Channel::Phone);
        // Gone from the desk for an hour.
        s.desk.last_active = Some(at(96_000));
        assert_eq!(resolve_channel(Some(Channel::Desktop), &s, true), Channel::Phone);
        // And no chat either: nothing is sent.
        s.chat_ready = false;
        assert_eq!(resolve_channel(Some(Channel::Desktop), &s, true), Channel::Silent);
        // A locked screen is nobody at it.
        let mut locked = at_desk(situation());
        locked.desk.locked = true;
        assert_eq!(resolve_channel(Some(Channel::Desktop), &locked, true), Channel::Silent);
    }

    #[test]
    fn the_phone_needs_a_chat_and_silent_stays_silent() {
        let mut s = situation();
        assert_eq!(resolve_channel(Some(Channel::Phone), &s, false), Channel::Silent);
        s.chat_ready = true;
        assert_eq!(resolve_channel(Some(Channel::Phone), &s, false), Channel::Phone);
        assert_eq!(resolve_channel(Some(Channel::Silent), &s, false), Channel::Silent);
    }

    #[test]
    fn no_channel_picks_by_the_situation() {
        let mut s = situation();
        assert_eq!(resolve_channel(None, &s, true), Channel::Silent);
        s.chat_ready = true;
        assert_eq!(resolve_channel(None, &s, true), Channel::Phone);
        let mut s2 = at_desk(s.clone());
        assert_eq!(resolve_channel(None, &s2, true), Channel::Desktop);
        s2.voice_open = true;
        assert_eq!(resolve_channel(None, &s2, true), Channel::Voice);
    }

    fn sent(id: &str, channel: Channel, at_s: i64) -> Contact {
        Contact {
            id: id.into(),
            at: at(at_s),
            channel,
            text: "hello".into(),
            spoken: None,
            choices: vec![],
            why_now: "w".into(),
            about: None,
            floor: None,
            expects_reply: true,
            outcome: ContactOutcome::Sent,
            answer: None,
            settled_at: None,
        }
    }

    fn line(at_s: i64, owner: bool, text: &str) -> ThreadLine {
        ThreadLine { at: at(at_s), from_owner: owner, text: text.into() }
    }

    #[test]
    fn a_reply_after_the_message_answers_it_with_its_first_words() {
        let contacts = [sent("a", Channel::Phone, 1_000)];
        let long = "x".repeat(500);
        let thread =
            [line(900, true, "earlier"), line(2_000, true, &long), line(3_000, true, "later")];
        let got = settle_decision(&contacts, &thread, at(4_000));
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].0, "a");
        assert_eq!(got[0].1, ContactOutcome::Answered);
        assert_eq!(got[0].2.as_ref().unwrap().chars().count(), 300);
    }

    #[test]
    fn the_phone_is_ignored_after_six_hours_and_not_before() {
        let contacts = [sent("a", Channel::Phone, 0)];
        assert!(settle_decision(&contacts, &[], at(5 * 3600)).is_empty());
        let got = settle_decision(&contacts, &[], at(6 * 3600));
        assert_eq!(got, vec![("a".to_string(), ContactOutcome::Ignored, None)]);
        // Only the owner's words count.
        let thread = [line(10, false, "me")];
        assert!(settle_decision(&contacts, &thread, at(100)).is_empty());
    }

    #[test]
    fn a_card_lost_to_a_restart_is_ignored_after_an_hour() {
        let contacts = [sent("d", Channel::Desktop, 0)];
        assert!(settle_decision(&contacts, &[], at(3_000)).is_empty());
        assert_eq!(settle_decision(&contacts, &[], at(3_700))[0].1, ContactOutcome::Ignored);
    }

    #[test]
    fn what_is_settled_or_spoken_is_left_alone() {
        let mut answered = sent("a", Channel::Phone, 0);
        answered.outcome = ContactOutcome::Answered;
        let voice = sent("v", Channel::Voice, 0);
        assert!(settle_decision(&[answered, voice], &[], at(100_000)).is_empty());
    }

    #[test]
    fn the_journal_says_what_when_and_why() {
        let mut c = sent("a", Channel::Desktop, 0);
        c.why_now = "Because".into();
        let line = journal_line(&c, &TimeZone::UTC, false);
        assert_eq!(line, "**00:00 \u{b7} desktop** \u{2014} hello\n*Why now:* Because");
        assert!(journal_line(&c, &TimeZone::UTC, true).contains("held: not sent"));
    }

    #[test]
    fn nobody_is_reached_in_their_night_unless_they_are_up() {
        let tz = jiff::tz::TimeZone::UTC;
        let local =
            |h: i8| jiff::civil::date(2026, 11, 28).at(h, 0, 0, 0).to_zoned(tz.clone()).unwrap();
        let settings = jatayu_core::AgentSettings::default();
        let book = AssistantBook::default();
        let mut situation = Situation::default();
        // Three in the morning, nothing seen: asleep.
        let three = local(3);
        assert!(asleep(&settings, &book, &situation, &three, three.timestamp()));
        // Ten in the morning: never.
        let ten = local(10);
        assert!(!asleep(&settings, &book, &situation, &ten, ten.timestamp()));
        // Eleven at night, at the desk: awake.
        let eleven = local(23);
        situation.desk.active_now = true;
        assert!(!asleep(&settings, &book, &situation, &eleven, eleven.timestamp()));
        // Eleven at night, last seen in the chat five minutes ago: awake.
        situation.desk.active_now = false;
        let mut book = AssistantBook::default();
        book.saw(Place::Chat, eleven.timestamp() - jiff::SignedDuration::from_mins(5), &tz);
        assert!(!asleep(&settings, &book, &situation, &eleven, eleven.timestamp()));
        // ...an hour ago: asleep.
        let mut book = AssistantBook::default();
        book.saw(Place::Chat, eleven.timestamp() - jiff::SignedDuration::from_mins(60), &tz);
        assert!(asleep(&settings, &book, &situation, &eleven, eleven.timestamp()));
    }

    #[test]
    fn an_answer_on_the_desk_does_not_answer_a_message_on_the_phone() {
        let phone = Contact {
            id: "p".into(),
            at: at(1_000),
            channel: Channel::Phone,
            text: "How was the dinner?".into(),
            spoken: None,
            choices: Vec::new(),
            why_now: "w".into(),
            about: None,
            floor: None,
            expects_reply: true,
            outcome: ContactOutcome::Sent,
            answer: None,
            settled_at: None,
        };
        let desk = Contact {
            id: "d".into(),
            at: at(2_000),
            channel: Channel::Desktop,
            outcome: ContactOutcome::Answered,
            answer: Some("later".into()),
            settled_at: Some(at(2_030)),
            ..phone.clone()
        };
        let lines = [ThreadLine { at: at(2_031), from_owner: true, text: "later".into() }];
        let decided = settle_decision(&[phone.clone(), desk.clone()], &lines, at(3_000));
        assert!(decided.is_empty(), "{decided:?}");
        // A real reply on the phone still settles it.
        let lines = [
            ThreadLine { at: at(2_031), from_owner: true, text: "later".into() },
            ThreadLine { at: at(2_500), from_owner: true, text: "Lovely, thanks".into() },
        ];
        let decided = settle_decision(&[phone, desk], &lines, at(3_000));
        assert_eq!(
            decided,
            vec![("p".into(), ContactOutcome::Answered, Some("Lovely, thanks".into()))]
        );
    }

    // ---- recorded as notices ------------------------------------------------

    /// The owner's chat, taking every message.
    #[derive(Default)]
    struct FakeOutlet {
        posts: std::sync::Mutex<Vec<(FromRun, String)>>,
    }

    impl crate::chat::ChatOutlet for FakeOutlet {
        fn post(
            &self,
            from: FromRun,
            markdown: String,
        ) -> futures::future::BoxFuture<'static, Result<(), String>> {
            self.posts.lock().unwrap().push((from, markdown));
            Box::pin(async { Ok(()) })
        }
        fn confirm(
            &self,
            _from: FromRun,
            _kind: String,
            _subject: String,
            _can_park: bool,
            _site: Option<String>,
        ) -> futures::future::BoxFuture<'static, crate::agent::ConfirmAnswer> {
            Box::pin(async { crate::agent::ConfirmAnswer::Decline })
        }
        fn ask(
            &self,
            _from: FromRun,
            _question: String,
            _choices: Vec<String>,
        ) -> futures::future::BoxFuture<'static, Option<String>> {
            Box::pin(async { None })
        }
    }

    /// A service with a vault whose assistant may reach out (or not), at any
    /// hour: quiet hours that cover no time leave no night to be in.
    fn reaching(reach_out: bool) -> (Arc<Service>, Arc<Vault>, tempfile::TempDir) {
        let svc = Arc::new(Service::new());
        let dir = tempfile::tempdir().unwrap();
        let vault = jatayu_vault::create(
            dir.path(),
            jatayu_core::VaultConfig {
                password: Some("correct horse battery staple".into()),
                kdf: jatayu_core::crypto::KdfParams::insecure_fast(),
                ..Default::default()
            },
        )
        .unwrap();
        let vault = svc.set(vault);
        let mut settings = jatayu_core::AgentSettings { enabled: true, ..Default::default() };
        settings.timezone = Some("UTC".into());
        settings.reach_out = reach_out;
        settings.max_contacts = 8;
        settings.quiet_hours = jatayu_core::agent::QuietHours {
            enabled: true,
            start: "04:00".into(),
            end: "04:00".into(),
        };
        vault.save_agent_settings(&settings).unwrap();
        (svc, vault, dir)
    }

    fn asking(text: &str, choices: &[&str]) -> ContactRequest {
        ContactRequest {
            channel: Some(Channel::Phone),
            text: text.into(),
            spoken: None,
            choices: choices.iter().map(|c| c.to_string()).collect(),
            why_now: "a test asked".into(),
            expects_reply: true,
            about: Some("the proposal".into()),
            floor: None,
        }
    }

    #[test]
    fn a_contact_reaches_the_router_by_the_channel_it_went_by() {
        use NoticeChannel as N;
        assert_eq!(notice_channel(Channel::Desktop, ContactOutcome::Sent, true), Some(N::Panel));
        assert_eq!(notice_channel(Channel::Phone, ContactOutcome::Sent, true), Some(N::Chat));
        assert_eq!(notice_channel(Channel::Voice, ContactOutcome::Sent, true), Some(N::Voice));
        assert_eq!(notice_channel(Channel::Call, ContactOutcome::Answered, true), Some(N::Call));
        assert_eq!(
            notice_channel(Channel::Call, ContactOutcome::Sent, true),
            Some(N::Chat),
            "nobody picked up: it was written instead"
        );
        assert_eq!(notice_channel(Channel::Silent, ContactOutcome::Sent, true), None);
        // No chat: the phone was reached by the web app's notifications.
        assert_eq!(notice_channel(Channel::Phone, ContactOutcome::Sent, false), Some(N::Push));
        assert_eq!(notice_channel(Channel::Call, ContactOutcome::Sent, false), Some(N::Push));
    }

    #[tokio::test]
    async fn a_contact_sent_to_the_phone_is_recorded_as_the_assistants_notice_in_the_chat() {
        let (svc, vault, _dir) = reaching(true);
        let outlet = Arc::new(FakeOutlet::default());
        svc.open_chat_outlet(jatayu_core::ChatLinkId::new(), outlet.clone());

        let made =
            reach(&svc, &vault, asking("**Lunch** or a walk?", &["Lunch", "Walk"])).await.unwrap();
        assert_eq!(made.outcome, ContactOutcome::Sent);
        assert_eq!(outlet.posts.lock().unwrap().len(), 1, "sent as before");
        let thread = vault.assistant_book().unwrap().thread.unwrap().conversation;

        let notices = svc.notices_now();
        assert_eq!(notices.len(), 1, "{notices:?}");
        let notice = &notices[0];
        assert_eq!(notice.source, "assistant");
        assert_eq!(notice.title, jatayu_core::agent::ASSISTANT_NAME);
        assert_eq!(notice.text, "Lunch or a walk?");
        assert_eq!(notice.about, "the proposal");
        assert_eq!(notice.key, Some(format!("contact:{}", made.id)));
        assert_eq!(notice.conversation, Some(thread));
        assert_eq!(notice.reply, Reply::Conversation { conversation: thread });
        assert_eq!(notice.domain.as_deref(), Some("agent"));
        let labels: Vec<_> = notice.answers.iter().map(|a| a.label.as_str()).collect();
        assert_eq!(labels, ["Lunch", "Walk"]);
        assert!(notice.legacy && notice.is_open());
        let went: Vec<_> = notice.deliveries.iter().map(|d| (d.channel, d.ok)).collect();
        assert_eq!(went, [(NoticeChannel::Chat, true)]);

        // The owner answers in the thread: the contact settles, and its
        // notice with it.
        vault.save_message(&Message::user(thread, "Walk")).unwrap();
        settle_replies(&svc, &vault);
        let notice = svc.notices_now().pop().unwrap();
        assert_eq!(notice.state, NoticeState::Resolved);
    }

    #[tokio::test]
    async fn a_held_contact_is_recorded_as_sent_nowhere_and_waits_for_nothing() {
        let (svc, vault, _dir) = reaching(false);
        let outlet = Arc::new(FakeOutlet::default());
        svc.open_chat_outlet(jatayu_core::ChatLinkId::new(), outlet.clone());

        let made = reach(&svc, &vault, asking("How did it go?", &["Well", "Badly"])).await.unwrap();
        assert_eq!(made.outcome, ContactOutcome::Held);
        assert!(outlet.posts.lock().unwrap().is_empty(), "nothing leaves while held");

        let notices = svc.notices_now();
        assert_eq!(notices.len(), 1, "{notices:?}");
        let notice = &notices[0];
        assert_eq!(notice.source, "assistant");
        assert_eq!(notice.conversation, None, "a held contact makes no thread");
        assert_eq!(notice.state, NoticeState::Withdrawn);
        assert!(!notice.needs_answer(), "nobody saw it, so it asks nobody");
        assert!(!notice.reached());
        assert_eq!(notice.deliveries.len(), 1);
        assert!(!notice.deliveries[0].ok);
        assert!(notice.deliveries[0].detail.contains("reaching out is off"));
    }
}
