//! Notifications for mail and calendar events that arrived on their own.
//!
//! The sync tasks already write the records and tell an open window to
//! reload. That is not the same as telling a person. A message they asked to
//! hear about that lands while the window is buried, and a meeting that
//! starts while they are in the journal, have to leave the process --
//! [`Reach::User`], which `ui/src/lib/notify.svelte.ts` routes to the
//! notification centre when the window is not in front and to a toast when
//! it is.
//!
//! What counts as news is decided here, with no vault and no clock of its
//! own, so the rules can be tested without either. The call sites are the
//! mail sync task, the model passes that file mail, the calendar sync
//! commands and the minute scheduler.
//!
//! # Mail, twice
//!
//! Which mail is wanted is
//! [`MailNotify`](jatayu_core::account::MailNotify), and where a message is filed can
//! change after it arrives: the rules file it as it is stored, and a model
//! files it again a minute later. So both moments ask. A message wanted at
//! either is announced then, and
//! [`StatusRegistry::first_announcement`](crate::mail::sync::status::StatusRegistry::first_announcement)
//! stops the second moment announcing it again. A model only speaks for what a
//! pass just stored -- see
//! [`StatusRegistry::note_arrival`](crate::mail::sync::status::StatusRegistry::note_arrival)
//! -- since the rest of what it files was delivered long ago.
//!
//! # People, and strangers who write like people
//!
//! The Priority and Important tabs are where a person writing to you lands,
//! and where a stranger's pitch dressed as one lands too: addressed to you by
//! name, ending in a question, and filed there by Gmail's own `\Important`
//! label as often as not. So under the default rule,
//! [`MailNotify::Important`], mail filed under either is announced only by
//! [`Standing`], unless a person filed the sender there themselves. "All new
//! mail" means all of it, and "Categories I choose" means exactly what was
//! ticked, so neither is narrowed here -- see [`guarded`].
//!
//! - **As it is stored**, before any model has read it, only mail from
//!   somebody you have written to, addressed to you by name, with nothing
//!   about it automated or sent to a list, and from a sender whose earlier
//!   mail in the thread a model or a person has not filed elsewhere -- see
//!   [`announce_on_arrival`]. This is what makes mail from people you know
//!   arrive the moment it is stored.
//! - **Once a model has filed it**, mail from somebody you have written to,
//!   or in a thread you have written in, from an address that does not read
//!   as a machine's -- to you by name or not, since the model has read who
//!   it was to. A stranger only when it is to you by name and a model says
//!   they are waiting on your reply and not reaching out cold -- see
//!   [`after_filing`] and `crate::mail::followup::stranger_waits`.
//!
//! Mail held back as it is stored waits for a model, and with no model that
//! may read the account's mail it is not announced at all: somebody new, a
//! list, or mail to an address the account does not know as its own. That is
//! the rule working, not a gap -- nothing else can tell a stranger who needs
//! you from one who is selling. A small model announces a stranger only by
//! moving them to Priority.

use std::collections::HashSet;

use jatayu_core::account::MailNotify;
use jatayu_core::calendar::{AccountCalendarSource, Calendar, CalendarOrigin, Event, EventStatus};
use jatayu_core::id::{CalendarId, MailMessageId};
use jatayu_core::mail::{Body, Category, Invite, InviteMethod, MailboxRole, Message};
use jatayu_core::store::calendars::EventQuery;
use jatayu_core::{Result as CoreResult, Vault};
use jiff::Timestamp;
use jiff::civil::Date;
use jiff::tz::TimeZone;

use crate::ctx::Scope;
use crate::events::{InviteNotice, InviteeNotice, Level, MailNotice, NoticeCard, Notification};
use crate::mail::ai::excerpt;
use crate::service::Service;

/// How old a message may be and still be news the first time this process
/// sees it. A first sync of an account is an archive; thirty-six hours is
/// "yesterday evening, still unread this morning" and not "every VIP from
/// 2019". An hour the other way is a sender's clock, not a reason to stay
/// quiet.
const NEWS_MAX_AGE_SECS: i64 = 36 * 60 * 60;
const NEWS_FUTURE_SKEW_SECS: i64 = 60 * 60;

/// How far ahead a newly synced event is still worth a notification. The
/// sync window itself runs two years forward, and a weekly meeting grows a
/// new occurrence at the far end of it on every refresh -- announcing that
/// would be a notification for a stand-up in 2028. Two weeks is a plan, not
/// an archive.
const FRESH_HORIZON_SECS: i64 = 14 * 24 * 60 * 60;
/// An event that ended more than this long ago is not news, even if this
/// sync is the first time the vault has stored it.
const FRESH_LOOKBACK_SECS: i64 = 60 * 60;
/// How far ahead the "before" snapshot reaches, in days. Wider than the
/// horizon, so an event moved from next month into next week is still
/// recognised as one the calendar already held; bounded at all because
/// every row read is a row unsealed, and the sync window runs two years.
const BEFORE_AHEAD_DAYS: i64 = 90;

/// How long after an event has started a reminder of it may still go out.
/// The scheduler runs once a minute, so this is a tick that landed late,
/// not a meeting that started while the app was quit an hour ago.
const REMIND_LOOKBACK_SECS: i64 = 2 * 60;

/// Past this many new events in one sync, one notification names the count
/// instead of a banner per event. The toast stack holds four; a calendar
/// that gained a dozen meetings should not fill it.
const FRESH_INDIVIDUAL_CAP: usize = 3;

/// A message to tell somebody about, as much of it as a notification needs --
/// and, for one announced on its own, as much as the desktop's panel needs to
/// draw it as a message and answer it there ([`MailNotice`]).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct NewMail {
    pub message_id: String,
    pub thread_id: String,
    pub account_id: String,
    /// Already a display label -- a name where the header had one, the
    /// address otherwise. See [`sender_label`].
    pub from: String,
    pub from_address: String,
    pub subject: String,
    /// The first words of the message: what a notification shows under the
    /// subject. A headers pass stores no body, so it fetches the body of what
    /// it is about to announce first (`passes::fetch_announced`); empty when
    /// that could not be done, or the message is too big to wait for.
    pub snippet: String,
    /// When the sender says they sent it.
    pub date: Timestamp,
    /// Which of the account's addresses it came to, where the account has
    /// more than one -- see [`came_to`].
    pub to_address: Option<String>,
    /// How many files it carries. Known once its body is in, which for mail
    /// announced as it is stored is only when `fetch_announced` fetched it;
    /// zero until then.
    pub attachments: u32,
    /// The invitation it carries, where it asks for an answer. Known, like
    /// `attachments`, once its body is in.
    pub invite: Option<InviteNotice>,
}

impl NewMail {
    /// `message` as an announcement says it. `own` is the account's addresses,
    /// lower-cased (`crate::mail::address::own_addresses`). What only the body
    /// says -- the first words, the files, an invitation -- is whatever
    /// `message` already has; a headers pass fills them in once it has fetched
    /// the body.
    pub fn from_message(message: &Message, own: &HashSet<String>) -> NewMail {
        NewMail {
            message_id: message.id.to_string(),
            thread_id: message.thread_id.to_string(),
            account_id: message.account_id.to_string(),
            from: sender_label(&message.from.name, &message.from.email),
            from_address: message.from.email.trim().to_string(),
            subject: message.subject.clone(),
            snippet: message.snippet.clone(),
            date: message.date,
            to_address: came_to(message, own),
            attachments: u32::from(message.has_attachments),
            invite: message.invite.as_ref().and_then(invite_notice),
        }
    }
}

/// Which of the account's own addresses `message` was sent to, as the message
/// wrote it -- `hari+shop@gmail.com` rather than the account's `hari@gmail.com`
/// -- where the account answers to more than one mailbox and so the answer
/// tells somebody something. `None` for an account with one, and for mail
/// that names none of them (a Bcc, a list).
pub fn came_to(message: &Message, own: &HashSet<String>) -> Option<String> {
    let mailboxes: HashSet<String> = own.iter().map(|o| mailbox_key(o)).collect();
    if mailboxes.len() < 2 {
        return None;
    }
    message
        .to
        .iter()
        .chain(&message.cc)
        .map(|a| a.email.trim())
        .find(|email| mailboxes.contains(&mailbox_key(email)))
        .map(str::to_string)
}

/// An invitation as the panel shows it, for one that asks for an answer: a
/// `REQUEST`. A reply, a counter or a cancellation has no Accept to press.
pub fn invite_notice(invite: &Invite) -> Option<InviteNotice> {
    if invite.method != InviteMethod::Request {
        return None;
    }
    let location = invite.location.as_deref().map(str::trim).filter(|l| !l.is_empty());
    Some(InviteNotice {
        summary: invite.summary.trim().to_string(),
        start: Some(invite.start),
        end: Some(invite.end),
        all_day: invite.all_day,
        location: location.map(str::to_string),
        organizer: sender_label(&invite.organizer.name, &invite.organizer.email),
        attendees: invite
            .attendees
            .iter()
            .map(|a| InviteeNotice {
                name: sender_label(&a.address.name, &a.address.email),
                email: a.address.email.trim().to_string(),
                response: Some(a.response),
            })
            .collect(),
        my_response: invite.my_response,
    })
}

/// How many of a message's parts are files somebody attached, as the thread
/// view counts them: not an image the HTML shows inline, not a signature.
pub fn attachment_count(body: &Body) -> u32 {
    let count = body
        .parts
        .iter()
        .filter(|part| {
            crate::mail::view::is_attachment(part, &body.html_sanitised, body.message_id)
        })
        .count();
    u32::try_from(count).unwrap_or(u32::MAX)
}

