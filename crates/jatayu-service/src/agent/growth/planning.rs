//! Feedback material on how the person plans and gets through what they
//! plan: over the last fourteen days, tasks planned for a day against those
//! done that day, what keeps being put off ([`jatayu_core::task::Task`]'s
//! deferrals), time set aside on the calendar against what came of it, and
//! the hours their calendar gave each area beside the priorities they said.
//! Counts, never a verdict.
//!
//! The "Stuck" and "Habits" sections of the dream's digest already list the
//! tasks that have sat longest and the habits behind; this block adds what
//! they lack -- the plan against the day's result, and the calendar.

use std::collections::{BTreeMap, HashMap};
use std::fmt::Write as _;

use jatayu_core::Vault;
use jatayu_core::agent::proactive::owner_day;
use jatayu_core::id::AreaId;
use jatayu_core::purpose::Purpose;
use jatayu_core::store::purpose::{GoalQuery, PurposeWindow};
use jatayu_core::store::tasks::{BlockQuery, TaskQuery};
use jatayu_core::task::{BlockKind, BlockSubject, Task, TaskStatus, TimeBlock};
use jiff::Zoned;
use jiff::civil::{Date, Weekday};
use jiff::tz::TimeZone;

use super::one_line;

/// Whole days looked at for plans against results, ending yesterday.
const PLAN_DAYS: i64 = 14;
/// Whole days looked at for time set aside and hours by area.
const WEEK_DAYS: i64 = 7;
/// Deferrals at which a task counts as one that keeps being put off.
const PUT_OFF_AT: u32 = 2;
const PUT_OFF_SHOWN: usize = 5;
const AREAS_SHOWN: usize = 6;
/// Longest a task's title or a priority is shown, in characters.
const TITLE_CHARS: usize = 60;
const PRIORITY_CHARS: usize = 90;

/// The planning block, as Markdown lines; empty when there is nothing to
/// say. Blocking.
///
/// "Today" is the owner's day, which turns at four in the morning, and only
/// days before it count, so a day still going never looks like a poor one.
pub fn material(vault: &Vault, now: &Zoned) -> String {
    let tz = now.time_zone().clone();
    let today = owner_day(now.timestamp(), &tz);
    let tasks: Vec<Task> = vault
        .tasks(&TaskQuery::default())
        .unwrap_or_default()
        .into_iter()
        .filter(|t| t.assignee.is_owner())
        .collect();
    let Some(plan_from) = back(today, PLAN_DAYS) else { return String::new() };
    let Some(week_from) = back(today, WEEK_DAYS) else { return String::new() };
    let Some(yesterday) = back(today, 1) else { return String::new() };

    // Blocks reach back two weeks for the plan and one for the rest.
    let all_blocks = vault.blocks(&BlockQuery::between(plan_from, yesterday)).unwrap_or_default();
    let blocks: Vec<_> = counted_blocks(&all_blocks).into_iter().cloned().collect();

    let mut out = String::new();
    let items = plan_items(&tasks, &blocks, &tz);
    let days = day_counts(&items, plan_from, yesterday);
    push_line(&mut out, &plan_line(&days));
    push_line(&mut out, &put_off_lines(&tasks, today, &tz));

    let week_blocks: Vec<_> = blocks.iter().filter(|b| b.local_date >= week_from).collect();
    let goals_touched = |b: &TimeBlock| match b.purpose {
        Some(Purpose::Goal { id }) => {
            vault.goal_activity(id).ok().and_then(|a| a.last_touched).map(|at| at >= b.start)
        }
        _ => None,
    };
    let set_aside: Vec<Aside> = week_blocks
        .iter()
        .filter(|b| !b.all_day)
        .map(|b| {
            let link = match b.subject {
                BlockSubject::Task { id } => match tasks.iter().find(|t| t.id == id) {
                    Some(t) => Link::Task { done: t.completed_at.is_some_and(|at| at >= b.start) },
                    None => Link::Nothing,
                },
                _ => goals_touched(b).map_or(Link::Nothing, |touched| Link::Goal { touched }),
            };
            let secs = b.end.as_second().saturating_sub(b.start.as_second()).max(0);
            Aside { minutes: secs as u64 / 60, link }
        })
        .collect();
    push_line(&mut out, &aside_line(&set_aside));

    let areas = hours_by_area(vault, PurposeWindow::new(week_from, yesterday));
    push_line(&mut out, &area_line(&areas, &priorities(vault, today)));
    out.trim_end().to_string()
}

