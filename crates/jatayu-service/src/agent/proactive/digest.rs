//! What the assistant reads of the person's life when it plans: the nightly
//! dream reads it beside yesterday's digest, and a daytime run of the nightly
//! dream reads it with yesterday in it, under the playbook and what woke it.

use std::fmt::Write as _;
use std::sync::Arc;

use jatayu_core::Vault;
use jatayu_core::agent::proactive::prompts::{DAYTIME, PLAYBOOK};
use jatayu_core::agent::proactive::{AssistantBook, Situation};
use jatayu_core::routine::DreamScope;
use jiff::civil::{Date, Weekday};
use jiff::tz::TimeZone;
use jiff::{SignedDuration, Timestamp, Zoned};

use crate::service::Service;

/// The marker between a run's instructions and its digest: the dream's own,
/// since a daytime run is a run of the nightly dream.
pub use jatayu_core::dream::DIGEST_MARKER;

/// Stuck tasks listed.
const STUCK_SHOWN: usize = 8;
/// Trackers with a target listed under habits.
const HABITS_SHOWN: usize = 15;
/// Goals listed in all, and projects.
const GOALS_SHOWN: usize = 20;
const PROJECTS_SHOWN: usize = 12;
/// Messages of today's thread, and how much of each.
const THREAD_SHOWN: usize = 20;
const MESSAGE_CHARS: usize = 400;
/// Contacts listed, from the last three days.
const CONTACTS_SHOWN: usize = 25;
/// How much of the picture and of the yesterday digest are read in full.
const YESTERDAY_CHARS: usize = 6_000;
/// Days of history a habit is read over, which is what its `best` and
/// `returns` are counted across.
const HABIT_HISTORY_DAYS: i64 = 120;

/// The whole first message of a daytime run of the nightly dream: the
/// playbook, the daytime instructions with what woke it, the person's own
/// paragraph on the routine, and the digest -- with yesterday in it -- fenced
/// as untrusted.
///
/// Blocking: it reads the vault throughout.
pub fn daytime_prompt(service: &Arc<Service>, vault: &Vault, woke: &str, extra: &str) -> String {
    let mut prompt = String::from(PLAYBOOK);
    prompt.push_str("\n\n");
    // How to give feedback, while there is feedback to give.
    let feedback = vault.agent_settings().unwrap_or_default().growth.cadence
        != jatayu_core::agent::growth::Cadence::Off;
    if feedback {
        prompt.push_str(jatayu_core::agent::growth::prompts::MENTOR);
        prompt.push_str("\n\n");
    }
    prompt.push_str(DAYTIME);
    prompt.push_str("\n\nWhat woke you: ");
    prompt.push_str(woke.trim());
    // The person's own paragraph stays outside the fence: it is theirs.
    let extra = extra.trim();
    if !extra.is_empty() {
        prompt.push_str("\n\n");
        prompt.push_str(extra);
    }
    prompt.push_str("\n\n");
    prompt.push_str(DIGEST_MARKER);
    prompt.push_str("\n\n");
    prompt.push_str(&crate::agent::fenced_as_untrusted(
        "the digest: what their records say about their life and about how you have reached \
         them, much of it written by other people",
        &digest(service, vault),
    ));
    prompt
}

/// The digest a daytime run reads, as Markdown: one heading per section,
/// each cut to a sensible size -- the situation; their priorities; the
/// picture as it stands; goals, projects and tracker standings with each
/// habit's consistency; what is stuck; the calendar today and tomorrow with
/// its free stretches; yesterday's dream digest; the day's first and last
/// sign of the owner over two weeks and their usual day; the last three days'
/// contacts and what came of them; and the thread so far today. What cannot
/// be read is left out, never an error: the assistant works with what it has.
pub fn digest(service: &Arc<Service>, vault: &Vault) -> String {
    sections(service, vault, true)
}

