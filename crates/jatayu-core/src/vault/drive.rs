//! The vault's side of a driven goal ([`crate::purpose::Drive`]): handing a
//! goal over, its plan note, its weekly reviews, and how it is doing.

use std::collections::HashMap;

use jiff::civil::Date;

use super::Vault;
use crate::agent::proactive::Push;
use crate::error::{Error, Result};
use crate::id::{GoalId, ProjectId, TaskId};
use crate::note::{Note, NoteOrigin};
use crate::purpose::{
    Drive, DriveStage, Forecast, Goal, GoalProgress, GoalReview, MAX_GOAL_REVIEWS, MAX_PLAN_CHARS,
    MeasureLine, Purpose,
};
use crate::record::RecordKind;
use crate::richtext::RichDoc;
use crate::store::purpose::GoalQuery;
use crate::store::tasks::{BlockQuery, TaskQuery};
use crate::store::trackers::ReadingQuery;
use crate::task::{BlockSubject, TimeBlock};
use crate::timestamped::Timestamped;
use crate::tracker::{Period, Standing, Target, TargetProgress, Tracker};

/// The most characters one driven goal takes in a digest.
const DIGEST_GOAL_CHARS: usize = 1_500;

impl Vault {
    /// Starts driving a goal (a fresh [`Drive`] at kickoff, `since` today),
    /// or reopens one that was finished or paused -- at kickoff when it has no
    /// plan note, otherwise under way -- keeping its plan and reviews. With
    /// `on: false` the drive is finished and everything on it kept. Refused
    /// on a goal that is done or dropped, and on stopping one that was never
    /// driven.
    pub fn drive_goal(&self, id: GoalId, on: bool, today: Date) -> Result<Goal> {
        self.writable()?;
        let mut goal = self.goal(id)?;
        if !goal.status.is_open() {
            return Err(Error::Invalid(format!(
                "\u{201c}{}\u{201d} is {}, so it cannot be driven",
                goal.title,
                goal.status.as_str()
            )));
        }
        if on {
            match goal.drive.as_mut() {
                None => goal.drive = Some(Drive::new(today)),
                Some(drive) if !drive.is_live() => {
                    drive.stage = if drive.plan_note_id.is_some() {
                        DriveStage::UnderWay
                    } else {
                        DriveStage::Kickoff
                    };
                }
                Some(_) => return Ok(goal),
            }
        } else {
            let Some(drive) = goal.drive.as_mut() else {
                return Err(Error::Invalid(format!(
                    "\u{201c}{}\u{201d} is not being driven",
                    goal.title
                )));
            };
            drive.stage = DriveStage::Finished;
        }
        self.put_driven(goal)
    }

    /// Changes a driven goal's drive with `change` and saves it, after
    /// [`Drive::validate`]. Refused on a goal not being driven. The one path
    /// that writes `Goal::drive`: [`Vault::save_goal`] keeps what is stored.
    pub fn update_drive(
        &self,
        id: GoalId,
        change: impl FnOnce(&mut Drive) -> Result<()>,
    ) -> Result<Goal> {
        self.writable()?;
        let mut goal = self.goal(id)?;
        let Some(drive) = goal.drive.as_mut() else {
            return Err(Error::Invalid(format!(
                "\u{201c}{}\u{201d} is not being driven",
                goal.title
            )));
        };
        change(drive)?;
        drive.validate()?;
        self.put_driven(goal)
    }

    /// Saves a goal with its drive as given, which [`Vault::save_goal`] never
    /// does.
    fn put_driven(&self, mut goal: Goal) -> Result<Goal> {
        goal.touch();
        self.with_domain(super::session::Domain::Purpose, |s| s.purpose().map(|p| p.put_goal(&goal)))?;
        self.wrote(RecordKind::Goal, goal.id);
        self.goal(goal.id)
    }

