//! Finding an episode's topics and ads, for the player to jump between and
//! step over. See `docs/plans/podcast-topics.md` and
//! `jatayu_core::news::topics` for the records and the pure rules.
//!
//! # Only what somebody is listening to
//!
//! Nothing here runs for an episode nobody plays. A progress report of an
//! episode that has been heard for a while ([`listening`]) asks once
//! ([`wanted`], [`request`]); a transcript that lands for such an episode
//! asks once more ([`after_transcript`]); a button asks on purpose
//! ([`request_again`]). What was asked is remembered until the vault locks, so
//! a failure is never retried by the next report -- a model that keeps
//! failing is not paid every fifteen seconds -- and found topics are kept on
//! the story, so an episode is never asked about twice for one transcript.
//!
//! # From what, cheapest first
//!
//! 1. The recording's own chapters (ID3 `CHAP`, an M4A's chapter track), read
//!    from the downloaded file: no model at all.
//! 2. The transcript, read by the Small model -- never the Medium one; with no
//!    Small model set up, nothing is found and the reason is said. The
//!    transcript goes as numbered lines in pieces of at most [`PIECE_CHARS`],
//!    and the model answers with line numbers and a few words a topic.
//!
//! Everything from the transcript is a stranger's words and goes inside
//! [`jatayu_core::prompt::fence`].

use crate::error::{CommandError, CommandResult, codes};
use crate::service::Service;
use crate::speech::transcribe::BoxFuture;
use jatayu_core::Vault;
use jatayu_core::id::StoryId;
use jatayu_core::news::{Consumption, Story};
use std::sync::Arc;

/// How long an episode must have been heard before it counts as being
/// listened to, in milliseconds: a press of Play and a pause a moment later
/// is not listening.
pub const LISTENING_MS: u64 = 20_000;

/// The most transcript sent in one ask, in characters: about an hour of
/// speech.
pub const PIECE_CHARS: usize = 60_000;

/// What reads a transcript for its topics: the Small model, or a test's
/// script. One ask: a system prompt, a message and the answer's JSON schema
/// in; the answer's JSON out.
pub trait Finder: Send + Sync {
    fn ask<'a>(
        &'a self,
        system: &'a str,
        user: &'a str,
        schema: serde_json::Value,
    ) -> BoxFuture<'a, CommandResult<serde_json::Value>>;
}

/// Whether `consumption` says somebody is listening to its thing: heard or
/// watched for at least [`LISTENING_MS`], and not finished.
pub fn listening(consumption: &Consumption) -> bool {
    let _ = consumption;
    false
}

/// Whether a report that left `consumption` as it is should ask for
/// `story`'s topics: an episode being listened to ([`listening`]), topics
/// switched on in Settings → Feed, none yet (or only stale ones), and
/// something to find them in -- the downloaded recording, or a transcript.
/// Reads the settings only when the story has no topics.
pub fn wanted(vault: &Vault, story: &Story, consumption: &Consumption) -> CommandResult<bool> {
    let _ = (vault, story, consumption);
    Ok(false)
}

/// Put the finding of `story`'s topics on the list, ahead of what nobody is
/// waiting for, unless it was already asked for since the vault was opened
/// -- waiting, under way, found, failed or found to have nothing to go on.
/// Quick, and no read of the vault.
pub fn request(svc: &Arc<Service>, story: StoryId) {
    let _ = (svc, story);
}

/// [`request`] for somebody who pressed a button: asked again whatever
/// happened before.
pub fn request_again(svc: &Arc<Service>, story: StoryId) {
    let _ = (svc, story);
}

/// A transcript was just written for `story`: ask for its topics, ahead of
/// everything nobody is waiting for, if somebody is listening to it
/// ([`listening`]) and topics are switched on. Never for an episode nobody
/// has played -- a transcript made on download, or for the Transcribe button,
/// asks nothing. Whether it asked: the transcription task then queues the
/// episode's article behind the topics rather than writing it first, since
/// somebody listening is waiting for the topics and not for the article.
pub async fn after_transcript(svc: &Arc<Service>, vault: &Arc<Vault>, story: StoryId) -> bool {
    let _ = (svc, vault, story);
    false
}

/// Whether `story`'s topics can be looked for now, answered as the refusal it
/// would otherwise be: not an episode, or neither a downloaded recording nor
/// a transcript to find them in. What `find_topics` asks before it promises
/// anything.
pub fn ready(vault: &Vault, story: StoryId) -> CommandResult<()> {
    let _ = (vault, story);
    Err(CommandError::new(codes::INVALID, "Topics are not found yet."))
}

/// Find `story`'s topics and ads and keep them on it: from the recording's
/// chapters, else by `finder` (the Small model when `None`) reading the
/// transcript. Nothing to go on yet -- no chapters and no transcript -- is not
/// a failure: the transcript asks again when it lands. Announces the story.
pub async fn find(
    svc: &Arc<Service>,
    finder: Option<&dyn Finder>,
    story: StoryId,
) -> CommandResult<()> {
    let _ = (svc, finder, story);
    Ok(())
}