fn push_line(out: &mut String, text: &str) {
    if !text.is_empty() {
        out.push_str(text);
        out.push('\n');
    }
}

fn back(day: Date, days: i64) -> Option<Date> {
    day.checked_sub(jiff::Span::new().days(days)).ok()
}

/// One task as the plan sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct PlanItem {
    /// The days it was planned for.
    planned: Vec<Date>,
    /// The day it was done, when it was.
    done: Option<Date>,
}

/// The blocks that count as time set aside. The vault settles every block
/// that has ended to a record (`BlockKind::Actual`), so a block's kind says
/// nothing of whether it was meant; what it keeps as a plan is only the copy
/// of an hour a record already accounts for. Those copies -- a planned block
/// overlapping a record of the same subject (and, for time that belongs to
/// no task, the same title) -- are dropped, and every other block counts.
fn counted_blocks(blocks: &[TimeBlock]) -> Vec<&TimeBlock> {
    blocks
        .iter()
        .filter(|b| {
            b.kind != BlockKind::Planned
                || !blocks.iter().any(|r| {
                    r.kind == BlockKind::Actual
                        && r.id != b.id
                        && r.subject == b.subject
                        && (b.subject != BlockSubject::Adhoc || r.title == b.title)
                        && r.start < b.end
                        && b.start < r.end
                })
        })
        .collect()
}

/// Every task's plan and result. A task is *planned for* a day when its due
/// date is that day, when it was put off from that day (`deferred_from`), or
/// when time was set aside for it that day: the ways somebody says "this, on
/// that day". A start date is
/// only the earliest sensible one and is not a plan. Cancelled tasks were
/// never to be done and are left out.
fn plan_items(tasks: &[Task], blocks: &[TimeBlock], tz: &TimeZone) -> Vec<PlanItem> {
    let mut blocked: HashMap<_, Vec<Date>> = HashMap::new();
    for b in blocks {
        if let Some(id) = b.subject.task_id() {
            blocked.entry(id).or_default().push(b.local_date);
        }
    }
    tasks
        .iter()
        .filter(|t| t.status != TaskStatus::Cancelled)
        .map(|t| {
            let mut planned: Vec<Date> = t.due_date.into_iter().collect();
            // A task put off was planned for each day it was moved off, and
            // its due date now is only the last of them.
            planned.extend(t.deferred_from.iter().copied());
            planned.extend(blocked.get(&t.id).into_iter().flatten().copied());
            planned.sort();
            planned.dedup();
            let done = (t.status == TaskStatus::Done)
                .then(|| t.completed_at.map(|at| owner_day(at, tz)))
                .flatten();
            PlanItem { planned, done }
        })
        .collect()
}

/// One day's plan against its result.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct DayCount {
    day: Date,
    /// Tasks planned for the day.
    planned: u32,
    /// Of those, done that day.
    kept: u32,
    /// Everything done that day, planned or not.
    done: u32,
}

/// The days from `from` to `to` that had something planned, oldest first.
fn day_counts(items: &[PlanItem], from: Date, to: Date) -> Vec<DayCount> {
    let mut out = Vec::new();
    let mut day = from;
    while day <= to {
        let planned = items.iter().filter(|i| i.planned.contains(&day)).count() as u32;
        if planned > 0 {
            let kept =
                items.iter().filter(|i| i.planned.contains(&day) && i.done == Some(day)).count()
                    as u32;
            let done = items.iter().filter(|i| i.done == Some(day)).count() as u32;
            out.push(DayCount { day, planned, kept, done });
        }
        let Ok(next) = day.tomorrow() else { break };
        day = next;
    }
    out
}

fn average(total: u32, days: usize) -> u32 {
    ((total as f64) / (days as f64)).round() as u32
}

fn day_words(d: &DayCount) -> String {
    format!("{} ({} of {})", d.day.strftime("%a %-d %b"), d.kept, d.planned)
}

