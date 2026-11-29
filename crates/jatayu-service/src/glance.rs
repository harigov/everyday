//! The counts in the window's top bar, beside the search field: the few
//! things somebody wants to see without opening an app -- Karma, the next
//! event, today's tasks, unread mail, mail that needs them, how far their
//! goals have got. The person picks up to four; the interface asks for those
//! and nothing else, every minute and on any change.
//!
//! Every count is from clear columns or a record already small to read, so a
//! glance costs a few milliseconds: the task stats, the unread counts the
//! app's badge reads, the follow-ups already decided, goal activity.

use std::collections::HashSet;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use jatayu_core::mail::FollowUpKind;
use jatayu_core::model::local_date_in;
use jatayu_core::store::mail::ThreadFilter;
use jatayu_core::store::tasks::{ParentScope, ProjectScope, TaskQuery};
use jatayu_core::task::{Assignee, Task};
use jatayu_core::{
    Calendar, Event, EventQuery, EventStatus, GoalQuery, GoalStatus, MailboxRole, TaskId, Vault,
};
use jiff::civil::{Date, Time};
use jiff::{Span, Timestamp};
use serde::{Deserialize, Serialize};

use crate::error::CommandResult;
use crate::service::{Service, blocking};

/// One count the top bar can show.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum GlanceStat {
    /// Today's Karma so far.
    KarmaToday,
    /// This week's Karma, from the week's first day.
    KarmaWeek,
    /// The next event on any calendar, today or later.
    NextEvent,
    /// Open tasks due today or earlier -- the Today list.
    TasksToday,
    /// Open tasks whose deadline has passed.
    Overdue,
    /// Open time-sensitive tasks due within a week, or already late.
    TimeSensitive,
    /// Tasks in the inbox: in no project.
    InboxTasks,
    /// Unread mail in every Inbox.
    UnreadMail,
    /// Mail waiting on the person's reply (follow-ups of the Reply kind).
    NeedsYou,
    /// How far the active goals' tasks have got.
    GoalProgress,
}

/// The next event, as the top bar shows it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GlanceEvent {
    /// The event's id, as a string.
    pub id: String,
    pub title: String,
    pub start: Timestamp,
    pub end: Timestamp,
    /// The day it is on, in the person's zone.
    pub day: Date,
    pub all_day: bool,
    /// Its calendar's colour, `#rrggbb`, when it has one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
}

/// Time-sensitive tasks coming up.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GlanceDeadlines {
    /// Open time-sensitive tasks due within a week, late ones included.
    pub count: u64,
    /// The soonest of them.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next: Option<GlanceDeadline>,
}

/// One time-sensitive task.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GlanceDeadline {
    pub id: TaskId,
    pub title: String,
    pub due_date: Date,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub due_time: Option<Time>,
}

/// How far the active goals have got, by their tasks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GlanceGoals {
    /// Active goals.
    pub goals: u64,
    /// Their tasks that are done.
    pub done: u64,
    /// Their tasks, done and open.
    pub total: u64,
}

/// What was asked for. A count not asked for, or one this vault cannot
/// answer (no tasks, no mail), is left out.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Glance {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub karma_today: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub karma_week: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_event: Option<GlanceEvent>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tasks_today: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub overdue: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub time_sensitive: Option<GlanceDeadlines>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inbox_tasks: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unread_mail: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub needs_you: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub goal_progress: Option<GlanceGoals>,
}

/// How far ahead the next event is looked for.
const EVENT_WINDOW_DAYS: i64 = 14;

/// How many of an inbox's snoozed threads [`Service::unread_inbox_count`]
/// reads, at most.
const SNOOZED_PAGE: u32 = 200;

