//! Settling whether a call that took over from another was the same call.
//!
//! The shell cannot always tell, at the moment one stream gives way to
//! another, whether the person has moved from one conversation to the next
//! (a Slack huddle that ends as a Zoom meeting begins) or the same one has
//! merely changed hands (the application reopened its microphone stream, a
//! call dropped and came back). It splits eagerly: the old recording ends
//! and a new one begins with [`Recording::follows`] naming it. Once the new
//! one's words are in, this step looks at the two and decides, cheapest
//! first (`jatayu_core::meeting::calls`):
//!
//! 1. what the facts settle without a model -- two different known
//!    applications, two different calendar meetings, goodbyes followed by
//!    hellos;
//! 2. the decision model, over the last words of the one and the first of the
//!    other, when one is set up and ready on this computer, trusted at
//!    [`TRUSTED`] probability or more;
//! 3. the language model that writes the notes, one word back;
//! 4. what the rules say with nobody to ask ([`calls::fallback`]).
//!
//! The same call puts the new recording on the old one's note
//! ([`Recording::continues`]; the combine machinery does the rest). Another
//! call keeps them apart ([`Recording::apart_from`]), and settles who of the
//! two keeps a calendar meeting they were both filed under -- see
//! [`keeps_meeting`]. A model that errs or hedges never fails the pipeline: it
//! falls through to the next judge, and the last is a rule.
//!
//! Nothing here logs a meeting's title or anybody's words; only ids and which
//! judge decided.

use std::sync::Arc;
use std::time::Duration;

use jatayu_core::llm::DecisionAccess;
use jatayu_core::meeting::calls::{self, Fit, Handover, Verdict};
use jatayu_core::meeting::{EventRef, Recording, Stage, Track, TrackSegment};
use jatayu_core::{RecordingId, Vault};

use crate::decision::{self, ChoiceOption, Content};
use crate::error::{CommandResult, codes};
use crate::events::EventSink;
use crate::meeting::spool;
use crate::service::blocking;

use super::adapters::Summariser;
use super::draft;

/// The least probability a decision model's answer is trusted at, when it
/// gives one. Below this it is as good as no answer and the next judge is
/// asked.
const TRUSTED: f64 = 0.6;

/// How long either model is given to answer: this is a nicety on the way to
/// a note, not worth holding the note up for.
const ASK_TIMEOUT: Duration = Duration::from_secs(45);

/// How much of each call's edge is shown: the last and the first minute and
/// a half.
const EDGE_MS: u64 = 90_000;

/// The most characters of either edge handed on.
const EDGE_CHARS: usize = 1_200;

/// How early before a meeting's start a call may begin and still be for it
/// (the five minutes `watch::now` looks ahead).
const LEAD_SECS: i64 = 5 * 60;

/// What the step reads, in one go off the async thread.
struct Loaded {
    recording: Recording,
    earlier: Recording,
    last_words: String,
    first_words: String,
    /// The decision model, when one is set up and can answer now.
    decision: Option<DecisionAccess>,
}

/// Who decided.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum By {
    Obvious,
    Decision,
    Language,
    Fallback,
}

/// Decide whether recording `id`, begun as following another, is the same
/// call as that one, and write the answer onto it. Does nothing unless it
/// follows a recording that is still there and neither it nor the person has
/// settled it already, and its words are in (it is being worked on).
///
/// A same call that was filed under its own draft note has that draft folded
/// into the earlier note at once ([`draft::ensure_draft`]); the combine
/// gate then holds it back until the earlier part is finished. Never fails
/// the pipeline for want of an answer.
pub(crate) async fn settle_follow(
    vault: &Arc<Vault>,
    summariser: Option<&dyn Summariser>,
    events: &dyn EventSink,
    id: RecordingId,
) -> CommandResult<()> {
    let loaded = {
        let vault = vault.clone();
        blocking(move || load(&vault, id)).await?
    };
    let Some(Loaded { recording, earlier, last_words, first_words, decision }) = loaded else {
        return Ok(());
    };

    let handover = handover_of(&earlier, &recording, &last_words, &first_words);
    let (verdict, by) = judge(&handover, decision.as_ref(), summariser, id).await;
    tracing::info!(
        recording = %id,
        followed = %earlier.id,
        verdict = ?verdict,
        by = ?by,
        "settled whether a call was the one before it carried on"
    );

    let vault_for_write = vault.clone();
    let (b_id, a) = (id, earlier);
    let continued = blocking(move || write(&vault_for_write, b_id, &a, verdict)).await?;

    if continued {
        // B's own draft note, written when its call ended, goes into the
        // earlier note now rather than waiting for the pass after linking.
        if let Err(e) = draft::ensure_draft(vault, id, events).await {
            tracing::warn!(
                recording = %id,
                error = %e.message,
                "meeting pipeline: could not fold the draft of a call carried on into its note"
            );
        }
    }
    Ok(())
}

