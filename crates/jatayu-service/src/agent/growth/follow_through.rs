//! Feedback material on whether what the person said they would do happens:
//! the promises the nightly writing review found
//! ([`jatayu_core::agent::growth::Promise`]) and whether each was followed up
//! (a later message of theirs in the thread), next steps the meetings' notes
//! gave them that are still open, replies they have owed for more than three
//! days, delegated projects with no check-in lately, and who starts the
//! conversations with the people they write to most.
//!
//! Gathering is code and runs once a night, so every scan is bounded: a few
//! pages of threads, a few score of threads opened, the last week of
//! meetings. Mail is read only from the accounts the assistant may read on
//! the run's model (`crate::brief::readable_mail_accounts`). Each part is a
//! pure function over plain values, and the vault reads that feed them are the
//! thin part.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::fmt::Write as _;

use jatayu_core::Vault;
use jatayu_core::account::Account;
use jatayu_core::agent::growth::{GrowthSource, WritingChannel};
use jatayu_core::id::{AccountId, MailboxId};
use jatayu_core::llm::ModelTier;
use jatayu_core::mail::categorize::looks_like_notification_sender;
use jatayu_core::mail::{Category, MailboxRole, Thread};
use jatayu_core::meeting::identify::parse_attendee;
use jatayu_core::meeting::people::Owner;
use jatayu_core::meeting::steps::{assigned_to_owner, next_steps};
use jatayu_core::store::mail::ThreadFilter;
use jatayu_core::store::meetings::RecordingQuery;
use jatayu_core::store::tasks::{TaskQuery, TaskSort};
use jatayu_core::task::TaskStatus;
use jiff::civil::Date;
use jiff::tz::TimeZone;
use jiff::{SignedDuration, Timestamp, Zoned};

use super::one_line;
use crate::mail::address::{is_own, own_mailboxes};
use crate::mail::judge::Judge;

/// A promise is looked at while it is this young, in days, or while its due
/// date is from this far back to [`PROMISE_AHEAD_DAYS`] ahead.
const PROMISE_DAYS: i64 = 3;
const PROMISE_AHEAD_DAYS: i64 = 7;
/// How far back meetings' next steps are read, in days.
const MEETING_DAYS: i64 = 7;
/// A reply owed is raised once it has waited more than this many days.
const OWED_DAYS: i64 = 3;
/// A delegated project is quiet after this many days with nothing on it.
const QUIET_DAYS: i64 = 14;
/// How far back threads are read for who starts them.
const REACH_WINDOW_DAYS: i64 = 90;

/// What each part lists at most.
const PROMISES_SHOWN: usize = 5;
const STEPS_SHOWN: usize = 5;
const OWED_SHOWN: usize = 5;
const DELEGATED_SHOWN: usize = 3;
const REACH_SHOWN: usize = 6;
/// Fewest threads with somebody before they are counted as somebody the
/// person writes to: two threads say nothing about who starts them.
const REACH_MIN_THREADS: usize = 3;
/// Most people one thread may be with: a thread of ten is a list, not a
/// correspondent.
const REACH_MAX_OTHERS: usize = 3;

/// Threads listed per page, pages read per mailbox, and the most threads
/// opened (their messages read) in all, so that a night's scan is light.
const PAGE: u32 = 50;
const PAGES: usize = 6;
const OPENED: usize = 120;

/// Longest a promise, subject, name or step is shown, in characters.
const WHAT_CHARS: usize = 80;
const SUBJECT_CHARS: usize = 60;
const NAME_CHARS: usize = 40;

/// The follow-through block, as Markdown lines; empty when there is nothing
/// to say. `tier` is the run's model, which decides the mail it may read.
/// Blocking.
pub fn material(vault: &Vault, tier: ModelTier, now: &Zoned) -> String {
    let tz = now.time_zone().clone();
    let today = jatayu_core::agent::proactive::owner_day(now.timestamp(), &tz);
    // The sources are checked here as well as by the section that calls: a
    // switch turned off means that part is not read at all.
    let sources = vault.agent_settings().unwrap_or_default().growth.sources;
    let mail_on = sources.allows(GrowthSource::Mail);
    let meetings_on = sources.allows(GrowthSource::Meetings);
    let readable: HashSet<AccountId> = if mail_on {
        crate::brief::readable_mail_accounts(vault, tier).into_iter().collect()
    } else {
        HashSet::new()
    };
    let mail = Mail::open(vault, &readable);

    let mut parts: Vec<String> = Vec::new();
    parts.push(promises_block(vault, &mail, today, &tz, mail_on, meetings_on));
    if mail_on {
        parts.push(owed_block(vault, &mail, now.timestamp()));
    }
    if meetings_on {
        parts.push(steps_block(vault, now, &tz));
    }
    parts.push(delegated_block(vault, now.timestamp()));
    if mail_on {
        parts.push(reach_block(vault, &mail, now.timestamp()));
    }
    parts.retain(|p| !p.is_empty());
    parts.join("\n")
}

