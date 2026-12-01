//! Feedback material from the replies the person sends: counted per
//! correspondent ([`jatayu_core::agent::growth::mail`]), with a few recent
//! replies beside what they answered so the model can read tone and clarity.
//! Only from the accounts the assistant may read on the run's model
//! (`crate::brief::readable_mail_accounts`).

use std::fmt::Write as _;

use jatayu_core::Vault;
use jatayu_core::agent::growth::mail::{ReplySample, ReplyStats, overall, reply_stats};
use jatayu_core::llm::ModelTier;
use jiff::{SignedDuration, Zoned};

use super::one_line;
use crate::mail::voicelearn::{Case, recent_cases};

/// How far back replies are counted, in days.
const DAYS: i64 = 30;
/// The most replies read from one account: enough for medians that mean
/// something, few enough that the Sent mailbox is read lightly, once a night
/// (daytime runs leave mail out: see `super::section`).
const READ_PER_ACCOUNT: usize = 80;
/// Fewest replies to somebody before they are shown by name: a median of two
/// is not a habit.
const MIN_REPLIES: usize = 3;
/// Correspondents listed, and recent replies shown beside what they answered.
const PEOPLE_SHOWN: usize = 5;
const RECENT_SHOWN: usize = 4;
/// Longest the message answered and the reply are shown, in characters.
const THEIRS_CHARS: usize = 200;
const REPLY_CHARS: usize = 400;
const SUBJECT_CHARS: usize = 80;

/// The mail block, as Markdown lines; empty when there is nothing to say or
/// no account may be read. `now` is the run's moment in the owner's zone.
/// Blocking.
pub fn material(vault: &Vault, tier: ModelTier, now: &Zoned) -> String {
    let allowed = crate::brief::readable_mail_accounts(vault, tier);
    if allowed.is_empty() {
        return String::new();
    }
    let after = now.timestamp() - SignedDuration::from_hours(24 * DAYS);
    let mut cases: Vec<Case> = Vec::new();
    // Only the accounts the assistant may read on this model, and one that
    // cannot be read is passed over, not the block.
    for account in vault.accounts().unwrap_or_default() {
        if !allowed.contains(&account.id) {
            continue;
        }
        match recent_cases(vault, &account, after, READ_PER_ACCOUNT) {
            Ok(found) => cases.extend(found),
            Err(e) => {
                tracing::debug!(account = %account.id, error = %e, "feedback: could not read Sent")
            }
        }
    }
    cases.sort_by_key(|c| std::cmp::Reverse(c.sent));
    format(&cases)
}

fn sample_of(case: &Case) -> Option<ReplySample> {
    let email = case.sender.email.trim().to_lowercase();
    (!email.is_empty()).then(|| ReplySample {
        email,
        name: case.sender.name.trim().to_string(),
        their_words: case.their_words,
        your_words: case.your_words,
        received: case.received,
        replied: case.sent,
    })
}

/// The block for `cases`, newest first. Empty with none.
fn format(cases: &[Case]) -> String {
    let samples: Vec<ReplySample> = cases.iter().filter_map(sample_of).collect();
    let Some(all) = overall(&samples) else { return String::new() };
    let mut out = String::new();
    let _ = writeln!(
        out,
        "Replies you sent in the last {DAYS} days: {}; you ~{} words, them ~{}; ~{} to reply; {}% \
         within a day.",
        all.replies,
        all.your_words,
        all.their_words,
        hours(all.reply_hours),
        percent(all.same_day),
    );
    for s in reply_stats(&samples, MIN_REPLIES).iter().take(PEOPLE_SHOWN) {
        let _ = writeln!(out, "- {}", person_line(s));
    }
    if !cases.is_empty() {
        out.push_str("Most recent replies, newest first:\n");
    }
    for case in cases.iter().take(RECENT_SHOWN) {
        let _ = writeln!(out, "- {}", recent_line(case));
    }
    out.trim_end().to_string()
}

