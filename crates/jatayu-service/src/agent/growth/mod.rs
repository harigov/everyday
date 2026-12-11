//! What the assistant reads when it looks for feedback worth giving -- see
//! [`jatayu_core::agent::growth`] and `docs/plans/growth.md`.
//!
//! Gathering is code; judging is the model's. Each source the person allows
//! ([`jatayu_core::agent::growth::GrowthSources`]) adds a short, capped block
//! of facts to the nightly dream's digest -- counts first, a few examples
//! after -- and the dream decides whether any of it is worth one note. A
//! source they have not allowed is never read at all, not merely left out of
//! the prompt.
//!
//! - [`section`] -- the "Feedback" section of the life digest the nightly
//!   dream and every daytime run of it read.
//! - [`scope_section`] -- what the weekly and monthly dreams read of it.
//! - [`mail`], [`meetings`], [`reading`], [`people`], [`time`] -- one source
//!   each.

pub mod focus;
pub mod follow_through;
pub mod mail;
pub mod meetings;
pub mod people;
pub mod planning;
pub mod reading;
pub mod time;
pub mod writing;

use std::fmt::Write as _;
use std::sync::Arc;

use jatayu_core::Vault;
use jatayu_core::agent::AgentSettings;
use jatayu_core::agent::growth::{
    Cadence, Growth, GrowthAbout, GrowthNote, GrowthSettings, GrowthSource, GrowthStatus,
    RECENT_DAYS,
};
use jatayu_core::llm::ModelTier;
use jatayu_core::routine::DreamScope;
use jiff::civil::{Date, Weekday};
use jiff::tz::TimeZone;

use crate::service::Service;

/// How much of the section each part may take, in characters, so that the
/// whole stays near nine thousand: the person's own standing, then one cap per
/// source. Cut at a line, never in the middle of one.
const OWN_CHARS: usize = 1_800;
const MAIL_CHARS: usize = 1_700;
const MEETINGS_CHARS: usize = 1_100;
const READING_CHARS: usize = 700;
const PEOPLE_CHARS: usize = 500;
const TIME_CHARS: usize = 450;
const WRITING_CHARS: usize = 900;
const PLANNING_CHARS: usize = 700;
const FOLLOW_CHARS: usize = 900;
const FOCUS_CHARS: usize = 450;
/// Notes listed from the last thirty days, and from a month.
const RECENT_SHOWN: usize = 10;
const MONTH_SHOWN: usize = 20;
/// Longest one note's suggestion or outcome is shown, in characters.
const LINE_CHARS: usize = 200;
/// Longest the last monthly review is shown, in characters.
const REVIEW_CHARS: usize = 1_200;

/// Feedback can come at all: the assistant on, dreaming, and not switched off.
fn is_on(settings: &AgentSettings) -> bool {
    settings.enabled && settings.dreaming && settings.growth.cadence != Cadence::Off
}

