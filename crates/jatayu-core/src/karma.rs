//! Karma: what a day's deeds come to, for better and for worse.
//!
//! The application's points, and the thing its ranks will one day be built
//! on. Two decisions shape everything here, and both were the owner's:
//!
//! * **Each app decides what earns Karma**, and Karma must not be easy to
//!   earn across apps. So every source has its own cap, a day has a ceiling
//!   ([`DAY_CEILING`]: a hundred is a well-lived day), and the busywork that
//!   would otherwise farm points -- ten trivial tasks ticked in a minute --
//!   runs into its source's cap long before it reaches the day's.
//! * **Karma can be lost.** A habit somebody is trying to break -- a drink,
//!   a cigarette, an hour past the limit on a screen -- costs Karma on every
//!   day it happens. A well-lived morning does not buy an evening's binge
//!   back, but one bad day does not undo weeks either: a day's losses stop
//!   at [`LOSS_FLOOR`].
//!
//! # Rules, version 2
//!
//! Version 2 is built from the research in `docs/plans/behaviour-change.md`:
//! Karma is information about how a life is going, not a stick.
//!
//! * **The tiny version counts.** A habit with a minimum and a tiny version
//!   ([`crate::tracker::Target::tiny`]) earns on a day the tiny version was
//!   done: a hard day that keeps the habit alive is worth what an easy one
//!   is.
//! * **Coming back is rewarded** ([`DeedKind::Return`]): the first kept day
//!   after [`RETURN_AFTER_MISSED`] missed days, once a week per habit.
//! * **Losses are floored** at [`LOSS_FLOOR`] a day.
//! * **Ranks and Siddhis.** [`Rank`] is the highest threshold lifetime Karma
//!   has reached, written down and never lost. A [`Siddhi`] is earned once,
//!   for a real change, and never taken back.
//!
//! # Derived, not stored
//!
//! A day's Karma is worked out from records the vault already keeps --
//! tasks finished, trackers recorded, journal entries written, time filed
//! under a goal, things got to the end of -- at the moment it is asked for,
//! the way a derived tracker's readings are. Nothing is written per deed, so
//! nothing can go stale when a task is reopened or a reading corrected.
//!
//! What *is* stored is [`KarmaBook::since`]: the day Karma started. Karma
//! starts at zero (the owner's call -- no backfill from history), so a deed
//! dated before that day counts for nothing, however it got into the vault.
//! That also keeps an import of ten years of somebody else's journal from
//! arriving as ten years of Karma.
//!
//! The rules are pure functions of their inputs, here and tested here. The
//! vault's half -- reading the records and handing them over -- is
//! `Vault::karma`.

use crate::store::trackers::TrackerDay;
use crate::tracker::{Period, Standing, Tally, Tracker, TrackerKind, TrackerSource};
use jiff::civil::Date;
use serde::{Deserialize, Serialize};

/// Which version of the rules below a report was scored under. Bumped when a
/// rule changes what a day is worth, so a reader can tell two reports apart.
pub const RULES_VERSION: u32 = 2;

/// The most a day can earn, after every source's own cap. A hundred is a
/// well-lived day; there is no such thing as a two-hundred day.
pub const DAY_CEILING: i32 = 100;

/// A finished task: five, and five more if it was filed under a goal or an
/// area -- work towards something is worth more than work.
pub const TASK_POINTS: i32 = 5;
pub const TASK_PURPOSE_BONUS: i32 = 5;
/// At most this from tasks in one day.
pub const TASK_CAP: i32 = 40;

/// What a tracker earns or costs on a day it counts, when it does not say.
pub const HABIT_DEFAULT: i32 = 5;
/// At most this from habits in one day. Losses are never capped.
pub const HABIT_CAP: i32 = 40;
/// The most one tracker can be set to earn or cost in a day, either way.
pub const HABIT_LIMIT: i32 = 50;

/// Writing in the journal on the day: once a day, however many entries.
pub const JOURNAL_POINTS: i32 = 10;