/// What a headers pass knows about one message at the moment it is stored.
#[derive(Debug, Clone, Copy)]
pub struct IngestFacts {
    pub is_new: bool,
    pub unread: bool,
    pub in_inbox: bool,
    pub deleted: bool,
    pub draft: bool,
    /// The account's own address sent it.
    pub own: bool,
    /// The mailbox has finished a sync before this pass. False on the fill
    /// that brings an account's history in.
    pub mailbox_known: bool,
    pub sent_at: Timestamp,
    pub now: Timestamp,
}

/// A name if the header had one, otherwise the address, otherwise nothing.
pub fn sender_label(name: &str, email: &str) -> String {
    let name = name.trim();
    if !name.is_empty() {
        return name.to_string();
    }
    email.trim().to_string()
}

/// Does this message belong to the inbox, as opposed to Sent, All Mail with
/// no inbox label, or a folder the person did not ask to be told about?
///
/// Gmail stores the physical message in All Mail and says `\Inbox` with a
/// label. Everywhere else the inbox is a mailbox of its own.
pub fn in_inbox(role: MailboxRole, labels: &[String]) -> bool {
    match role {
        MailboxRole::Inbox => true,
        MailboxRole::All => labels.iter().any(|label| label == "\\Inbox"),
        _ => false,
    }
}

/// Did a message just stored by sync arrive, as far as anybody could want to
/// be told about it? Whether they do is
/// [`MailNotify`](jatayu_core::account::MailNotify)'s to say.
///
/// Unread, somebody else's, and actually in the inbox. A mailbox this account
/// has already been syncing announces every such message -- a delayed one with
/// an old `Date` still just arrived. The first fill of a mailbox announces only
/// mail that is still current, so connecting an account does not announce the
/// archive and does announce this morning's.
pub fn ingest_is_news(facts: &IngestFacts) -> bool {
    if !facts.is_new
        || !facts.unread
        || !facts.in_inbox
        || facts.deleted
        || facts.draft
        || facts.own
    {
        return false;
    }
    facts.mailbox_known || is_recent(facts.sent_at, facts.now)
}

/// Is a message a model just filed where it is wanted still somewhere it is
/// news? It may have been read, archived or trashed since it arrived.
pub fn filed_is_news(facts: &FiledFacts) -> bool {
    facts.unread && facts.in_inbox && !facts.deleted && !facts.draft && !facts.own
}

/// What [`filed_is_news`] reads about the message a model just filed.
#[derive(Debug, Clone, Copy)]
pub struct FiledFacts {
    pub unread: bool,
    pub in_inbox: bool,
    pub deleted: bool,
    pub draft: bool,
    pub own: bool,
}

/// How the sender of a message stands with the account: what decides whether
/// mail filed under Priority or Important is announced. See the module docs'
/// "people, and strangers who write like people".
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Standing {
    /// You have sent mail naming the sender in `To` or `Cc`.
    pub known_sender: bool,
    /// You have written in the message's thread.
    pub wrote_in_thread: bool,
    /// The message names one of your addresses in `To` or `Cc` -- see
    /// [`addressed_to`].
    pub addressed: bool,
    /// The sender's address reads as a machine's, or the message carries a
    /// list or bulk-mail header.
    pub automated: bool,
    /// The sender's earlier mail in this thread was filed off the Priority
    /// and Important tabs by a model or a person.
    pub filed_elsewhere_before: bool,
}

impl Standing {
    /// Neither have you ever written to the sender, nor in this thread.
    pub fn first_contact(&self) -> bool {
        !self.known_sender && !self.wrote_in_thread
    }
}

/// What a notification rule guards: mail filed under the tabs a person writing
/// to you lands in, under the default rule, whose "important" is this module's
/// to define. "All new mail" and "Categories I choose" say exactly what they
/// want, a category somebody ticked included; mail filed elsewhere is announced
/// just as the rule says.
pub fn guarded(notify: &MailNotify, category: Option<Category>) -> bool {
    matches!(notify, MailNotify::Important)
        && matches!(category, Some(Category::Priority | Category::Important))
}

/// One address as a mailbox: lower-cased, a `+tag` dropped, and on Gmail the
/// dots, which Gmail ignores, dropped too, with `googlemail.com` read as
/// `gmail.com`. So `H.ari+lists@googlemail.com` and `hari@gmail.com` are one
/// mailbox, as Gmail delivers them.
pub fn mailbox_key(email: &str) -> String {
    let email = email.trim().to_lowercase();
    let Some((local, domain)) = email.rsplit_once('@') else { return email };
    let local = local.split('+').next().unwrap_or(local);
    match domain {
        "gmail.com" | "googlemail.com" => format!("{}@gmail.com", local.replace('.', "")),
        _ => format!("{local}@{domain}"),
    }
}

/// Does any of `recipients` name one of `own` -- the account's addresses,
/// lower-cased -- as Gmail would deliver it? See [`mailbox_key`].
pub fn addressed_to<'a>(
    recipients: impl IntoIterator<Item = &'a str>,
    own: &HashSet<String>,
) -> bool {
    let own: HashSet<String> = own.iter().map(|o| mailbox_key(o)).collect();
    recipients.into_iter().any(|r| own.contains(&mailbox_key(r)))
}

/// May a message the rules filed under a guarded tab be announced as it is
/// stored, before any model has read it? `person_said` is a correction of
/// somebody's own naming the sender, which outranks everything here.
pub fn announce_on_arrival(standing: &Standing, person_said: bool) -> bool {
    person_said
        || (standing.known_sender
            && standing.addressed
            && !standing.automated
            && !standing.filed_elsewhere_before)
}

/// What [`after_filing`] says of a message a model filed under a guarded tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AfterFiling {
    Announce,
    Quiet,
    /// A stranger: announced only if a model says they are waiting on your
    /// reply rather than reaching out cold.
    AskIfWaiting,
}

/// Once a model has filed a message under a guarded tab: announce it, keep
/// quiet, or ask whether a stranger is waiting on you.
///
/// Somebody you know is announced whoever the mail was to: the model was told
/// that and filed it where people writing to you land anyway, and an alias,
/// a forwarding domain or a Bcc is no reason to miss your colleague. A
/// stranger's mail not to you by name is a list or a blast.
pub fn after_filing(standing: &Standing) -> AfterFiling {
    if standing.automated {
        AfterFiling::Quiet
    } else if !standing.first_contact() {
        AfterFiling::Announce
    } else if standing.addressed {
        AfterFiling::AskIfWaiting
    } else {
        AfterFiling::Quiet
    }
}

/// Has this account written in `message`'s thread? What
/// [`MailNotify::Replies`](jatayu_core::account::MailNotify::Replies) asks of
/// a new message there, from the thread's own messages: somebody's own copy
/// of what they sent is in the thread on every provider, whichever client
/// they sent it from. A draft on the server is not something they said yet.
/// `own` is lower-case. By message and not by thread, because storing the
/// account's own answer can fold the thread this message started in into
/// another.
pub fn thread_has_own_message(
    vault: &Vault,
    message: MailMessageId,
    own: &HashSet<String>,
) -> bool {
    let Ok(message) = vault.mail_message(message) else { return false };
    vault.thread(message.thread_id).is_ok_and(|(_, messages)| {
        messages.iter().any(|m| !m.flags.draft && own.contains(&m.from.email.to_lowercase()))
    })
}

fn is_recent(sent_at: Timestamp, now: Timestamp) -> bool {
    let age = now.as_second() - sent_at.as_second();
    (-NEWS_FUTURE_SKEW_SECS..=NEWS_MAX_AGE_SECS).contains(&age)
}

/// One notification for a batch of new mail from a single pass.
///
/// `total` is how many messages the batch held, which can be more than
/// `mail` -- a pass keeps only the first few for their names. One message
/// names its sender, with its subject and, when its body is in, its first
/// words underneath. Several are one line, keyed on the account and the
/// batch's first message: a later batch, from the next pass or from a
/// model's own, posts its own line rather than replacing this one and losing
/// who wrote.
///
/// One message also carries itself, structured ([`NoticeCard::Mail`]), for
/// the desktop's panel to show as a message with a box to reply in. Several
/// stay a line: a card each would be a stack of them.
pub fn new_mail_notice(account_id: &str, mail: &[NewMail], total: usize) -> Option<Notification> {
    let total = total.max(mail.len());
    match mail {
        [] => None,
        [one] if total == 1 => Some(
            Notification::new(Level::Info, sender_or(one))
                .body(subject_and_snippet(one))
                .domain(Scope::Mail)
                .for_user()
                .key(format!("mail:{}", one.message_id))
                .card(NoticeCard::Mail(Box::new(mail_notice(account_id, one)))),
        ),
        many => {
            let preview = many
                .iter()
                .take(FRESH_INDIVIDUAL_CAP)
                .map(|item| format!("{}: {}", sender_or(item), subject_or(item)))
                .collect::<Vec<_>>()
                .join(" · ");
            Some(
                Notification::new(Level::Info, format!("{total} new emails"))
                    .body(preview)
                    .domain(Scope::Mail)
                    .for_user()
                    .key(format!("mail-new:{account_id}:{}", many[0].message_id)),
            )
        }
    }
}

/// One message, structured, for [`NoticeCard::Mail`]. The account is the one
/// the caller announces for, where the message did not say.
fn mail_notice(account_id: &str, mail: &NewMail) -> MailNotice {
    let account_id = match mail.account_id.trim() {
        "" => account_id.to_string(),
        own => own.to_string(),
    };
    MailNotice {
        account_id,
        message_id: mail.message_id.clone(),
        thread_id: mail.thread_id.clone(),
        from_name: mail.from.trim().to_string(),
        from_address: mail.from_address.trim().to_string(),
        subject: mail.subject.trim().to_string(),
        snippet: mail.snippet.trim().to_string(),
        date: mail.date,
        to_address: mail.to_address.clone(),
        attachments: mail.attachments,
        invite: mail.invite.clone(),
    }
}