/// [`digest`] without yesterday: what the nightly dream reads of their life
/// beside its own digest of yesterday, which it already has.
pub fn life(service: &Arc<Service>, vault: &Vault) -> String {
    sections(service, vault, false)
}

fn sections(service: &Arc<Service>, vault: &Vault, with_yesterday: bool) -> String {
    let settings = vault.agent_settings().unwrap_or_default();
    let tz = settings.zone();
    let now = service.now().to_zoned(tz.clone());
    // The owner's day, as everything else the assistant reckons: a run at
    // half past midnight is still in the day before.
    let today = jatayu_core::agent::proactive::owner_day(now.timestamp(), &tz);
    let book = vault.assistant_book().unwrap_or_default();
    let situation = crate::agent::proactive::situation::situation(service, vault, &book);
    let tier = vault
        .nightly_dream()
        .ok()
        .flatten()
        .and_then(|r| r.model)
        // The tier the run itself is on, worked out as the scheduler does --
        // a routine left on Medium is stored with no model -- since it is what
        // decides whose mail this digest may carry to it.
        .unwrap_or(jatayu_core::llm::ModelTier::Medium);

    let mut out = String::new();
    section(&mut out, "Now", &situation.to_markdown(&tz));
    section(&mut out, "How they want you to work", &how_to_work(&settings));
    section(&mut out, "Their priorities", &priorities(&book, today));
    section(&mut out, "The picture as it stands", &picture(vault));
    section(&mut out, "Goals and projects", &goals_and_projects(vault));
    if with_yesterday {
        // The nightly dream's own digest carries these; a daytime run has no
        // such digest, so it reads them here.
        let driven = vault.driven_goals_digest(today).unwrap_or_default().join("\n\n");
        if !driven.trim().is_empty() {
            section(&mut out, "Goals you drive", &driven);
        }
    }
    section(&mut out, "Habits", &habits(vault, &book, today));
    section(&mut out, "Karma", &karma(vault, today));
    // Said rather than left as "(nothing)": nothing here means none may be
    // given, not that none is waiting.
    let feedback = crate::agent::growth::section(service, vault, tier, !with_yesterday);
    section(
        &mut out,
        "Feedback",
        if feedback.trim().is_empty() {
            "Switched off: offer none and settle none."
        } else {
            &feedback
        },
    );
    section(&mut out, "Stuck", &stuck(vault, today, &tz));
    section(&mut out, "Calendar today and tomorrow", &calendar(vault, &situation, &now));
    if with_yesterday {
        section(&mut out, "Yesterday", &yesterday(vault, &now, tier));
    }
    section(&mut out, "Their rhythm", &rhythm(&book, &now, &tz));
    section(&mut out, "Your contacts", &contacts(&book, now.timestamp(), &tz));
    section(&mut out, "Today's thread so far", &thread(vault, &book, today));
    out
}

/// One section: its heading, then `body`, or "nothing" when there is none.
fn section(out: &mut String, heading: &str, body: &str) {
    let body = body.trim();
    let _ = write!(out, "## {heading}\n\n");
    out.push_str(if body.is_empty() { "(nothing)" } else { body });
    out.push_str("\n\n");
}

fn cut(text: &str, most: usize) -> String {
    let text = text.trim();
    match text.char_indices().nth(most) {
        Some((at, _)) => format!("{}\u{2026}", text[..at].trim_end()),
        None => text.to_string(),
    }
}

fn one_line(text: &str, most: usize) -> String {
    cut(&text.split_whitespace().collect::<Vec<_>>().join(" "), most)
}

/// The lower-case name an enum serialises as.
fn name_of<T: serde::Serialize>(value: &T) -> String {
    serde_json::to_value(value)
        .ok()
        .and_then(|v| v.as_str().map(str::to_string))
        .unwrap_or_default()
}