/// Each whole hour of recorded time filed under a goal or an area.
pub const TIME_POINTS_PER_HOUR: i32 = 5;
pub const TIME_CAP: i32 = 20;

/// Getting to the end of something on a shelf: a book, a series, a game.
pub const FINISHED_POINTS: i32 = 10;
pub const FINISHED_CAP: i32 = 20;

/// Where a deed came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub enum DeedKind {
    /// A task finished that day.
    Task,
    /// A tracker kept -- or, for a habit being broken, a day it slipped.
    Habit,
    /// The journal written in.
    Journal,
    /// Time recorded against a goal or an area.
    Time,
    /// Something on a shelf got to the end of.
    Finished,
    /// Coming back to a habit after a real miss: the return is what is
    /// rewarded, not the streak. See [`RETURN_POINTS`].
    Return,
}

impl DeedKind {
    /// How much of this kind a day can earn. Losses are held to
    /// [`LOSS_FLOOR`] for the day as a whole.
    pub fn cap(self) -> i32 {
        match self {
            DeedKind::Task => TASK_CAP,
            DeedKind::Habit => HABIT_CAP,
            DeedKind::Journal => JOURNAL_POINTS,
            DeedKind::Time => TIME_CAP,
            DeedKind::Finished => FINISHED_CAP,
            DeedKind::Return => RETURN_CAP,
        }
    }
}

/// What coming back to a habit earns: the first day it is kept after at
/// least [`RETURN_AFTER_MISSED`] missed days in a row (pauses do not count as
/// missed), once per tracker per seven days.
pub const RETURN_POINTS: i32 = 5;
/// The most a day can earn from returns.
pub const RETURN_CAP: i32 = 10;
/// How many missed days in a row make the next kept day a return.
pub const RETURN_AFTER_MISSED: u32 = 2;
/// The most a day can lose. Losses used to be uncapped; one bad day should
/// not undo weeks.
pub const LOSS_FLOOR: i32 = -40;

/// The seven ranks, in order. Earned from lifetime Karma and never lost.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize,
)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub enum Rank {
    #[default]
    Shishya,
    Abhyasi,
    Sadhaka,
    Tapasvi,
    Yogi,
    Muni,
    Siddha,
}

impl Rank {
    pub const ALL: [Rank; 7] = [
        Rank::Shishya,
        Rank::Abhyasi,
        Rank::Sadhaka,
        Rank::Tapasvi,
        Rank::Yogi,
        Rank::Muni,
        Rank::Siddha,
    ];

    /// The lifetime Karma at which this rank is reached.
    pub fn threshold(self) -> i64 {
        match self {
            Rank::Shishya => 0,
            Rank::Abhyasi => 300,
            Rank::Sadhaka => 1_000,
            Rank::Tapasvi => 2_500,
            Rank::Yogi => 5_000,
            Rank::Muni => 9_000,
            Rank::Siddha => 15_000,
        }
    }

    /// The name as written: "Shishya".
    pub fn name(self) -> &'static str {
        match self {
            Rank::Shishya => "Shishya",
            Rank::Abhyasi => "Abhyasi",
            Rank::Sadhaka => "Sadhaka",
            Rank::Tapasvi => "Tapasvi",
            Rank::Yogi => "Yogi",
            Rank::Muni => "Muni",
            Rank::Siddha => "Siddha",
        }
    }

    /// The rank `total` lifetime Karma reaches: the highest whose threshold
    /// it has met, Shishya for anything below the first (a negative total
    /// included).
    pub fn for_total(total: i64) -> Rank {
        Rank::ALL.iter().rev().copied().find(|r| total >= r.threshold()).unwrap_or(Rank::Shishya)
    }

    pub fn next(self) -> Option<Rank> {
        Rank::ALL.iter().copied().find(|r| *r > self)
    }
}

/// A rank, and the day it was reached.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct RankReached {
    pub rank: Rank,
    pub on: Date,
}