    /// Writes a driven goal's plan: rewrites its plan note, or makes one --
    /// titled "Plan: <goal>", filed under the goal, written by the assistant
    /// -- and keeps its id on the drive. At most
    /// [`crate::purpose::MAX_PLAN_CHARS`]. Returns the note and, when it
    /// already existed, the note as it was. A goal at kickoff goes under way
    /// once it has a plan.
    pub fn write_goal_plan(&self, id: GoalId, markdown: &str) -> Result<(Note, Option<Note>)> {
        self.writable()?;
        let goal = self.goal(id)?;
        let Some(drive) = &goal.drive else {
            return Err(Error::Invalid(format!(
                "\u{201c}{}\u{201d} is not being driven, so it has no plan",
                goal.title
            )));
        };
        let chars = markdown.trim().chars().count();
        if chars == 0 {
            return Err(Error::Invalid("a plan needs some words".into()));
        }
        if chars > MAX_PLAN_CHARS {
            return Err(Error::Invalid(format!(
                "a plan is at most {MAX_PLAN_CHARS} characters; this one is {chars}. Keep what \
                 matters now and leave the rest out."
            )));
        }
        let title = format!("Plan: {}", goal.title.trim());
        let before = drive.plan_note_id.and_then(|n| self.note(n).ok());
        let note = match &before {
            Some(stored) => {
                if !stored.body.blob_refs().is_empty() {
                    return Err(Error::Invalid(
                        "the plan note has photographs or files in it, and rewriting its text \
                         would take them off the page. Ask them to move those first."
                            .into(),
                    ));
                }
                let mut note = stored.clone();
                note.title = title;
                note.body = RichDoc::from_markdown(markdown.trim());
                note.purpose = Some(goal.purpose());
                note.touch();
                note
            }
            None => {
                let mut note = Note::written_by(NoteOrigin::Assistant, title, markdown.trim());
                note.purpose = Some(goal.purpose());
                note
            }
        };
        self.overwrite_note(&note)?;
        let note_id = note.id;
        self.update_drive(id, |d| {
            d.plan_note_id = Some(note_id);
            if d.stage == DriveStage::Kickoff {
                d.stage = DriveStage::UnderWay;
            }
            Ok(())
        })?;
        Ok((self.note(note_id)?, before))
    }

    /// Adds a weekly review to a driven goal, keeping the newest
    /// [`crate::purpose::MAX_GOAL_REVIEWS`]; a second review on the same day
    /// replaces the first.
    pub fn add_goal_review(&self, id: GoalId, review: GoalReview) -> Result<Goal> {
        self.update_drive(id, |d| {
            d.reviews.retain(|r| r.on != review.on);
            d.reviews.push(review);
            d.reviews.sort_by_key(|r| r.on);
            let extra = d.reviews.len().saturating_sub(MAX_GOAL_REVIEWS);
            d.reviews.drain(..extra);
            Ok(())
        })
    }

    /// How a goal is doing, as of `today`: see [`GoalProgress`].
    pub fn goal_progress(&self, id: GoalId, today: Date) -> Result<GoalProgress> {
        let goal = self.goal(id)?;
        let week_from = Period::Week.start_of(today);
        let week_to = Period::Week.end_from(week_from);
        let now = jiff::Timestamp::now();

        let sessions = self.goal_sessions(&goal, week_from, week_to)?;
        let (mut planned, mut done, mut minutes_planned, mut minutes_done) = (0, 0, 0u32, 0u32);
        for b in &sessions {
            let minutes = block_minutes(b);
            planned += 1;
            minutes_planned += minutes;
            if b.end <= now {
                done += 1;
                minutes_done += minutes;
            }
        }

        let (mut open_tasks, mut tasks_done_this_week) = (0, 0);
        if self.supports_tasks() {
            let tasks = self.tasks(&TaskQuery::default())?;
            let filed = self.purposes_of_tasks(tasks.iter())?;
            let zone = self.zone();
            for t in tasks.iter().filter(|t| filed.get(&t.id) == Some(&goal.purpose())) {
                if t.status.is_open() {
                    open_tasks += 1;
                } else if t.status == crate::task::TaskStatus::Done
                    && t.completed_at.is_some_and(|c| {
                        let day = c.to_zoned(zone.clone()).date();
                        day >= week_from && day <= today
                    })
                {
                    tasks_done_this_week += 1;
                }
            }
        }

        let plan = goal
            .drive
            .as_ref()
            .and_then(|d| d.plan_note_id)
            .and_then(|n| self.note(n).ok())
            .map(|n| n.body.to_markdown());
        Ok(GoalProgress {
            goal_id: id,
            plan,
            measures: self.goal_measures(&goal, today)?,
            sessions_planned: planned,
            sessions_done: done,
            minutes_planned,
            minutes_done,
            open_tasks,
            tasks_done_this_week,
            weeks_left: goal.horizon.map(|h| (h - today).get_days().div_euclid(7).into()),
            last_review: goal.drive.as_ref().and_then(|d| d.last_review().cloned()),
        })
    }