/// What they chose in Settings about how the assistant reaches them: how hard
/// to push, whether it may reach them yet or is practising, whether it may
/// call, and their night.
fn how_to_work(settings: &jatayu_core::AgentSettings) -> String {
    use jatayu_core::agent::proactive::Push;
    let push = match settings.push {
        Push::Gentle => "gentle -- few contacts, soft wording, never blunt",
        Push::Steady => "steady -- present every day, direct when it matters",
        Push::Firm => {
            "firm -- hold them to what they said, say plainly when something is slipping, \
             follow up"
        }
    };
    let night = settings.night();
    [
        format!("- How hard to push: {push}"),
        if settings.reach_out {
            "- Reaching out: on".to_string()
        } else {
            "- Reaching out: off -- you are practising: decide as if it were on; what you \
             would send is kept for them to read, not sent"
                .to_string()
        },
        if settings.calls {
            "- Calls: allowed, for what matters, after a message did not land, never in their \
             night"
                .to_string()
        } else {
            "- Calls: not allowed".to_string()
        },
        format!(
            "- Their night: {} to {}{}",
            night.start,
            night.end,
            if settings.quiet_hours.enabled {
                " (their quiet hours)"
            } else {
                " (not set; the usual)"
            }
        ),
    ]
    .join("\n")
}

fn priorities(book: &AssistantBook, today: Date) -> String {
    let current = book.priorities.current(today, Weekday::Monday);
    let line = |label: &str, p: &Option<jatayu_core::agent::proactive::CurrentPriority>| match p {
        Some(p) => format!(
            "- {label}: {} (said {}{})",
            p.text,
            p.set_on.strftime("%a %-d %b"),
            if p.fresh { "" } else { ", no longer current: ask again" },
        ),
        None => format!("- {label}: not said yet"),
    };
    [
        line("This month", &current.month),
        line("This week", &current.week),
        line("Today", &current.day),
    ]
    .join("\n")
}

fn picture(vault: &Vault) -> String {
    match vault.picture_note() {
        Ok(Some(note)) => {
            let markdown = note.body.to_markdown();
            format!(
                "(last written {})\n\n{}",
                note.updated_at.strftime("%Y-%m-%d"),
                cut(&markdown, jatayu_core::agent::proactive::MAX_PICTURE_CHARS),
            )
        }
        _ => {
            "None yet: this is the first time you are looking. Write it with write_picture.".into()
        }
    }
}

fn goals_and_projects(vault: &Vault) -> String {
    use jatayu_core::purpose::{GoalStatus, Purpose};
    use jatayu_core::store::purpose::GoalQuery;
    let mut out = String::new();
    if vault.supports_purpose() {
        let areas: Vec<_> =
            vault.areas().unwrap_or_default().into_iter().filter(|a| !a.archived).collect();
        let goals = vault
            .goals(&GoalQuery { statuses: vec![GoalStatus::Active], ..GoalQuery::default() })
            .unwrap_or_default();
        let mut shown = 0;
        for area in &areas {
            let mut mine: Vec<_> = goals.iter().filter(|g| g.area_id == area.id).collect();
            if mine.is_empty() {
                continue;
            }
            mine.sort_by_key(|g| g.horizon.unwrap_or(Date::constant(9999, 12, 31)));
            let _ = writeln!(out, "**{}**", area.name);
            for goal in mine {
                if shown == GOALS_SHOWN {
                    break;
                }
                shown += 1;
                // A goal it drives is told in full under "Goals you drive";
                // here it is only marked, so the same plan
                // and measures are not read twice.
                let driven = if goal.drive.as_ref().is_some_and(|d| {
                    matches!(
                        d.stage,
                        jatayu_core::purpose::DriveStage::Kickoff
                            | jatayu_core::purpose::DriveStage::UnderWay
                    )
                }) {
                    " [you drive this one]"
                } else {
                    ""
                };
                let _ = match goal.horizon {
                    Some(h) => writeln!(out, "- {} (by {h}){driven}", goal.title),
                    None => writeln!(out, "- {}{driven}", goal.title),
                };
            }
        }
        if shown == GOALS_SHOWN {
            out.push_str("- ...and more goals, cut for length\n");
        }
        if !out.is_empty() {
            out.push('\n');
        }
        if vault.supports_tasks() {
            let projects: Vec<_> = vault
                .projects()
                .unwrap_or_default()
                .into_iter()
                .filter(|p| p.status == jatayu_core::task::ProjectStatus::Active)
                .collect();
            if !projects.is_empty() {
                out.push_str("Active projects:\n");
            }
            for project in projects.iter().take(PROJECTS_SHOWN) {
                let under = match &project.purpose {
                    Some(Purpose::Goal { id }) => goals
                        .iter()
                        .find(|g| g.id == *id)
                        .map(|g| format!(", for the goal \u{201c}{}\u{201d}", g.title)),
                    Some(Purpose::Area { id }) => {
                        areas.iter().find(|a| a.id == *id).map(|a| format!(", under {}", a.name))
                    }
                    None => None,
                }
                .unwrap_or_default();
                let due = project.due_date.map(|d| format!(", due {d}")).unwrap_or_default();
                let _ = writeln!(out, "- {}{under}{due}", project.name);
            }
            if projects.len() > PROJECTS_SHOWN {
                out.push_str("- ...and more projects, cut for length\n");
            }
        }
    }
    out
}