/// The plan-against-done line: averages over the days with something planned,
/// then the best and worst of them by the share kept. Empty with no plans.
fn plan_line(days: &[DayCount]) -> String {
    if days.is_empty() {
        return String::new();
    }
    let n = days.len();
    let planned: u32 = days.iter().map(|d| d.planned).sum();
    let kept: u32 = days.iter().map(|d| d.kept).sum();
    let done: u32 = days.iter().map(|d| d.done).sum();
    let mut out = format!(
        "Planned against done, the last {PLAN_DAYS} days ({n} with a plan): about {} tasks \
         planned a day, about {} of them finished that day, about {} tasks done in all.",
        average(planned, n),
        average(kept, n),
        average(done, n)
    );
    if n >= 2 {
        let share = |d: &&DayCount| d.kept as f64 / d.planned as f64;
        let cmp = |a: &&DayCount, b: &&DayCount| {
            share(a).total_cmp(&share(b)).then(a.planned.cmp(&b.planned))
        };
        if let (Some(best), Some(worst)) = (days.iter().max_by(cmp), days.iter().min_by(cmp)) {
            let _ = write!(out, " Best day {}; worst {}.", day_words(best), day_words(worst));
        }
    }
    out
}

/// A task put off at least [`PUT_OFF_AT`] times: its title, how many times,
/// and for how many days it has been open.
#[derive(Debug, Clone, PartialEq, Eq)]
struct PutOff {
    title: String,
    deferrals: u32,
    open_days: i64,
}

fn put_off(tasks: &[Task], today: Date, tz: &TimeZone) -> Vec<PutOff> {
    let mut rows: Vec<PutOff> = tasks
        .iter()
        .filter(|t| t.status.is_open() && t.deferrals >= PUT_OFF_AT)
        .map(|t| PutOff {
            title: one_line(&t.title, TITLE_CHARS),
            deferrals: t.deferrals,
            open_days: i64::from((today - owner_day(t.created_at, tz)).get_days()).max(0),
        })
        .collect();
    rows.sort_by(|a, b| b.deferrals.cmp(&a.deferrals).then(b.open_days.cmp(&a.open_days)));
    rows.truncate(PUT_OFF_SHOWN);
    rows
}

/// One line on what keeps being put off: how many tasks, and the one put off
/// most. The digest's "Stuck" section already lists each with its count, so
/// this says only what that list does not -- how much of the plan it is.
fn put_off_lines(tasks: &[Task], today: Date, tz: &TimeZone) -> String {
    let rows = put_off(tasks, today, tz);
    let Some(worst) = rows.first() else { return String::new() };
    let total = tasks.iter().filter(|t| t.status.is_open() && t.deferrals >= PUT_OFF_AT).count();
    format!(
        "Kept being put off: {total} open {} moved later {PUT_OFF_AT} times or more; most, \
         \"{}\" ({} times, open {} days). Each is under Stuck.",
        if total == 1 { "task" } else { "tasks" },
        worst.title,
        worst.deferrals,
        worst.open_days
    )
}

/// What a block set aside was for, and whether anything came of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Link {
    /// For a task; `done` when it was finished after the block began.
    Task {
        done: bool,
    },
    /// Filed under a goal; `touched` when the goal had activity since.
    Goal {
        touched: bool,
    },
    Nothing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Aside {
    minutes: u64,
    link: Link,
}

fn hours(minutes: u64) -> String {
    let tenths = (minutes * 10 + 30) / 60;
    if tenths.is_multiple_of(10) {
        format!("{}", tenths / 10)
    } else {
        format!("{}.{}", tenths / 10, tenths % 10)
    }
}

/// The time-set-aside line; empty with no blocks.
fn aside_line(blocks: &[Aside]) -> String {
    if blocks.is_empty() {
        return String::new();
    }
    let total: u64 = blocks.iter().map(|b| b.minutes).sum();
    let mut out = format!(
        "Time set aside in the last {WEEK_DAYS} days: {} blocks, {} hours",
        blocks.len(),
        hours(total)
    );
    let tasks = blocks.iter().filter(|b| matches!(b.link, Link::Task { .. })).count();
    let done = blocks.iter().filter(|b| b.link == Link::Task { done: true }).count();
    let goals = blocks.iter().filter(|b| matches!(b.link, Link::Goal { .. })).count();
    let touched = blocks.iter().filter(|b| b.link == Link::Goal { touched: true }).count();
    let nothing = blocks.len() - tasks - goals;
    if tasks > 0 {
        let _ = write!(out, "; {tasks} for a task, of which the task was finished after: {done}");
    }
    if goals > 0 {
        let _ = write!(out, "; {goals} under a goal, which had activity since: {touched}");
    }
    if nothing > 0 {
        let _ = write!(out, "; {nothing} for neither");
    }
    out.push('.');
    out
}

