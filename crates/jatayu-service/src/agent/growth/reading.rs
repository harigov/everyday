//! Feedback material from what the person read and listened to: the last
//! three days' finished or kept stories and episodes from the Feed and the
//! Library, each with its title, where it came from and a short summary --
//! what lets the assistant connect an idea to something they are working on.

use std::collections::HashSet;

use jatayu_core::StoryQuery;
use jatayu_core::Vault;
use jatayu_core::news::{ConsumedQuery, ContentRef};
use jiff::{Span, Zoned};

/// How far back reading is still fresh.
const DAYS: i64 = 3;

/// The most items shown.
const MAX_ITEMS: usize = 6;

/// The longest a summary may be.
const SUMMARY_CHARS: usize = 300;

/// The reading block, as Markdown lines; empty when there is nothing.
/// Blocking.
pub fn material(vault: &Vault, now: &Zoned) -> String {
    if !vault.supports_news() {
        return String::new();
    }
    let since = now.timestamp() - Span::new().hours(DAYS * 24);
    let mut lines: Vec<String> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();

    // Finished: what the Feed remembers, stories, episodes and Library items.
    let query = ConsumedQuery {
        since: Some(since),
        until: None,
        finished_only: true,
        limit: MAX_ITEMS as u32,
    };
    for c in vault.consumptions(&query).unwrap_or_default() {
        let key = c.what.key();
        if !seen.insert(key.clone()) {
            continue;
        }
        let summary = match c.what {
            ContentRef::Story(id) => vault.story(id).map(|s| s.summary).unwrap_or_default(),
            _ => String::new(),
        };
        lines.push(entry("finished", &c.title, &c.source, &key, &summary));
    }

    // Kept: saved stories that arrived in the window.
    let saved =
        StoryQuery { saved_only: true, since: Some(since), limit: 20, ..Default::default() };
    for s in vault.stories(&saved).map(|p| p.stories).unwrap_or_default() {
        let key = ContentRef::Story(s.id).key();
        if !seen.insert(key.clone()) {
            continue;
        }
        let source = vault.news_source(s.source_id).map(|n| n.title).unwrap_or_default();
        lines.push(entry("kept", &s.title, &source, &key, &s.summary));
    }

    lines.truncate(MAX_ITEMS);
    if lines.is_empty() {
        return String::new();
    }
    format!("Read or heard in the last {DAYS} days:\n{}\n", lines.join("\n"))
}

fn entry(how: &str, title: &str, source: &str, key: &str, summary: &str) -> String {
    let mut line = format!("- {} ({how}", one_line(title, 120));
    if !source.trim().is_empty() {
        line.push_str(&format!(", {}", one_line(source, 60)));
    }
    line.push_str(&format!(") -- key {key}"));
    let summary = one_line(summary, SUMMARY_CHARS);
    if !summary.is_empty() {
        line.push_str(&format!("\n  {summary}"));
    }
    line
}

fn one_line(text: &str, most: usize) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    match text.char_indices().nth(most) {
        Some((at, _)) => format!("{}\u{2026}", text[..at].trim_end()),
        None => text,
    }
}