/// The Siddhis: achievements for real change in a life, never for time in
/// the application. Dated, never taken back, none hidden.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub enum Siddhi {
    /// The first day that came to [`GOOD_DAY`] or more.
    FirstGoodDay,
    /// Came back to a habit three times.
    ThreeReturns,
    /// Kept one habit on at least 24 of 28 days.
    FourWeeks,
    /// Wrote in the journal on 30 days.
    ThirtyEntries,
    /// Fifty days that came to anything good.
    FiftyGoodDays,
    /// A goal marked done.
    GoalDone,
    /// A week in which every day earned something.
    FullWeek,
    /// A hundred tasks finished.
    HundredTasks,
}

impl Siddhi {
    pub const ALL: [Siddhi; 8] = [
        Siddhi::FirstGoodDay,
        Siddhi::ThreeReturns,
        Siddhi::FourWeeks,
        Siddhi::ThirtyEntries,
        Siddhi::FiftyGoodDays,
        Siddhi::GoalDone,
        Siddhi::FullWeek,
        Siddhi::HundredTasks,
    ];

    /// The title as shown.
    pub fn title(self) -> &'static str {
        match self {
            Siddhi::FirstGoodDay => "A good day",
            Siddhi::ThreeReturns => "Came back, three times",
            Siddhi::FourWeeks => "Four weeks kept",
            Siddhi::ThirtyEntries => "Thirty pages",
            Siddhi::FiftyGoodDays => "Fifty good days",
            Siddhi::GoalDone => "A goal reached",
            Siddhi::FullWeek => "A full week",
            Siddhi::HundredTasks => "A hundred things done",
        }
    }

    /// What earns it, in a sentence.
    pub fn earned_by(self) -> &'static str {
        match self {
            Siddhi::FirstGoodDay => "A day that came to 50 Karma or more.",
            Siddhi::ThreeReturns => "Coming back to a habit after missing it, three times.",
            Siddhi::FourWeeks => "Keeping one habit on 24 of 28 days.",
            Siddhi::ThirtyEntries => "Writing in the journal on 30 days.",
            Siddhi::FiftyGoodDays => "Fifty days that earned something.",
            Siddhi::GoalDone => "Marking a goal done.",
            Siddhi::FullWeek => "Seven days in a row that each earned something.",
            Siddhi::HundredTasks => "Finishing a hundred tasks.",
        }
    }
}

/// A day that comes to this or more is a good day.
pub const GOOD_DAY: i32 = 50;

/// A Siddhi, the day it was earned, and what earned it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct SiddhiEarned {
    pub siddhi: Siddhi,
    pub on: Date,
    /// What earned it, in a few words: "Walk, 25 of 28 days".
    pub evidence: String,
}

/// Running counts kept as days settle, which the Siddhis are earned from:
/// a settled day keeps no deeds, so what they came to is counted on the way
/// in.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase", default)]
pub struct KarmaCounts {
    /// Returns to a habit.
    pub returns: u32,
    /// Days that earned anything.
    pub good_days: u32,
    /// Days the journal was written in.
    pub journal_days: u32,
    /// Tasks finished.
    pub tasks: u32,
    /// Days in a row, up to the last settled one, that each earned something.
    pub run: u32,
}

/// Where the person stands: the rank, the next one, and what is left.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct RankStanding {
    pub rank: Rank,
    /// The day the rank was reached; `None` for the first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub since: Option<Date>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<Rank>,
    /// Lifetime Karma still to go to the next rank.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to_next: Option<i64>,
}

/// One thing done (or slipped into) on a day, and what it was worth before
/// any cap.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct Deed {
    pub kind: DeedKind,
    /// What it was: a task's title, a tracker's name, "Wrote in the journal".
    pub label: String,
    /// Signed. A habit being broken is negative.
    pub points: i32,
}

/// One day's Karma.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct KarmaDay {
    pub date: Date,
    /// What the good deeds came to, after every cap. Never negative.
    pub earned: i32,
    /// What the day's slips cost. Never positive, never below [`LOSS_FLOOR`].
    pub lost: i32,
    /// `earned + lost`: the day's Karma.
    pub net: i32,
    /// Every deed, at its own worth before the caps, gains first.
    pub deeds: Vec<Deed>,
}