/// Count what `stats` names. `week_start` is the first day of this week as the
/// interface draws weeks; `None` is Monday.
///
/// One count failing -- a domain this vault does not keep, a read that
/// errors -- leaves that count out and says so at debug level; it never fails
/// the call, since the bar asks every minute and must not flicker an error.
pub async fn glance(
    service: &Arc<Service>,
    stats: Vec<GlanceStat>,
    week_start: Option<Date>,
) -> CommandResult<Glance> {
    let vault = service.require()?;
    let now = service.now();
    let wants: HashSet<GlanceStat> = stats.into_iter().collect();
    let mut out = {
        let svc = service.clone();
        let vault = vault.clone();
        let wants = wants.clone();
        blocking(move || Ok(read_all(&svc, &vault, &wants, now, week_start))).await?
    };
    if wants.contains(&GlanceStat::NeedsYou) {
        out.needs_you = needs_you(service, &vault).await;
    }
    Ok(out)
}

/// How long a count of mail waiting on a reply is reused. Finding it walks
/// and decrypts pages of threads in every inbox and sent mailbox, which the
/// bar's minute-by-minute (and on-every-change) asking cannot afford.
const NEEDS_YOU_TTL: Duration = Duration::from_secs(120);

async fn needs_you(service: &Arc<Service>, vault: &Arc<Vault>) -> Option<u64> {
    let key = Arc::as_ptr(vault) as usize;
    if let Some((at, of, n)) = *service.state.glance.needs_you.lock().unwrap()
        && of == key
        && at.elapsed() < NEEDS_YOU_TTL
    {
        return Some(n);
    }
    match crate::mail::followup::follow_ups(service, None).await {
        Ok(threads) => {
            let n = threads
                .iter()
                .filter(|t| t.follow_up.as_ref().is_some_and(|f| f.kind == FollowUpKind::Reply))
                .count() as u64;
            *service.state.glance.needs_you.lock().unwrap() = Some((Instant::now(), key, n));
            Some(n)
        }
        Err(e) => {
            tracing::debug!(error = %e.message, "the glance could not count mail that needs a reply");
            None
        }
    }
}

/// Everything but the follow-ups, which are async.
fn read_all(
    svc: &Service,
    vault: &Vault,
    wants: &HashSet<GlanceStat>,
    now: Timestamp,
    week_start: Option<Date>,
) -> Glance {
    let tz = vault.zone_name();
    let today = local_date_in(now, &tz);
    let mut out = Glance::default();
    let has = |s: GlanceStat| wants.contains(&s);

    if vault.supports_tasks() {
        if (has(GlanceStat::TasksToday) || has(GlanceStat::Overdue))
            && let Some(stats) = read("task stats", vault.task_stats(today))
        {
            out.tasks_today = has(GlanceStat::TasksToday).then_some(stats.due_today);
            out.overdue = has(GlanceStat::Overdue).then_some(stats.overdue);
        }
        if has(GlanceStat::InboxTasks) {
            let query = TaskQuery {
                project: ProjectScope::Inbox,
                parent: ParentScope::TopLevel,
                ..TaskQuery::open()
            };
            out.inbox_tasks = read("inbox tasks", vault.tasks(&query)).map(|t| t.len() as u64);
        }
        if has(GlanceStat::TimeSensitive) {
            let query = TaskQuery {
                due_to: Some(today.saturating_add(Span::new().days(7))),
                ..TaskQuery::open()
            };
            out.time_sensitive = read("time-sensitive tasks", vault.tasks(&query)).map(|tasks| {
                let sensitive: Vec<Task> = tasks
                    .into_iter()
                    .filter(|t| t.time_sensitive && t.assignee == Assignee::Owner)
                    .collect();
                GlanceDeadlines {
                    count: sensitive.len() as u64,
                    next: soonest_deadline(&sensitive),
                }
            });
        }
    }

    if has(GlanceStat::KarmaToday) || has(GlanceStat::KarmaWeek) {
        let start = week_first_day(today, week_start);
        if let Some(report) = read("karma", vault.karma(start, today, today)) {
            if has(GlanceStat::KarmaToday) {
                out.karma_today = Some(i64::from(report.today));
            }
            if has(GlanceStat::KarmaWeek) {
                out.karma_week = Some(
                    report
                        .days
                        .iter()
                        .filter(|d| d.date >= start && d.date <= today)
                        .map(|d| i64::from(d.net))
                        .sum(),
                );
            }
        }
    }

    if has(GlanceStat::NextEvent) && vault.supports_calendars() {
        out.next_event = next_event_in(vault, now, today, &tz);
    }

    if has(GlanceStat::UnreadMail) && vault.supports_mail() && vault.supports_accounts() {
        out.unread_mail = Some(svc.unread_inbox_count(vault));
    }

    if has(GlanceStat::GoalProgress) && vault.supports_purpose() {
        let query = GoalQuery { statuses: vec![GoalStatus::Active], ..Default::default() };
        if let Some(goals) = read("goals", vault.goals(&query)) {
            let mut progress = GlanceGoals { goals: goals.len() as u64, done: 0, total: 0 };
            let mut complete = true;
            for goal in &goals {
                match read("goal activity", vault.goal_activity(goal.id)) {
                    Some(a) => {
                        progress.done += a.done_tasks;
                        progress.total += a.done_tasks + a.open_tasks;
                    }
                    None => complete = false,
                }
            }
            if complete {
                out.goal_progress = Some(progress);
            }
        }
    }
    out
}