// ---- the readable mail ------------------------------------------------------

/// The accounts that may be read, each with its own addresses.
struct Mail {
    own: HashMap<AccountId, HashSet<String>>,
    accounts: Vec<Account>,
}

impl Mail {
    fn open(vault: &Vault, readable: &HashSet<AccountId>) -> Self {
        let accounts: Vec<Account> = vault
            .accounts()
            .unwrap_or_default()
            .into_iter()
            .filter(|a| readable.contains(&a.id))
            .collect();
        let own = accounts.iter().map(|a| (a.id, own_mailboxes(a))).collect();
        Mail { own, accounts }
    }

    fn accounts(&self) -> Vec<AccountId> {
        let mut ids: Vec<AccountId> = self.own.keys().copied().collect();
        ids.sort_by_key(|id| id.to_string());
        ids
    }

    /// Whether this account's mail may be read at all.
    fn readable(&self, account: AccountId) -> bool {
        self.own.contains_key(&account)
    }
}

/// `mailbox`'s threads, newest first, none snoozed, back to `since` and for
/// at most [`PAGES`] pages. A local read.
fn recent_threads(vault: &Vault, mailbox: MailboxId, since: Timestamp) -> Vec<Thread> {
    let filter = ThreadFilter { snoozed: Some(false), ..ThreadFilter::default() };
    let mut cursor: Option<String> = None;
    let mut found = Vec::new();
    for _ in 0..PAGES {
        let Ok(page) = vault.list_threads(mailbox, &filter, cursor.as_deref(), PAGE) else {
            break;
        };
        for thread in page.threads {
            if thread.last_date < since {
                return found;
            }
            found.push(thread);
        }
        match page.next_cursor {
            Some(next) => cursor = Some(next),
            None => break,
        }
    }
    found
}

/// The mailbox of `role` in `account`, if it has one.
fn mailbox_of(vault: &Vault, account: AccountId, role: MailboxRole) -> Option<MailboxId> {
    vault.mailboxes(account).ok()?.into_iter().find(|m| m.role == role).map(|m| m.id)
}

fn days_ago(now: Timestamp, days: i64) -> Timestamp {
    now - SignedDuration::from_hours(24 * days)
}

/// Whole days from `since` to `now`, never fewer than none.
fn whole_days(since: Timestamp, now: Timestamp) -> i64 {
    now.duration_since(since).as_hours().max(0) / 24
}

fn day_words(day: Date) -> String {
    day.strftime("%a %-d %b").to_string()
}

// ---- promises ---------------------------------------------------------------

/// Where a promise stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Standing {
    /// Past its due date and nothing sent since.
    Overdue(Date),
    /// Due today and nothing sent yet.
    DueToday,
    /// Nothing seen: not due yet, or no due date, or nowhere to look.
    NoSign(Option<Date>),
    /// A later message of theirs in the thread, on this day.
    FollowedUp(Date),
}

impl Standing {
    /// Most telling first: what is late, then what is due, then the rest.
    fn rank(self) -> u8 {
        match self {
            Standing::Overdue(_) => 0,
            Standing::DueToday => 1,
            Standing::NoSign(_) => 2,
            Standing::FollowedUp(_) => 3,
        }
    }

    fn words(self) -> String {
        match self {
            Standing::Overdue(due) => format!("open, due {} (overdue)", day_words(due)),
            Standing::DueToday => "open, due today".into(),
            Standing::NoSign(Some(due)) => format!("no sign yet, due {}", day_words(due)),
            Standing::NoSign(None) => "no sign yet".into(),
            Standing::FollowedUp(day) => format!("followed up on {}", day_words(day)),
        }
    }
}

/// The first day on which the person wrote in the thread after the promise.
/// `messages` are each message's moment and whether the person sent it.
///
/// A message on a later day counts. A message on the day of the promise is
/// the promise itself, except when the promise was due that same day: then a
/// second message of theirs that day is the follow-up (the first of the day
/// is taken to be the promise's own).
fn first_follow_up(
    messages: &[(Timestamp, bool)],
    made_on: Date,
    due: Option<Date>,
    tz: &TimeZone,
) -> Option<Date> {
    let mut mine: Vec<Date> = messages
        .iter()
        .filter(|(_, mine)| *mine)
        .map(|(at, _)| at.to_zoned(tz.clone()).date())
        .collect();
    mine.sort();
    if let Some(later) = mine.iter().copied().find(|day| *day > made_on) {
        return Some(later);
    }
    if due == Some(made_on) && mine.iter().filter(|day| **day == made_on).count() >= 2 {
        return Some(made_on);
    }
    None
}