impl KarmaDay {
    /// Score a day from its deeds.
    ///
    /// Gains are summed per kind and each kind is held to its own cap, then
    /// the whole to [`DAY_CEILING`]. Losses are summed and held to
    /// [`LOSS_FLOOR`].
    pub fn score(date: Date, mut deeds: Vec<Deed>) -> Self {
        let mut gains: std::collections::BTreeMap<DeedKind, i32> = Default::default();
        let mut lost = 0i32;
        for deed in &deeds {
            if deed.points >= 0 {
                *gains.entry(deed.kind).or_default() += deed.points;
            } else {
                lost = lost.saturating_add(deed.points);
            }
        }
        let lost = lost.max(LOSS_FLOOR);
        let earned =
            gains.iter().map(|(kind, sum)| (*sum).min(kind.cap())).sum::<i32>().min(DAY_CEILING);
        deeds.sort_by(|a, b| (b.points >= 0).cmp(&(a.points >= 0)).then(b.points.cmp(&a.points)));
        KarmaDay { date, earned, lost, net: earned + lost, deeds }
    }
}

/// Karma over a window, and in all.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct KarmaReport {
    /// The day Karma started. Nothing before it counts.
    pub since: Date,
    /// Every day's net from `since` to today. Can be below zero.
    pub total: i64,
    /// Today's net, on its own -- what a day so far has come to.
    pub today: i32,
    /// The days asked for that have anything, oldest first. A day with no
    /// deeds is absent rather than a row of zeros.
    pub days: Vec<KarmaDay>,
    /// [`RULES_VERSION`].
    pub rules: u32,
    /// The rank, never lower than the highest reached.
    #[serde(default)]
    pub standing: Option<RankStanding>,
    /// Every Siddhi earned, oldest first.
    #[serde(default)]
    pub siddhis: Vec<SiddhiEarned>,
}

/// What the vault keeps about Karma: when it started, and the days old
/// enough to be settled.
///
/// A day more than [`GRACE_DAYS`] old is **settled**: its earned, lost and
/// net are written down here and never worked out again. That bounds the
/// work a report does -- only the unsettled days and the window being drawn
/// are scored, however long Karma has been running -- and it means a later
/// change to the rules, or to what a tracker is worth, cannot rewrite a
/// month ago. A week's grace is room for a reading logged late or a task
/// ticked the next morning to still count where it belongs.
///
/// Written only by `Vault::settle_karma`, which runs after an unlock -- never
/// by a report, which is a read.
///
/// A sealed singleton of its own rather than a field on the profile or the
/// assistant's settings, because both of those are saved whole from a pane
/// that knows nothing about Karma, and a save that did not carry this day
/// back would restart Karma from zero without anybody noticing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct KarmaBook {
    pub since: Date,
    /// The last settled day; `None` until one is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settled_through: Option<Date>,
    /// Every settled day that came to anything, oldest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub settled: Vec<SettledDay>,
    /// Every rank reached, in order, with its day. Never shortened.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ranks: Vec<RankReached>,
    /// Every Siddhi earned, in order. Never shortened.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub siddhis: Vec<SiddhiEarned>,
    /// Counted as days settle; what the Siddhis are earned from.
    #[serde(default, skip_serializing_if = "is_zero_counts")]
    pub counts: KarmaCounts,
}

fn is_zero_counts(counts: &KarmaCounts) -> bool {
    *counts == KarmaCounts::default()
}

impl KarmaBook {
    /// A book starting on `since`, with nothing settled.
    pub fn new(since: Date) -> Self {
        Self {
            since,
            settled_through: None,
            settled: Vec::new(),
            ranks: Vec::new(),
            siddhis: Vec::new(),
            counts: KarmaCounts::default(),
        }
    }

    /// The highest rank reached and written down; Shishya before any.
    pub fn rank_reached(&self) -> Option<RankReached> {
        self.ranks.iter().max_by_key(|r| r.rank).copied()
    }