/// A count's result, or nothing for one that could not be read -- see
/// [`glance`].
fn read<T>(what: &str, result: jatayu_core::Result<T>) -> Option<T> {
    result
        .inspect_err(|e| tracing::debug!(error = %e, what, "the glance could not count this"))
        .ok()
}

/// The first day of the week being counted: what the interface sent, kept
/// within the last seven days so a stale or hostile value cannot make the
/// karma read walk a long window; Monday of this week when none was sent.
fn week_first_day(today: Date, asked: Option<Date>) -> Date {
    let earliest = today.saturating_sub(Span::new().days(6));
    match asked {
        Some(day) => day.clamp(earliest, today),
        None => {
            let since_monday = i64::from(today.weekday().to_monday_zero_offset());
            today.saturating_sub(Span::new().days(since_monday))
        }
    }
}

/// The soonest deadline among `tasks`: earliest date, then earliest time,
/// with a task that has no time after those that do (it is due by the end of
/// the day).
fn soonest_deadline(tasks: &[Task]) -> Option<GlanceDeadline> {
    tasks
        .iter()
        .filter_map(|t| t.due_date.map(|d| (d, t)))
        .min_by_key(|(d, t)| (*d, t.due_time.is_none(), t.due_time))
        .map(|(due_date, t)| GlanceDeadline {
            id: t.id,
            title: t.title.clone(),
            due_date,
            due_time: t.due_time,
        })
}

fn next_event_in(vault: &Vault, now: Timestamp, today: Date, tz: &str) -> Option<GlanceEvent> {
    // Calendars the person has switched off are left out, as the grid does.
    let query = EventQuery {
        visible_only: true,
        ..EventQuery::between(today, today.saturating_add(Span::new().days(EVENT_WINDOW_DAYS)))
    };
    let events = read("events", vault.events(&query))?;
    let event = pick_next_event(&events, now, today)?;
    let color = vault
        .calendars()
        .ok()
        .and_then(|cals| cals.into_iter().find(|c: &Calendar| c.id == event.calendar_id))
        .map(|c| c.color)
        .filter(|c| !c.is_empty());
    Some(GlanceEvent {
        id: event.id.to_string(),
        title: event.title.clone(),
        start: event.start,
        end: event.end,
        day: event_day(event, today, tz),
        all_day: event.all_day,
        color,
    })
}

/// The day to show for an event: a timed one's start day; an all-day one's
/// first day, or today when it began earlier and is still under way (a
/// holiday from the 27th to the 29th is "today" on the 28th, not the 27th).
fn event_day(event: &Event, today: Date, tz: &str) -> Date {
    if event.all_day { event.local_date.max(today) } else { local_date_in(event.start, tz) }
}

/// The event to show: the earliest timed one that has not ended (one in
/// progress counts), else the earliest all-day one on `today` or later.
/// Cancelled events are never shown. Whether the person declined an invite is
/// not used: an event records its guests' answers, not which guest is them.
fn pick_next_event(events: &[Event], now: Timestamp, today: Date) -> Option<&Event> {
    let live = events.iter().filter(|e| e.status != EventStatus::Cancelled);
    let timed = live.clone().filter(|e| !e.all_day && e.end > now).min_by_key(|e| (e.start, e.end));
    timed.or_else(|| {
        live.filter(|e| e.all_day && e.end_date >= today).min_by_key(|e| (e.local_date, e.start))
    })
}