/// The "Feedback" section of the life digest, as Markdown (no heading of its
/// own: the caller writes `## Feedback`): what they are working on; how often
/// feedback may come and whether a note may be offered today (and if not,
/// why); the sources allowed; the themes dropped; today's note if one is
/// waiting; each look back that is due, with what it suggested and since
/// when; the last thirty days' notes and what came of them; and then the
/// material from every allowed source. `tier` is the model the run is on,
/// which decides the mail it may read. `nightly` is false for a daytime run,
/// which leaves out the mail and follow-through (which reads it): reading a
/// month of Sent mail is a night's work, and a moment in the day is not when
/// a note about replies is decided.
/// Blocking: it reads the vault. Empty when feedback is off.
pub fn section(service: &Arc<Service>, vault: &Vault, tier: ModelTier, nightly: bool) -> String {
    let settings = vault.agent_settings().unwrap_or_default();
    if !is_on(&settings) {
        return String::new();
    }
    let tz = settings.zone();
    let now = service.now().to_zoned(tz.clone());
    let today = jatayu_core::agent::proactive::owner_day(now.timestamp(), &tz);
    let growth = vault.assistant_book().unwrap_or_default().growth;
    let sources = settings.growth.sources;

    let mut out = cut_lines(&own_lines(&growth, &settings.growth, today, &tz), OWN_CHARS);
    // A source that is not allowed is not read at all, not merely left out.
    let mut part = |heading: &str, text: String, most: usize| {
        let text = cut_lines(&text, most);
        if !text.is_empty() {
            let _ = write!(out, "\n\n### {heading}\n\n{text}");
        }
    };
    if sources.allows(GrowthSource::Mail) && nightly {
        part("Mail", mail::material(vault, tier, &now), MAIL_CHARS);
    }
    if sources.allows(GrowthSource::Meetings) {
        part("Meetings", meetings::material(vault, &now), MEETINGS_CHARS);
    }
    if sources.allows(GrowthSource::Reading) {
        part("Reading", reading::material(vault, &now), READING_CHARS);
    }
    if sources.allows(GrowthSource::People) {
        part("People", people::material(vault, &now), PEOPLE_CHARS);
    }
    if sources.allows(GrowthSource::Habits) {
        part("Habits", "See Habits above.".into(), usize::MAX);
    }
    if sources.allows(GrowthSource::Time) {
        part("Time", time::material(vault, &now), TIME_CHARS);
    }
    if sources.allows(GrowthSource::Writing) {
        part("Writing", writing::material(vault, tier, today), WRITING_CHARS);
    }
    if sources.allows(GrowthSource::Planning) {
        part("Planning", planning::material(vault, &now), PLANNING_CHARS);
    }
    // Follow-through reads mail too, so it waits for the night like mail.
    if sources.allows(GrowthSource::FollowThrough) && nightly {
        part("Follow-through", follow_through::material(vault, tier, &now), FOLLOW_CHARS);
    }
    if sources.allows(GrowthSource::Focus) {
        part("Focus", focus::material(vault, &now), FOCUS_CHARS);
    }
    // Only the journals their owner has opened to the assistant can be read
    // (see `Vault::journals_open_to_assistant`); with none open, there is
    // nothing to notice and the section is left out.
    if sources.allows(GrowthSource::Journal) {
        let open: Vec<String> = vault
            .journals_open_to_assistant()
            .unwrap_or_default()
            .into_iter()
            .map(|j| format!("\u{201c}{}\u{201d}", j.name))
            .collect();
        if !open.is_empty() {
            part(
                "Journal",
                format!(
                    "They allow feedback from their journal, and have opened these to you: {}. \
                     No other journal can be read. You may notice a pattern they could see \
                     themselves (energy after late nights, what they keep coming back to) with \
                     the journal tools; never quote or retell what they confided.",
                    open.join(", ")
                ),
                usize::MAX,
            );
        }
    }
    if sources.allows(GrowthSource::Health) {
        part(
            "Health",
            "They allow feedback from their health trackers. You may set them beside the rest \
             of their life; never diagnose, and never say more than the numbers show."
                .into(),
            usize::MAX,
        );
    }
    out
}