    /// The first day still worked out from the records.
    pub fn first_open_day(&self) -> Date {
        self.settled_through.and_then(|d| d.tomorrow().ok()).unwrap_or(self.since).max(self.since)
    }

    /// Every settled day's net, added up.
    pub fn settled_total(&self) -> i64 {
        self.settled.iter().map(|d| i64::from(d.net)).sum()
    }
}

/// A settled day: what it came to, without the deeds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "camelCase")]
pub struct SettledDay {
    pub date: Date,
    pub earned: i32,
    pub lost: i32,
    pub net: i32,
}

/// How many days back are still open: a day older than this is settled.
pub const GRACE_DAYS: i32 = 7;

/// The associated data the [`KarmaBook`] is sealed under.
pub fn book_aad() -> Vec<u8> {
    b"jatayu.karma-book.v1".to_vec()
}

/// What a tracker earns (positive) or costs (negative) on a day it counts,
/// when its own [`Tracker::karma`] is not set.
///
/// * A tracker shaped like a limit -- a maximum on some target and a minimum
///   on none, "at most an hour of TV", "at most seven drinks a week" --
///   costs [`HABIT_DEFAULT`] on a day it slipped (see [`habit_points`]).
/// * A habit recorded by hand -- a tick, an amount -- earns it on a day it
///   is kept.
/// * A dose or a symptom earns nothing: a pill taken is not a deed, and a
///   migraine is certainly not one.
/// * Derived trackers earn nothing by default, except screen time or a
///   Health measure with a target: time on a goal and things finished are
///   already deeds of their own, and counting them twice would be farming.
pub fn default_points(tracker: &Tracker) -> i32 {
    let limit = limit_shaped(tracker);
    let has_min = tracker.targets.iter().any(|t| t.min.is_some());
    match &tracker.source {
        TrackerSource::Manual => match tracker.kind {
            TrackerKind::Check | TrackerKind::Amount if limit => -HABIT_DEFAULT,
            TrackerKind::Check | TrackerKind::Amount => HABIT_DEFAULT,
            TrackerKind::Dose | TrackerKind::Scale => 0,
        },
        TrackerSource::ScreenTime { .. }
        | TrackerSource::Health { .. }
        | TrackerSource::Workouts { .. }
            if limit =>
        {
            -HABIT_DEFAULT
        }
        TrackerSource::ScreenTime { .. }
        | TrackerSource::Health { .. }
        | TrackerSource::Workouts { .. }
            if has_min =>
        {
            HABIT_DEFAULT
        }
        _ => 0,
    }
}

/// What a tracker is worth on a day it counts: its own setting, or
/// [`default_points`], held to [`HABIT_LIMIT`] either way.
pub fn points_for(tracker: &Tracker) -> i32 {
    tracker.karma.unwrap_or_else(|| default_points(tracker)).clamp(-HABIT_LIMIT, HABIT_LIMIT)
}

/// The tracker's daily target on its value, if it has one -- the only kind a
/// single day can be judged against.
pub fn daily_target(tracker: &Tracker) -> Option<&crate::tracker::Target> {
    tracker.targets.iter().find(|t| t.per == Period::Day && t.tally == Tally::Value)
}

/// Is this a habit read a day at a time -- the kind a return or four kept
/// weeks is judged on? It has a daily target of either tally (a check's is
/// "days", and always is: [`Tracker::normalize`] makes it so), or no target
/// at all, which the interface holds to "every day".
pub fn is_daily_habit(tracker: &Tracker) -> bool {
    tracker.targets.is_empty() || tracker.targets.iter().any(|t| t.per == Period::Day)
}

/// Is this a habit being kept down rather than built up: a maximum on some
/// target and a minimum on none? "At most an hour of TV a day", "at most
/// seven drinks a week" and "smoked on at most two days a week" all are,
/// whatever their period -- a day with any of it recorded is a day it
/// happened, which is what a habit being broken costs on.
fn limit_shaped(tracker: &Tracker) -> bool {
    tracker.targets.iter().any(|t| t.max.is_some())
        && tracker.targets.iter().all(|t| t.min.is_none())
}

