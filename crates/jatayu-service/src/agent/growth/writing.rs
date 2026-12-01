//! How the person writes, read once a night -- see
//! [`jatayu_core::agent::growth::writing`].
//!
//! [`review`] gathers their own words from the last seven days and asks the
//! Medium model once for the patterns that recur and the promises they made,
//! and keeps the answer in the assistant's book; the scheduler calls it before
//! the nightly dream reads its digest, at most once an owner's day. [`material`]
//! is what the digest's Feedback section says of it, from the kept review --
//! no model.
//!
//! Only their own words, and only from where feedback may look: the mail
//! accounts the assistant may read on the Medium model
//! (`crate::brief::readable_mail_accounts`), the microphone's lines of
//! meetings with transcripts, and what they wrote to the assistant.

use std::sync::Arc;
use std::time::Duration;

use jatayu_core::Vault;
use jatayu_core::agent::Role;
use jatayu_core::agent::growth::writing::{
    SYSTEM, Sample, WINDOW_DAYS, WritingChannel, parse, schema, user_message,
};
use jatayu_core::agent::growth::{Growth, GrowthSource, WritingReview};
use jatayu_core::agent::proactive::owner_day;
use jatayu_core::llm::ModelTier;
use jatayu_core::store::agent::ConversationQuery;
use jatayu_core::store::meetings::RecordingQuery;
use jiff::civil::Date;
use jiff::tz::TimeZone;
use jiff::{SignedDuration, Timestamp};

use super::is_on;
use crate::error::CommandError;
use crate::mail::voicelearn::recent_cases;
use crate::service::{Service, blocking};

/// The most pieces of writing one review reads, and the most characters of
/// them: a week of somebody's replies is more than one read can take in, and
/// the newest are the ones worth a note.
const MAX_SAMPLES: usize = 30;
const MAX_CHARS: usize = 14_000;
/// Fewest pieces of writing worth a review: a pattern is something seen
/// twice, and two is not a week.
const MIN_SAMPLES: usize = 5;
/// The most replies read from one mail account.
const MAIL_PER_ACCOUNT: usize = 30;
/// Longest the person's part of one meeting, and one message to the
/// assistant, goes into a sample, in characters.
const MEETING_CHARS: usize = 1_500;
const CHAT_CHARS: usize = 400;
/// Said to the model when only the promises are wanted.
const PROMISES_ONLY: &str = "For this reading, return no patterns at all: an empty `patterns` \
list. Only the promises are wanted.";
/// The most thread-starting messages read from one account.
const STARTED_PER_ACCOUNT: usize = 20;
/// Pages of the Sent mailbox read for them, newest first.
const SENT_PAGES: u32 = 3;
const SENT_PAGE_SIZE: u32 = 25;
/// Longest the model may take. Nobody waits on it, but the dream does.
const TIMEOUT: Duration = Duration::from_secs(120);