/// Where a promise stands. `checked` says whether anybody could look for a
/// follow-up at all -- a readable mail thread -- since "overdue" claims the
/// person did nothing, which cannot be said of what was never looked at.
fn standing(due: Option<Date>, followed: Option<Date>, checked: bool, today: Date) -> Standing {
    if let Some(day) = followed {
        return Standing::FollowedUp(day);
    }
    if !checked {
        return Standing::NoSign(due);
    }
    match due {
        Some(due) if due < today => Standing::Overdue(due),
        Some(due) if due == today => Standing::DueToday,
        other => Standing::NoSign(other),
    }
}

/// Whether a promise is still looked at: made in the last [`PROMISE_DAYS`]
/// days, or due from that long ago to [`PROMISE_AHEAD_DAYS`] ahead -- a
/// promise made a week ago for next week is still in the latest review and
/// still to be kept.
fn in_window(made_on: Date, due: Option<Date>, today: Date) -> bool {
    let day = |n: i64| today.checked_add(jiff::Span::new().days(n)).unwrap_or(today);
    made_on >= day(-PROMISE_DAYS)
        || due.is_some_and(|d| d >= day(-PROMISE_DAYS) && d <= day(PROMISE_AHEAD_DAYS))
}

/// Whether a promise may be shown: a mail promise only while mail is a
/// source and its account is one the assistant may read on this model (one
/// with no account recorded is left out); a meeting promise only while
/// meetings are a source.
fn may_show(
    channel: WritingChannel,
    account_readable: bool,
    mail_on: bool,
    meetings_on: bool,
) -> bool {
    match channel {
        WritingChannel::Mail => mail_on && account_readable,
        WritingChannel::Meetings => meetings_on,
        WritingChannel::Chat => true,
    }
}

/// One promise on a line.
fn promise_line(what: &str, to: Option<&str>, made_on: Date, standing: Standing) -> String {
    let who = match to.map(str::trim).filter(|t| !t.is_empty()) {
        Some(to) => format!("to {}, ", one_line(to, NAME_CHARS)),
        None => String::new(),
    };
    format!(
        "- {} ({who}said {}): {}",
        one_line(what, WHAT_CHARS),
        day_words(made_on),
        standing.words()
    )
}

fn promises_block(
    vault: &Vault,
    mail: &Mail,
    today: Date,
    tz: &TimeZone,
    mail_on: bool,
    meetings_on: bool,
) -> String {
    let Some(review) = vault.assistant_book().ok().and_then(|b| b.growth.writing) else {
        return String::new();
    };
    let mut lines: Vec<(Standing, String)> = Vec::new();
    for p in review.promises.iter().filter(|p| in_window(p.made_on, p.due, today)) {
        let readable = p.account.is_some_and(|a| mail.readable(a));
        if !may_show(p.channel, readable, mail_on, meetings_on) {
            continue;
        }
        // Only a mail promise in a readable thread can be checked.
        let followed =
            (p.channel == WritingChannel::Mail).then_some(p.thread).flatten().and_then(|id| {
                let (thread, messages) = vault.thread(id).ok()?;
                let own = mail.own.get(&thread.account_id)?;
                let sent: Vec<(Timestamp, bool)> = messages
                    .iter()
                    .filter(|m| !m.flags.draft)
                    .map(|m| (m.date, is_own(&m.from.email, own)))
                    .collect();
                Some(first_follow_up(&sent, p.made_on, p.due, tz))
            });
        let checked = followed.is_some();
        let stand = standing(p.due, followed.flatten(), checked, today);
        lines.push((stand, promise_line(&p.what, p.to.as_deref(), p.made_on, stand)));
    }
    if lines.is_empty() {
        return String::new();
    }
    lines.sort_by_key(|(stand, _)| stand.rank());
    let mut out = String::from("Promises they made, by when they said:\n");
    for (_, line) in lines.iter().take(PROMISES_SHOWN) {
        let _ = writeln!(out, "{line}");
    }
    out
}

// ---- replies owed -----------------------------------------------------------

/// A reply the person owes.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Owed {
    who: String,
    subject: String,
    since: Timestamp,
}

/// The replies waiting more than [`OWED_DAYS`] and within the follow-ups'
/// own window (`window_days`, as the Inbox's top shows them), oldest first,
/// and how many there are in all.
fn owed_in_order(mut owed: Vec<Owed>, now: Timestamp, window_days: u32) -> (Vec<Owed>, usize) {
    let oldest = days_ago(now, i64::from(window_days));
    owed.retain(|o| whole_days(o.since, now) > OWED_DAYS && o.since >= oldest);
    owed.sort_by_key(|o| o.since);
    let total = owed.len();
    (owed, total)
}

/// The model follow-ups are kept by, chosen exactly as follow-ups choose it
/// (`crate::mail::followup::pick_judge`), so that whose consent applies is
/// one rule in one place. `None` when no model is ready.
fn follow_up_judge(vault: &Vault) -> Option<Judge> {
    crate::mail::followup::pick_judge(vault).ok()
}