/// What one tracker's day is worth: `0` when the day does not count.
///
/// A tracker that earns counts on a day it was **kept**: something was
/// recorded (a tick of "done", not a deliberate "not done") and, if there is
/// a daily target, the day kept it ([`crate::tracker::Target::kept_by`]:
/// within its bounds, or at least its tiny version).
///
/// A tracker that costs counts on a day it **slipped**: something was
/// recorded and, if there is a daily target, the day went over it. A
/// weekly or yearly limit cannot be judged a day at a time, so there every
/// day it happens costs. "A
/// drink" with no target costs on every day one is recorded; "at most an
/// hour of TV" costs only on a day past the hour; and logging "no alcohol
/// today" as a deliberate zero costs nothing.
pub fn habit_points(tracker: &Tracker, day: Option<&TrackerDay>) -> i32 {
    let points = points_for(tracker);
    let Some(day) = day.filter(|d| d.count > 0) else { return 0 };
    if points == 0 {
        return 0;
    }
    let value = day.value_for(tracker.kind.aggregate());
    // A check stores 1 for done and 0 for deliberately not done, and every
    // other kind reads the same way: nought drinks, nought minutes, a
    // severity of nought is a day it did not happen, recorded on purpose.
    if day.sum <= 0.0 {
        return 0;
    }
    let target = daily_target(tracker);
    let standing = target.map(|t| t.standing(value));
    let counts = if points > 0 {
        // Kept: within the bounds, or at least the tiny version.
        target.is_none_or(|t| t.kept_by(value))
    } else {
        // A cost with no target is a cost on every day it happens.
        standing.is_none_or(|s| s == Standing::Over)
    };
    if counts { points } else { 0 }
}

/// Whole hours of time on purpose, as points. Part hours earn nothing: the
/// fifty-minute block is a block, the five-minute one is not a deed.
pub fn time_points(minutes: u64) -> i32 {
    i32::try_from(minutes / 60).unwrap_or(i32::MAX).saturating_mul(TIME_POINTS_PER_HOUR)
}

/// What a finished task is worth.
pub fn task_points(purposed: bool) -> i32 {
    TASK_POINTS + if purposed { TASK_PURPOSE_BONUS } else { 0 }
}

