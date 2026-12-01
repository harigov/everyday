//! The replies a person sends, counted: what feedback on their mail rests on.
//!
//! Pure functions over samples the service has already read -- one per reply
//! they sent, beside the message it answered -- so the rules are tested here
//! without a store. Counts only: what the replies *say* is for the model to
//! read, from the few the digest shows it.

use std::collections::BTreeMap;

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

/// One reply the person sent, beside the message it answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplySample {
    /// Who they replied to, lower-case.
    pub email: String,
    /// Their name as the message gave it; may be empty.
    pub name: String,
    /// Words in the message answered, its own words only (quotes cut).
    pub their_words: u32,
    /// Words the person typed, signature and quotes cut.
    pub your_words: u32,
    /// When the message answered arrived.
    pub received: Timestamp,
    /// When the reply was sent.
    pub replied: Timestamp,
}

/// How the person replies to one correspondent, or to everybody.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReplyStats {
    /// Lower-case; empty for the overall figures.
    pub email: String,
    pub name: String,
    pub replies: u32,
    /// Median words they typed per reply.
    pub your_words: u32,
    /// Median words in the messages they answered.
    pub their_words: u32,
    /// Median hours from a message arriving to their reply.
    pub reply_hours: f32,
    /// Share of replies sent within 24 hours of the message arriving, 0 to 1.
    /// Not the calendar day: a message at 11 pm answered at 8 am is a quick
    /// reply, and one at 9 am answered at 10 am the next day is not.
    pub same_day: f32,
}

/// The most hours that still count as "the same day".
const SAME_DAY_HOURS: f32 = 24.0;

/// The median of `values`, which need not be sorted: the middle one, or with
/// an even count the mean of the two in the middle (whole numbers round
/// down). Zero for none. Medians, not means: one very long reply, or one
/// message left for a fortnight, must not stand for how they usually write.
fn median_u32(values: &mut [u32]) -> u32 {
    values.sort_unstable();
    match values.len() {
        0 => 0,
        n if n % 2 == 1 => values[n / 2],
        n => {
            let (a, b) = (values[n / 2 - 1], values[n / 2]);
            a / 2 + b / 2 + (a % 2 + b % 2) / 2
        }
    }
}

/// [`median_u32`] for hours.
fn median_f32(values: &mut [f32]) -> f32 {
    values.sort_unstable_by(f32::total_cmp);
    match values.len() {
        0 => 0.0,
        n if n % 2 == 1 => values[n / 2],
        n => (values[n / 2 - 1] + values[n / 2]) / 2.0,
    }
}

/// Hours from a message arriving to its reply; a reply stamped before the
/// message (clocks disagree) counts as none.
fn hours_to_reply(sample: &ReplySample) -> f32 {
    let secs = sample.replied.as_second() - sample.received.as_second();
    secs.max(0) as f32 / 3600.0
}

fn stats_of(email: &str, name: &str, samples: &[&ReplySample]) -> ReplyStats {
    let mut yours: Vec<u32> = samples.iter().map(|s| s.your_words).collect();
    let mut theirs: Vec<u32> = samples.iter().map(|s| s.their_words).collect();
    let mut hours: Vec<f32> = samples.iter().map(|s| hours_to_reply(s)).collect();
    let quick = hours.iter().filter(|h| **h <= SAME_DAY_HOURS).count();
    ReplyStats {
        email: email.to_string(),
        name: name.to_string(),
        replies: samples.len() as u32,
        your_words: median_u32(&mut yours),
        their_words: median_u32(&mut theirs),
        reply_hours: median_f32(&mut hours),
        same_day: if samples.is_empty() { 0.0 } else { quick as f32 / samples.len() as f32 },
    }
}