/// Replies owed, by the same rules the top of the Inbox follows: nothing
/// while follow-ups are off or no model is ready to keep them, only accounts
/// the judge may read, only within the follow-up window.
fn owed_block(vault: &Vault, mail: &Mail, now: Timestamp) -> String {
    let Ok(sorting) = vault.mail_sorting() else { return String::new() };
    if !sorting.follow_up.on {
        return String::new();
    }
    let Some(judge) = follow_up_judge(vault) else { return String::new() };
    let window = sorting.follow_up.window_days;
    let since = days_ago(now, i64::from(window));
    let mut owed: Vec<Owed> = Vec::new();
    for a in &mail.accounts {
        if !a.services.mail || judge.allowed(a).is_err() {
            continue;
        }
        let account = a.id;
        let Ok(Some(inbox)) = vault.mail_inbox(account) else { continue };
        let own = &mail.own[&account];
        for thread in recent_threads(vault, inbox, since) {
            let Some(f) = thread.follow_up.as_ref() else { continue };
            if f.kind != jatayu_core::mail::FollowUpKind::Reply || filed_as_bulk(&thread) {
                continue;
            }
            let who = thread
                .participants
                .iter()
                .find(|a| !is_own(&a.email, own))
                .map(|a| if a.name.trim().is_empty() { a.email.clone() } else { a.name.clone() })
                .unwrap_or_default();
            owed.push(Owed {
                who,
                subject: jatayu_core::hidden::strip_hidden(&thread.subject).into_owned(),
                since: f.since,
            });
        }
    }
    let (owed, total) = owed_in_order(owed, now, window);
    if total == 0 {
        return String::new();
    }
    let mut out = format!("Replies they owe, waiting more than {OWED_DAYS} days: {total}\n");
    for o in owed.iter().take(OWED_SHOWN) {
        let _ = writeln!(
            out,
            "- {}: \"{}\", {} days",
            one_line(&o.who, NAME_CHARS),
            one_line(&o.subject, SUBJECT_CHARS),
            whole_days(o.since, now)
        );
    }
    out
}

/// Mail sorting has filed as a newsletter or a notification: not waiting on
/// anybody, as the Inbox's own follow-ups leave it out.
fn filed_as_bulk(thread: &Thread) -> bool {
    matches!(thread.category, Some(Category::Newsletter | Category::Notification))
}

// ---- next steps from meetings -----------------------------------------------

/// The words of a title that say what it is about: lower-cased, three
/// letters or more, without the small words.
fn content_words(text: &str) -> BTreeSet<String> {
    const SMALL: [&str; 12] = [
        "the", "and", "for", "with", "that", "this", "about", "from", "your", "our", "their", "all",
    ];
    text.split(|c: char| !c.is_alphanumeric())
        .map(str::to_lowercase)
        .filter(|w| w.chars().count() >= 3 && !SMALL.contains(&w.as_str()))
        .collect()
}

/// Whether a task's title is clearly the same thing as a next step: at least
/// three quarters of the shorter one's words are in the other, and at least two
/// words in common (one word, alone, is a topic) unless both are that one word.
fn same_task(step: &str, title: &str) -> bool {
    let (a, b) = (content_words(step), content_words(title));
    let shortest = a.len().min(b.len());
    if shortest == 0 {
        return false;
    }
    let shared = a.intersection(&b).count();
    (shared >= 2 || a.len() == b.len() && shortest == 1 && shared == 1)
        && shared * 4 >= shortest * 3
}

/// A next step the person was given.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Step {
    action: String,
    meeting: String,
    day: Date,
    done: bool,
}

/// Open steps first, each group newest meeting first; the count still open.
fn steps_in_order(mut steps: Vec<Step>) -> (Vec<Step>, usize) {
    steps.sort_by(|a, b| a.done.cmp(&b.done).then(b.day.cmp(&a.day)));
    let open = steps.iter().filter(|s| !s.done).count();
    (steps, open)
}

fn step_line(s: &Step) -> String {
    format!(
        "- {} (\"{}\", {}): {}",
        one_line(&s.action, WHAT_CHARS),
        one_line(&s.meeting, SUBJECT_CHARS),
        day_words(s.day),
        if s.done { "done" } else { "open" }
    )
}

/// The profile's own owner: every address they have and the name they go by.
fn owner_of(vault: &Vault) -> Owner {
    let profile = vault.profile().unwrap_or_default();
    let name = format!("{} {}", profile.first_name.trim(), profile.last_name.trim());
    Owner { addresses: jatayu_core::brief::own_addresses(vault), name: name.trim().to_string() }
}