    /// The time blocks filed under a goal -- by their own purpose, else their
    /// task's or project's -- on `from..=to`, in time order.
    fn goal_sessions(&self, goal: &Goal, from: Date, to: Date) -> Result<Vec<TimeBlock>> {
        if !self.supports_tasks() {
            return Ok(Vec::new());
        }
        let blocks = self.blocks(&BlockQuery::between(from, to))?;
        let mut tasks: HashMap<TaskId, Option<Purpose>> = HashMap::new();
        let mut projects: HashMap<ProjectId, Option<Purpose>> = HashMap::new();
        let mut mine = Vec::new();
        for b in blocks {
            let purpose = match (b.purpose, &b.subject) {
                (Some(p), _) => Some(p),
                (None, BlockSubject::Task { id }) => {
                    let task = match tasks.get(id) {
                        Some(p) => *p,
                        None => {
                            let task = self.task(*id).ok();
                            let p = task.as_ref().and_then(|t| t.purpose).or_else(|| {
                                task.as_ref()
                                    .and_then(|t| t.project_id)
                                    .and_then(|pid| self.project_purpose(pid, &mut projects))
                            });
                            tasks.insert(*id, p);
                            p
                        }
                    };
                    task
                }
                (None, BlockSubject::Project { id }) => self.project_purpose(*id, &mut projects),
                (None, BlockSubject::Adhoc) => None,
            };
            if purpose == Some(goal.purpose()) {
                mine.push(b);
            }
        }
        mine.sort_by_key(|b| b.start);
        Ok(mine)
    }

    fn project_purpose(
        &self,
        id: ProjectId,
        cache: &mut HashMap<ProjectId, Option<Purpose>>,
    ) -> Option<Purpose> {
        *cache.entry(id).or_insert_with(|| self.project(id).ok().and_then(|p| p.purpose))
    }