/// What the weekly ([`DreamScope::Week`]) or monthly ([`DreamScope::Month`])
/// dream reads of feedback, as Markdown with no heading of its own: what they
/// are working on, the window's notes with their answers and outcomes, the
/// themes dropped, and the week's theme or the last review as it stands.
/// Empty for [`DreamScope::Day`] and when feedback is off. Blocking.
///
/// After the notes come the figures as they stand -- the latest writing
/// review, planning and focus, from the sources they allow -- so that a theme
/// drawn from how they write or spend their attention, and a month's review
/// of what changed, rest on something the dream was shown. `tier` is the
/// run's model, which decides whether the review's quotes from mail are
/// shown. Follow-through, which reads mail, is the nightly dream's alone.
pub fn scope_section(
    service: &Arc<Service>,
    vault: &Vault,
    scope: DreamScope,
    tier: ModelTier,
) -> String {
    let settings = vault.agent_settings().unwrap_or_default();
    if !is_on(&settings) || scope == DreamScope::Day {
        return String::new();
    }
    let tz = settings.zone();
    let now = service.now().to_zoned(tz.clone());
    let today = jatayu_core::agent::proactive::owner_day(now.timestamp(), &tz);
    let growth = vault.assistant_book().unwrap_or_default().growth;
    let mut out = scope_lines(&growth, scope, today, &tz);
    let sources = settings.growth.sources;
    let mut figures = String::new();
    let mut part = |heading: &str, text: String, most: usize| {
        let text = cut_lines(&text, most);
        if !text.is_empty() {
            let _ = write!(figures, "\n\n### {heading}\n\n{text}");
        }
    };
    if sources.allows(GrowthSource::Writing) {
        part("Writing", writing::material(vault, tier, today), WRITING_CHARS);
    }
    if sources.allows(GrowthSource::Planning) {
        part("Planning", planning::material(vault, &now), PLANNING_CHARS);
    }
    if sources.allows(GrowthSource::Focus) {
        part("Focus", focus::material(vault, &now), FOCUS_CHARS);
    }
    if !figures.is_empty() {
        out.push_str("\n\n## The figures as they stand (the last week or two)");
        out.push_str(&figures);
    }
    out
}

// ---- the pure parts ---------------------------------------------------------

/// `text` cut at the last whole line within `most` characters.
fn cut_lines(text: &str, most: usize) -> String {
    let text = text.trim();
    if text.chars().count() <= most {
        return text.to_string();
    }
    let end = text.char_indices().nth(most).map_or(text.len(), |(at, _)| at);
    let head = &text[..end];
    // A cut in the middle of a line drops that line; one line over the cap on
    // its own is cut where it stands.
    match head.rfind('\n') {
        Some(at) => head[..at].trim_end().to_string(),
        None => one_line(text, most),
    }
}

/// `text` as one line, cut to `most` characters with an ellipsis.
fn one_line(text: &str, most: usize) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    match flat.char_indices().nth(most) {
        Some((at, _)) => format!("{}\u{2026}", flat[..at].trim_end()),
        None => flat,
    }
}

fn cadence_words(cadence: Cadence) -> &'static str {
    match cadence {
        Cadence::Off => "off: no feedback at all",
        Cadence::Weekly => "at most one note in any seven days",
        Cadence::FewAWeek => "a few a week: at most three in any seven days, never two in a day",
        Cadence::Daily => "at most one a day",
    }
}

fn status_word(status: GrowthStatus) -> &'static str {
    match status {
        GrowthStatus::Offered => "offered, no answer yet",
        GrowthStatus::Trying => "trying",
        GrowthStatus::Helped => "helped",
        GrowthStatus::NotHelpful => "no help",
        GrowthStatus::Dismissed => "not for them",
        GrowthStatus::Ignored => "ignored",
    }
}

fn about_words(about: &GrowthAbout) -> String {
    match about {
        GrowthAbout::Person { email, name: Some(name) } => format!("{name} <{email}>"),
        GrowthAbout::Person { email, name: None } => email.clone(),
        GrowthAbout::Meeting { title, .. } => format!("the meeting \"{}\"", one_line(title, 80)),
        GrowthAbout::Story { title, .. } => format!("\"{}\"", one_line(title, 80)),
    }
}

fn focus_lines(growth: &Growth) -> String {
    if growth.focus.is_empty() {
        return "What they are working on: nothing said yet.".into();
    }
    let mut out =
        String::from("What they are working on (pass the id as focus when a note serves one):\n");
    for f in &growth.focus {
        let _ = writeln!(out, "- [{}] {}", f.id, one_line(&f.text, LINE_CHARS));
    }
    out.trim_end().to_string()
}