fn habits(vault: &Vault, book: &AssistantBook, today: Date) -> String {
    use jatayu_core::store::trackers::ReadingQuery;
    if !vault.supports_trackers() {
        return String::new();
    }
    let trackers: Vec<_> = vault
        .trackers()
        .unwrap_or_default()
        .into_iter()
        .filter(|t| !t.archived && !t.targets.is_empty())
        .collect();
    let mut out = String::new();
    for tracker in trackers.iter().take(HABITS_SHOWN) {
        let Some(target) = jatayu_core::habit::streak_target(tracker) else { continue };
        let days = vault
            .tracker_days(&ReadingQuery {
                tracker_ids: vec![tracker.id],
                from: today.checked_sub(SignedDuration::from_hours(24 * HABIT_HISTORY_DAYS)).ok(),
                to: Some(today),
                ..ReadingQuery::default()
            })
            .unwrap_or_default();
        let paused = |d: Date| book.paused_on(d);
        let stats = jatayu_core::habit::habit_stats(tracker, target, &days, today, &paused);
        // `describe` already says the tiny version ("5 at the least").
        let mut line = format!("- {}: {}", tracker.name, target.describe(&tracker.unit));
        match stats {
            Some(s) => {
                let _ = write!(
                    line,
                    " -- kept {} of the last {} {}; streak {}, best {}",
                    s.kept, s.of, s.unit, s.streak, s.best
                );
                if s.shields > 0 {
                    let _ = write!(line, ", {} shield(s)", s.shields);
                }
                if s.returns > 0 {
                    let _ = write!(line, ", came back {} time(s)", s.returns);
                }
                match (s.kept_now, s.last_kept) {
                    (true, _) => line.push_str("; kept in the open period"),
                    (false, Some(d)) => {
                        let _ = write!(line, "; last kept {d}");
                    }
                    (false, None) => line.push_str("; never kept yet"),
                }
            }
            None => line.push_str(" -- no read on it yet"),
        }
        out.push_str(&line);
        out.push('\n');
    }
    if trackers.len() > HABITS_SHOWN {
        out.push_str("- ...and more, cut for length\n");
    }
    out
}

fn karma(vault: &Vault, today: Date) -> String {
    let from = today.checked_sub(SignedDuration::from_hours(24 * 6)).unwrap_or(today);
    let Ok(report) = vault.karma(from, today, today) else { return String::new() };
    let mut out =
        format!("Total {} since {}; today so far {}.\n", report.total, report.since, report.today);
    if !report.days.is_empty() {
        let nets: Vec<String> =
            report.days.iter().map(|d| format!("{} {:+}", d.date.strftime("%a"), d.net)).collect();
        let _ = writeln!(out, "Last seven days: {}.", nets.join(", "));
    }
    if let Some(standing) = &report.standing {
        let _ = write!(out, "Standing: {}", standing.rank.name());
        if let (Some(next), Some(to_next)) = (standing.next, standing.to_next) {
            let _ = write!(out, ", {to_next} to {}", next.name());
        }
        out.push_str(".\n");
    }
    out
}