/// Did somebody write this entry on (or the morning after) the day it is
/// for? An entry written up a week later is a fine entry and no deed of
/// that day's: otherwise a quiet evening could write a month of Karma.
pub fn written_on_the_day(entry_date: Date, created: Date) -> bool {
    let next = entry_date.tomorrow().unwrap_or(entry_date);
    created == entry_date || created == next
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::id::TrackerId;
    use crate::tracker::Target;

    fn d(s: &str) -> Date {
        s.parse().unwrap()
    }

    fn tracker(kind: TrackerKind) -> Tracker {
        Tracker::new("t", kind)
    }

    fn day(count: u32, sum: f64) -> TrackerDay {
        TrackerDay {
            tracker_id: TrackerId::new(),
            date: d("2026-11-16"),
            count,
            sum,
            max: sum,
            first_at: None,
            last_at: None,
        }
    }

    fn deed(kind: DeedKind, points: i32) -> Deed {
        Deed { kind, label: String::new(), points }
    }

    #[test]
    fn a_kept_habit_earns_and_a_missed_one_does_not() {
        let t = tracker(TrackerKind::Check);
        assert_eq!(habit_points(&t, Some(&day(1, 1.0))), HABIT_DEFAULT);
        assert_eq!(habit_points(&t, None), 0);
        // A deliberate "not done" is not a kept day.
        assert_eq!(habit_points(&t, Some(&day(1, 0.0))), 0);
    }

    #[test]
    fn a_habit_being_broken_costs_on_every_day_it_happens() {
        let mut drink = tracker(TrackerKind::Check);
        drink.karma = Some(-20);
        assert_eq!(habit_points(&drink, Some(&day(1, 1.0))), -20);
        assert_eq!(habit_points(&drink, Some(&day(1, 0.0))), 0, "\"none today\" costs nothing");
        assert_eq!(habit_points(&drink, None), 0);
    }

    #[test]
    fn a_limit_costs_only_past_it() {
        let mut tv = tracker(TrackerKind::Amount);
        tv.targets = vec![Target::at_most(60.0, Period::Day)];
        assert_eq!(default_points(&tv), -HABIT_DEFAULT);
        assert_eq!(habit_points(&tv, Some(&day(1, 45.0))), 0);
        assert_eq!(habit_points(&tv, Some(&day(1, 60.0))), 0, "the bound is inclusive");
        assert_eq!(habit_points(&tv, Some(&day(2, 90.0))), -HABIT_DEFAULT);
    }

    #[test]
    fn a_deliberate_zero_is_a_day_it_did_not_happen_for_every_kind() {
        let mut drinks = tracker(TrackerKind::Amount);
        drinks.karma = Some(-20);
        assert_eq!(habit_points(&drinks, Some(&day(1, 0.0))), 0);
        assert_eq!(habit_points(&drinks, Some(&day(1, 2.0))), -20);
        let run = tracker(TrackerKind::Amount);
        assert_eq!(habit_points(&run, Some(&day(1, 0.0))), 0, "nought minutes is no run");
    }

    #[test]
    fn a_limit_over_any_period_is_a_habit_being_broken() {
        let mut drinks = tracker(TrackerKind::Amount);
        drinks.targets = vec![Target::at_most(7.0, Period::Week)];
        assert_eq!(default_points(&drinks), -HABIT_DEFAULT);
        assert_eq!(habit_points(&drinks, Some(&day(1, 1.0))), -HABIT_DEFAULT);
        let mut smoked = tracker(TrackerKind::Check);
        smoked.targets = vec![Target {
            min: None,
            max: Some(2.0),
            per: Period::Week,
            tally: Tally::Days,
            tiny: None,
        }];
        assert_eq!(default_points(&smoked), -HABIT_DEFAULT);
        // A minimum anywhere makes it a habit being built.
        let mut piano = tracker(TrackerKind::Amount);
        piano.targets = vec![Target::between(60.0, 120.0, Period::Week)];
        assert_eq!(default_points(&piano), HABIT_DEFAULT);
    }

    #[test]
    fn the_open_days_start_after_the_settled_ones() {
        let mut book = KarmaBook::new(d("2026-11-01"));
        assert_eq!(book.first_open_day(), d("2026-11-01"));
        book.settled_through = Some(d("2026-11-09"));
        assert_eq!(book.first_open_day(), d("2026-11-10"));
    }

    #[test]
    fn a_daily_minimum_has_to_be_reached_to_earn() {
        let mut read = tracker(TrackerKind::Amount);
        read.targets = vec![Target::at_least(30.0, Period::Day)];
        assert_eq!(habit_points(&read, Some(&day(1, 10.0))), 0);
        assert_eq!(habit_points(&read, Some(&day(1, 30.0))), HABIT_DEFAULT);
    }

    #[test]
    fn doses_symptoms_and_double_counted_sources_earn_nothing_by_default() {
        assert_eq!(default_points(&tracker(TrackerKind::Dose)), 0);
        assert_eq!(default_points(&tracker(TrackerKind::Scale)), 0);
        let mut time = tracker(TrackerKind::Amount);
        time.source = TrackerSource::Time;
        assert_eq!(default_points(&time), 0);
        let mut finished = tracker(TrackerKind::Amount);
        finished.source = TrackerSource::Finished { kind_id: None };
        assert_eq!(default_points(&finished), 0);
    }

    #[test]
    fn a_tracker_cannot_be_set_past_the_limit() {
        let mut t = tracker(TrackerKind::Check);
        t.karma = Some(1000);
        assert_eq!(points_for(&t), HABIT_LIMIT);
        t.karma = Some(-1000);
        assert_eq!(points_for(&t), -HABIT_LIMIT);
    }

    #[test]
    fn each_kind_is_capped_then_the_day() {
        // Twenty tasks: 200 raw, 40 after the cap.
        let tasks = (0..20).map(|_| deed(DeedKind::Task, 10)).collect::<Vec<_>>();
        let day = KarmaDay::score(d("2026-11-16"), tasks);
        assert_eq!(day.earned, TASK_CAP);

        // Every source at its cap still stops at the ceiling.
        let all = vec![
            deed(DeedKind::Task, 100),
            deed(DeedKind::Habit, 100),
            deed(DeedKind::Journal, 10),
            deed(DeedKind::Time, 100),
            deed(DeedKind::Finished, 100),
        ];
        assert_eq!(KarmaDay::score(d("2026-11-16"), all).earned, DAY_CEILING);
    }

    #[test]
    fn losses_stop_at_the_floor_and_can_take_a_day_below_zero() {
        let deeds =
            vec![deed(DeedKind::Task, 10), deed(DeedKind::Habit, -50), deed(DeedKind::Habit, -50)];
        let day = KarmaDay::score(d("2026-11-16"), deeds);
        assert_eq!((day.earned, day.lost, day.net), (10, LOSS_FLOOR, 10 + LOSS_FLOOR));
        // Under the floor nothing changes.
        let small = KarmaDay::score(d("2026-11-16"), vec![deed(DeedKind::Habit, -20)]);
        assert_eq!(small.lost, -20);
        // Gains first, then losses.
        assert!(day.deeds[0].points > 0);
    }

    #[test]
    fn returns_are_capped_like_any_other_kind() {
        let deeds = (0..5).map(|_| deed(DeedKind::Return, RETURN_POINTS)).collect::<Vec<_>>();
        assert_eq!(KarmaDay::score(d("2026-11-16"), deeds).earned, RETURN_CAP);
    }

    #[test]
    fn the_tiny_version_earns_the_habits_points() {
        let mut read = tracker(TrackerKind::Amount);
        read.targets = vec![Target { tiny: Some(5.0), ..Target::at_least(30.0, Period::Day) }];
        assert_eq!(habit_points(&read, Some(&day(1, 5.0))), HABIT_DEFAULT);
        assert_eq!(habit_points(&read, Some(&day(1, 4.0))), 0);
        // A limit-shaped habit has no tiny version and is unchanged.
        let mut tv = tracker(TrackerKind::Amount);
        tv.targets = vec![Target::at_most(60.0, Period::Day)];
        assert_eq!(habit_points(&tv, Some(&day(1, 90.0))), -HABIT_DEFAULT);
    }

    #[test]
    fn a_rank_is_the_highest_threshold_met() {
        assert_eq!(Rank::for_total(-500), Rank::Shishya);
        assert_eq!(Rank::for_total(0), Rank::Shishya);
        assert_eq!(Rank::for_total(299), Rank::Shishya);
        assert_eq!(Rank::for_total(300), Rank::Abhyasi);
        assert_eq!(Rank::for_total(2_499), Rank::Sadhaka);
        assert_eq!(Rank::for_total(15_000), Rank::Siddha);
        assert_eq!(Rank::for_total(1_000_000), Rank::Siddha);
    }

    #[test]
    fn time_counts_in_whole_hours() {
        assert_eq!(time_points(59), 0);
        assert_eq!(time_points(60), TIME_POINTS_PER_HOUR);
        assert_eq!(time_points(150), 2 * TIME_POINTS_PER_HOUR);
    }

    #[test]
    fn an_entry_counts_only_when_written_on_the_day_or_the_morning_after() {
        assert!(written_on_the_day(d("2026-11-16"), d("2026-11-16")));
        assert!(written_on_the_day(d("2026-11-16"), d("2026-11-17")));
        assert!(!written_on_the_day(d("2026-11-16"), d("2026-11-20")));
        assert!(!written_on_the_day(d("2026-11-16"), d("2026-11-15")));
    }
}
