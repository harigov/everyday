//! The phone's app usage, as Screen time takes it: runs of apps in front,
//! cut into heartbeats the vault will accept.
//!
//! The native side reads whole runs -- this app in front from then to then --
//! which is exactly what a [`Heartbeat`] with an end is; Screen time joins
//! runs of one app that follow each other, and takes a run that lies inside
//! what it already has as the same time rather than more of it. On Android
//! consecutive reads overlap: a run open when the last read was made comes
//! back whole. An iPhone knows only how long each app was used in an hour,
//! so it sends the hours that are over, each app's time laid end to end with
//! the others' from the top of the hour, and never an hour twice -- runs
//! that overlapped would be one device using two apps at once, which Screen
//! time settles by keeping one of them.
//!
//! What is left to do here is what the vault would otherwise refuse
//! (`jatayu_core::screentime::merge::clean`): a run longer than a span may
//! be, one that starts before the vault keeps anything, one with no length;
//! and, after a rename, the part of a run already sent under the old name
//! ([`Run::after`]).

use jatayu_core::screentime::{Heartbeat, MAX_BACKLOG_DAYS, SpanKind};
use jiff::Timestamp;

const HOUR_MS: i64 = 3_600_000;
const DAY_MS: i64 = 24 * HOUR_MS;

/// The longest heartbeat sent. A span may last 12 hours
/// ([`MAX_SPAN_SECS`](jatayu_core::screentime::MAX_SPAN_SECS)) and a beat
/// longer than that is refused, not cut; half of it leaves room for the vault
/// joining a piece onto the span before it, and a phone left on one app all
/// night is the only thing that runs this long.
pub(crate) const MAX_PIECE_MS: i64 = 6 * HOUR_MS;

/// Shorter than this is not somebody using an app: a flicker of one through
/// the app switcher, or a run cut at the edge of a read.
pub(crate) const MIN_RUN_MS: i64 = 1_000;

/// Heartbeats in one `record_screen_time` call. The vault takes up to 5,000
/// ([`MAX_BEATS`](jatayu_core::screentime::MAX_BEATS)); fewer keeps each
/// call well inside the connection's timeout on a slow network, and a week
/// of a busy phone is a few batches.
pub(crate) const BATCH: usize = 2_000;

/// How far back the very first read goes, before there is a cursor: a week,
/// which is about what Android keeps of its events and more than enough for
/// the person to recognise their week in Screen time on the first day.
pub(crate) const FIRST_LOOK_BACK_MS: i64 = 7 * DAY_MS;

/// The oldest a heartbeat may start, before now. The vault refuses anything
/// older than [`MAX_BACKLOG_DAYS`] by its own clock, and the phone's clock
/// and the computer's are not the same clock: an hour short of it leaves
/// room for them to disagree.
const BACKLOG_MS: i64 = MAX_BACKLOG_DAYS * DAY_MS - HOUR_MS;

/// One run of one app in front, as the native side read it.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Run<'a> {
    /// The app's id: an Android package, an iOS bundle id.
    pub app: &'a str,
    /// What the phone calls it; empty when it does not know.
    pub name: &'a str,
    /// Milliseconds since the epoch.
    pub start_ms: i64,
    pub end_ms: i64,
}

impl Run<'_> {
    /// The run, starting no earlier than `clip_ms`. What was before it went
    /// under the phone's old name; a run wholly before it is left with no
    /// length, which [`heartbeats`] leaves out. A clip of 0 is none.
    pub(crate) fn after(self, clip_ms: i64) -> Self {
        Run { start_ms: self.start_ms.max(clip_ms), ..self }
    }
}

/// Where the next usage read starts: the cursor, or a week before `now_ms`
/// when there is none yet. Never after now: a clock put back would otherwise
/// read nothing until it caught up.
pub(crate) fn since(cursor_ms: i64, now_ms: i64) -> i64 {
    if cursor_ms > 0 { cursor_ms.min(now_ms) } else { now_ms - FIRST_LOOK_BACK_MS }
}

