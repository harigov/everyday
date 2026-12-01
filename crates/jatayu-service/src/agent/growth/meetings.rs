//! Feedback material from meetings: the last seven days' meetings that have
//! a transcript, each with the person's part in it
//! ([`jatayu_core::meeting::talk::talk_stats`]) and the head of its note
//! (decisions and next steps), and the meetings coming today and tomorrow
//! with the same people -- the moment a note about a meeting matters.

use std::collections::{BTreeMap, HashSet};

use jatayu_core::Vault;
use jatayu_core::meeting::brief::guests_of;
use jatayu_core::meeting::identify::parse_attendee;
use jatayu_core::meeting::talk::{TalkStats, talk_stats};
use jatayu_core::store::calendars::EventQuery;
use jatayu_core::store::meetings::RecordingQuery;
use jiff::{Span, Zoned};

/// How far back a meeting is still worth a note.
const DAYS: i64 = 7;

/// The most meetings shown.
const MAX_MEETINGS: usize = 6;

/// The longest the head of a note may be.
const HEAD_CHARS: usize = 400;

/// The most upcoming meetings listed.
const MAX_COMING: usize = 6;

/// The meetings block, as Markdown lines; empty when there is nothing.
/// Blocking.
pub fn material(vault: &Vault, now: &Zoned) -> String {
    if !vault.supports_meetings() {
        return String::new();
    }
    let since = now.timestamp() - Span::new().hours(DAYS * 24);
    let query = RecordingQuery {
        stages: vec!["done".into()],
        from: Some(since),
        to: None,
        calendar_id: None,
        limit: Some(100),
    };
    let mut recordings = vault.recordings(&query).unwrap_or_default();
    recordings.sort_by_key(|r| std::cmp::Reverse(r.started_at));

    let owners = jatayu_core::brief::own_addresses(vault);
    let mut seen = HashSet::new();
    // Everybody met, by address, for the meetings coming.
    let mut met: BTreeMap<String, String> = BTreeMap::new();
    let mut lines = Vec::new();
    for recording in recordings {
        let Some(note_id) = recording.note_id else { continue };
        if !seen.insert(note_id) {
            continue;
        }
        let Ok(Some(transcript)) = vault.transcript_for_note(note_id) else { continue };
        let people: Vec<(String, Option<String>)> =
            recording.event.as_ref().map(|e| attendees_of(e, &owners)).unwrap_or_default();
        for (name, email) in &people {
            if let Some(email) = email {
                met.entry(email.clone()).or_insert_with(|| name.clone());
            }
        }
        let day = recording.started_at.to_zoned(now.time_zone().clone()).strftime("%a %-d %b");
        let mut line = format!("- {} ({day}) -- note id {note_id}", one_line(&recording.title, 80));
        if !people.is_empty() {
            let names: Vec<&str> = people.iter().map(|(n, _)| n.as_str()).take(8).collect();
            line.push_str(&format!("\n  with {}", names.join(", ")));
        }
        let counts = match talk_stats(&transcript) {
            Some(stats) => counts_line(&stats),
            None => "a room: could not tell you apart".to_string(),
        };
        line.push_str(&format!("\n  {counts}"));
        if let Ok(note) = vault.note(note_id) {
            let head = note_head(&note.body.to_markdown());
            if !head.is_empty() {
                line.push_str(&format!("\n  note: {head}"));
            }
        }
        lines.push(line);
        if lines.len() == MAX_MEETINGS {
            break;
        }
    }
    if lines.is_empty() {
        return String::new();
    }

    let mut out = format!(
        "Meetings in the last {DAYS} days with a transcript (newest first):\n{}\n",
        lines.join("\n")
    );
    let coming = coming_up(vault, now, &owners, &met);
    if !coming.is_empty() {
        out.push_str(&format!("\nComing up with the same people:\n{}\n", coming.join("\n")));
    }
    out
}

