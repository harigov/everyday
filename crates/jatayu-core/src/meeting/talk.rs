//! How the person took part in a meeting, counted from its transcript: what
//! feedback on their meetings rests on, and the private "For you" line on a
//! meeting's note.
//!
//! Counted only where the transcript can tell the person apart: their words
//! are the microphone track's ([`super::Attribution::Owner`]), so a room
//! where everybody was heard on the one microphone ([`super::Transcript::room`])
//! says nothing about them and gives `None`.

use serde::{Deserialize, Serialize};

use std::collections::BTreeSet;

use super::{Attribution, Segment, Transcript};

/// The person's part in one meeting.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TalkStats {
    /// From the first word to the last, rounded to the minute.
    pub minutes: u32,
    /// Voices heard, the person's among them.
    pub speakers: u32,
    /// The person's share of the words spoken, 0 to 1.
    pub your_share: f32,
    pub your_words: u32,
    pub their_words: u32,
    /// Questions the person asked: their sentences ending in a question mark.
    pub your_questions: u32,
    /// Questions everybody else asked.
    pub their_questions: u32,
    /// The person's longest stretch of talking without anybody else
    /// speaking, in minutes, to one decimal place.
    pub longest_minutes: f32,
}

/// Fewest words in all before the counts mean anything.
const MIN_WORDS: u32 = 50;

/// The person's part in `transcript`; `None` for a room, a transcript with no
/// microphone speaker or nobody else in it, or under fifty words in all.
pub fn talk_stats(transcript: &Transcript) -> Option<TalkStats> {
    if transcript.room {
        return None;
    }
    let owner =
        transcript.speakers.iter().find(|s| matches!(s.how, Attribution::Owner)).map(|s| s.key)?;

    let mut segments: Vec<&Segment> = transcript.segments.iter().collect();
    segments.sort_by_key(|s| (s.start_ms, s.end_ms));

    let (mut your_words, mut their_words) = (0u32, 0u32);
    let (mut your_questions, mut their_questions) = (0u32, 0u32);
    let mut voices: BTreeSet<u16> = BTreeSet::new();
    let (mut first, mut last) = (u64::MAX, 0u64);
    // The current run of the owner's segments, and the longest so far.
    let (mut run_start, mut run_end): (Option<u64>, u64) = (None, 0);
    let mut longest_ms = 0u64;
    let mut others = false;

    for seg in segments {
        let words = seg.text.split_whitespace().count() as u32;
        let questions = questions_in(&seg.text);
        if words == 0 {
            continue;
        }
        voices.insert(seg.speaker);
        first = first.min(seg.start_ms);
        last = last.max(seg.end_ms);
        if seg.speaker == owner {
            your_words += words;
            your_questions += questions;
            let start = *run_start.get_or_insert(seg.start_ms);
            run_end = run_end.max(seg.end_ms);
            longest_ms = longest_ms.max(run_end.saturating_sub(start));
        } else {
            others = true;
            their_words += words;
            their_questions += questions;
            run_start = None;
        }
    }

    let total = your_words + their_words;
    if !others || your_words == 0 || total < MIN_WORDS {
        return None;
    }
    Some(TalkStats {
        minutes: (last.saturating_sub(first) as f64 / 60_000.0).round() as u32,
        speakers: voices.len() as u32,
        your_share: your_words as f32 / total as f32,
        your_words,
        their_words,
        your_questions,
        their_questions,
        longest_minutes: ((longest_ms as f64 / 60_000.0) * 10.0).round() as f32 / 10.0,
    })
}

/// Sentences ending in a question mark: each run of `?` (or `?!`) counts once.
fn questions_in(text: &str) -> u32 {
    let mut n = 0;
    let mut in_run = false;
    for c in text.chars() {
        match c {
            '?' => {
                if !in_run {
                    n += 1;
                    in_run = true;
                }
            }
            '!' => {}
            _ => in_run = false,
        }
    }
    n
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::meeting::Speaker;
    use jiff::Timestamp;

    fn speaker(key: u16, how: Attribution) -> Speaker {
        Speaker {
            key,
            label: format!("S{key}"),
            email: None,
            voiceprint_id: None,
            how,
            centroid: Vec::new(),
            embedding_model: String::new(),
        }
    }

    fn seg(start_s: u64, end_s: u64, speaker: u16, words: usize, tail: &str) -> Segment {
        let mut text = vec!["word"; words].join(" ");
        text.push_str(tail);
        Segment { start_ms: start_s * 1000, end_ms: end_s * 1000, speaker, text }
    }

    fn transcript(speakers: Vec<Speaker>, segments: Vec<Segment>, room: bool) -> Transcript {
        let now = Timestamp::now();
        Transcript {
            id: crate::id::TranscriptId::new(),
            note_id: crate::id::NoteId::new(),
            recording_id: None,
            language: None,
            backend: "test".into(),
            speakers,
            segments,
            room,
            created_at: now,
            updated_at: now,
        }
    }

    fn call() -> Vec<Speaker> {
        vec![speaker(0, Attribution::Owner), speaker(1, Attribution::Unknown)]
    }

    #[test]
    fn counts_a_call() {
        let t = transcript(
            call(),
            vec![
                seg(0, 60, 0, 30, "?"),
                seg(60, 120, 0, 10, "."),
                seg(120, 180, 1, 39, "? Really?"),
                seg(180, 240, 0, 20, ""),
            ],
            false,
        );
        let s = talk_stats(&t).unwrap();
        assert_eq!((s.your_words, s.their_words), (60, 40));
        assert!((s.your_share - 0.6).abs() < 1e-6);
        assert_eq!((s.your_questions, s.their_questions), (1, 2));
        assert_eq!(s.longest_minutes, 2.0);
        assert_eq!((s.minutes, s.speakers), (4, 2));
    }

    #[test]
    fn a_room_and_thin_transcripts_say_nothing() {
        let segs = vec![seg(0, 60, 0, 50, ""), seg(60, 120, 1, 50, "")];
        assert!(talk_stats(&transcript(call(), segs.clone(), true)).is_none());
        // Nobody else speaking.
        assert!(talk_stats(&transcript(call(), vec![seg(0, 60, 0, 100, "")], false)).is_none());
        // No owner speaker.
        let none = vec![speaker(0, Attribution::Unknown), speaker(1, Attribution::Unknown)];
        assert!(talk_stats(&transcript(none, segs, false)).is_none());
        // Under fifty words.
        let few = vec![seg(0, 10, 0, 20, ""), seg(10, 20, 1, 29, "")];
        assert!(talk_stats(&transcript(call(), few, false)).is_none());
    }
}