fn sender_or(mail: &NewMail) -> String {
    let from = mail.from.trim();
    if from.is_empty() { "New email".to_string() } else { excerpt(from, 80) }
}

fn subject_or(mail: &NewMail) -> String {
    let subject = mail.subject.trim();
    if subject.is_empty() { "(no subject)".to_string() } else { excerpt(subject, 140) }
}

/// How much of a message's first words a notification shows: two or three
/// lines on a desktop's banner, which cuts the rest itself anyway.
const SNIPPET_CHARS: usize = 160;

/// The subject, and the message's first words on the line below it when
/// there are any that the subject does not already say.
fn subject_and_snippet(mail: &NewMail) -> String {
    let subject = subject_or(mail);
    let snippet = mail.snippet.trim();
    // A one-line message is often its own subject again: saying it twice
    // tells nobody anything.
    let repeats = snippet.to_lowercase() == mail.subject.trim().to_lowercase();
    if snippet.is_empty() || repeats {
        subject
    } else if snippet.chars().count() > SNIPPET_CHARS {
        format!("{subject}\n{}\u{2026}", excerpt(snippet, SNIPPET_CHARS).trim_end())
    } else {
        format!("{subject}\n{snippet}")
    }
}

/// An event, as much of it as "is this new, and is it soon?" needs.
#[derive(Debug, Clone)]
pub struct FreshEvent {
    pub uid: String,
    /// What stays the same when the event is moved -- see
    /// [`event_identity`]. What `before` holds.
    pub identity: String,
    pub title: String,
    pub start: Timestamp,
    pub end: Timestamp,
    /// The day an all-day event is on, in its own calendar's terms. `start`
    /// is midnight in that calendar's zone, which is not this machine's.
    pub local_date: Date,
    pub all_day: bool,
    pub cancelled: bool,
    /// The account's own event, made here, on a phone or anywhere else.
    /// Not news to the person who made it, and the one a write from this
    /// app brings back by its own resync.
    pub own: bool,
}

/// The part of an event's uid that survives it being moved.
///
/// A feed keys every occurrence `<UID>@<local start>` and CalDAV
/// `<href>#<start>`, so moving an event gives it a new uid; comparing
/// whole uids would announce a meeting moved from 10:00 to 11:00 as a new
/// one. The series' own UID, or the resource's href, is what was there
/// before. It is also shared by every occurrence of a repeating event, so
/// a series growing an occurrence is not news either -- it never was.
/// Google and Graph ids are stable across a move and are used whole.
pub fn event_identity<'a>(origin: &CalendarOrigin, uid: &'a str) -> &'a str {
    let split = match origin {
        CalendarOrigin::Url { .. } | CalendarOrigin::File { .. } => uid.rsplit_once('@'),
        CalendarOrigin::Account { source: AccountCalendarSource::CalDav, .. } => {
            uid.rsplit_once('#')
        }
        CalendarOrigin::Account { .. } => None,
    };
    split.map_or(uid, |(identity, _)| identity)
}

/// Events in `events` whose identity was not in `before`.
///
/// Cancelled events stay on the calendar struck through, and are not news.
/// Neither is the account's own event, nor anything that ended a while ago
/// or that starts past [`FRESH_HORIZON_SECS`]. The first sync of a calendar
/// has no honest `before`; the caller does not ask then.
pub fn select_fresh(
    before: &HashSet<String>,
    events: &[FreshEvent],
    now: Timestamp,
) -> Vec<FreshEvent> {
    let mut out: Vec<FreshEvent> = events
        .iter()
        .filter(|event| {
            !event.uid.is_empty()
                && !before.contains(&event.identity)
                && !event.cancelled
                && !event.own
                && event.end.as_second() >= now.as_second() - FRESH_LOOKBACK_SECS
                && event.start.as_second() <= now.as_second() + FRESH_HORIZON_SECS
        })
        .cloned()
        .collect();
    out.sort_by_key(|event| (event.start, event.uid.clone()));
    out
}

/// Notifications for [`select_fresh`]'s answer. A few events are named
/// individually; more than that is one line, or a calendar that gained a
/// conference's worth of sessions would post a conference's worth of banners.
///
/// `zone` is the person's: a time is read out in their day, not the machine's.
pub fn fresh_notices(
    calendar_id: &str,
    calendar_name: &str,
    events: &[FreshEvent],
    zone: &TimeZone,
) -> Vec<Notification> {
    if events.is_empty() {
        return Vec::new();
    }
    if events.len() <= FRESH_INDIVIDUAL_CAP {
        return events
            .iter()
            .map(|event| one_fresh(calendar_id, calendar_name, event, zone))
            .collect();
    }
    let listed =
        events.iter().take(FRESH_INDIVIDUAL_CAP).map(event_title).collect::<Vec<_>>().join(", ");
    let name = calendar_label(calendar_name);
    vec![
        Notification::new(Level::Info, format!("{} new events on {name}", events.len()))
            .body(listed)
            .domain(Scope::Calendars)
            .for_user()
            .key(format!("calendar-new:{calendar_id}")),
    ]
}

fn one_fresh(
    calendar_id: &str,
    calendar_name: &str,
    event: &FreshEvent,
    zone: &TimeZone,
) -> Notification {
    let when = when_label(event, zone);
    let body = match calendar_name.trim() {
        "" => when,
        name => format!("{when} · {name}"),
    };
    Notification::new(Level::Info, event_title(event))
        .body(body)
        .domain(Scope::Calendars)
        .for_user()
        .key(format!("event-new:{calendar_id}:{}", event.uid))
}

fn event_title(event: &FreshEvent) -> String {
    let title = event.title.trim();
    if title.is_empty() { "Calendar event".to_string() } else { excerpt(title, 80) }
}

fn calendar_label(name: &str) -> String {
    let name = name.trim();
    if name.is_empty() { "your calendar".to_string() } else { name.to_string() }
}

fn when_label(event: &FreshEvent, zone: &TimeZone) -> String {
    if event.all_day {
        event.local_date.strftime("%a %-d %b, all day").to_string()
    } else {
        event.start.to_zoned(zone.clone()).strftime("%a %-d %b, %H:%M").to_string()
    }
}

/// The identities `calendar` holds now, over the days a moved event could
/// have come from -- the "before" [`announce_fresh_events`] compares with.
/// Bounded, like that function's own read: see [`BEFORE_AHEAD_DAYS`].
pub fn event_identities(
    vault: &Vault,
    calendar: &Calendar,
    now: Timestamp,
) -> CoreResult<HashSet<String>> {
    let zone = vault.zone();
    let events = vault.events(&window_query(calendar.id, now, BEFORE_AHEAD_DAYS, &zone))?;
    Ok(events
        .iter()
        .map(|event| event_identity(&calendar.origin, &event.uid).to_string())
        .collect())
}

/// Tell the user about events this sync added. `before` is
/// [`event_identities`] from just before the sync; the caller does not call
/// this on a calendar's first sync, nor for a hidden calendar.
pub fn announce_fresh_events(
    svc: &Service,
    vault: &Vault,
    calendar: &Calendar,
    before: &HashSet<String>,
) {
    let now = svc.now();
    let zone = vault.zone();
    let Ok(events) =
        vault.events(&window_query(calendar.id, now, FRESH_HORIZON_SECS / 86_400 + 1, &zone))
    else {
        return;
    };
    let events = events.iter().map(|event| fresh_from(calendar, event)).collect::<Vec<_>>();
    let fresh = select_fresh(before, &events, now);
    for notice in fresh_notices(&calendar.id.to_string(), &calendar.name, &fresh, &zone) {
        svc.events().notify(notice);
    }
}

/// `id`'s events from yesterday to `ahead` days from now, in the person's
/// days -- a day either side of the exact window, which the filters after
/// it settle.
fn window_query(id: CalendarId, now: Timestamp, ahead: i64, zone: &TimeZone) -> EventQuery {
    let today = now.to_zoned(zone.clone()).date();
    EventQuery {
        calendar_id: Some(id),
        from: today.checked_sub(jiff::Span::new().days(1)).ok(),
        to: today.checked_add(jiff::Span::new().days(ahead)).ok(),
        ..Default::default()
    }
}

fn fresh_from(calendar: &Calendar, event: &Event) -> FreshEvent {
    FreshEvent {
        uid: event.uid.clone(),
        identity: event_identity(&calendar.origin, &event.uid).to_string(),
        title: event.title.clone(),
        start: event.start,
        end: event.end,
        local_date: event.local_date,
        all_day: event.all_day,
        cancelled: event.status == EventStatus::Cancelled,
        own: event.own == Some(true),
    }
}

/// An event the reminder tick is considering.
#[derive(Debug, Clone)]
pub struct ReminderEvent {
    pub calendar_id: CalendarId,
    pub uid: String,
    pub title: String,
    pub location: String,
    pub start: Timestamp,
    pub end: Timestamp,
    /// The day it is on, in its own zone: what an all-day event's notice
    /// names, since its start is midnight somewhere that need not be here.
    pub local_date: Date,
    pub all_day: bool,
    pub cancelled: bool,
    /// Minutes before `start` to remind at, largest first -- what
    /// [`EventReminders::for_event`](jatayu_core::EventReminders::for_event)
    /// made of its own alerts and the default. Negative is during an
    /// all-day event's day.
    pub at: Vec<i32>,
}

impl ReminderEvent {
    /// When the alert `minutes` before the start goes off.
    fn alert_at(&self, minutes: i32) -> Timestamp {
        Timestamp::from_second(self.start.as_second() - i64::from(minutes) * 60)
            .unwrap_or(self.start)
    }

    /// What tells one occurrence from another and from itself moved: Google's
    /// and Graph's ids stay put when a meeting changes time, and a reminder
    /// sent for Monday says nothing about Thursday.
    fn occurrence(&self) -> String {
        format!("{}@{}", self.uid, self.start.as_second())
    }
}