/// One note on a line: the day, the theme, where it came from, how it stands
/// and what came of it.
fn note_line(n: &GrowthNote, tz: &TimeZone) -> String {
    let mut line = format!(
        "{} \u{b7} {} ({}) \u{b7} {}",
        n.day,
        one_line(&n.theme, 60),
        n.source.as_str(),
        status_word(n.status)
    );
    if let Some(at) = n.answered_at {
        let _ = write!(line, ", answered {}", at.to_zoned(tz.clone()).date());
    }
    if let Some(outcome) = n.outcome.as_deref().filter(|o| !o.trim().is_empty()) {
        let _ = write!(line, " \u{b7} outcome: {}", one_line(outcome, LINE_CHARS));
    }
    line
}

/// A note in full, for one the dream must act on: its id, theme, suggestion
/// and what it is about.
fn note_detail(n: &GrowthNote) -> String {
    let mut line = format!(
        "[{}] {}: \"{}\"",
        n.id,
        one_line(&n.theme, 60),
        one_line(&n.suggestion, LINE_CHARS)
    );
    if let Some(about) = &n.about {
        let _ = write!(line, " (about {})", about_words(about));
    }
    if let Some(day) = n.tried_on {
        let _ = write!(line, "; tried since {day}");
    }
    if let Some(day) = n.check_on {
        let _ = write!(line, "; look back due {day}");
    }
    line
}

fn notes_list(notes: &[&GrowthNote], most: usize, tz: &TimeZone) -> String {
    let mut out = String::new();
    for n in notes.iter().take(most) {
        let _ = writeln!(out, "- {}", note_line(n, tz));
    }
    out.trim_end().to_string()
}

/// The person's own standing in feedback: focus, how often, whether a note
/// may be offered today, the sources, the dropped themes, today's note, the
/// look backs due and the last thirty days.
fn own_lines(growth: &Growth, settings: &GrowthSettings, today: Date, tz: &TimeZone) -> String {
    // What the dream must act on comes first -- whether it may offer, today's
    // note, and the looks back with the ids `settle_feedback` needs -- so the
    // cut to size can only ever take the background, never those.
    let mut out =
        format!("How often: {}. Most days need nothing.", cadence_words(settings.cadence));
    match growth.may_offer(settings, today) {
        Ok(()) => out.push_str("\nA note may be offered today."),
        Err(why) => {
            let _ = write!(out, "\nNo note may be offered today: {why}.");
        }
    }
    if let Some(n) = growth.current(today) {
        let _ = write!(out, "\n\nToday's note, waiting for an answer: {}", note_detail(n));
    }
    let due = growth.due(today);
    if !due.is_empty() {
        out.push_str("\n\nLooks back due (settle each with what the evidence since shows):\n");
        for n in due {
            let _ = writeln!(out, "- {}", note_detail(n));
        }
    }
    let focus = focus_lines(growth);
    if !focus.trim().is_empty() {
        let _ = write!(out, "\n\n{}", focus.trim());
    }
    let (allowed, refused): (Vec<_>, Vec<_>) = GrowthSource::ALL
        .into_iter()
        .filter(|s| *s != GrowthSource::Life)
        .partition(|s| settings.sources.allows(*s));
    let words = |v: &[GrowthSource]| {
        if v.is_empty() {
            "none".to_string()
        } else {
            v.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(", ")
        }
    };
    let _ = write!(
        out,
        "\n\nSources you may draw from: {}. Not allowed (leave alone): {}. What they have told \
         you yourself is always fair.",
        words(&allowed),
        words(&refused)
    );
    let dropped = growth.dropped_themes(today);
    if !dropped.is_empty() {
        let _ = write!(
            out,
            "\nThemes dropped, not to be offered again for now: {}.",
            dropped.join("; ")
        );
    }
    let recent = growth.recent(today, RECENT_DAYS);
    if !recent.is_empty() {
        let _ = write!(
            out,
            "\n\nNotes in the last {RECENT_DAYS} days, newest first:\n{}",
            notes_list(&recent, RECENT_SHOWN, tz)
        );
    }
    out.trim_end().to_string()
}