/// `runs` as heartbeats, read at `now_ms` (the phone's clock when it read),
/// oldest first.
///
/// A run is cut to start no earlier than the vault keeps and to end no later
/// than `now_ms`; one with no app, or shorter than [`MIN_RUN_MS`] once cut, is
/// left out; one longer than [`MAX_PIECE_MS`] goes as several pieces of equal
/// length, end to end, which the vault joins up again. Oldest first because
/// the vault folds each batch onto the last span it holds for this phone, so
/// batches sent in order make one span of a run where batches out of order
/// would make overlapping ones.
pub(crate) fn heartbeats<'a>(
    runs: impl IntoIterator<Item = Run<'a>>,
    now_ms: i64,
) -> Vec<Heartbeat> {
    let oldest = now_ms.saturating_sub(BACKLOG_MS);
    let mut beats = Vec::new();
    for run in runs {
        let app = run.app.trim();
        if app.is_empty() {
            continue;
        }
        let start = run.start_ms.max(oldest);
        let end = run.end_ms.min(now_ms);
        let len = end.saturating_sub(start);
        if len < MIN_RUN_MS {
            continue;
        }
        let name = run.name.trim();
        let pieces = 1 + (len - 1) / MAX_PIECE_MS;
        for piece in 0..pieces {
            let from = start + len * piece / pieces;
            let to = start + len * (piece + 1) / pieces;
            let (Ok(from), Ok(to)) =
                (Timestamp::from_millisecond(from), Timestamp::from_millisecond(to))
            else {
                // Outside what a timestamp can hold: a clock gone mad, and
                // nothing the vault could store either.
                break;
            };
            beats.push(Heartbeat {
                kind: SpanKind::App,
                app: app.to_string(),
                name: name.to_string(),
                host: String::new(),
                title: String::new(),
                start: from,
                end: Some(to),
            });
        }
    }
    beats.sort_by_key(|beat| (beat.start, beat.end));
    beats
}