/// The names of everybody in a meeting but the person: the guests, as the
/// invitation names them, and the voices the transcript tells apart, each as
/// (name, address). The person is left out by address or by name, as is "You"
/// (the microphone's label when the profile has no name).
fn others_named(
    guests: &[(String, Option<String>)],
    speakers: &[(String, Option<String>)],
    owner: &Owner,
) -> Vec<String> {
    let mine = owner.name.trim().to_lowercase();
    let mut names: Vec<String> = Vec::new();
    for (name, email) in guests.iter().chain(speakers) {
        let name = name.trim();
        let is_owner = email.as_ref().is_some_and(|e| owner.addresses.contains(&e.to_lowercase()))
            || name.eq_ignore_ascii_case("you")
            || (!mine.is_empty() && name.to_lowercase() == mine);
        if !name.is_empty() && !is_owner && !names.iter().any(|n| n.eq_ignore_ascii_case(name)) {
            names.push(name.to_string());
        }
    }
    names
}

fn steps_block(vault: &Vault, now: &Zoned, tz: &TimeZone) -> String {
    if !vault.supports_meetings() {
        return String::new();
    }
    let since = days_ago(now.timestamp(), MEETING_DAYS);
    let query = RecordingQuery {
        stages: vec!["done".into()],
        from: Some(since),
        to: None,
        calendar_id: None,
        limit: Some(100),
    };
    let mut recordings = vault.recordings(&query).unwrap_or_default();
    recordings.sort_by_key(|r| std::cmp::Reverse(r.started_at));
    let owner = owner_of(vault);
    let finished: Vec<(Timestamp, String)> = if vault.supports_tasks() {
        vault
            .tasks(&TaskQuery {
                sort: TaskSort::CompletedDesc,
                statuses: vec![TaskStatus::Done],
                limit: Some(300),
                ..Default::default()
            })
            .unwrap_or_default()
            .into_iter()
            .filter_map(|t| Some((t.completed_at?, t.title)))
            .collect()
    } else {
        Vec::new()
    };

    let mut seen = HashSet::new();
    let mut steps: Vec<Step> = Vec::new();
    for recording in recordings {
        let Some(note_id) = recording.note_id else { continue };
        if !seen.insert(note_id) {
            continue;
        }
        let Ok(note) = vault.note(note_id) else { continue };
        let day = recording.started_at.to_zoned(tz.clone()).date();
        // Everybody else in the room, so that a first name two people share
        // is not taken as the person's own.
        let guests: Vec<(String, Option<String>)> = match &recording.event {
            Some(e) if !e.guests.is_empty() => {
                e.guests.iter().map(|g| (g.name.clone(), Some(g.email.clone()))).collect()
            }
            Some(e) => e
                .attendees
                .iter()
                .map(|a| parse_attendee(a))
                .map(|(n, e)| (n.unwrap_or_default(), e))
                .collect(),
            None => Vec::new(),
        };
        let speakers: Vec<(String, Option<String>)> = match vault.transcript_for_note(note_id) {
            Ok(Some(t)) => t.speakers.into_iter().map(|s| (s.label, s.email)).collect(),
            _ => Vec::new(),
        };
        let others = others_named(&guests, &speakers, &owner);
        let mine = next_steps(&note.body.to_markdown(), day)
            .into_iter()
            .filter(|s| assigned_to_owner(&s.owner, &owner, &others));
        for step in mine {
            let done = finished
                .iter()
                .any(|(at, title)| *at >= recording.started_at && same_task(&step.action, title));
            steps.push(Step { action: step.action, meeting: recording.title.clone(), day, done });
        }
    }
    let (steps, open) = steps_in_order(steps);
    if steps.is_empty() {
        return String::new();
    }
    let mut out = format!(
        "Next steps from meetings in the last {MEETING_DAYS} days that were theirs ({open} \
         open of {}):\n",
        steps.len()
    );
    for s in steps.iter().take(STEPS_SHOWN) {
        let _ = writeln!(out, "{}", step_line(s));
    }
    out
}

// ---- delegated work ---------------------------------------------------------

/// A delegated project nothing has happened on.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Quiet {
    name: String,
    days: i64,
}

/// The projects among `last` (name and the moment anything last happened on
/// them) that have been quiet at least [`QUIET_DAYS`], the longest first.
fn quiet_projects(last: Vec<(String, Timestamp)>, now: Timestamp) -> Vec<Quiet> {
    let mut quiet: Vec<Quiet> = last
        .into_iter()
        .map(|(name, at)| Quiet { name, days: whole_days(at, now) })
        .filter(|q| q.days >= QUIET_DAYS)
        .collect();
    quiet.sort_by(|a, b| b.days.cmp(&a.days).then_with(|| a.name.cmp(&b.name)));
    quiet
}