/// Minutes per area name over the window, biggest first, merged by name.
fn rank_areas(rows: Vec<(String, u64)>) -> Vec<(String, u64)> {
    let mut by: BTreeMap<String, u64> = BTreeMap::new();
    for (name, minutes) in rows {
        *by.entry(name).or_default() += minutes;
    }
    let mut out: Vec<_> = by.into_iter().filter(|(_, m)| *m >= 30).collect();
    out.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    out.truncate(AREAS_SHOWN);
    out
}

/// The window's calendar minutes by area. A purpose is an area, or a goal in
/// one (resolved here); time on neither is "Not filed". Per purpose the
/// larger of planned and actual is taken, so a block that was both planned
/// and recorded is not counted twice; subscribed calendars' events are added
/// to their own area.
fn hours_by_area(vault: &Vault, window: PurposeWindow) -> Vec<(String, u64)> {
    let names: HashMap<AreaId, String> =
        vault.areas().unwrap_or_default().into_iter().map(|a| (a.id, a.name)).collect();
    let goal_area: HashMap<_, _> = vault
        .goals(&GoalQuery::default())
        .unwrap_or_default()
        .into_iter()
        .map(|g| (g.id, g.area_id))
        .collect();
    let name = |area: Option<AreaId>| {
        area.and_then(|id| names.get(&id).cloned()).unwrap_or_else(|| "Not filed".into())
    };
    let mut rows = Vec::new();
    for m in vault.time_by_purpose(window).unwrap_or_default() {
        let area = match m.purpose {
            Some(Purpose::Area { id }) => Some(id),
            Some(Purpose::Goal { id }) => goal_area.get(&id).copied(),
            None => None,
        };
        rows.push((name(area), m.actual_minutes.max(m.planned_minutes)));
    }
    for e in vault.events_by_area(window).unwrap_or_default() {
        rows.push((name(e.area_id), e.minutes));
    }
    rank_areas(rows)
}

/// The month's and the week's stated priorities that are still current.
fn priorities(vault: &Vault, today: Date) -> Vec<(&'static str, String)> {
    let book = vault.assistant_book().unwrap_or_default();
    let current = book.priorities.current(today, Weekday::Monday);
    let mut out = Vec::new();
    for (label, p) in [("month", current.month), ("week", current.week)] {
        if let Some(p) = p.filter(|p| p.fresh) {
            out.push((label, one_line(&p.text, PRIORITY_CHARS)));
        }
    }
    out
}