/// "Sam <sam@x.com>: 6 replies; you ~40 words, them ~15; ~3 h to reply".
fn person_line(s: &ReplyStats) -> String {
    let who = if s.name.is_empty() { s.email.clone() } else { format!("{} <{}>", s.name, s.email) };
    format!(
        "{who}: {} replies; you ~{} words, them ~{}; ~{} to reply",
        s.replies,
        s.your_words,
        s.their_words,
        hours(s.reply_hours)
    )
}

/// One recent reply: to whom, about what, what they wrote, what you wrote.
fn recent_line(case: &Case) -> String {
    let took = (case.sent.as_second() - case.received.as_second()).max(0) as f32 / 3600.0;
    format!(
        "to {}, \"{}\" (~{} to reply). They wrote: \"{}\" You wrote: \"{}\"",
        case.from,
        one_line(&case.subject, SUBJECT_CHARS),
        hours(took),
        one_line(&case.theirs, THEIRS_CHARS),
        one_line(&case.reply, REPLY_CHARS),
    )
}

/// Hours in a few characters: "<1 h", "3 h", "2 days" from 48 h.
fn hours(h: f32) -> String {
    if h < 1.0 {
        "<1 h".into()
    } else if h < 48.0 {
        format!("{} h", h.round() as u32)
    } else {
        format!("{} days", (h / 24.0).round() as u32)
    }
}

fn percent(share: f32) -> u32 {
    (share * 100.0).round() as u32
}

#[cfg(test)]
mod tests {
    use super::*;
    use jatayu_core::id::MailMessageId;
    use jatayu_core::mail::Address;
    use jiff::Timestamp;

    fn at(hours: i64) -> Timestamp {
        Timestamp::from_second(1_800_000_000 + hours * 3600).unwrap()
    }

    fn case(email: &str, took: i64, sent_at: i64) -> Case {
        Case {
            answered: MailMessageId::new(),
            from: format!("Sam <{email}>"),
            subject: "Budget  for\nQ3".into(),
            theirs: "Can you send the\nnumbers?".into(),
            offered: Vec::new(),
            reply: "Attached.".into(),
            sent: at(sent_at),
            sender: Address::new("Sam", email),
            received: at(sent_at - took),
            their_words: 5,
            your_words: 1,
            thread: jatayu_core::id::ThreadId::new(),
        }
    }

    #[test]
    fn hours_are_short() {
        assert_eq!(hours(0.2), "<1 h");
        assert_eq!(hours(2.6), "3 h");
        assert_eq!(hours(72.0), "3 days");
    }

    #[test]
    fn nothing_read_is_nothing_said() {
        assert_eq!(format(&[]), "");
    }

    #[test]
    fn the_block_has_figures_people_and_recent_replies() {
        let cases: Vec<Case> = (0..4).map(|i| case("sam@x.com", 2, 100 - i)).collect();
        let text = format(&cases);
        let mut lines = text.lines();
        assert_eq!(
            lines.next().unwrap(),
            "Replies you sent in the last 30 days: 4; you ~1 words, them ~5; ~2 h to reply; 100% \
             within a day."
        );
        assert_eq!(
            lines.next().unwrap(),
            "- Sam <sam@x.com>: 4 replies; you ~1 words, them ~5; ~2 h to reply"
        );
        assert_eq!(lines.next().unwrap(), "Most recent replies, newest first:");
        let recent = lines.next().unwrap();
        assert!(recent.contains("\"Budget for Q3\""), "{recent}");
        assert!(recent.contains("They wrote: \"Can you send the numbers?\""), "{recent}");
        assert_eq!(text.lines().count(), 3 + RECENT_SHOWN);
    }

    #[test]
    fn a_correspondent_needs_three_replies_to_be_named() {
        let cases = vec![case("a@x.com", 1, 10), case("a@x.com", 1, 9), case("b@x.com", 1, 8)];
        let text = format(&cases);
        assert!(!text.contains("a@x.com>:"), "{text}");
        assert!(text.contains("3"), "{text}");
    }

    #[test]
    fn long_words_are_cut_to_a_line() {
        let mut c = case("a@x.com", 1, 10);
        c.reply = "word ".repeat(300);
        let line = recent_line(&c);
        assert!(line.chars().count() < 700, "{}", line.chars().count());
        assert!(!line.contains('\n'));
    }
}