fn delegated_block(vault: &Vault, now: Timestamp) -> String {
    if !vault.supports_tasks() {
        return String::new();
    }
    let mut last: Vec<(String, Timestamp)> = Vec::new();
    for project in vault.projects().unwrap_or_default() {
        let delegated = project
            .tags
            .iter()
            .any(|t| t.trim().eq_ignore_ascii_case(jatayu_core::brief::DELEGATED_TAG));
        if !delegated || !project.status.is_open() {
            continue;
        }
        // Anything on the project counts: the project itself being edited, a
        // task added, changed or finished.
        let mut at = project.updated_at;
        let tasks = vault
            .tasks(&TaskQuery { limit: Some(200), ..TaskQuery::in_project(project.id) })
            .unwrap_or_default();
        for t in &tasks {
            at = at.max(t.updated_at).max(t.completed_at.unwrap_or(t.updated_at));
        }
        last.push((jatayu_core::hidden::strip_hidden(&project.name).into_owned(), at));
    }
    let quiet = quiet_projects(last, now);
    if quiet.is_empty() {
        return String::new();
    }
    let mut out = String::from("Work they handed to somebody, nothing on it lately:\n");
    for q in quiet.iter().take(DELEGATED_SHOWN) {
        let _ =
            writeln!(out, "- {}: no activity in {} days", one_line(&q.name, NAME_CHARS), q.days);
    }
    out
}

// ---- who reaches out --------------------------------------------------------

/// One thread, seen from the person: who else was in it, and whether they
/// wrote its first message.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Seed {
    /// Each other person as (key, name).
    others: Vec<(String, String)>,
    mine: bool,
}

/// Somebody the person writes to, and how many of the threads with them the
/// person started.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Reach {
    name: String,
    started: usize,
    total: usize,
}

/// The people in at least `min` threads, the most threads first, at most
/// `most`. A thread with more than [`REACH_MAX_OTHERS`] others is a list and
/// counts for nobody.
fn reach(seeds: &[Seed], min: usize, most: usize) -> Vec<Reach> {
    let mut by: HashMap<&str, Reach> = HashMap::new();
    for seed in seeds.iter().filter(|s| !s.others.is_empty() && s.others.len() <= REACH_MAX_OTHERS)
    {
        for (key, name) in &seed.others {
            let r = by.entry(key.as_str()).or_insert_with(|| Reach {
                name: name.clone(),
                started: 0,
                total: 0,
            });
            // A name beats the bare address the same person was first seen by.
            if r.name.trim().is_empty() || (r.name.contains('@') && !name.contains('@')) {
                r.name = name.clone();
            }
            r.total += 1;
            r.started += usize::from(seed.mine);
        }
    }
    let mut people: Vec<Reach> = by
        .into_iter()
        .map(|(key, mut r)| {
            // Nobody is shown without a name: the address stands in.
            if r.name.trim().is_empty() {
                r.name = key.to_string();
            }
            r
        })
        .filter(|r| r.total >= min)
        .collect();
    people.sort_by(|a, b| b.total.cmp(&a.total).then_with(|| a.name.cmp(&b.name)));
    people.truncate(most);
    people
}

fn reach_line(r: &Reach) -> String {
    format!(
        "- you started {} of {} threads with {}",
        r.started,
        r.total,
        one_line(&r.name, NAME_CHARS)
    )
}