impl Service {
    /// Unread messages in every mail account's inbox, leaving out threads
    /// snoozed away from it.
    ///
    /// Two reads per inbox rather than one list of its unread threads: the
    /// service's unread total (a clear-column `SUM`, cached until the next
    /// mail write -- see `mail::sync::unread_cache`), less what the inbox's
    /// snoozed threads hold. The first is exact and costs nothing between
    /// writes; the second reads the snoozed threads, which are a handful, from
    /// clear columns through the index of snoozed threads -- where listing
    /// them walked the whole inbox, and listing every unread thread would
    /// decrypt all of them every minute.
    ///
    /// The sidebar leaves snoozed threads out of the Inbox row's number --
    /// see `mail.svelte.ts`'s `refreshUnreadCounts` -- and so does this. The
    /// app's icon badge and the top bar's glance both count this way, so the
    /// two cannot disagree.
    pub fn unread_inbox_count(&self, vault: &Vault) -> u64 {
        let accounts = match vault.accounts() {
            Ok(accounts) => accounts,
            Err(e) => {
                tracing::debug!(error = %e, "could not list mail accounts to count unread mail");
                return 0;
            }
        };
        let snoozed =
            ThreadFilter { unread: Some(true), snoozed: Some(true), ..Default::default() };

        let mut total = 0;
        for account in accounts.iter().filter(|a| a.services.mail) {
            let Ok(mailboxes) = vault.mailboxes(account.id) else {
                continue;
            };
            let inboxes: Vec<_> =
                mailboxes.iter().filter(|m| m.role == MailboxRole::Inbox).map(|m| m.id).collect();
            if inboxes.is_empty() {
                continue;
            }
            // Through the service's cache once mail is open, and straight
            // from the vault in the moment after an unlock before it is.
            let counts = match self.mail_unread_counts(account.id) {
                Ok(counts) => counts,
                Err(_) => match vault.mail_unread_counts(account.id) {
                    Ok(counts) => counts,
                    Err(e) => {
                        tracing::debug!(error = %e, "could not count unread mail");
                        continue;
                    }
                },
            };
            let lists: Vec<_> = inboxes.iter().map(|&inbox| (inbox, snoozed)).collect();
            let held = vault.mail_listed_unread(&lists, SNOOZED_PAGE).unwrap_or_default();
            for (i, inbox) in inboxes.into_iter().enumerate() {
                let unread: u64 =
                    counts.iter().filter(|(id, _)| *id == inbox).map(|(_, n)| n).sum();
                let held: u64 = held
                    .get(i)
                    .map(|threads| threads.iter().map(|&(_, n)| u64::from(n)).sum())
                    .unwrap_or(0);
                total += unread.saturating_sub(held);
            }
        }
        total
    }
}

/// One person's cached top-bar counts.
///
/// The count of mail needing a reply walks and decrypts pages of threads, so
/// it is kept for [`NEEDS_YOU_TTL`]. It was one slot for the whole process,
/// keyed by the open vault's address, which with several people's vaults open
/// at once would have been refilled by each in turn and served to none.
#[derive(Default)]
pub struct GlanceCache {
    /// The last count of mail needing a reply: when it was made, for which
    /// open vault (by address, so locking or switching vaults never serves
    /// another's number), and what it was.
    needs_you: Mutex<Option<(Instant, usize, u64)>>,
}