/// Read how they wrote over the last seven days and keep the review, unless
/// one was already made on the owner's day, feedback is off, writing is not a
/// source they allow, there is too little of their writing to read, or no
/// Medium model may be used. Answers the review kept, if one was made now.
/// Best-effort: a failure is logged, never raised.
pub async fn review(service: &Arc<Service>, vault: &Arc<Vault>) -> Option<WritingReview> {
    let now = service.now();
    let read = {
        let vault = vault.clone();
        blocking(move || Ok(gather(&vault, now))).await
    };
    let (samples, from, to, today, patterns) = match read {
        Ok(Some(found)) => found,
        Ok(None) => return None,
        Err(e) => {
            tracing::warn!(error = %e, "feedback: could not read their writing");
            return None;
        }
    };

    let (_settings, access) = match vault.agent_credentials(ModelTier::Medium) {
        Ok(found) => found,
        Err(e) => {
            tracing::debug!(error = %e, "feedback: no Medium model to read their writing with");
            return None;
        }
    };
    let client = match crate::llm::client_for(&access) {
        Ok(client) => client,
        Err(e) => {
            tracing::debug!(error = %e, "feedback: could not reach the model to read their writing");
            return None;
        }
    };
    let user = crate::agent::trust::fenced_as_untrusted(
        "samples of the person's own writing from the last week, which may quote others",
        &user_message(&samples),
    );
    let system = if patterns {
        SYSTEM.to_string()
    } else {
        // Writing is off and follow-through is on: only the promises are
        // wanted, and any pattern the model returns anyway is dropped below.
        format!("{SYSTEM}\n\n{PROMISES_ONLY}")
    };
    let answer = match crate::quick::run_prompt_within(
        client,
        &access.config.model,
        &system,
        &user,
        schema(),
        TIMEOUT,
    )
    .await
    {
        Ok(answer) => answer,
        Err(e) => {
            tracing::warn!(why = %e.message, "feedback: the model could not read their writing");
            return None;
        }
    };

    let mut review = parse(&answer, &samples, from, to, today, service.now());
    if !patterns {
        review.patterns.clear();
    }
    let kept = review.clone();
    let saved = {
        let vault = vault.clone();
        blocking(move || {
            vault
                .update_assistant_book(|b| {
                    // Another night's read, or the same night's twice, loses
                    // to the one already kept for this day.
                    if b.growth.writing.as_ref().is_some_and(|w| w.day >= review.day) {
                        return Ok(false);
                    }
                    b.growth.writing = Some(review);
                    Ok(true)
                })
                .map(|(_, wrote)| wrote)
                .map_err(CommandError::from)
        })
        .await
    };
    match saved {
        Ok(true) => Some(kept),
        Ok(false) => None,
        Err(e) => {
            tracing::warn!(error = %e, "feedback: could not keep the review of their writing");
            None
        }
    }
}

/// Everything [`review`] needs before it asks: the samples, the window
/// (inclusive) and the owner's day -- or `None` when there is nothing to do.
/// Blocking.
fn gather(vault: &Vault, now: Timestamp) -> Option<(Vec<Sample>, Date, Date, Date, bool)> {
    let settings = vault.agent_settings().ok()?;
    let sources = settings.growth.sources;
    // The promises it finds are follow-through's, so that source alone is
    // reason enough to read; the patterns are writing's.
    let patterns = sources.allows(GrowthSource::Writing);
    if !is_on(&settings) || !(patterns || sources.allows(GrowthSource::FollowThrough)) {
        return None;
    }
    let tz = settings.zone();
    let today = owner_day(now, &tz);
    let book = vault.assistant_book().ok()?;
    if book.growth.writing.as_ref().is_some_and(|w| w.day >= today) {
        return None;
    }
    let since = now - SignedDuration::from_hours(24 * WINDOW_DAYS);
    let local_today = now.to_zoned(tz.clone()).date();
    let from = today.checked_add(jiff::Span::new().days(-WINDOW_DAYS)).ok()?;
    let to = local_today.max(today);

    let mut found: Vec<(Timestamp, Sample)> = Vec::new();
    // Writing is how they write across these: turning mail or meetings off
    // stops them being read.
    if sources.allows(GrowthSource::Mail) {
        mail_samples(vault, since, &tz, &mut found);
    }
    if sources.allows(GrowthSource::Meetings) {
        meeting_samples(vault, since, &tz, &mut found);
    }
    chat_samples(vault, since, &tz, &mut found);
    let samples = fit(found);
    (samples.len() >= MIN_SAMPLES).then_some((samples, from, to, today, patterns))
}

/// The newest of `found` that fit in [`MAX_SAMPLES`] and [`MAX_CHARS`], keyed
/// m1.., t1.., c1.. in the order they were found, newest first.
fn fit(mut found: Vec<(Timestamp, Sample)>) -> Vec<Sample> {
    found.sort_by_key(|f| std::cmp::Reverse(f.0));
    let (mut mail, mut meetings, mut chats) = (0, 0, 0);
    let mut chars = 0;
    let mut out = Vec::new();
    for (_, mut sample) in found {
        if out.len() == MAX_SAMPLES {
            break;
        }
        let size = sample.text.chars().count();
        if chars + size > MAX_CHARS {
            continue;
        }
        chars += size;
        sample.key = match sample.channel {
            WritingChannel::Mail => {
                mail += 1;
                format!("m{mail}")
            }
            WritingChannel::Meetings => {
                meetings += 1;
                format!("t{meetings}")
            }
            WritingChannel::Chat => {
                chats += 1;
                format!("c{chats}")
            }
        };
        out.push(sample);
    }
    out
}