/// The two recordings and what was said at the edges, or `None` when there
/// is nothing to settle.
fn load(vault: &Vault, id: RecordingId) -> CommandResult<Option<Loaded>> {
    let recording = vault.recording(id)?;
    let Some(followed) = recording.follows.filter(|f| *f != id) else {
        return Ok(None);
    };
    let pending =
        matches!(recording.stage, Stage::Transcribing | Stage::Identifying | Stage::Summarising);
    if recording.continues.is_some() || recording.apart_from.is_some() || !pending {
        return Ok(None);
    }
    // Deleted since: nothing to compare with, and nothing to carry on.
    let earlier = match vault.recording(followed) {
        Ok(earlier) => earlier,
        Err(e) if e.code() == codes::NOT_FOUND => return Ok(None),
        Err(e) => return Err(e.into()),
    };

    let before = segments_of(vault, &earlier);
    let end = before.iter().map(|s| s.end_ms).max().unwrap_or(0);
    let last_words =
        calls::words_between(&before, end.saturating_sub(EDGE_MS), end, EDGE_CHARS, true);
    let first_words = calls::words_between(&recording.partial, 0, EDGE_MS, EDGE_CHARS, false);

    // As the mail sorter and the watches do: a model on this computer that is
    // not downloaded is no model for this call, and nothing waits for it.
    let decision =
        vault.decision_access().ok().filter(|access| match access.config.local_model() {
            Some(model) => crate::local::decide::not_ready(model).is_none(),
            None => !access.config.is_local(),
        });
    Ok(Some(Loaded { recording, earlier, last_words, first_words, decision }))
}

/// What the earlier recording's words were: its own, while it still has them
/// (it was not long ago), or else its note's transcript.
fn segments_of(vault: &Vault, earlier: &Recording) -> Vec<TrackSegment> {
    if !earlier.partial.is_empty() {
        return earlier.partial.clone();
    }
    let Some(note_id) = earlier.note_id else { return Vec::new() };
    let Ok(Some(transcript)) = vault.transcript_for_note(note_id) else {
        return Vec::new();
    };
    transcript
        .segments
        .iter()
        .map(|s| TrackSegment {
            track: Track::System,
            start_ms: s.start_ms,
            end_ms: s.end_ms,
            text: s.text.clone(),
            speaker_hint: None,
            hint_scope: 0,
        })
        .collect()
}

/// The facts of the handover from `earlier` to `later`.
fn handover_of<'a>(
    earlier: &'a Recording,
    later: &'a Recording,
    last_words: &'a str,
    first_words: &'a str,
) -> Handover<'a> {
    let gap_ms = earlier
        .ended_at
        .map_or(0, |ended| later.started_at.as_millisecond() - ended.as_millisecond());
    Handover {
        gap_secs: u64::try_from(gap_ms.max(0) / 1000).unwrap_or(0),
        app_before: earlier.app.as_deref(),
        app_after: later.app.as_deref(),
        meeting_before: earlier.event.as_ref().map(|e| e.title.as_str()),
        meeting_after: later.event.as_ref().map(|e| e.title.as_str()),
        same_meeting: match (&earlier.event, &later.event) {
            (Some(a), Some(b)) => Some(same_event(a, b)),
            _ => None,
        },
        last_words,
        first_words,
    }
}

fn same_event(a: &EventRef, b: &EventRef) -> bool {
    a.calendar_id == b.calendar_id && a.uid == b.uid
}

/// The verdict and who gave it: the facts, the decision model, the language
/// model, the rule -- the first that has an answer.
async fn judge(
    handover: &Handover<'_>,
    decision: Option<&DecisionAccess>,
    summariser: Option<&dyn Summariser>,
    id: RecordingId,
) -> (Verdict, By) {
    if let Some(verdict) = calls::obvious(handover) {
        return (verdict, By::Obvious);
    }

    if let Some(access) = decision {
        let (fields, text) = calls::content(handover);
        let content = Content { fields, text };
        let options: Vec<ChoiceOption> = calls::options()
            .iter()
            .map(|(name, when)| ChoiceOption {
                name: (*name).to_string(),
                description: (*when).to_string(),
            })
            .collect();
        let asked = decision::choose(access, &content, calls::INSTRUCTIONS, &options);
        match tokio::time::timeout(ASK_TIMEOUT, asked).await {
            Ok(Ok(choice)) => {
                let sure = choice.probability.is_none_or(|p| p >= TRUSTED);
                if sure && let Some(verdict) = calls::verdict_of(&choice.name) {
                    return (verdict, By::Decision);
                }
                tracing::debug!(recording = %id, sure, "the decision model did not settle a handover");
            }
            Ok(Err(e)) => tracing::warn!(
                recording = %id,
                error = %e.message,
                "the decision model could not say whether a call was carried on"
            ),
            Err(_) => tracing::warn!(
                recording = %id,
                "the decision model took too long to say whether a call was carried on"
            ),
        }
    }

    if let Some(summariser) = summariser {
        let (system, user) = calls::llm_request(handover);
        match tokio::time::timeout(ASK_TIMEOUT, summariser.ask(&system, &user)).await {
            Ok(Ok(answer)) => {
                if let Some(verdict) = calls::parse_llm(&answer) {
                    return (verdict, By::Language);
                }
                tracing::debug!(recording = %id, "the model's answer on a handover was not one word");
            }
            Ok(Err(e)) => tracing::warn!(
                recording = %id,
                error = %e.message,
                "could not ask whether a call was carried on"
            ),
            Err(_) => tracing::warn!(
                recording = %id,
                "the model took too long to say whether a call was carried on"
            ),
        }
    }

    (calls::fallback(handover), By::Fallback)
}