fn stuck(vault: &Vault, today: Date, tz: &TimeZone) -> String {
    use jatayu_core::store::tasks::TaskQuery;
    use jatayu_core::task::{Assignee, TaskStatus};
    if !vault.supports_tasks() {
        return String::new();
    }
    let open = vault
        .tasks(&TaskQuery {
            statuses: vec![TaskStatus::Todo, TaskStatus::Doing, TaskStatus::Blocked],
            assignee: Some(Assignee::Owner),
            ..TaskQuery::default()
        })
        .unwrap_or_default();
    let days_between = |from: Date, to: Date| i64::from((to - from).get_days());
    let mut rows: Vec<(u32, i64, i64, String)> = open
        .iter()
        .map(|t| {
            let overdue = t.due_date.map_or(0, |d| days_between(d, today).max(0));
            let age = days_between(t.created_at.to_zoned(tz.clone()).date(), today).max(0);
            let mut line = t.title.clone();
            let mut facts = Vec::new();
            if t.deferrals > 0 {
                facts.push(format!("put off {} time(s)", t.deferrals));
            }
            if overdue > 0 {
                facts.push(format!("{overdue} day(s) overdue"));
            }
            facts.push(format!("{age} day(s) old"));
            let _ = write!(line, " ({})", facts.join(", "));
            (t.deferrals, overdue, age, line)
        })
        // Only what is actually stuck: put off, late, or a week old.
        .filter(|(deferrals, overdue, age, _)| *deferrals > 0 || *overdue > 0 || *age >= 7)
        .collect();
    rows.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.cmp(&a.1)).then(b.2.cmp(&a.2)));
    rows.into_iter()
        .take(STUCK_SHOWN)
        .map(|(.., line)| format!("- {line}"))
        .collect::<Vec<_>>()
        .join("\n")
}

fn calendar(vault: &Vault, situation: &Situation, now: &Zoned) -> String {
    use jatayu_core::store::calendars::EventQuery;
    if !vault.supports_calendars() {
        return String::new();
    }
    let today = jatayu_core::agent::proactive::owner_day(now.timestamp(), now.time_zone());
    let Ok(tomorrow) = today.tomorrow() else { return String::new() };
    let mut events = vault.events(&EventQuery::between(today, tomorrow)).unwrap_or_default();
    events.sort_by_key(|e| e.start);
    let tz = now.time_zone().clone();
    let mut out = String::new();
    for day in [today, tomorrow] {
        let _ = writeln!(out, "**{}**", if day == today { "Today" } else { "Tomorrow" });
        let mine: Vec<_> =
            events.iter().filter(|e| e.local_date <= day && e.end_date >= day).collect();
        if mine.is_empty() {
            out.push_str("- nothing on\n");
        }
        for e in mine {
            let when = if e.all_day {
                "all day".to_string()
            } else {
                format!(
                    "{}\u{2013}{}",
                    e.start.to_zoned(tz.clone()).strftime("%H:%M"),
                    e.end.to_zoned(tz.clone()).strftime("%H:%M")
                )
            };
            let people = match e.attendees.len() {
                0 => String::new(),
                n => format!(", {n} attendee(s)"),
            };
            let _ = writeln!(out, "- {when} {}{people}", one_line(&e.title, 80));
        }
    }
    if !situation.gaps.is_empty() {
        let gaps: Vec<String> = situation
            .gaps
            .iter()
            .map(|g| {
                format!("{} ({} min)", g.start.to_zoned(tz.clone()).strftime("%H:%M"), g.minutes)
            })
            .collect();
        let _ = writeln!(out, "\nFree stretches left today, from: {}", gaps.join(", "));
    }
    out
}