/// Per correspondent with at least `min_replies` replies, most replies first
/// (then by email). Correspondents are told apart by address, without case;
/// the name shown is the one on their most recent message that had one.
/// Each figure is a median -- see [`ReplyStats`].
pub fn reply_stats(samples: &[ReplySample], min_replies: usize) -> Vec<ReplyStats> {
    let mut by: BTreeMap<String, Vec<&ReplySample>> = BTreeMap::new();
    for s in samples {
        by.entry(s.email.trim().to_lowercase()).or_default().push(s);
    }
    let mut stats: Vec<ReplyStats> = by
        .into_iter()
        .filter(|(_, group)| group.len() >= min_replies.max(1))
        .map(|(email, group)| {
            let name = group
                .iter()
                .filter(|s| !s.name.trim().is_empty())
                .max_by_key(|s| s.replied)
                .map(|s| s.name.trim().to_string())
                .unwrap_or_default();
            stats_of(&email, &name, &group)
        })
        .collect();
    // BTreeMap order is by email already; the sort is stable.
    stats.sort_by_key(|s| std::cmp::Reverse(s.replies));
    stats
}

/// Every sample together, as one [`ReplyStats`] with an empty email and name;
/// `None` with no samples.
pub fn overall(samples: &[ReplySample]) -> Option<ReplyStats> {
    if samples.is_empty() {
        return None;
    }
    let all: Vec<&ReplySample> = samples.iter().collect();
    Some(stats_of("", "", &all))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ts(hours: i64) -> Timestamp {
        Timestamp::from_second(1_800_000_000 + hours * 3600).unwrap()
    }

    fn sample(email: &str, theirs: u32, yours: u32, took_hours: i64) -> ReplySample {
        ReplySample {
            email: email.into(),
            name: String::new(),
            their_words: theirs,
            your_words: yours,
            received: ts(0),
            replied: ts(took_hours),
        }
    }

    #[test]
    fn medians_take_the_middle_and_average_a_pair() {
        assert_eq!(median_u32(&mut [9, 1, 5]), 5);
        assert_eq!(median_u32(&mut [4, 1, 100, 2]), 3);
        assert_eq!(median_u32(&mut [1, 2]), 1, "whole numbers round down");
        assert_eq!(median_u32(&mut []), 0);
        assert_eq!(median_f32(&mut [3.0, 1.0]), 2.0);
    }

    #[test]
    fn correspondents_are_counted_most_replies_first() {
        let mut samples = vec![
            sample("a@x.com", 10, 40, 2),
            sample("B@x.com", 20, 30, 30),
            sample("b@x.com", 20, 50, 1),
            sample("b@x.com", 20, 10, 100),
        ];
        samples[1].name = "Bea".into();
        let stats = reply_stats(&samples, 2);
        assert_eq!(stats.len(), 1, "a@x.com has only one");
        let b = &stats[0];
        assert_eq!((b.email.as_str(), b.name.as_str(), b.replies), ("b@x.com", "Bea", 3));
        assert_eq!((b.your_words, b.their_words), (30, 20));
        assert_eq!(b.reply_hours, 30.0);
        assert!((b.same_day - 1.0 / 3.0).abs() < 1e-6);
        let all = reply_stats(&samples, 1);
        assert_eq!(all[0].email, "b@x.com");
        assert_eq!(all[1].email, "a@x.com");
    }

    #[test]
    fn ties_go_by_email() {
        let samples = [sample("z@x.com", 1, 1, 1), sample("m@x.com", 1, 1, 1)];
        let stats = reply_stats(&samples, 1);
        assert_eq!(stats[0].email, "m@x.com");
    }

    #[test]
    fn overall_is_everybody_together() {
        assert!(overall(&[]).is_none());
        let samples = [sample("a@x.com", 10, 20, 1), sample("b@x.com", 30, 40, 48)];
        let all = overall(&samples).unwrap();
        assert!(all.email.is_empty() && all.name.is_empty());
        assert_eq!(all.replies, 2);
        assert_eq!((all.their_words, all.your_words), (20, 30));
        assert_eq!(all.same_day, 0.5);
        assert_eq!(all.reply_hours, 24.5);
    }

    #[test]
    fn a_reply_stamped_before_the_message_took_no_time() {
        let s = sample("a@x.com", 1, 1, -5);
        assert_eq!(hours_to_reply(&s), 0.0);
    }
}