/// The hours-against-priorities line: the areas and their hours, then what
/// they said mattered, laid side by side for the model to judge. Empty with
/// no hours.
fn area_line(areas: &[(String, u64)], priorities: &[(&str, String)]) -> String {
    if areas.is_empty() {
        return String::new();
    }
    let list: Vec<String> = areas.iter().map(|(n, m)| format!("{n} {}h", hours(*m))).collect();
    let mut out =
        format!("Calendar hours by area, the last {WEEK_DAYS} days: {}.", list.join(", "));
    for (label, text) in priorities {
        let _ = write!(out, " Priority this {label}: {text}.");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::date;

    fn item(planned: &[Date], done: Option<Date>) -> PlanItem {
        PlanItem { planned: planned.to_vec(), done }
    }

    #[test]
    fn a_day_counts_what_was_planned_and_kept_and_everything_done() {
        let d1 = date(2026, 11, 20);
        let d2 = date(2026, 11, 21);
        let items = [
            item(&[d1], Some(d1)),
            item(&[d1], Some(d2)),
            item(&[d1], None),
            item(&[], Some(d1)),
            item(&[d2], Some(d2)),
        ];
        let days = day_counts(&items, d1, date(2026, 11, 22));
        assert_eq!(
            days,
            vec![
                DayCount { day: d1, planned: 3, kept: 1, done: 2 },
                DayCount { day: d2, planned: 1, kept: 1, done: 2 },
            ],
            "the empty day is left out and done counts the unplanned task"
        );
    }

    #[test]
    fn the_plan_line_averages_and_names_the_best_and_worst_days() {
        let days = [
            DayCount { day: date(2026, 11, 20), planned: 10, kept: 2, done: 5 },
            DayCount { day: date(2026, 11, 21), planned: 8, kept: 6, done: 7 },
        ];
        let line = plan_line(&days);
        assert!(line.contains("about 9 tasks planned a day"), "{line}");
        assert!(line.contains("about 4 of them finished"), "{line}");
        assert!(line.contains("about 6 tasks done in all"), "{line}");
        assert!(
            line.contains("Best day Sat 21 Nov (6 of 8); worst Fri 20 Nov (2 of 10)"),
            "{line}"
        );
        assert_eq!(plan_line(&[]), "");
    }

    fn block(subject: BlockSubject, at: i64, kind: BlockKind) -> TimeBlock {
        let mut b = TimeBlock::new(subject, jiff::Timestamp::from_second(at).unwrap(), 60, "UTC");
        b.kind = kind;
        b
    }

    #[test]
    fn a_planned_copy_of_a_recorded_hour_is_not_counted_twice() {
        let id = jatayu_core::id::TaskId::new();
        let task = BlockSubject::Task { id };
        let other = BlockSubject::Task { id: jatayu_core::id::TaskId::new() };
        let blocks = [
            block(task, 3_600_000, BlockKind::Actual),
            block(task, 3_600_000, BlockKind::Planned),
            block(other, 3_600_000, BlockKind::Planned),
            block(task, 9_000_000, BlockKind::Actual),
        ];
        let kept = counted_blocks(&blocks);
        assert_eq!(kept.len(), 3, "only the copy of the recorded hour goes");
        assert!(!std::ptr::eq(kept[1], &blocks[1]));
    }

    #[test]
    fn a_task_put_off_was_planned_for_the_day_it_left() {
        let mut t = Task::new("Write it");
        let (d1, d2) = (date(2026, 11, 20), date(2026, 11, 24));
        t.due_date = Some(d2);
        t.deferred_from = vec![d1];
        let items = plan_items(&[t], &[], &TimeZone::UTC);
        assert_eq!(items[0].planned, vec![d1, d2]);
        let days = day_counts(&items, d1, d1);
        assert_eq!(days, vec![DayCount { day: d1, planned: 1, kept: 0, done: 0 }]);
    }

    #[test]
    fn one_day_has_no_best_or_worst() {
        let line = plan_line(&[DayCount { day: date(2026, 11, 20), planned: 4, kept: 1, done: 1 }]);
        assert!(!line.contains("Best"), "{line}");
    }

    #[test]
    fn blocks_are_counted_by_what_came_of_them() {
        let blocks = [
            Aside { minutes: 90, link: Link::Task { done: true } },
            Aside { minutes: 60, link: Link::Task { done: false } },
            Aside { minutes: 30, link: Link::Goal { touched: true } },
            Aside { minutes: 30, link: Link::Nothing },
        ];
        let line = aside_line(&blocks);
        assert!(line.contains("4 blocks, 3.5 hours"), "{line}");
        assert!(line.contains("2 for a task, of which the task was finished after: 1"), "{line}");
        assert!(line.contains("1 under a goal, which had activity since: 1"), "{line}");
        assert!(line.contains("1 for neither"), "{line}");
        assert_eq!(aside_line(&[]), "");
    }

    #[test]
    fn areas_merge_by_name_and_drop_slivers() {
        let ranked = rank_areas(vec![
            ("Work".into(), 600),
            ("Health".into(), 120),
            ("Work".into(), 300),
            ("Home".into(), 10),
        ]);
        assert_eq!(ranked, vec![("Work".to_string(), 900), ("Health".to_string(), 120)]);
    }

    #[test]
    fn hours_and_priorities_sit_side_by_side() {
        let line = area_line(
            &[("Work".into(), 900), ("Health".into(), 90)],
            &[("week", "Ship the beta".into())],
        );
        assert_eq!(
            line,
            "Calendar hours by area, the last 7 days: Work 15h, Health 1.5h. Priority this week: \
             Ship the beta."
        );
        assert_eq!(area_line(&[], &[("week", "x".into())]), "");
    }
}