fn reach_block(vault: &Vault, mail: &Mail, now: Timestamp) -> String {
    let since = days_ago(now, REACH_WINDOW_DAYS);
    let mut seeds: Vec<Seed> = Vec::new();
    let mut opened = 0;
    'accounts: for account in mail.accounts() {
        // The Sent mailbox holds every thread the person wrote in, so it is
        // every conversation they took part in, whoever began it.
        let Some(sent) = mailbox_of(vault, account, MailboxRole::Sent) else { continue };
        let own = &mail.own[&account];
        for thread in recent_threads(vault, sent, since) {
            if opened >= OPENED {
                break 'accounts;
            }
            if filed_as_bulk(&thread) {
                continue;
            }
            let others: Vec<(String, String)> = thread
                .participants
                .iter()
                .filter(|a| !is_own(&a.email, own) && !looks_like_notification_sender(&a.email))
                .map(|a| {
                    let name = a.name.trim();
                    let shown = if name.is_empty() { a.email.trim() } else { name };
                    (crate::arrivals::mailbox_key(&a.email), shown.to_string())
                })
                .collect();
            if others.is_empty() || others.len() > REACH_MAX_OTHERS {
                continue;
            }
            opened += 1;
            let Ok((_, messages)) = vault.thread(thread.id) else { continue };
            let first = messages.iter().filter(|m| !m.flags.draft).min_by_key(|m| m.date);
            let Some(first) = first else { continue };
            seeds.push(Seed { others, mine: is_own(&first.from.email, own) });
        }
    }
    let people = reach(&seeds, REACH_MIN_THREADS, REACH_SHOWN);
    if people.is_empty() {
        return String::new();
    }
    let mut out = format!("Who starts the conversation, last {REACH_WINDOW_DAYS} days of mail:\n");
    for r in &people {
        let _ = writeln!(out, "{}", reach_line(r));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::date;

    fn at(d: Date, hour: i8) -> Timestamp {
        d.at(hour, 0, 0, 0).to_zoned(TimeZone::UTC).unwrap().timestamp()
    }

    #[test]
    fn a_later_message_of_theirs_is_a_follow_up_and_the_promise_itself_is_not() {
        let said = date(2026, 11, 30);
        let tz = TimeZone::UTC;
        let thread = [
            (at(date(2026, 11, 29), 9), false),
            (at(said, 9), true),
            (at(said, 17), true),
            (at(date(2026, 12, 1), 8), false),
        ];
        assert_eq!(first_follow_up(&thread, said, None, &tz), None);
        let mut later = thread.to_vec();
        later.push((at(date(2026, 12, 2), 8), true));
        later.push((at(date(2026, 12, 3), 8), true));
        assert_eq!(first_follow_up(&later, said, None, &tz), Some(date(2026, 12, 2)));
        // Somebody else writing later is not them following up.
        assert_eq!(first_follow_up(&[(at(date(2026, 12, 2), 8), false)], said, None, &tz), None);
        // Due the day it was said: a second message of theirs that day is the follow-up.
        assert_eq!(first_follow_up(&thread, said, Some(said), &tz), Some(said));
        assert_eq!(first_follow_up(&thread[..2], said, Some(said), &tz), None);
    }

    #[test]
    fn standing_says_overdue_and_due_today_plainly() {
        let today = date(2026, 12, 1);
        assert_eq!(
            standing(Some(date(2026, 11, 29)), None, true, today),
            Standing::Overdue(date(2026, 11, 29))
        );
        assert_eq!(standing(Some(today), None, true, today), Standing::DueToday);
        assert_eq!(
            standing(Some(date(2026, 12, 4)), None, true, today),
            Standing::NoSign(Some(date(2026, 12, 4)))
        );
        assert_eq!(standing(None, None, true, today), Standing::NoSign(None));
        // Nothing that could not be checked is ever overdue or due today.
        assert_eq!(
            standing(Some(date(2026, 11, 29)), None, false, today),
            Standing::NoSign(Some(date(2026, 11, 29)))
        );
        assert_eq!(standing(Some(today), None, false, today), Standing::NoSign(Some(today)));
        // A follow-up settles it whatever the date.
        assert_eq!(
            standing(Some(date(2026, 11, 29)), Some(date(2026, 11, 30)), true, today),
            Standing::FollowedUp(date(2026, 11, 30))
        );
        assert_eq!(
            promise_line(
                "send Sam the deck",
                Some("Sam"),
                date(2026, 11, 28),
                Standing::Overdue(date(2026, 11, 29))
            ),
            "- send Sam the deck (to Sam, said Sat 28 Nov): open, due Sun 29 Nov (overdue)"
        );
        assert_eq!(
            promise_line("call back", None, date(2026, 11, 28), Standing::NoSign(None)),
            "- call back (said Sat 28 Nov): no sign yet"
        );
        assert!(Standing::Overdue(today).rank() < Standing::DueToday.rank());
        assert!(Standing::NoSign(None).rank() < Standing::FollowedUp(today).rank());
    }

    #[test]
    fn a_next_step_matches_a_task_only_when_it_is_clearly_the_same_thing() {
        assert!(same_task("Send Acme the revised pricing deck", "Send Acme revised pricing deck"));
        assert!(same_task("Send the deck", "Send the deck to Acme"));
        assert!(!same_task("Send Acme deck", "Send Sam deck"));
        // One word in common is a topic, not a match.
        assert!(!same_task("Pricing", "Pricing review with finance team"));
        assert!(!same_task("", "Anything"));
    }

    #[test]
    fn steps_list_open_ones_first_and_count_them() {
        let step = |a: &str, d: i8, done: bool| Step {
            action: a.into(),
            meeting: "Sync".into(),
            day: date(2026, 11, d),
            done,
        };
        let (steps, open) = steps_in_order(vec![
            step("old open", 25, false),
            step("done", 29, true),
            step("new open", 28, false),
        ]);
        assert_eq!(open, 2);
        let order: Vec<&str> = steps.iter().map(|s| s.action.as_str()).collect();
        assert_eq!(order, ["new open", "old open", "done"]);
        assert_eq!(step_line(&steps[0]), "- new open (\"Sync\", Sat 28 Nov): open");
    }

    #[test]
    fn replies_owed_are_those_waiting_over_three_days_oldest_first() {
        let now = at(date(2026, 12, 1), 12);
        let owed = |who: &str, d: i8| Owed {
            who: who.into(),
            subject: "Hi".into(),
            since: at(date(2026, 11, d), 9),
        };
        let (shown, total) = owed_in_order(
            vec![owed("Fresh", 30), owed("Recent", 27), owed("Old", 20), owed("Edge", 28)],
            now,
            14,
        );
        // Three whole days is not more than three.
        assert_eq!(total, 2);
        assert_eq!(shown.iter().map(|o| o.who.as_str()).collect::<Vec<_>>(), ["Old", "Recent"]);
        assert_eq!(owed_in_order(Vec::new(), now, 14).1, 0);
        // Waiting longer than the follow-up window is no longer shown.
        assert_eq!(owed_in_order(vec![owed("Old", 20), owed("Recent", 27)], now, 7).1, 1);
    }

    #[test]
    fn quiet_projects_are_those_untouched_for_two_weeks_longest_first() {
        let now = at(date(2026, 12, 1), 12);
        let quiet = quiet_projects(
            vec![
                ("Fresh".into(), at(date(2026, 11, 25), 9)),
                ("Edge".into(), at(date(2026, 11, 17), 9)),
                ("Ancient".into(), at(date(2026, 10, 1), 9)),
            ],
            now,
        );
        assert_eq!(
            quiet,
            [Quiet { name: "Ancient".into(), days: 61 }, Quiet { name: "Edge".into(), days: 14 }]
        );
    }

    #[test]
    fn initiation_counts_who_started_each_thread_with_each_person() {
        let seed = |who: &[(&str, &str)], mine: bool| Seed {
            others: who.iter().map(|(k, n)| (k.to_string(), n.to_string())).collect(),
            mine,
        };
        let priya = [("priya@x.com", "Priya")];
        let mut seeds: Vec<Seed> = (0..11).map(|i| seed(&priya, i < 2)).collect();
        seeds.extend((0..3).map(|_| seed(&[("sam@x.com", "")], true)));
        // Two threads with one person is not enough to say anything.
        seeds.extend((0..2).map(|_| seed(&[("lee@x.com", "Lee")], false)));
        // A list of five people counts for none of them.
        seeds.push(seed(&[("a@x", "A"), ("b@x", "B"), ("c@x", "C"), ("d@x", "D")], true));
        let people = reach(&seeds, REACH_MIN_THREADS, REACH_SHOWN);
        assert_eq!(people.len(), 2);
        assert_eq!(reach_line(&people[0]), "- you started 2 of 11 threads with Priya");
        // Nobody is shown without a name: the address stands in.
        assert_eq!(reach_line(&people[1]), "- you started 3 of 3 threads with sam@x.com");
        // A name seen later replaces the bare address.
        let both = [seed(&[("a@x.com", "a@x.com")], true), seed(&[("a@x.com", "Asha")], false)];
        assert_eq!(reach(&both, 2, 3)[0].name, "Asha");
    }

    #[test]
    fn promises_are_kept_by_age_or_by_a_due_date_still_to_come() {
        let today = date(2026, 12, 1);
        // Said two days ago.
        assert!(in_window(date(2026, 11, 29), None, today));
        // Said a week ago, due on Friday: still to be kept.
        assert!(in_window(date(2026, 11, 24), Some(date(2026, 12, 4)), today));
        // Said a week ago, due a week and a day ahead, or long past: not yet / no longer.
        assert!(!in_window(date(2026, 11, 24), Some(date(2026, 12, 9)), today));
        assert!(!in_window(date(2026, 11, 24), Some(date(2026, 11, 26)), today));
        assert!(!in_window(date(2026, 11, 24), None, today));
    }

    #[test]
    fn a_promise_is_shown_only_where_its_source_and_model_allow() {
        use WritingChannel::*;
        // Mail: the source on and the account readable on this model; none recorded is unreadable.
        assert!(may_show(Mail, true, true, true));
        assert!(!may_show(Mail, false, true, true));
        assert!(!may_show(Mail, true, false, true));
        // Meetings: only while meetings are a source.
        assert!(may_show(Meetings, false, false, true));
        assert!(!may_show(Meetings, false, true, false));
        assert!(may_show(Chat, false, false, false));
    }

    #[test]
    fn others_in_the_room_leave_out_the_person_and_are_named_once() {
        let owner = Owner {
            addresses: ["hari@x.com".to_string()].into_iter().collect(),
            name: "Hari Govardhanam".into(),
        };
        let guests = vec![
            ("Hari G".to_string(), Some("hari@x.com".to_string())),
            ("Hari Kumar".to_string(), Some("hk@y.com".to_string())),
            (String::new(), None),
        ];
        let speakers = vec![
            ("Hari Govardhanam".to_string(), None),
            ("You".to_string(), None),
            ("hari kumar".to_string(), None),
            ("Priya".to_string(), None),
        ];
        let others = others_named(&guests, &speakers, &owner);
        assert_eq!(others, ["Hari Kumar", "Priya"]);
        // A bare "Hari" is therefore not the person's own step.
        assert!(!assigned_to_owner("Hari", &owner, &others));
        assert!(assigned_to_owner("Hari", &owner, &["Priya"]));
    }
}