/// A reminder whose moment has come, and the moment: the latest of the
/// event's alerts to have come round, which stands for any earlier one
/// missed in the same window.
#[derive(Debug, Clone)]
pub struct DueReminder {
    pub event: ReminderEvent,
    pub at: Timestamp,
}

/// The reminders due at `now`: an alert whose moment came round within the
/// last [`REMIND_LATE_SECS`], of an event still to come -- or, all day, still
/// going on.
///
/// The bound below is what keeps a restart, or the first sync to give a
/// week of events their alerts, from announcing every alert already passed
/// at once: a ten-minute warning heard eight minutes late is still worth
/// having, yesterday's day-before warning is not. Which were already
/// announced is the caller's to know.
pub fn due_reminders(events: &[ReminderEvent], now: Timestamp) -> Vec<DueReminder> {
    let now_s = now.as_second();
    let mut out: Vec<DueReminder> = events
        .iter()
        .filter(|event| {
            let still_on = if event.all_day {
                now_s < event.end.as_second()
            } else {
                now_s <= event.start.as_second() + REMIND_LOOKBACK_SECS
            };
            !event.cancelled && !event.uid.is_empty() && still_on
        })
        .filter_map(|event| {
            event
                .at
                .iter()
                .map(|m| event.alert_at(*m))
                .filter(|at| at.as_second() <= now_s && now_s - at.as_second() <= REMIND_LATE_SECS)
                .max()
                .map(|at| DueReminder { event: event.clone(), at })
        })
        .collect();
    out.sort_by_key(|due| (due.event.start, due.event.uid.clone()));
    out
}

/// The notification for an event coming up: how long is left, in words that
/// suit how long that is, and where.
pub fn reminder_notice(event: &ReminderEvent, now: Timestamp, zone: &TimeZone) -> Notification {
    let mut body = when_it_starts(event, now, zone);
    let location = event.location.trim();
    if !location.is_empty() {
        body.push_str(" \u{b7} ");
        body.push_str(&excerpt(location, 60));
    }
    let title = event.title.trim();
    let title = if title.is_empty() { "Calendar event".to_string() } else { excerpt(title, 80) };
    Notification::new(Level::Info, title)
        .body(body)
        .domain(Scope::Calendars)
        .for_user()
        .key(format!("event-soon:{}:{}", event.calendar_id, event.uid))
}

/// One notification standing for more reminders than the stack should hold
/// at once -- a machine woken just before a morning of meetings.
pub fn reminders_notice(due: &[DueReminder], now: Timestamp, zone: &TimeZone) -> Notification {
    let names: Vec<String> = due
        .iter()
        .take(FRESH_INDIVIDUAL_CAP)
        .map(|d| {
            format!(
                "{} ({})",
                excerpt(d.event.title.trim(), 40),
                when_it_starts(&d.event, now, zone)
            )
        })
        .collect();
    let mut body = names.join(", ");
    if due.len() > names.len() {
        body.push_str(&format!(" and {} more", due.len() - names.len()));
    }
    Notification::new(Level::Info, format!("{} events coming up", due.len()))
        .body(body)
        .domain(Scope::Calendars)
        .for_user()
        .key("event-soon:several")
}

/// "Starting now", "Starts in 10 minutes", "Starts at 3:30 pm",
/// "Tomorrow at 9:00 am", "Fri 6 Nov at 9:00 am"; "Today" and "Tomorrow"
/// alone for an all-day event, which has no time to give.
fn when_it_starts(event: &ReminderEvent, now: Timestamp, zone: &TimeZone) -> String {
    let start = event.start.to_zoned(zone.clone());
    let today = now.to_zoned(zone.clone()).date();
    let day_name = |d: Date| match d {
        d if d == today => None,
        d if today.tomorrow().ok() == Some(d) => Some("Tomorrow".to_string()),
        d => Some(d.strftime("%a %-d %b").to_string()),
    };
    if event.all_day {
        return day_name(event.local_date).unwrap_or_else(|| "Today".to_string());
    }
    let delta = event.start.as_second() - now.as_second();
    // To the nearest minute: a tick 4:59 out says five, not four.
    let minutes = (delta + 30) / 60;
    let clock = start.strftime("%-I:%M %P").to_string();
    // Within the hour it is minutes, whatever the date: at five to midnight a
    // meeting seven minutes away "starts in 7 minutes", not "tomorrow at
    // 12:02 am", which reads as a day away.
    match day_name(start.date()) {
        _ if delta <= 60 => "Starting now".to_string(),
        _ if minutes == 1 => "Starts in 1 minute".to_string(),
        _ if minutes < 60 => format!("Starts in {minutes} minutes"),
        None => format!("Starts at {clock}"),
        Some(day) => format!("{day} at {clock}"),
    }
}

/// How far ahead the reminder tick tells the calendar refresher what is coming
/// round -- see [`upcoming`]. More than the refresher's minute between looks,
/// so a reminder never falls between two; few enough minutes that a meeting
/// moved just before is still caught.
const UPCOMING_SECS: i64 = 3 * 60;

/// Every moment in the next [`UPCOMING_SECS`] at which an event not called off
/// is reminded of -- [`ReminderEvent::alert_at`], the rule the reminders
/// themselves follow -- or starts, which is when the meeting-notes offer comes,
/// with its calendar. What `Service::calendars_alerting_soon` answers from.
pub fn upcoming(events: &[ReminderEvent], now: Timestamp) -> Vec<(CalendarId, i64)> {
    let window = now.as_second()..=now.as_second() + UPCOMING_SECS;
    events
        .iter()
        .filter(|event| !event.cancelled)
        .flat_map(|event| {
            event
                .at
                .iter()
                .map(|minutes| event.alert_at(*minutes).as_second())
                .chain(std::iter::once(event.start.as_second()))
                .filter(|at| window.contains(at))
                .map(|at| (event.calendar_id, at))
        })
        .collect()
}

/// How late an alert may still be announced: a minute tick that landed late,
/// a machine woken a few minutes after the moment -- and the gap between two
/// of the reminder tick's wider looks ([`REMIND_WIDE_EVERY_SECS`]), which
/// this must stay longer than or an alert could fall between them.
const REMIND_LATE_SECS: i64 = 15 * 60;

/// How far ahead the reminder tick looks every minute: two days, enough for
/// any alert of up to a day before.
const REMIND_NEAR_DAYS: i64 = 2;

/// How far ahead it looks now and then: as far as the longest alert an
/// event can carry, and a day more for the zones in between. Every row read
/// is a row unsealed, so a week of them is read every
/// [`REMIND_WIDE_EVERY_SECS`] rather than every minute.
const REMIND_AHEAD_DAYS: i64 = (jatayu_core::calendar::MAX_ALERT_MINUTES / (24 * 60)) as i64 + 1;
const REMIND_WIDE_EVERY_SECS: i64 = 10 * 60;

// When the reminder tick last looked [`REMIND_AHEAD_DAYS`] ahead is kept per
// person in `SchedulerMarks` (`crate::scheduler`): a process-wide mark made
// the second person's tick think the first's look was its own.

/// One pass of "something on the calendar is coming up".
///
/// Called from the minute scheduler, beside the meeting-notes watcher. A
/// meeting can receive both: that one asks about notes as it starts, this
/// one says it is coming, at the times its calendar or
/// [`EventReminders`](jatayu_core::EventReminders) say.
pub fn tick_calendars(svc: &Service, vault: &Vault) {
    if !vault.supports_calendars() {
        return;
    }
    if let Err(e) = tick_calendars_inner(svc, vault) {
        tracing::warn!(error = %e, "calendar reminders: tick failed");
    }
}