fn cut(text: &str, most: usize) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    match text.char_indices().nth(most) {
        Some((at, _)) => format!("{}\u{2026}", text[..at].trim_end()),
        None => text,
    }
}

fn mail_samples(
    vault: &Vault,
    since: Timestamp,
    tz: &TimeZone,
    out: &mut Vec<(Timestamp, Sample)>,
) {
    // Only the accounts the assistant may read on the Medium model.
    let allowed = crate::brief::readable_mail_accounts(vault, ModelTier::Medium);
    if allowed.is_empty() {
        return;
    }
    for account in vault.accounts().unwrap_or_default() {
        if !allowed.contains(&account.id) {
            continue;
        }
        match recent_cases(vault, &account, since, MAIL_PER_ACCOUNT) {
            Ok(cases) => {
                for case in cases {
                    out.push((
                        case.sent,
                        Sample {
                            key: String::new(),
                            channel: WritingChannel::Mail,
                            day: case.sent.to_zoned(tz.clone()).date(),
                            to: case.from,
                            thread: Some(case.thread),
                            account: Some(account.id),
                            note: None,
                            // Their own words only: the case's reply is what
                            // they typed above the quote, less the signature.
                            text: case.reply,
                        },
                    ));
                }
            }
            Err(e) => {
                tracing::debug!(account = %account.id, error = %e, "feedback: could not read Sent")
            }
        }
        // A promise made in a thread they started is in no reply.
        match started_threads(vault, &account, since, STARTED_PER_ACCOUNT) {
            Ok(found) => {
                for (sent, thread, to, text) in found {
                    out.push((
                        sent,
                        Sample {
                            key: String::new(),
                            channel: WritingChannel::Mail,
                            day: sent.to_zoned(tz.clone()).date(),
                            to,
                            thread: Some(thread),
                            account: Some(account.id),
                            note: None,
                            text,
                        },
                    ));
                }
            }
            Err(e) => {
                tracing::debug!(account = %account.id, error = %e, "feedback: could not read Sent")
            }
        }
    }
}

/// The newest `cap` threads in `account`'s Sent mailbox that they began after
/// `since` -- the first message in the thread is theirs -- as the time sent,
/// the thread, who it went to, and what they typed (quote and signature cut,
/// as [`crate::mail::voicelearn`] cuts a reply). Blocking.
fn started_threads(
    vault: &Vault,
    account: &jatayu_core::account::Account,
    since: Timestamp,
    cap: usize,
) -> crate::error::CommandResult<Vec<(Timestamp, jatayu_core::id::ThreadId, String, String)>> {
    use jatayu_core::mail::MailboxRole;
    use jatayu_core::store::mail::ThreadFilter;

    let own = crate::mail::address::own_addresses(account);
    let Some(sent) = vault.mailboxes(account.id)?.into_iter().find(|m| m.role == MailboxRole::Sent)
    else {
        return Ok(Vec::new());
    };
    let filter = ThreadFilter::default();
    let mut found = Vec::new();
    let mut cursor: Option<String> = None;
    'pages: for _ in 0..SENT_PAGES {
        let page = vault.list_threads(sent.id, &filter, cursor.as_deref(), SENT_PAGE_SIZE)?;
        for thread in &page.threads {
            let (record, messages) = vault.thread(thread.id)?;
            let Some(first) = messages.iter().find(|m| !m.flags.draft) else { continue };
            let mine = |m: &jatayu_core::mail::Message| {
                !m.flags.draft && own.contains(&m.from.email.to_lowercase())
            };
            if !mine(first) {
                // Newest-first by the thread's newest message: a thread they
                // did not start may still hold older ones below, so go on.
                if messages.iter().filter(|m| mine(m)).all(|m| m.date <= since) {
                    break 'pages;
                }
                continue;
            }
            if first.date <= since {
                continue;
            }
            let signature = crate::mail::voice::signature_text(account, &first.from.email);
            let text = vault.body(first.id).ok().map(|b| b.model_text()).unwrap_or_default();
            let typed = crate::mail::voice::typed_words(&text, &signature);
            let typed = typed.trim();
            if typed.is_empty() {
                continue;
            }
            let to = first
                .to
                .iter()
                .map(crate::mail::address::display_address)
                .collect::<Vec<_>>()
                .join(", ");
            found.push((
                first.date,
                record.id,
                cut(&to, 120),
                crate::mail::voice::clamp_chars(typed, 1_200),
            ));
        }
        cursor = page.next_cursor;
        if cursor.is_none() {
            break;
        }
    }
    found.sort_by_key(|f| std::cmp::Reverse(f.0));
    found.truncate(cap);
    Ok(found)
}