fn counts_by_status(notes: &[&GrowthNote]) -> String {
    let all = [
        GrowthStatus::Offered,
        GrowthStatus::Trying,
        GrowthStatus::Helped,
        GrowthStatus::NotHelpful,
        GrowthStatus::Dismissed,
        GrowthStatus::Ignored,
    ];
    let parts: Vec<String> = all
        .into_iter()
        .filter_map(|s| {
            let n = notes.iter().filter(|n| n.status == s).count();
            (n > 0).then(|| format!("{n} {}", status_word(s)))
        })
        .collect();
    parts.join(", ")
}

/// What the weekly and monthly dreams read: see [`scope_section`].
fn scope_lines(growth: &Growth, scope: DreamScope, today: Date, tz: &TimeZone) -> String {
    let mut out = focus_lines(growth);
    match scope {
        DreamScope::Day => return String::new(),
        DreamScope::Week => {
            let notes = growth.recent(today, 6);
            if notes.is_empty() {
                out.push_str("\n\nNo feedback was offered in the last seven days.");
            } else {
                let _ = write!(
                    out,
                    "\n\nNotes in the last seven days, newest first, with how they were answered \
                     and what came of them:\n{}",
                    notes_list(&notes, notes.len(), tz)
                );
            }
        }
        DreamScope::Month => {
            // The calendar month the review is of -- the one before today's,
            // as `write_month_review` takes it -- not the last thirty days.
            let this_month = today.first_of_month();
            let last_month = this_month.yesterday().unwrap_or(this_month).first_of_month();
            let notes: Vec<&GrowthNote> = growth
                .notes
                .iter()
                .rev()
                .filter(|n| last_month <= n.day && n.day < this_month)
                .collect();
            if notes.is_empty() {
                out.push_str("\n\nNo feedback was offered last month.");
            } else {
                let _ = write!(
                    out,
                    "\n\nLast month's notes: {} in all ({}). Newest first:\n{}",
                    notes.len(),
                    counts_by_status(&notes),
                    notes_list(&notes, MONTH_SHOWN, tz)
                );
            }
        }
    }
    let dropped = growth.dropped_themes(today);
    if !dropped.is_empty() {
        let _ = write!(out, "\n\nThemes dropped: {}.", dropped.join("; "));
    }
    match scope {
        DreamScope::Week => {
            if let Some(w) = growth.week_theme(today, Weekday::Monday) {
                let _ = write!(
                    out,
                    "\n\nThis week's theme: {} (why: {})",
                    one_line(&w.text, LINE_CHARS),
                    one_line(&w.why, LINE_CHARS)
                );
            }
        }
        _ => {
            if let Some(r) = &growth.review {
                let _ = write!(
                    out,
                    "\n\nLast month's review (for {}):\n{}",
                    r.month,
                    cut_lines(&r.markdown, REVIEW_CHARS)
                );
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use jatayu_core::agent::growth::{GrowthFocus, GrowthTheme, NoteDraft};
    use jiff::Timestamp;
    use jiff::civil::date;

    fn ts(d: Date) -> Timestamp {
        d.at(9, 0, 0, 0).to_zoned(TimeZone::UTC).unwrap().timestamp()
    }

    fn draft(theme: &str) -> NoteDraft {
        NoteDraft {
            source: GrowthSource::Mail,
            theme: theme.into(),
            observation: "Replies ran long.".into(),
            suggestion: "Try three lines.".into(),
            about: Some(GrowthAbout::Person {
                email: "sam@x.com".into(),
                name: Some("Sam".into()),
            }),
            focus: None,
            check_days: None,
            send_check: None,
        }
    }

    #[test]
    fn lines_are_cut_whole_never_midway() {
        let text = "one\ntwo two\nthree three three";
        assert_eq!(cut_lines(text, 100), text);
        assert_eq!(cut_lines(text, 15), "one\ntwo two");
        assert_eq!(cut_lines("a very long single line", 6), "a very\u{2026}");
    }

    #[test]
    fn one_line_flattens_and_cuts() {
        assert_eq!(one_line("a  b\nc", 10), "a b c");
        assert_eq!(one_line("abcdef", 3), "abc\u{2026}");
    }

    #[test]
    fn a_fresh_book_says_what_may_be_done() {
        let g = Growth::default();
        let s = GrowthSettings::default();
        let text = own_lines(&g, &s, date(2026, 11, 30), &TimeZone::UTC);
        assert!(text.contains("nothing said yet"), "{text}");
        assert!(text.contains("at most one a day"), "{text}");
        assert!(text.contains("A note may be offered today."), "{text}");
        assert!(text.contains("Not allowed (leave alone): journal, health."), "{text}");
        assert!(!text.contains("Notes in the last"), "{text}");
    }

    #[test]
    fn a_note_offered_today_blocks_another_and_is_shown_whole() {
        let mut g = Growth::default();
        let s = GrowthSettings::default();
        let today = date(2026, 11, 30);
        g.focus.push(GrowthFocus { id: "f1".into(), text: "be concise".into(), set_on: today });
        let n = g.offer(draft("concise replies"), &s, today, ts(today)).unwrap();
        let text = own_lines(&g, &s, today, &TimeZone::UTC);
        assert!(text.contains("- [f1] be concise"), "{text}");
        assert!(text.contains("No note may be offered today: one note has already"), "{text}");
        assert!(
            text.contains(&format!("[{}] concise replies: \"Try three lines.\"", n.id)),
            "{text}"
        );
        assert!(text.contains("(about Sam <sam@x.com>)"), "{text}");
        assert!(
            text.contains("2026-11-30 \u{b7} concise replies (mail) \u{b7} offered, no answer yet"),
            "{text}"
        );
    }

    #[test]
    fn a_look_back_due_carries_its_id_and_since_when() {
        let mut g = Growth::default();
        let s = GrowthSettings::default();
        let day = date(2026, 11, 20);
        let n = g.offer(draft("concise replies"), &s, day, ts(day)).unwrap();
        g.respond(&n.id, jatayu_core::agent::growth::GrowthResponse::Try, day, ts(day)).unwrap();
        let text = own_lines(&g, &s, date(2026, 11, 30), &TimeZone::UTC);
        assert!(text.contains("Looks back due"), "{text}");
        assert!(text.contains("tried since 2026-11-20; look back due 2026-11-27"), "{text}");
        assert!(text.contains(&n.id));
    }

    #[test]
    fn the_week_and_month_read_their_own_windows() {
        let mut g = Growth::default();
        let s = GrowthSettings::default();
        let old = date(2026, 11, 10);
        g.offer(draft("old theme"), &s, old, ts(old)).unwrap();
        let today = date(2026, 11, 30);
        g.offer(draft("new theme"), &s, today, ts(today)).unwrap();
        g.week = Some(GrowthTheme {
            text: "listen more".into(),
            why: "talked a lot".into(),
            week_of: date(2026, 11, 30),
            at: ts(today),
        });
        let week = scope_lines(&g, DreamScope::Week, today, &TimeZone::UTC);
        assert!(week.contains("new theme") && !week.contains("old theme"), "{week}");
        assert!(week.contains("This week's theme: listen more"), "{week}");
        // The monthly dream runs on the 1st and reads the calendar month before:
        // all of November, nothing of October or of the 1st itself.
        let first = date(2026, 12, 1);
        g.offer(draft("december theme"), &s, first, ts(first)).unwrap();
        let october = date(2026, 10, 31);
        g.notes.insert(0, {
            let mut n = g.notes[0].clone();
            n.id = "october".into();
            n.theme = "october theme".into();
            n.day = october;
            n
        });
        let month = scope_lines(&g, DreamScope::Month, first, &TimeZone::UTC);
        assert!(month.contains("2 in all (2 offered, no answer yet)"), "{month}");
        assert!(month.contains("old theme") && month.contains("new theme"), "{month}");
        assert!(!month.contains("december theme") && !month.contains("october theme"), "{month}");
        assert_eq!(scope_lines(&g, DreamScope::Day, today, &TimeZone::UTC), "");
    }
}