fn tick_calendars_inner(svc: &Service, vault: &Vault) -> CoreResult<()> {
    let settings = vault.agent_settings().map(|s| s.reminders.events).unwrap_or_default();
    let now = svc.now();
    let zone = svc.zone();
    let today = now.to_zoned(zone.clone()).date();
    let wide = svc
        .state
        .sched
        .last_wide_look()
        .is_none_or(|last| now.as_second() - last >= REMIND_WIDE_EVERY_SECS);
    let ahead = if wide { REMIND_AHEAD_DAYS } else { REMIND_NEAR_DAYS };
    let events = vault.events(&EventQuery {
        from: today.checked_sub(jiff::Span::new().days(1)).ok(),
        to: today.checked_add(jiff::Span::new().days(ahead)).ok(),
        visible_only: true,
        ..Default::default()
    })?;
    if wide {
        svc.state.sched.wide_look_made(now.as_second());
    }
    let all: Vec<ReminderEvent> = events
        .iter()
        .map(|event| ReminderEvent {
            calendar_id: event.calendar_id,
            uid: event.uid.clone(),
            title: event.title.clone(),
            location: event.location.clone(),
            start: event.start,
            end: event.end,
            local_date: event.local_date,
            all_day: event.all_day,
            cancelled: event.status == EventStatus::Cancelled,
            at: settings.for_event(event),
        })
        .collect();
    svc.set_upcoming_alerts(upcoming(&all, now));
    let considered: Vec<ReminderEvent> =
        all.into_iter().filter(|event| !event.at.is_empty()).collect();
    // Last, as the meeting watcher does: recording an alert as announced for
    // a reason that then skipped it would swallow the real reminder.
    let fresh: Vec<DueReminder> = due_reminders(&considered, now)
        .into_iter()
        .filter(|due| {
            svc.calendar_reminder_due(due.event.calendar_id, &due.event.occurrence(), due.at)
        })
        .collect();
    if fresh.len() > FRESH_INDIVIDUAL_CAP {
        svc.events().notify(reminders_notice(&fresh, now, &zone));
    } else {
        for due in &fresh {
            svc.events().notify(reminder_notice(&due.event, now, &zone));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::events::{EventSink, Reach};
    use jatayu_core::calendar::AccountSyncCursor;
    use jatayu_core::id::{AccountId, EventId};
    use std::sync::{Arc, Mutex};

    fn ts(secs: i64) -> Timestamp {
        Timestamp::from_second(secs).unwrap()
    }

    /// Somebody you have written to, writing to you, by hand.
    fn friend() -> Standing {
        Standing { known_sender: true, addressed: true, ..Standing::default() }
    }

    #[test]
    fn only_the_people_tabs_are_guarded_and_only_under_the_default_rule() {
        let important = Some(Category::Important);
        assert!(guarded(&MailNotify::Important, important));
        assert!(guarded(&MailNotify::Important, Some(Category::Priority)));
        assert!(!guarded(&MailNotify::Important, Some(Category::Newsletter)));
        assert!(!guarded(&MailNotify::All, important), "everything means everything");
        let ticked = MailNotify::Categories { tabs: vec![Category::Important], sorted: vec![] };
        assert!(!guarded(&ticked, important), "a category somebody ticked is what they asked for");
    }

    #[test]
    fn an_address_is_matched_as_gmail_delivers_it() {
        let own = HashSet::from(["hari@gmail.com".to_string(), "me@example.com".to_string()]);
        assert!(addressed_to(["H.ari@gmail.com"], &own));
        assert!(addressed_to(["hari+lists@googlemail.com"], &own));
        assert!(addressed_to(["ME+work@Example.com"], &own));
        assert!(!addressed_to(["m.e@example.com"], &own), "only Gmail ignores dots");
        assert!(!addressed_to(["team@example.com"], &own));
        assert_eq!(mailbox_key("not an address"), "not an address");
    }

    #[test]
    fn as_it_is_stored_only_somebody_you_know_writing_to_you_is_announced() {
        assert!(announce_on_arrival(&friend(), false));
        let stranger = Standing { known_sender: false, ..friend() };
        assert!(!announce_on_arrival(&stranger, false), "Gmail's own Important is not enough");
        assert!(
            !announce_on_arrival(&Standing { wrote_in_thread: true, ..stranger }, false),
            "a newcomer in your thread waits for a model too"
        );
        assert!(!announce_on_arrival(&Standing { addressed: false, ..friend() }, false));
        assert!(!announce_on_arrival(&Standing { automated: true, ..friend() }, false));
        assert!(!announce_on_arrival(
            &Standing { filed_elsewhere_before: true, ..friend() },
            false
        ));
        assert!(announce_on_arrival(&Standing::default(), true), "a person's own filing wins");
    }

    #[test]
    fn once_filed_a_stranger_has_to_be_waiting_on_you() {
        assert_eq!(after_filing(&friend()), AfterFiling::Announce);
        let in_thread = Standing { known_sender: false, wrote_in_thread: true, ..friend() };
        assert_eq!(after_filing(&in_thread), AfterFiling::Announce);
        assert_eq!(
            after_filing(&Standing { addressed: false, ..friend() }),
            AfterFiling::Announce,
            "a friend writing to an alias, or by Bcc, still reaches you"
        );
        let stranger = Standing { known_sender: false, ..friend() };
        assert_eq!(after_filing(&stranger), AfterFiling::AskIfWaiting);
        assert_eq!(after_filing(&Standing { addressed: false, ..stranger }), AfterFiling::Quiet);
        assert_eq!(after_filing(&Standing { automated: true, ..friend() }), AfterFiling::Quiet);
    }

    fn facts(mailbox_known: bool) -> IngestFacts {
        let now = ts(1_700_000_000);
        IngestFacts {
            is_new: true,
            unread: true,
            in_inbox: true,
            deleted: false,
            draft: false,
            own: false,
            mailbox_known,
            sent_at: now,
            now,
        }
    }

    fn mail(id: &str, from: &str, subject: &str) -> NewMail {
        NewMail {
            message_id: id.into(),
            from: from.into(),
            subject: subject.into(),
            ..NewMail::default()
        }
    }

    #[test]
    fn a_new_unread_message_in_the_inbox_is_news() {
        assert!(ingest_is_news(&facts(true)));
    }

    #[test]
    fn anything_short_of_unread_inbox_mail_from_somebody_else_is_not_news() {
        let mut read = facts(true);
        read.unread = false;
        let mut own = facts(true);
        own.own = true;
        let mut seen_before = facts(true);
        seen_before.is_new = false;
        let mut archived = facts(true);
        archived.in_inbox = false;
        let mut deleted = facts(true);
        deleted.deleted = true;
        let mut draft = facts(true);
        draft.draft = true;
        for facts in [read, own, seen_before, archived, deleted, draft] {
            assert!(!ingest_is_news(&facts), "{facts:?}");
        }
    }

    #[test]
    fn a_first_sync_announces_recent_mail_and_not_the_archive() {
        let mut recent = facts(false);
        assert!(ingest_is_news(&recent), "this morning's mail is news even on the first fill");

        recent.sent_at = ts(recent.now.as_second() - NEWS_MAX_AGE_SECS - 1);
        assert!(!ingest_is_news(&recent), "a first fill must not announce the archive");

        let mut known_old = facts(true);
        known_old.sent_at = ts(known_old.now.as_second() - 400 * 24 * 60 * 60);
        assert!(
            ingest_is_news(&known_old),
            "a delayed message on a mailbox already syncing just arrived"
        );
    }

    #[test]
    fn gmail_all_mail_is_the_inbox_only_when_it_carries_the_label() {
        assert!(in_inbox(MailboxRole::Inbox, &[]));
        assert!(in_inbox(MailboxRole::All, &[String::from("\\Inbox")]));
        assert!(!in_inbox(MailboxRole::All, &[String::from("Travel")]));
        assert!(!in_inbox(MailboxRole::Sent, &[String::from("\\Inbox")]));
        assert!(!in_inbox(MailboxRole::Spam, &[]));
    }

    #[test]
    fn what_a_model_files_is_news_only_while_it_is_unread_in_the_inbox() {
        let news =
            FiledFacts { unread: true, in_inbox: true, deleted: false, draft: false, own: false };
        assert!(filed_is_news(&news));
        assert!(!filed_is_news(&FiledFacts { unread: false, ..news }), "already read");
        assert!(!filed_is_news(&FiledFacts { deleted: true, ..news }), "deleted");
        assert!(!filed_is_news(&FiledFacts { draft: true, ..news }), "a draft");
        assert!(!filed_is_news(&FiledFacts { own: true, ..news }), "the account's own");
        assert!(!filed_is_news(&FiledFacts { in_inbox: false, ..news }), "filtered past the inbox");
    }

    #[test]
    fn one_email_names_its_sender_and_several_are_one_line() {
        let one = new_mail_notice("acct", &[mail("m1", "Ada Lovelace", "The proof")], 1).unwrap();
        assert_eq!(one.title, "Ada Lovelace");
        assert_eq!(one.body.as_deref(), Some("The proof"));
        assert_eq!(one.key.as_deref(), Some("mail:m1"));
        assert!(matches!(one.reach, Reach::User));

        let many = new_mail_notice(
            "acct",
            &[mail("m1", "Ada", "One"), mail("m2", "Grace", "Two"), mail("m3", "Edsger", "Three")],
            3,
        )
        .unwrap();
        assert_eq!(many.title, "3 new emails");
        assert_eq!(many.key.as_deref(), Some("mail-new:acct:m1"), "one line per batch");
        assert!(many.body.unwrap().contains("Ada: One"));
        assert!(new_mail_notice("acct", &[], 0).is_none());
    }

    #[test]
    fn one_email_shows_its_first_words_under_the_subject() {
        let mut with_body = mail("m1", "Ada Lovelace", "The proof");
        with_body.snippet = "  Here is the second half, with the lemma you asked about.  ".into();
        let notice = new_mail_notice("acct", &[with_body.clone()], 1).unwrap();
        assert_eq!(
            notice.body.as_deref(),
            Some("The proof\nHere is the second half, with the lemma you asked about.")
        );

        let mut long = with_body.clone();
        long.snippet = "word ".repeat(100);
        let body = new_mail_notice("acct", &[long], 1).unwrap().body.unwrap();
        let (_, shown) = body.split_once('\n').unwrap();
        assert!(shown.chars().count() <= SNIPPET_CHARS + 1, "cut short: {shown}");

        let mut same = with_body;
        same.snippet = "the proof".into();
        let notice = new_mail_notice("acct", &[same], 1).unwrap();
        assert_eq!(notice.body.as_deref(), Some("The proof"), "not said twice");

        let mut untitled = mail("m2", "Grace", "");
        untitled.snippet = "Are you free at four?".into();
        let notice = new_mail_notice("acct", &[untitled], 1).unwrap();
        assert_eq!(notice.body.as_deref(), Some("(no subject)\nAre you free at four?"));
    }

    #[test]
    fn a_batch_counts_the_mail_it_did_not_keep() {
        let notice = new_mail_notice("acct", &[mail("m1", "Ada", "One")], 50).unwrap();
        assert_eq!(notice.title, "50 new emails");
    }

    #[test]
    fn a_blank_sender_still_reads_as_mail() {
        let notice = new_mail_notice("acct", &[mail("m1", "  ", "")], 1).unwrap();
        assert_eq!(notice.title, "New email");
        assert_eq!(notice.body.as_deref(), Some("(no subject)"));
    }

    fn invite(method: InviteMethod) -> Invite {
        use jatayu_core::mail::{Address, AttendeeResponse, InviteAttendee};
        Invite {
            uid: "abc@example.com".into(),
            method,
            summary: " Design sync ".into(),
            start: ts(1_800_000_000),
            end: ts(1_800_001_800),
            all_day: false,
            location: Some("  ".into()),
            organizer: Address::new("", "ada@example.com"),
            attendees: vec![
                InviteAttendee {
                    address: Address::new("Grace Hopper", "grace@example.com"),
                    response: AttendeeResponse::Accepted,
                },
                InviteAttendee {
                    address: Address::new("", "me@example.com"),
                    response: AttendeeResponse::NeedsAction,
                },
            ],
            my_response: Some(AttendeeResponse::NeedsAction),
            recurrence: None,
        }
    }

    #[test]
    fn one_email_carries_itself_for_the_panel_and_says_the_same_as_before() {
        let mut one = mail("m1", "Ada Lovelace", " The proof ");
        one.thread_id = "t1".into();
        one.from_address = "ada@example.com".into();
        one.snippet = "  Here is the lemma.  ".into();
        one.date = ts(1_700_000_000);
        one.to_address = Some("hari+maths@example.com".into());
        one.attachments = 2;
        one.invite = invite_notice(&invite(InviteMethod::Request));

        let notice = new_mail_notice("acct", std::slice::from_ref(&one), 1).unwrap();
        assert_eq!(notice.title, "Ada Lovelace", "the notification's own words are unchanged");
        assert_eq!(notice.body.as_deref(), Some("The proof\nHere is the lemma."));
        assert_eq!(notice.key.as_deref(), Some("mail:m1"));
        let Some(NoticeCard::Mail(card)) = notice.card.clone() else {
            panic!("no card: {notice:?}")
        };
        assert_eq!(
            *card,
            MailNotice {
                account_id: "acct".into(),
                message_id: "m1".into(),
                thread_id: "t1".into(),
                from_name: "Ada Lovelace".into(),
                from_address: "ada@example.com".into(),
                subject: "The proof".into(),
                snippet: "Here is the lemma.".into(),
                date: ts(1_700_000_000),
                to_address: Some("hari+maths@example.com".into()),
                attachments: 2,
                invite: one.invite.clone(),
            }
        );

        one.account_id = "own-account".into();
        let notice = new_mail_notice("acct", &[one], 1).unwrap();
        let Some(NoticeCard::Mail(card)) = notice.card else { panic!("no card") };
        assert_eq!(card.account_id, "own-account", "the message's own account wins");
    }

    #[test]
    fn several_emails_are_a_line_and_no_card() {
        let many =
            new_mail_notice("acct", &[mail("m1", "Ada", "One"), mail("m2", "Grace", "Two")], 2)
                .unwrap();
        assert!(many.card.is_none(), "{many:?}");
        let counted = new_mail_notice("acct", &[mail("m1", "Ada", "One")], 5).unwrap();
        assert!(counted.card.is_none(), "one kept of five is still a batch");
    }

    #[test]
    fn only_an_invitation_that_asks_is_carried() {
        use jatayu_core::mail::AttendeeResponse;
        let asked = invite_notice(&invite(InviteMethod::Request)).unwrap();
        assert_eq!(asked.summary, "Design sync");
        assert_eq!(asked.organizer, "ada@example.com", "the address, where there is no name");
        assert_eq!(asked.location, None, "a blank place is no place");
        assert_eq!(asked.start, Some(ts(1_800_000_000)));
        assert_eq!(asked.attendees.len(), 2);
        assert_eq!(asked.attendees[0].name, "Grace Hopper");
        assert_eq!(asked.attendees[0].response, Some(AttendeeResponse::Accepted));
        assert_eq!(asked.attendees[1].name, "me@example.com");
        assert_eq!(asked.my_response, Some(AttendeeResponse::NeedsAction));
        for method in [InviteMethod::Cancel, InviteMethod::Reply, InviteMethod::Counter] {
            assert!(invite_notice(&invite(method)).is_none(), "{method:?}");
        }
    }

    fn message(to: &[&str], cc: &[&str]) -> Message {
        use jatayu_core::id::{AccountId, PackId, ThreadId};
        use jatayu_core::mail::{Address, CategorySource, MessageFlags};
        let account_id = AccountId::new();
        Message {
            id: MailMessageId::new(),
            account_id,
            thread_id: ThreadId::new(),
            message_id_header: "<m@example.com>".into(),
            date: ts(1_700_000_000),
            from: Address::new("Ada Lovelace", " ada@example.com "),
            to: to.iter().map(|a| Address::new("", *a)).collect(),
            cc: cc.iter().map(|a| Address::new("", *a)).collect(),
            bcc: Vec::new(),
            reply_to: Vec::new(),
            subject: "The proof".into(),
            snippet: "Here it is".into(),
            flags: MessageFlags::default(),
            labels: Vec::new(),
            has_attachments: true,
            size: 0,
            category: None,
            category_source: CategorySource::Rules,
            pack: jatayu_core::packstore::PackRef {
                account: account_id.to_string(),
                pack: PackId::new(),
                offset: 0,
                len: 0,
            },
            gmail: None,
            invite: Some(invite(InviteMethod::Request)),
            unsubscribe: None,
        }
    }

    #[test]
    fn a_message_announced_says_who_where_and_when() {
        let own = HashSet::from(["me@example.com".to_string()]);
        let msg = message(&["me@example.com"], &[]);
        let new = NewMail::from_message(&msg, &own);
        assert_eq!(new.message_id, msg.id.to_string());
        assert_eq!(new.thread_id, msg.thread_id.to_string());
        assert_eq!(new.account_id, msg.account_id.to_string());
        assert_eq!(new.from, "Ada Lovelace");
        assert_eq!(new.from_address, "ada@example.com");
        assert_eq!(new.snippet, "Here it is");
        assert_eq!(new.date, ts(1_700_000_000));
        assert_eq!(new.to_address, None, "one address: nothing to tell apart");
        assert_eq!(new.attachments, 1, "at least one, until the body is counted");
        assert_eq!(new.invite.map(|i| i.summary), Some("Design sync".to_string()));
    }

    #[test]
    fn which_address_mail_came_to_is_said_only_where_there_are_several() {
        let one = HashSet::from(["hari@gmail.com".to_string()]);
        let several = HashSet::from(["hari@gmail.com".to_string(), "me@work.com".to_string()]);
        let msg = message(&["team@work.com"], &["H.ari+shop@gmail.com"]);
        assert_eq!(came_to(&msg, &one), None);
        assert_eq!(came_to(&msg, &several).as_deref(), Some("H.ari+shop@gmail.com"));
        assert_eq!(came_to(&message(&["list@example.com"], &[]), &several), None, "a Bcc");
        let same_mailbox =
            HashSet::from(["hari@gmail.com".to_string(), "h.ari@googlemail.com".to_string()]);
        assert_eq!(came_to(&msg, &same_mailbox), None, "two spellings of one mailbox");
    }

    #[test]
    fn only_attached_files_are_counted() {
        use jatayu_core::mail::PartRef;
        let part = |filename: Option<&str>, mime: &str, attached: bool| PartRef {
            cid: None,
            filename: filename.map(str::to_string),
            mime_type: mime.into(),
            size: 10,
            blob: None,
            attached,
        };
        let body = Body {
            message_id: MailMessageId::new(),
            html_sanitised: String::new(),
            text: String::new(),
            quoted_ranges: Vec::new(),
            signature_range: None,
            parts: vec![
                part(Some("plan.pdf"), "application/pdf", true),
                part(Some("photo.jpg"), "image/jpeg", true),
                part(None, "text/plain", false),
                part(None, "application/pgp-signature", true),
            ],
            remote_images: Vec::new(),
        };
        assert_eq!(attachment_count(&body), 2);
    }

    fn fresh(uid: &str, start: i64, end: i64) -> FreshEvent {
        FreshEvent {
            uid: uid.into(),
            identity: uid.into(),
            title: format!("Event {uid}"),
            start: ts(start),
            end: ts(end),
            local_date: ts(start).to_zoned(jiff::tz::TimeZone::UTC).date(),
            all_day: false,
            cancelled: false,
            own: false,
        }
    }

    #[test]
    fn a_sync_announces_what_is_new_and_soon_and_not_the_users_own() {
        let now = ts(1_700_000_000);
        let soon = fresh("soon", now.as_second() + 3_600, now.as_second() + 7_200);
        let far = fresh(
            "far",
            now.as_second() + FRESH_HORIZON_SECS + 86_400,
            now.as_second() + FRESH_HORIZON_SECS + 90_000,
        );
        let old = fresh("old", now.as_second() - 86_400, now.as_second() - 80_000);
        let mut cancelled = fresh("off", now.as_second() + 3_600, now.as_second() + 7_200);
        cancelled.cancelled = true;
        let known = fresh("known", now.as_second() + 3_600, now.as_second() + 7_200);
        let mut mine = fresh("mine", now.as_second() + 3_600, now.as_second() + 7_200);
        mine.own = true;
        let events = vec![soon.clone(), far, old, cancelled, known.clone(), mine];

        let before = HashSet::from([known.uid.clone()]);
        let selected = select_fresh(&before, &events, now);
        assert_eq!(selected.len(), 1);
        assert_eq!(selected[0].uid, "soon");
    }

    #[test]
    fn a_moved_feed_or_caldav_event_keeps_its_identity() {
        let url = CalendarOrigin::Url { url: "https://example.com/a.ics".into() };
        let caldav = CalendarOrigin::Account {
            account_id: AccountId::new(),
            remote_id: "/cal/".into(),
            remote_name: "Work".into(),
            source: AccountCalendarSource::CalDav,
        };
        let google = CalendarOrigin::Account {
            account_id: AccountId::new(),
            remote_id: "primary".into(),
            remote_name: "Work".into(),
            source: AccountCalendarSource::Google,
        };
        assert_eq!(
            event_identity(&url, "abc@example.com@2026-10-23T10:00:00"),
            event_identity(&url, "abc@example.com@2026-10-23T11:00:00"),
        );
        assert_eq!(event_identity(&url, "abc@example.com@2026-10-23T10:00:00"), "abc@example.com");
        assert_eq!(
            event_identity(&caldav, "/cal/x.ics#2026-10-23 10:00:00 UTC"),
            event_identity(&caldav, "/cal/x.ics#2026-10-23 11:00:00 UTC"),
        );
        assert_eq!(event_identity(&google, "abc_20261023T100000Z"), "abc_20261023T100000Z");

        let now = ts(1_700_000_000);
        let mut moved = fresh("abc@11:00", now.as_second() + 3_600, now.as_second() + 7_200);
        moved.identity = "abc".into();
        assert!(select_fresh(&HashSet::from(["abc".to_string()]), &[moved], now).is_empty());
    }

    #[test]
    fn an_all_day_event_is_labelled_with_its_own_day() {
        // Midnight UTC on Friday is Thursday evening west of Greenwich;
        // the label must still say Friday.
        let mut holiday = fresh("day", 1_792_713_600, 1_792_800_000);
        holiday.all_day = true;
        holiday.local_date = jiff::civil::date(2026, 10, 23);
        assert_eq!(when_label(&holiday, &TimeZone::system()), "Fri 23 Oct, all day");
    }

    #[test]
    fn more_than_a_few_new_events_collapse_into_one_notification() {
        let now = ts(1_700_000_000);
        let events: Vec<_> = (0..4)
            .map(|i| fresh(&format!("e{i}"), now.as_second() + i, now.as_second() + 60))
            .collect();
        let notices = fresh_notices("cal", "Work", &events, &TimeZone::system());
        assert_eq!(notices.len(), 1);
        assert_eq!(notices[0].title, "4 new events on Work");
        assert_eq!(notices[0].key.as_deref(), Some("calendar-new:cal"));

        let one = fresh_notices("cal", "Work", &events[..1], &TimeZone::system());
        assert_eq!(one.len(), 1);
        assert_eq!(one[0].title, "Event e0");
        assert_eq!(one[0].key.as_deref(), Some("event-new:cal:e0"));
        assert!(one[0].body.as_deref().unwrap().contains("Work"));
    }

    fn reminding(uid: &str, start: Timestamp, at: &[i32]) -> ReminderEvent {
        ReminderEvent {
            calendar_id: CalendarId::new(),
            uid: uid.into(),
            title: "Design sync".into(),
            location: String::new(),
            start,
            end: ts(start.as_second() + 30 * 60),
            local_date: start.to_zoned(TimeZone::UTC).date(),
            all_day: false,
            cancelled: false,
            at: at.to_vec(),
        }
    }

    #[test]
    fn an_alert_is_due_from_its_moment_until_just_after_the_start() {
        let now = ts(1_700_000_000);
        let soon = reminding("soon", ts(now.as_second() + 5 * 60), &[10]);
        let later = reminding("later", ts(now.as_second() + 11 * 60), &[10]);
        let begun = reminding("begun", ts(now.as_second() - 3 * 60), &[10]);
        let mut cancelled = soon.clone();
        cancelled.uid = "off".into();
        cancelled.cancelled = true;

        let due = due_reminders(&[soon, later, begun, cancelled], now);
        assert_eq!(due.len(), 1, "{due:?}");
        assert_eq!(due[0].event.uid, "soon");
        assert_eq!(due[0].at, ts(now.as_second() - 5 * 60));
    }

    /// A restart, or the first sync to give a week of events their alerts,
    /// announces only what came round in the last quarter of an hour -- not
    /// every day-before alert already passed for tomorrow's meetings.
    #[test]
    fn an_alert_long_past_is_not_announced_late() {
        let now = ts(1_700_000_000);
        let tomorrow = reminding("t", ts(now.as_second() + 20 * 60 * 60), &[24 * 60]);
        let within = reminding("w", ts(now.as_second() + 50 * 60), &[60, 15]);
        let due = due_reminders(&[tomorrow, within], now);
        assert_eq!(due.len(), 1, "{due:?}");
        assert_eq!(due[0].event.uid, "w");
        assert_eq!(due[0].at, ts(now.as_second() - 10 * 60), "the hour's alert, ten minutes late");
    }

    /// Apple's "on the day, at 9 AM": nine hours into an all-day event.
    #[test]
    fn an_all_day_alert_during_its_day_is_due_then() {
        let now = ts(1_700_000_000);
        let mut day = reminding("d", ts(now.as_second() - 9 * 60 * 60 + 60), &[-9 * 60]);
        day.all_day = true;
        day.end = ts(day.start.as_second() + 24 * 60 * 60);
        assert!(due_reminders(std::slice::from_ref(&day), now).is_empty(), "a minute early");
        let due = due_reminders(&[day], ts(now.as_second() + 60));
        assert_eq!(due.len(), 1);
    }

    #[test]
    fn the_notice_says_how_long_is_left_in_words_that_fit() {
        let zone = TimeZone::UTC;
        // 2023-11-14 22:13:20 UTC.
        let now = ts(1_700_000_000);
        let say = |start: i64| {
            reminder_notice(&reminding("e", ts(now.as_second() + start), &[]), now, &zone)
                .body
                .unwrap()
        };
        assert_eq!(say(30), "Starting now");
        assert_eq!(say(75), "Starts in 1 minute");
        assert_eq!(say(4 * 60 + 59), "Starts in 5 minutes");
        assert_eq!(say(90 * 60), "Starts at 11:43 pm");
        assert_eq!(say(3 * 60 * 60), "Tomorrow at 1:13 am");
        assert_eq!(say(3 * 24 * 60 * 60), "Fri 17 Nov at 10:13 pm");
        // Across midnight, within the hour: minutes, not tomorrow.
        let late = ts(1_700_006_100); // 2023-11-14 23:55:00 UTC.
        let soon = reminding("e", ts(late.as_second() + 7 * 60), &[]);
        assert_eq!(
            reminder_notice(&soon, late, &zone).body.as_deref(),
            Some("Starts in 7 minutes")
        );
        let later = reminding("e", ts(late.as_second() + 70 * 60), &[]);
        assert_eq!(
            reminder_notice(&later, late, &zone).body.as_deref(),
            Some("Tomorrow at 1:05 am")
        );

        let mut event = reminding("e", ts(now.as_second() + 5 * 60), &[]);
        event.location = "Room 4".into();
        let notice = reminder_notice(&event, now, &zone);
        assert_eq!(notice.title, "Design sync");
        assert_eq!(notice.body.as_deref(), Some("Starts in 5 minutes \u{b7} Room 4"));
        assert!(matches!(notice.reach, Reach::User));

        event.all_day = true;
        event.start = ts(now.as_second() + 2 * 60 * 60);
        event.local_date = jiff::civil::date(2023, 11, 15);
        assert_eq!(
            reminder_notice(&event, now, &zone).body.as_deref(),
            Some("Tomorrow \u{b7} Room 4")
        );
    }

    #[derive(Clone, Default)]
    struct TestSink {
        notifications: Arc<Mutex<Vec<Notification>>>,
    }

    impl EventSink for TestSink {
        fn notify(&self, notification: Notification) {
            self.notifications.lock().unwrap().push(notification);
        }
    }

    fn env() -> (Arc<Service>, Arc<Vault>, tempfile::TempDir) {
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
        let svc = Arc::new(Service::new());
        let vault = svc.set(vault);
        (svc, vault, dir)
    }

    fn account_calendar(vault: &Vault, name: &str) -> Calendar {
        let mut calendar = Calendar::subscribed(name, "https://example.com/work.ics");
        calendar.origin = CalendarOrigin::Account {
            account_id: AccountId::new(),
            remote_id: "primary".into(),
            remote_name: name.into(),
            source: AccountCalendarSource::Google,
        };
        vault.save_calendar(&calendar).unwrap();
        calendar
    }

    fn event_at(calendar_id: CalendarId, title: &str, offset_secs: i64, all_day: bool) -> Event {
        let now = Timestamp::now();
        let start = Timestamp::from_second(now.as_second() + offset_secs).unwrap();
        let end = Timestamp::from_second(start.as_second() + if all_day { 86_400 } else { 1_800 })
            .unwrap();
        let day = |at: Timestamp| at.to_zoned(jiff::tz::TimeZone::system()).date();
        Event {
            id: EventId::new(),
            calendar_id,
            uid: format!("{title}-{offset_secs}"),
            title: title.into(),
            description: String::new(),
            location: String::new(),
            start,
            end,
            local_date: day(start),
            end_date: day(end),
            tz: "UTC".into(),
            all_day,
            status: EventStatus::Confirmed,
            organizer: String::new(),
            attendees: Vec::new(),
            guests: Vec::new(),
            url: String::new(),
            busy: true,
            series: None,
            own: None,
            alerts: None,
            updated_at: now,
        }
    }

    fn seed(vault: &Vault, calendar_id: CalendarId, event: &Event) {
        vault
            .sync_account_calendar(
                calendar_id,
                std::slice::from_ref(event),
                &[],
                AccountSyncCursor::default(),
            )
            .unwrap();
    }

    /// The calendar of a reminder about to go out, or of a meeting about to
    /// start, is checked first; one whose reminder is a while off, or that
    /// was called off, is not.
    #[test]
    fn the_calendar_of_a_reminder_about_to_go_out_is_checked_first() {
        let (svc, vault, _dir) = env();
        let work = account_calendar(&vault, "Work");
        let home = account_calendar(&vault, "Home");
        let gone = account_calendar(&vault, "Gone");
        let standup = account_calendar(&vault, "Stand-up");
        // The default reminder is ten minutes before.
        seed(&vault, work.id, &event_at(work.id, "Design sync", 11 * 60, false));
        seed(&vault, home.id, &event_at(home.id, "Dinner", 60 * 60, false));
        let mut called_off = event_at(gone.id, "Called off", 11 * 60, false);
        called_off.status = EventStatus::Cancelled;
        seed(&vault, gone.id, &called_off);
        seed(&vault, standup.id, &event_at(standup.id, "Stand-up", 2 * 60, false));

        tick_calendars(&svc, &vault);
        let soon = svc.calendars_alerting_soon(svc.now());
        assert_eq!(soon, std::collections::HashSet::from([work.id, standup.id]));
    }

    #[test]
    fn a_timed_event_starting_soon_is_reminded_once() {
        let (svc, vault, _dir) = env();
        let sink = TestSink::default();
        svc.set_events(Arc::new(sink.clone()));
        let calendar = account_calendar(&vault, "Work");
        let soon = event_at(calendar.id, "Design sync", 5 * 60, false);
        let later = event_at(calendar.id, "Next week", 7 * 24 * 60 * 60, false);
        let all_day = event_at(calendar.id, "Holiday", 0, true);
        seed(&vault, calendar.id, &soon);
        seed(&vault, calendar.id, &later);
        seed(&vault, calendar.id, &all_day);

        tick_calendars(&svc, &vault);
        tick_calendars(&svc, &vault);

        let notices = sink.notifications.lock().unwrap();
        assert_eq!(
            notices.len(),
            1,
            "once, and not for the all-day event or the one a week away: {notices:?}"
        );
        assert_eq!(notices[0].title, "Design sync");
        assert!(matches!(notices[0].reach, Reach::User));
        assert_eq!(
            notices[0].key.as_deref(),
            Some(format!("event-soon:{}:{}", calendar.id, soon.uid).as_str())
        );
    }

    #[test]
    fn a_hidden_calendar_is_not_reminded() {
        let (svc, vault, _dir) = env();
        let sink = TestSink::default();
        svc.set_events(Arc::new(sink.clone()));
        let mut calendar = account_calendar(&vault, "Work");
        calendar.visible = false;
        vault.save_calendar(&calendar).unwrap();
        seed(&vault, calendar.id, &event_at(calendar.id, "Design sync", 60, false));

        tick_calendars(&svc, &vault);

        assert!(sink.notifications.lock().unwrap().is_empty());
    }

    fn remind_events(vault: &Vault, events: jatayu_core::EventReminders) {
        let mut settings = vault.agent_settings().unwrap();
        settings.reminders.events = events;
        vault.save_agent_settings(&settings).unwrap();
    }

    /// The calendar said twenty minutes: that is when it is said, and the
    /// default's ten is not added to it.
    #[test]
    fn an_event_with_its_own_alert_is_reminded_then_and_not_at_the_default() {
        let (svc, vault, _dir) = env();
        let sink = TestSink::default();
        svc.set_events(Arc::new(sink.clone()));
        let calendar = account_calendar(&vault, "Work");
        let mut own = event_at(calendar.id, "Board", 15 * 60, false);
        own.alerts = Some(vec![20]);
        let plain = event_at(calendar.id, "Lunch", 15 * 60, false);
        seed(&vault, calendar.id, &own);
        seed(&vault, calendar.id, &plain);

        tick_calendars(&svc, &vault);

        let notices = sink.notifications.lock().unwrap();
        assert_eq!(notices.len(), 1, "{notices:?}");
        assert_eq!(notices[0].title, "Board");
        assert_eq!(notices[0].body.as_deref(), Some("Starts in 15 minutes"));
    }

    #[test]
    fn the_default_is_the_settings_and_own_alerts_can_be_ignored() {
        let (svc, vault, _dir) = env();
        let sink = TestSink::default();
        svc.set_events(Arc::new(sink.clone()));
        let calendar = account_calendar(&vault, "Work");
        let mut own = event_at(calendar.id, "Board", 25 * 60, false);
        own.alerts = Some(vec![30]);
        seed(&vault, calendar.id, &own);
        seed(&vault, calendar.id, &event_at(calendar.id, "Lunch", 25 * 60, false));
        remind_events(&vault, jatayu_core::EventReminders { own: false, minutes: Some(30) });

        tick_calendars(&svc, &vault);
        assert_eq!(sink.notifications.lock().unwrap().len(), 2, "both, at the default's 30");

        let (svc, vault, _dir) = env();
        let sink = TestSink::default();
        svc.set_events(Arc::new(sink.clone()));
        let calendar = account_calendar(&vault, "Work");
        let mut own = event_at(calendar.id, "Board", 5 * 60, false);
        own.alerts = Some(vec![10]);
        seed(&vault, calendar.id, &own);
        seed(&vault, calendar.id, &event_at(calendar.id, "Lunch", 5 * 60, false));
        remind_events(&vault, jatayu_core::EventReminders { own: true, minutes: None });

        tick_calendars(&svc, &vault);
        let notices = sink.notifications.lock().unwrap();
        assert_eq!(notices.len(), 1, "no default: only the one with its own alert");
        assert_eq!(notices[0].title, "Board");
    }

    #[test]
    fn an_all_day_event_is_reminded_only_at_its_own_alert() {
        let (svc, vault, _dir) = env();
        let sink = TestSink::default();
        svc.set_events(Arc::new(sink.clone()));
        let calendar = account_calendar(&vault, "Work");
        // Its day began nine hours and five minutes ago; its 9 AM alert was
        // five minutes ago.
        let began = -(9 * 60 * 60 + 5 * 60);
        let mut flight = event_at(calendar.id, "Flight", began, true);
        flight.alerts = Some(vec![-9 * 60]);
        seed(&vault, calendar.id, &flight);
        seed(&vault, calendar.id, &event_at(calendar.id, "Holiday", began, true));

        tick_calendars(&svc, &vault);

        let notices = sink.notifications.lock().unwrap();
        assert_eq!(notices.len(), 1, "{notices:?}");
        assert_eq!(notices[0].title, "Flight");
    }

    /// "No alert" from its calendar is kept: the default is for an event
    /// whose calendar said nothing.
    #[test]
    fn an_event_whose_calendar_says_no_alert_gets_no_default() {
        let (svc, vault, _dir) = env();
        let sink = TestSink::default();
        svc.set_events(Arc::new(sink.clone()));
        let calendar = account_calendar(&vault, "Work");
        let mut off = event_at(calendar.id, "Quiet", 5 * 60, false);
        off.alerts = Some(Vec::new());
        seed(&vault, calendar.id, &off);

        tick_calendars(&svc, &vault);

        assert!(sink.notifications.lock().unwrap().is_empty());
    }

    /// The ten-minute reminder went out; the default is then made fifteen.
    /// The meeting is not announced again for a moment already passed.
    #[test]
    fn a_changed_alert_does_not_announce_the_same_meeting_twice() {
        let (svc, vault, _dir) = env();
        let sink = TestSink::default();
        svc.set_events(Arc::new(sink.clone()));
        let calendar = account_calendar(&vault, "Work");
        seed(&vault, calendar.id, &event_at(calendar.id, "Design sync", 5 * 60, false));

        tick_calendars(&svc, &vault);
        remind_events(&vault, jatayu_core::EventReminders { own: true, minutes: Some(15) });
        tick_calendars(&svc, &vault);

        assert_eq!(sink.notifications.lock().unwrap().len(), 1);
    }

    /// Google keeps an event's id when it moves: a reminder sent for the old
    /// time says nothing about the new one.
    #[test]
    fn a_meeting_moved_after_its_reminder_is_reminded_again() {
        let (svc, vault, _dir) = env();
        let sink = TestSink::default();
        svc.set_events(Arc::new(sink.clone()));
        let calendar = account_calendar(&vault, "Work");
        let mut event = event_at(calendar.id, "Design sync", 5 * 60, false);
        seed(&vault, calendar.id, &event);
        tick_calendars(&svc, &vault);

        event.start = Timestamp::from_second(event.start.as_second() + 2 * 60).unwrap();
        event.end = Timestamp::from_second(event.end.as_second() + 2 * 60).unwrap();
        seed(&vault, calendar.id, &event);
        tick_calendars(&svc, &vault);

        let notices = sink.notifications.lock().unwrap();
        assert_eq!(notices.len(), 2, "{notices:?}");
        assert_eq!(notices[1].body.as_deref(), Some("Starts in 7 minutes"));
    }

    #[test]
    fn more_reminders_at_once_than_the_stack_holds_are_one_notice() {
        let (svc, vault, _dir) = env();
        let sink = TestSink::default();
        svc.set_events(Arc::new(sink.clone()));
        let calendar = account_calendar(&vault, "Work");
        for (i, title) in ["One", "Two", "Three", "Four"].iter().enumerate() {
            seed(&vault, calendar.id, &event_at(calendar.id, title, (4 + i as i64) * 60, false));
        }

        tick_calendars(&svc, &vault);

        let notices = sink.notifications.lock().unwrap();
        assert_eq!(notices.len(), 1, "{notices:?}");
        assert_eq!(notices[0].title, "4 events coming up");
        assert!(notices[0].body.as_deref().unwrap().ends_with("and 1 more"), "{notices:?}");
    }

    #[test]
    fn a_new_event_on_a_calendar_already_synced_is_announced() {
        let (svc, vault, _dir) = env();
        let sink = TestSink::default();
        svc.set_events(Arc::new(sink.clone()));
        let calendar = account_calendar(&vault, "Work");
        let event = event_at(calendar.id, "Dentist", 2 * 24 * 60 * 60, false);
        seed(&vault, calendar.id, &event);

        announce_fresh_events(&svc, &vault, &calendar, &HashSet::new());
        let mut before = HashSet::new();
        before.insert(event.uid.clone());
        announce_fresh_events(&svc, &vault, &calendar, &before);

        let notices = sink.notifications.lock().unwrap();
        assert_eq!(notices.len(), 1, "{notices:?}");
        assert_eq!(notices[0].title, "Dentist");
        assert!(matches!(notices[0].reach, Reach::User));
        assert_eq!(
            notices[0].key.as_deref(),
            Some(format!("event-new:{}:{}", calendar.id, event.uid).as_str())
        );
    }
}