/// The call application of a recording: what the platform named, else the
/// program in a title the shell made ("Call on Slack").
fn app_of(recording: &Recording) -> Option<&str> {
    recording.app.as_deref().or_else(|| {
        recording.title.strip_prefix("Call on ").map(str::trim).filter(|a| !a.is_empty())
    })
}

/// Which of two calls filed under the same meeting `x` keeps it: `true` when
/// the later. By application first -- the one whose application cannot be
/// that meeting's service gives it up -- and then by time: a call begun
/// at or after the meeting's start (less [`LEAD_SECS`]) is the meeting, and
/// one begun before that was held ahead of it.
pub(super) fn keeps_meeting(earlier: &Recording, later: &Recording, x: &EventRef) -> bool {
    let fit = |r: &Recording| calls::app_fits_link(app_of(r), &x.join_url);
    let (before, after) = (fit(earlier), fit(later));
    if before == Fit::No && after != Fit::No {
        return true;
    }
    if after == Fit::No && before != Fit::No {
        return false;
    }
    let lead = x.start.as_second() - LEAD_SECS;
    later.started_at.as_second() >= lead && earlier.started_at.as_second() < lead
}

/// A title that was `x`'s, once `x` is given up: the generic one a call with
/// no meeting has. A title that was typed is left alone.
fn without_meeting_title(title: &str, x: &EventRef) -> String {
    if title.trim() == x.title.trim() { "Recording".to_string() } else { title.to_string() }
}

/// Write the verdict onto `id`, re-checking under the recording's own lock
/// that nobody (the person pressing "Separate note", say) has settled it in
/// the meantime. Answers whether the recording now continues `earlier`.
fn write(
    vault: &Arc<Vault>,
    id: RecordingId,
    earlier: &Recording,
    verdict: Verdict,
) -> CommandResult<bool> {
    let mut applied = false;
    let mut lost_meeting: Option<EventRef> = None;
    let updated = spool::mutate_recording(vault, id, |r| {
        if r.follows != Some(earlier.id) || r.continues.is_some() || r.apart_from.is_some() {
            return Ok(());
        }
        applied = true;
        match verdict {
            Verdict::SameCall => {
                r.continues = Some(earlier.id);
                if r.event.is_none() {
                    r.event = earlier.event.clone();
                }
                if spool::is_generic_title(&r.title) {
                    r.title = earlier.title.clone();
                }
                // The meeting's note keeps the layout its first part was
                // asked for, as in `spool::begin`.
                r.template_id = earlier.template_id;
            }
            Verdict::NewCall => {
                r.apart_from = Some(earlier.id);
                if let (Some(x), Some(a)) = (r.event.clone(), earlier.event.as_ref())
                    && same_event(&x, a)
                {
                    // Both are filed under one meeting; one of them is not it.
                    // The later, when it loses it, is looked at again by the
                    // link step; the earlier, when it does, is unfiled below.
                    if keeps_meeting(earlier, r, &x) {
                        lost_meeting = Some(x);
                    } else {
                        r.title = without_meeting_title(&r.title, &x);
                        r.event = None;
                        r.link_checked = false;
                    }
                }
            }
        }
        r.updated_at = jiff::Timestamp::now();
        Ok(())
    })?;
    if !applied {
        return Ok(false);
    }

    // The earlier call gives the meeting up to the later one, but only while
    // its note is not final: a finished note stays filed where it was, and
    // the meeting then has both. `link_checked` so linking does not put it
    // straight back.
    if let Some(x) = lost_meeting {
        spool::mutate_recording(vault, earlier.id, |a| {
            let still_there = a.event.as_ref().is_some_and(|e| same_event(e, &x));
            if matches!(a.stage, Stage::Done) || !still_there {
                return Ok(());
            }
            a.title = without_meeting_title(&a.title, &x);
            a.event = None;
            a.link_checked = true;
            a.updated_at = jiff::Timestamp::now();
            Ok(())
        })?;
    }
    Ok(updated.continues == Some(earlier.id))
}