/// Everybody on `event` but the person, as name and address: the guest list
/// when the recording kept one, otherwise the plain attendees.
fn attendees_of(
    event: &jatayu_core::meeting::EventRef,
    owners: &HashSet<String>,
) -> Vec<(String, Option<String>)> {
    let raw: Vec<(String, Option<String>)> = if event.guests.is_empty() {
        event
            .attendees
            .iter()
            .map(|a| {
                let (name, email) = parse_attendee(a);
                (name.unwrap_or_default(), email.map(|e| e.to_lowercase()))
            })
            .collect()
    } else {
        event
            .guests
            .iter()
            .map(|g| (g.name.trim().to_string(), Some(g.key()).filter(|k| !k.is_empty())))
            .collect()
    };
    raw.into_iter()
        .filter(|(_, email)| !email.as_ref().is_some_and(|e| owners.contains(e)))
        .filter_map(|(name, email)| {
            let shown = if name.is_empty() { email.clone()? } else { name };
            Some((shown, email))
        })
        .collect()
}

/// "you 64% of the words; you asked 3 questions, others 9; longest stretch
/// 4.2 min; 34 min, 3 voices".
fn counts_line(s: &TalkStats) -> String {
    format!(
        "you {}% of the words; you asked {} question{}, others {}; longest stretch {:.1} min; \
         {} min, {} voice{}",
        (s.your_share * 100.0).round() as u32,
        s.your_questions,
        if s.your_questions == 1 { "" } else { "s" },
        s.their_questions,
        s.longest_minutes,
        s.minutes,
        s.speakers,
        if s.speakers == 1 { "" } else { "s" },
    )
}

/// What a note starts with, in a line: its decisions and next steps when it
/// has sections of that name, otherwise its first words.
fn note_head(markdown: &str) -> String {
    let mut wanted: Vec<&str> = Vec::new();
    let mut in_wanted = false;
    for line in markdown.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('#') {
            let heading = trimmed.trim_start_matches('#').trim().to_lowercase();
            in_wanted =
                ["decision", "next step", "action", "follow"].iter().any(|w| heading.contains(w));
        } else if in_wanted && !trimmed.is_empty() {
            wanted.push(trimmed);
        }
    }
    if !wanted.is_empty() {
        return one_line(&wanted.join(" "), HEAD_CHARS);
    }
    let body: Vec<&str> =
        markdown.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')).collect();
    one_line(&body.join(" "), HEAD_CHARS)
}

/// Today's and tomorrow's meetings still to come that somebody `met` is at.
fn coming_up(
    vault: &Vault,
    now: &Zoned,
    owners: &HashSet<String>,
    met: &BTreeMap<String, String>,
) -> Vec<String> {
    if met.is_empty() || !vault.supports_calendars() {
        return Vec::new();
    }
    let today = now.date();
    let Ok(tomorrow) = today.checked_add(Span::new().days(1)) else { return Vec::new() };
    let query = EventQuery {
        from: Some(today),
        to: Some(tomorrow),
        visible_only: true,
        limit: Some(300),
        ..Default::default()
    };
    let mut events = vault.events(&query).unwrap_or_default();
    events.retain(|e| {
        !e.all_day
            && e.end > now.timestamp()
            && e.status != jatayu_core::calendar::EventStatus::Cancelled
    });
    events.sort_by_key(|e| e.start);
    let mut out = Vec::new();
    for event in events {
        let overlap: Vec<&str> = guests_of(&event, owners)
            .iter()
            .filter_map(|g| g.email.as_deref())
            .filter_map(|email| met.get(email).map(String::as_str))
            .collect();
        if overlap.is_empty() {
            continue;
        }
        let start = event.start.to_zoned(now.time_zone().clone());
        let when = if start.date() == today { "today" } else { "tomorrow" };
        out.push(format!(
            "- {} ({when} {}) -- {}",
            one_line(&event.title, 80),
            start.strftime("%H:%M"),
            overlap.join(", ")
        ));
        if out.len() == MAX_COMING {
            break;
        }
    }
    out
}

fn one_line(text: &str, most: usize) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    match text.char_indices().nth(most) {
        Some((at, _)) => format!("{}\u{2026}", text[..at].trim_end()),
        None => text,
    }
}