/// `beats` in the batches they are sent in, oldest first.
pub(crate) fn batches(beats: &[Heartbeat]) -> std::slice::Chunks<'_, Heartbeat> {
    beats.chunks(BATCH)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// 2026-12-02T12:00:00Z.
    const NOW: i64 = 1_796_212_800_000;
    const MINUTE: i64 = 60_000;

    fn run(app: &'static str, start_ms: i64, end_ms: i64) -> Run<'static> {
        Run { app, name: "", start_ms, end_ms }
    }

    fn ms(timestamp: Timestamp) -> i64 {
        timestamp.as_millisecond()
    }

    #[test]
    fn the_clock_in_these_tests_is_the_one_it_says() {
        assert_eq!(Timestamp::from_millisecond(NOW).unwrap().to_string(), "2026-12-02T12:00:00Z");
    }

    #[test]
    fn a_run_is_a_heartbeat_of_an_app_with_an_end() {
        let beats = heartbeats(
            [Run {
                app: " com.instagram.android ",
                name: " Instagram ",
                start_ms: NOW - 30 * MINUTE,
                end_ms: NOW - 20 * MINUTE,
            }],
            NOW,
        );
        assert_eq!(beats.len(), 1);
        // Exactly what `record_screen_time` reads: camelCase, RFC 3339.
        assert_eq!(
            serde_json::to_value(&beats[0]).unwrap(),
            json!({
                "kind": "app",
                "app": "com.instagram.android",
                "name": "Instagram",
                "host": "",
                "title": "",
                "start": "2026-12-02T11:30:00Z",
                "end": "2026-12-02T11:40:00Z",
            })
        );
    }

    #[test]
    fn under_a_second_backwards_or_without_an_app_is_left_out() {
        let beats = heartbeats(
            [
                run("com.whatsapp", NOW - 10 * MINUTE, NOW - 10 * MINUTE + 999),
                run("com.whatsapp", NOW - 5 * MINUTE, NOW - 6 * MINUTE),
                run("com.whatsapp", NOW - 5 * MINUTE, NOW - 5 * MINUTE),
                run("  ", NOW - 5 * MINUTE, NOW - MINUTE),
                run("com.whatsapp", NOW - 2 * MINUTE, NOW - 2 * MINUTE + 1_000),
            ],
            NOW,
        );
        assert_eq!(beats.len(), 1, "only the run of exactly a second is kept: {beats:?}");
        assert_eq!(ms(beats[0].start), NOW - 2 * MINUTE);
    }

    #[test]
    fn a_long_run_goes_as_equal_pieces_of_at_most_six_hours_end_to_end() {
        let start = NOW - 13 * HOUR_MS;
        let beats = heartbeats([run("com.netflix.mediaclient", start, NOW)], NOW);
        assert_eq!(beats.len(), 3);
        assert_eq!(ms(beats[0].start), start);
        assert_eq!(ms(beats[2].end.unwrap()), NOW);
        for pair in beats.windows(2) {
            assert_eq!(pair[0].end, Some(pair[1].start), "the pieces leave no gap and overlap not");
        }
        for beat in &beats {
            let len = ms(beat.end.unwrap()) - ms(beat.start);
            assert!((4 * HOUR_MS..=MAX_PIECE_MS).contains(&len), "{len}");
        }

        // Six hours exactly is one piece; a millisecond more is two.
        assert_eq!(heartbeats([run("a", NOW - MAX_PIECE_MS, NOW)], NOW).len(), 1);
        assert_eq!(heartbeats([run("a", NOW - MAX_PIECE_MS - 1, NOW)], NOW).len(), 2);
    }

    #[test]
    fn no_piece_is_longer_than_six_hours_whatever_the_length() {
        let six = MAX_PIECE_MS;
        for len in [3 * six - 1, 3 * six + 1, 7 * six - 2, 2 * DAY_MS + 7] {
            let beats = heartbeats([run("a", NOW - len, NOW)], NOW);
            let total: i64 = beats.iter().map(|b| ms(b.end.unwrap()) - ms(b.start)).sum();
            assert_eq!(total, len, "the pieces add up to the run");
            assert!(beats.iter().all(|b| ms(b.end.unwrap()) - ms(b.start) <= MAX_PIECE_MS));
        }
    }

    #[test]
    fn a_run_starts_no_earlier_than_the_vault_keeps_and_ends_no_later_than_now() {
        let old = NOW - 40 * DAY_MS;
        let beats = heartbeats([run("org.telegram.messenger", old, old + 10 * MINUTE)], NOW);
        assert!(beats.is_empty(), "wholly older than the vault keeps: {beats:?}");

        let beats = heartbeats([run("org.telegram", NOW - 31 * DAY_MS, NOW - 29 * DAY_MS)], NOW);
        assert_eq!(ms(beats[0].start), NOW - BACKLOG_MS);
        assert!(NOW - ms(beats[0].start) < MAX_BACKLOG_DAYS * DAY_MS);

        let beats = heartbeats([run("org.telegram.messenger", NOW - MINUTE, NOW + HOUR_MS)], NOW);
        assert_eq!(ms(beats[0].end.unwrap()), NOW);
    }

    #[test]
    fn heartbeats_go_oldest_first_in_batches_of_two_thousand() {
        let runs: Vec<_> = (0..4_500)
            .rev()
            .map(|i| run("com.discord", NOW - (i + 1) * MINUTE, NOW - i * MINUTE - 1_000))
            .collect();
        let beats = heartbeats(runs, NOW);
        assert!(beats.windows(2).all(|pair| pair[0].start < pair[1].start));
        let sizes: Vec<_> = batches(&beats).map(<[Heartbeat]>::len).collect();
        assert_eq!(sizes, [2_000, 2_000, 500]);
        assert_eq!(batches(&[]).count(), 0, "nothing read is nothing sent");
    }

    #[test]
    fn after_a_rename_only_what_followed_it_is_sent() {
        let clip = NOW - HOUR_MS;
        let runs = [
            run("com.spotify.music", NOW - 2 * HOUR_MS, NOW - 90 * MINUTE),
            run("com.whatsapp", NOW - 70 * MINUTE, NOW - 50 * MINUTE),
            run("com.discord", NOW - 30 * MINUTE, NOW - 20 * MINUTE),
        ];
        let beats = heartbeats(runs.map(|r| r.after(clip)), NOW);
        let kept: Vec<_> = beats.iter().map(|b| (b.app.as_str(), ms(b.start))).collect();
        assert_eq!(kept, [("com.whatsapp", clip), ("com.discord", NOW - 30 * MINUTE)]);
        assert_eq!(ms(beats[0].end.unwrap()), NOW - 50 * MINUTE);

        let unclipped = heartbeats(runs.map(|r| r.after(0)), NOW);
        assert_eq!(unclipped.len(), 3, "no clip, no change");
    }

    #[test]
    fn the_first_read_goes_back_a_week_and_later_ones_from_the_cursor() {
        assert_eq!(since(0, NOW), NOW - 7 * DAY_MS);
        assert_eq!(since(NOW - HOUR_MS, NOW), NOW - HOUR_MS);
        assert_eq!(since(NOW + HOUR_MS, NOW), NOW, "a clock put back reads from now");
    }
}