impl GlanceCache {
    /// Drop the remembered count, so the next glance counts afresh. Called
    /// when something changes it that the glance would otherwise not see for
    /// two minutes: a follow-up dismissed.
    pub(crate) fn forget_needs_you(&self) {
        *self.needs_you.lock().unwrap() = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jatayu_core::id::{CalendarId, EventId};
    use jiff::civil::date;

    fn ts(s: &str) -> Timestamp {
        s.parse().unwrap()
    }

    fn event(title: &str, start: &str, end: &str, all_day: bool) -> Event {
        let (start, end) = (ts(start), ts(end));
        let day = |at: Timestamp| at.to_zoned(jiff::tz::TimeZone::UTC).date();
        Event {
            id: EventId::new(),
            calendar_id: CalendarId::new(),
            uid: format!("evt-{title}"),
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
            updated_at: start,
        }
    }

    #[test]
    fn the_week_starts_on_monday_unless_told_otherwise() {
        // 2026-11-28 is a Saturday.
        let today = date(2026, 11, 28);
        assert_eq!(week_first_day(today, None), date(2026, 11, 23));
        assert_eq!(week_first_day(today, Some(date(2026, 11, 22))), date(2026, 11, 22));
    }

    #[test]
    fn a_week_start_outside_the_last_seven_days_is_clamped() {
        let today = date(2026, 11, 28);
        assert_eq!(week_first_day(today, Some(date(2026, 1, 1))), date(2026, 11, 22));
        assert_eq!(week_first_day(today, Some(date(2026, 12, 5))), today);
    }

    #[test]
    fn a_timed_event_in_progress_counts_and_beats_an_earlier_all_day_one() {
        let now = ts("2026-11-28T10:30:00Z");
        let events = vec![
            event("Holiday", "2026-11-28T00:00:00Z", "2026-11-29T00:00:00Z", true),
            event("Over", "2026-11-28T08:00:00Z", "2026-11-28T09:00:00Z", false),
            event("Later", "2026-11-28T14:00:00Z", "2026-11-28T15:00:00Z", false),
            event("Now", "2026-11-28T10:00:00Z", "2026-11-28T11:00:00Z", false),
        ];
        let next = pick_next_event(&events, now, date(2026, 11, 28)).unwrap();
        assert_eq!(next.title, "Now");
    }

    #[test]
    fn all_day_events_are_shown_only_when_no_timed_one_remains() {
        let now = ts("2026-11-28T16:00:00Z");
        let events = vec![
            event("Over", "2026-11-28T08:00:00Z", "2026-11-28T09:00:00Z", false),
            event("Holiday", "2026-11-29T00:00:00Z", "2026-11-30T00:00:00Z", true),
        ];
        let next = pick_next_event(&events, now, date(2026, 11, 28)).unwrap();
        assert_eq!(next.title, "Holiday");
    }

    #[test]
    fn cancelled_events_are_skipped() {
        let now = ts("2026-11-28T10:00:00Z");
        let mut called_off =
            event("Called off", "2026-11-28T11:00:00Z", "2026-11-28T12:00:00Z", false);
        called_off.status = EventStatus::Cancelled;
        let events =
            vec![called_off, event("Real", "2026-11-28T13:00:00Z", "2026-11-28T14:00:00Z", false)];
        assert_eq!(pick_next_event(&events, now, date(2026, 11, 28)).unwrap().title, "Real");
        assert!(pick_next_event(&events[..1], now, date(2026, 11, 28)).is_none());
    }

    #[test]
    fn an_all_day_event_under_way_is_shown_on_today() {
        let e = event("Trip", "2026-11-27T00:00:00Z", "2026-11-30T00:00:00Z", true);
        assert_eq!(event_day(&e, date(2026, 11, 28), "UTC"), date(2026, 11, 28));
        assert_eq!(event_day(&e, date(2026, 11, 26), "UTC"), date(2026, 11, 27));
    }

    fn due(title: &str, day: Date, time: Option<Time>) -> Task {
        let mut t = Task::new(title);
        t.due_date = Some(day);
        t.due_time = time;
        t.time_sensitive = true;
        t
    }

    #[test]
    fn the_soonest_deadline_goes_by_date_then_time_with_no_time_last() {
        let d = date(2026, 12, 1);
        let tasks = vec![
            due("Later day", date(2026, 12, 2), Some(Time::constant(8, 0, 0, 0))),
            due("No time", d, None),
            due("Evening", d, Some(Time::constant(18, 0, 0, 0))),
            due("Morning", d, Some(Time::constant(9, 0, 0, 0))),
        ];
        assert_eq!(soonest_deadline(&tasks).unwrap().title, "Morning");
        assert_eq!(soonest_deadline(&tasks[..2]).unwrap().title, "No time");
        assert!(soonest_deadline(&[]).is_none());
    }
}