/// What the nightly dream saw of yesterday, as the dream reads it.
fn yesterday(vault: &Vault, now: &Zoned, tier: jatayu_core::llm::ModelTier) -> String {
    let mail = crate::brief::readable_mail_accounts(vault, tier);
    match jatayu_core::dream::digest(vault, DreamScope::Day, now, &mail) {
        Ok(d) if !d.is_empty() => cut(&d.to_markdown(), YESTERDAY_CHARS),
        _ => String::new(),
    }
}

fn rhythm(book: &AssistantBook, now: &Zoned, tz: &TimeZone) -> String {
    let mut days: Vec<_> = book.days.clone();
    days.sort_by_key(|d| std::cmp::Reverse(d.date));
    let mut out = String::new();
    for d in days.iter().take(14) {
        let _ = writeln!(
            out,
            "- {}: first {}, last {}",
            d.date.strftime("%a %-d %b"),
            d.first.to_zoned(tz.clone()).strftime("%H:%M"),
            d.last.to_zoned(tz.clone()).strftime("%H:%M"),
        );
    }
    if let Some(usual) = jatayu_core::agent::proactive::usual_bounds(&book.days, now.weekday(), tz)
    {
        let _ = writeln!(
            out,
            "Usual for a {}: first {}, last {} (over {} days).",
            now.strftime("%A"),
            usual.first.strftime("%H:%M"),
            usual.last.strftime("%H:%M"),
            usual.days,
        );
    }
    out
}

fn contacts(book: &AssistantBook, now: Timestamp, tz: &TimeZone) -> String {
    let since = now - SignedDuration::from_hours(72);
    let mut mine: Vec<_> = book.contacts.iter().filter(|c| c.at >= since).collect();
    mine.sort_by_key(|c| std::cmp::Reverse(c.at));
    let mut out = String::new();
    for c in mine.iter().take(CONTACTS_SHOWN) {
        let _ = write!(
            out,
            "- {} {}: \u{201c}{}\u{201d} -- why then: {} -- {}",
            c.at.to_zoned(tz.clone()).strftime("%a %H:%M"),
            name_of(&c.channel),
            one_line(&c.text, 200),
            one_line(&c.why_now, 160),
            name_of(&c.outcome),
        );
        if let Some(answer) = &c.answer {
            let _ = write!(out, ", they said: \u{201c}{}\u{201d}", one_line(answer, 200));
        }
        out.push('\n');
    }
    if mine.len() > CONTACTS_SHOWN {
        out.push_str("- ...and older ones, cut for length\n");
    }
    let rates = jatayu_core::agent::proactive::reply_rates(
        &book.contacts,
        now - SignedDuration::from_hours(24 * 14),
    );
    if !rates.is_empty() {
        let rates: Vec<String> = rates
            .iter()
            .map(|r| format!("{} {} of {}", name_of(&r.channel), r.answered, r.sent))
            .collect();
        let _ = writeln!(out, "\nAnswered in the last two weeks: {}.", rates.join("; "));
    }
    out
}

fn thread(vault: &Vault, book: &AssistantBook, today: Date) -> String {
    use jatayu_core::agent::Role;
    let Some(thread) = book.thread.as_ref().filter(|t| t.date == today) else {
        return String::new();
    };
    let messages = vault.messages(thread.conversation).unwrap_or_default();
    let spoken: Vec<_> = messages
        .iter()
        .filter(|m| matches!(m.role, Role::User | Role::Assistant) && !m.content.trim().is_empty())
        .collect();
    let from = spoken.len().saturating_sub(THREAD_SHOWN);
    spoken[from..]
        .iter()
        .map(|m| {
            let who = if m.role == Role::User { "They" } else { "You" };
            format!("- {who}: {}", one_line(&m.content, MESSAGE_CHARS))
        })
        .collect::<Vec<_>>()
        .join("\n")
}