    /// Each live tracker filed under the goal, in words, against its targets.
    fn goal_measures(&self, goal: &Goal, today: Date) -> Result<Vec<MeasureLine>> {
        if !self.supports_trackers() {
            return Ok(Vec::new());
        }
        let trackers: Vec<Tracker> = self
            .trackers()?
            .into_iter()
            .filter(|t| !t.archived && t.purpose == Some(goal.purpose()))
            .collect();
        let measured = self.target_progress(&trackers, today)?;
        let mut out = Vec::new();
        for t in &trackers {
            let each = measured.iter().find(|(m, _)| m.id == t.id).map(|(_, e)| e.as_slice());
            let (line, standing) = match each {
                Some(each) if !each.is_empty() => {
                    let words: Vec<(String, &'static str)> =
                        each.iter().map(|(g, p)| measure_words(t, g, p)).collect();
                    let standing = words.first().map(|(_, s)| (*s).to_string());
                    (words.into_iter().map(|(l, _)| l).collect::<Vec<_>>().join("; "), standing)
                }
                _ => (self.last_answer(t, today)?, None),
            };
            out.push(MeasureLine {
                tracker_id: t.id,
                name: t.name.clone(),
                line,
                standing,
                question: t.question.clone(),
            });
        }
        Ok(out)
    }

    /// The latest value a tracker without a target has, in words.
    fn last_answer(&self, tracker: &Tracker, today: Date) -> Result<String> {
        let from = today.checked_sub(jiff::Span::new().days(90)).unwrap_or(today);
        let query = ReadingQuery {
            tracker_ids: vec![tracker.id],
            ..ReadingQuery::between(from, today)
        };
        let days = self.tracker_days(&query)?;
        Ok(match days.iter().filter(|d| tracker.recorded(d)).max_by_key(|d| d.date) {
            Some(d) => format!(
                "last: {} on {}",
                tracker.format_value(d.value_for(tracker.aggregate())),
                d.date
            ),
            None => "nothing recorded yet".into(),
        })
    }

    /// Every goal being driven (kickoff or under way), each as a few
    /// plain lines for a dream's digest: the goal with its stage, push and
    /// weeks left; its why and rhythm; each measure against its target; this
    /// week's sessions planned and done and the days still ahead with none;
    /// yesterday's session and whether a measure moved; the last review; and
    /// the ids the tools take. A goal paused gets one line. Empty when none
    /// is driven. Each goal stays under about 1,500 characters.
    pub fn driven_goals_digest(&self, today: Date) -> Result<Vec<String>> {
        if !self.supports_purpose() {
            return Ok(Vec::new());
        }
        let zone = self.zone();
        let clock = |b: &TimeBlock| {
            let (s, e) = (b.start.to_zoned(zone.clone()), b.end.to_zoned(zone.clone()));
            format!("{}-{}", s.strftime("%H:%M"), e.strftime("%H:%M"))
        };
        let mut out = Vec::new();
        for goal in self.goals(&GoalQuery::open())? {
            let Some(drive) = &goal.drive else { continue };
            if drive.stage == DriveStage::Paused {
                out.push(format!(
                    "{} -- driving paused since {}; goal id {}",
                    goal.title, drive.since, goal.id
                ));
                continue;
            }
            if !drive.is_live() {
                continue;
            }
            let progress = self.goal_progress(goal.id, today)?;
            let stage = match drive.stage {
                DriveStage::Kickoff => "kickoff",
                _ => "under way",
            };
            let push = match drive.push {
                Some(Push::Gentle) => "gentle",
                Some(Push::Firm) => "firm",
                Some(Push::Steady) => "steady",
                None => "the usual push",
            };
            let left = match progress.weeks_left {
                Some(w) if w < 0 => format!("{} weeks past its date", -w),
                Some(w) => format!("{w} weeks left"),
                None => "no date".into(),
            };
            let mut lines = vec![format!("{} -- {stage}, push {push}, {left}", goal.title)];
            let short = |text: &str, max: usize| -> String {
                let one: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
                if one.chars().count() > max {
                    format!("{}...", one.chars().take(max).collect::<String>())
                } else {
                    one
                }
            };
            if !drive.why.trim().is_empty() {
                lines.push(format!("Why: {}", short(&drive.why, 250)));
            }
            if !drive.rhythm.trim().is_empty() {
                lines.push(format!("Rhythm: {}", short(&drive.rhythm, 250)));
            }
            for m in progress.measures.iter().take(5) {
                lines.push(format!("Measure {}: {}", m.name, short(&m.line, 200)));
            }

            let week_from = Period::Week.start_of(today);
            let week_to = Period::Week.end_from(week_from);
            let sessions = self.goal_sessions(&goal, week_from, week_to)?;
            let mut ahead = Vec::new();
            let mut day = today;
            while day <= week_to {
                if !sessions.iter().any(|b| b.local_date == day) {
                    ahead.push(day.strftime("%a").to_string());
                }
                day = match day.tomorrow() {
                    Ok(d) => d,
                    Err(_) => break,
                };
            }
            let none_ahead = if ahead.is_empty() {
                "every day left has one".to_string()
            } else {
                format!("no session on {}", ahead.join(", "))
            };
            lines.push(format!(
                "This week: {} of {} sessions done ({} of {} min); {none_ahead}",
                progress.sessions_done,
                progress.sessions_planned,
                progress.minutes_done,
                progress.minutes_planned
            ));

            if let Ok(yesterday) = today.yesterday() {
                let held: Vec<String> = self
                    .goal_sessions(&goal, yesterday, yesterday)?
                    .iter()
                    .map(|b| clock(b))
                    .collect();
                if !held.is_empty() {
                    let moved = self.measures_moved(&goal, yesterday)?;
                    lines.push(format!(
                        "Yesterday: session {}; {}",
                        held.join(", "),
                        if moved {
                            "a measure recorded something that day"
                        } else {
                            "no measure recorded anything that day, so check whether it happened"
                        }
                    ));
                }
            }

            if let Some(r) = drive.last_review() {
                let forecast = match r.forecast {
                    Forecast::OnTrack => "on track",
                    Forecast::AtRisk => "at risk",
                    Forecast::OffTrack => "off track",
                };
                let mut line = format!("Last review {}: {forecast}. {}", r.on, short(&r.summary, 200));
                if !r.next.trim().is_empty() {
                    line.push_str(&format!(" Next: {}", short(&r.next, 200)));
                }
                lines.push(line);
            }
            match drive.plan_note_id {
                Some(note) if drive.stage == DriveStage::UnderWay => {
                    lines.push(format!("Plan note id {note}; goal id {}", goal.id))
                }
                Some(note) => lines.push(format!(
                    "Plan written but not yet under way; plan note id {note}; goal id {}",
                    goal.id
                )),
                None => lines.push(format!("No plan yet; goal id {}", goal.id)),
            }

            // Held to the cap by cutting the middle first: the heading and the
            // ids at the ends are what the tools need.
            let mut total: usize = lines.iter().map(|l| l.chars().count() + 1).sum();
            while total > DIGEST_GOAL_CHARS && lines.len() > 2 {
                let cut = lines.remove(lines.len() - 2);
                total -= cut.chars().count() + 1;
            }
            out.push(lines.join("\n"));
        }
        Ok(out)
    }

    /// Did any tracker filed under the goal have something on `day`?
    fn measures_moved(&self, goal: &Goal, day: Date) -> Result<bool> {
        if !self.supports_trackers() {
            return Ok(false);
        }
        let ids: Vec<_> = self
            .trackers()?
            .into_iter()
            .filter(|t| !t.archived && t.purpose == Some(goal.purpose()))
            .map(|t| t.id)
            .collect();
        if ids.is_empty() {
            return Ok(false);
        }
        let query = ReadingQuery { tracker_ids: ids, ..ReadingQuery::between(day, day) };
        Ok(self.tracker_days(&query)?.iter().any(|d| d.sum > 0.0))
    }
}

/// A block's minutes, whole.
fn block_minutes(b: &TimeBlock) -> u32 {
    u32::try_from(((b.end.as_second() - b.start.as_second()).max(0)) / 60).unwrap_or(u32::MAX)
}

/// One target in words, with how it stands: `met`, `onPace`, `short`, `over`
/// or `unrecorded`.
fn measure_words(t: &Tracker, target: &Target, p: &TargetProgress) -> (String, &'static str) {
    let when = match target.per {
        Period::Day => "today",
        Period::Week => "this week",
        Period::Month => "this month",
        Period::Quarter => "this quarter",
        Period::Year => "this year",
    };
    let standing = if p.standing == Standing::Over {
        "over"
    } else if target.min.is_none() {
        "met"
    } else if p.standing == Standing::Within || p.kept {
        "met"
    } else if p.value <= 0.0 {
        "unrecorded"
    } else if p.on_pace.is_some_and(|pace| p.value >= pace) {
        "onPace"
    } else {
        "short"
    };
    let word = match standing {
        "met" => "met",
        "onPace" => "on pace",
        "over" => "over",
        "unrecorded" => "nothing yet",
        _ => "behind",
    };
    (
        format!("{} {when}; target {} -- {word}", t.format_value(p.value), target.describe(&t.unit)),
        standing,
    )
}