/// What the person said in each meeting of the window with a transcript: the
/// microphone's lines, joined. A room's transcript is skipped, since its
/// microphone heard everyone.
fn meeting_samples(
    vault: &Vault,
    since: Timestamp,
    tz: &TimeZone,
    out: &mut Vec<(Timestamp, Sample)>,
) {
    if !vault.supports_meetings() {
        return;
    }
    let query = RecordingQuery {
        stages: vec!["done".into()],
        from: Some(since),
        to: None,
        calendar_id: None,
        limit: Some(100),
    };
    let mut seen = std::collections::HashSet::new();
    for recording in vault.recordings(&query).unwrap_or_default() {
        let Some(note) = recording.note_id else { continue };
        if !seen.insert(note) {
            continue;
        }
        let Ok(Some(transcript)) = vault.transcript_for_note(note) else { continue };
        if transcript.room {
            continue;
        }
        let Some(me) = transcript.owner().map(|s| s.key) else { continue };
        let said = transcript
            .segments
            .iter()
            .filter(|s| s.speaker == me)
            .map(|s| s.text.trim())
            .filter(|t| !t.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        if said.is_empty() {
            continue;
        }
        out.push((
            recording.started_at,
            Sample {
                key: String::new(),
                channel: WritingChannel::Meetings,
                day: recording.started_at.to_zoned(tz.clone()).date(),
                to: cut(&recording.title, 80),
                thread: None,
                account: None,
                note: Some(note),
                text: cut(&said, MEETING_CHARS),
            },
        ));
    }
}

/// What the person typed to the assistant in the conversations they had with
/// it -- never a routine's or a job's transcript.
fn chat_samples(
    vault: &Vault,
    since: Timestamp,
    tz: &TimeZone,
    out: &mut Vec<(Timestamp, Sample)>,
) {
    let conversations = vault.conversations(&ConversationQuery::chats(200)).unwrap_or_default();
    for conversation in conversations.into_iter().filter(|c| c.updated_at >= since) {
        let Ok(messages) = vault.messages(conversation.id) else { continue };
        for m in messages {
            // Only what they typed: a spoken turn is what a recogniser heard.
            if m.role != Role::User || m.spoken || m.created_at < since {
                continue;
            }
            let text = cut(&m.content, CHAT_CHARS);
            if text.is_empty() {
                continue;
            }
            out.push((
                m.created_at,
                Sample {
                    key: String::new(),
                    channel: WritingChannel::Chat,
                    day: m.created_at.to_zoned(tz.clone()).date(),
                    to: String::new(),
                    thread: None,
                    account: None,
                    note: None,
                    text,
                },
            ));
        }
    }
}

/// The writing block of the digest, as Markdown lines, from the review kept
/// in the book: when it was made and over how many samples, each pattern with
/// its count, where it showed, an example and the suggestion. Empty when there
/// is no review younger than two days. Promises are not here: the
/// follow-through block owns them. Blocking.
///
/// `tier` is the run's model. The review read mail the Medium model may read;
/// when the run's model may not read every one of those accounts, its quotes
/// from mail are left out -- the patterns themselves, which quote nobody,
/// stay.
pub fn material(vault: &Vault, tier: jatayu_core::llm::ModelTier, today: Date) -> String {
    let growth = vault.assistant_book().unwrap_or_default().growth;
    let readable = crate::brief::readable_mail_accounts(vault, tier);
    let mail_quotes = growth
        .writing
        .as_ref()
        .is_some_and(|w| w.mail_accounts.iter().all(|a| readable.contains(a)));
    lines(&growth, today, mail_quotes)
}

fn lines(growth: &Growth, today: Date, mail_quotes: bool) -> String {
    let Some(review) = growth.writing.as_ref() else { return String::new() };
    let age = (today - review.day).get_days();
    if !(-1..=2).contains(&age) {
        return String::new();
    }
    let n = review.samples;
    let mut out = format!(
        "Read on {} over {} samples (mail {}, meetings {}, chats {}), {}..{}\n",
        review.day,
        n.total(),
        n.mail,
        n.meetings,
        n.chat,
        review.from,
        review.to
    );
    if review.patterns.is_empty() {
        out.push_str("No pattern recurred.\n");
    }
    for p in &review.patterns {
        let kind = format!("{:?}", p.kind).to_lowercase();
        let channels: Vec<&str> = p
            .channels
            .iter()
            .map(|c| match c {
                WritingChannel::Mail => "mail",
                WritingChannel::Meetings => "meetings",
                WritingChannel::Chat => "chats",
            })
            .collect();
        out.push_str(&format!("- [{kind}] {} ({} of {}", p.pattern, p.count, p.of));
        if !channels.is_empty() {
            out.push_str(&format!(", in {}", channels.join(", ")));
        }
        out.push(')');
        let quotable = mail_quotes || !p.channels.contains(&WritingChannel::Mail);
        if let Some(example) = p.examples.first().filter(|_| quotable) {
            out.push_str(&format!(". E.g. \"{example}\""));
        }
        out.push_str(&format!(". To try: {}\n", p.suggestion));
    }
    out.trim_end().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use jatayu_core::agent::growth::writing::{
        WritingKind, WritingPattern, WritingReview, WritingSamples,
    };
    use jiff::civil::date;

    fn growth(day: Date) -> Growth {
        Growth {
            writing: Some(WritingReview {
                day,
                at: Timestamp::from_second(1_800_000_000).unwrap(),
                from: date(2026, 11, 24),
                to: date(2026, 11, 30),
                samples: WritingSamples { mail: 12, meetings: 3, chat: 8 },
                patterns: vec![WritingPattern {
                    kind: WritingKind::Structure,
                    pattern: "The ask comes in the last paragraph".into(),
                    count: 9,
                    of: 23,
                    channels: vec![WritingChannel::Mail, WritingChannel::Chat],
                    examples: vec!["so anyway, could you".into()],
                    suggestion: "Lead with the ask.".into(),
                }],
                promises: Vec::new(),
                mail_accounts: Vec::new(),
            }),
            ..Growth::default()
        }
    }

    #[test]
    fn a_recent_review_is_said_with_each_patterns_count_and_suggestion() {
        let text = lines(&growth(date(2026, 11, 30)), date(2026, 12, 1), true);
        let unquoted = lines(&growth(date(2026, 11, 30)), date(2026, 12, 1), false);
        assert!(!unquoted.contains("E.g."), "no mail quotes for a model that may not read it");
        assert!(unquoted.contains("The ask comes in the last paragraph"));
        assert_eq!(
            text,
            "Read on 2026-11-30 over 23 samples (mail 12, meetings 3, chats 8), \
             2026-11-24..2026-11-30\n- [structure] The ask comes in the last paragraph (9 of 23, \
             in mail, chats). E.g. \"so anyway, could you\". To try: Lead with the ask."
        );
    }

    #[test]
    fn an_old_review_or_none_says_nothing() {
        assert_eq!(lines(&growth(date(2026, 11, 20)), date(2026, 12, 1), true), "");
        assert_eq!(lines(&Growth::default(), date(2026, 12, 1), true), "");
    }

    #[test]
    fn the_newest_writing_that_fits_is_kept_and_keyed_by_channel() {
        let at = |s| Timestamp::from_second(1_800_000_000 + s).unwrap();
        let one = |s: i64, channel, text: &str| {
            (
                at(s),
                Sample {
                    key: String::new(),
                    channel,
                    day: date(2026, 11, 30),
                    to: String::new(),
                    thread: None,
                    account: None,
                    note: None,
                    text: text.into(),
                },
            )
        };
        let kept = fit(vec![
            one(1, WritingChannel::Mail, "old mail"),
            one(3, WritingChannel::Chat, "new chat"),
            one(2, WritingChannel::Mail, "newer mail"),
            one(4, WritingChannel::Meetings, &"x".repeat(MAX_CHARS + 1)),
        ]);
        let keys: Vec<(&str, &str)> =
            kept.iter().map(|s| (s.key.as_str(), s.text.as_str())).collect();
        assert_eq!(keys, vec![("c1", "new chat"), ("m1", "newer mail"), ("m2", "old mail")]);
    }
}
