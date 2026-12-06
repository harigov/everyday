//! Listen in a browser: something read aloud by this computer's voice, sent
//! as an audio file that is still being made.
//!
//! A desktop on another computer plays a Listen session through its own
//! speakers, over a socket (`crate::listen`). A browser could too, through
//! the page's audio, but a phone stops a page's audio when its screen locks,
//! and somebody listening to an article has usually put the phone away. What
//! a phone does keep playing with its screen locked is the page's media
//! element, as it does a podcast -- so here the reading is that: an Ogg Opus
//! file the player opens at an address, each sentence sent the moment the
//! voice has said it, which plays on the lock screen with its controls, and
//! stops for the sleep timer, as any recording does.
//!
//! ```text
//!   GET /v1/listen/audio?type=story&id=…&from=12&stream=s1   audio/ogg, sent as made
//!   GET /v1/listen/timeline?stream=s1                        where each sentence begins
//! ```
//!
//! - **Played at its own pace.** The session is told a sentence was played as
//!   soon as it is sent, so the voice runs ahead of the listener; how far is
//!   up to the browser, which stops reading what it has buffered enough of,
//!   and that holds the voice back -- and the model with it -- as a listener
//!   who stopped needs. Speed is the player's own (`playbackRate`).
//! - **A place is a sentence.** An article's text gives the same sentences
//!   every time, so going back or forward a sentence, or picking up a reading
//!   whose connection was dropped during a long pause, is a new request
//!   `from` that sentence. The [`Timeline`] says where in the file each
//!   sentence began, so the page can tell which one is playing.
//! - **Reached with the media token.** An `<audio>` element sends no
//!   headers, so, like a file's bytes, these are answered for a browser's
//!   media token (`crate::web::routes`). They only read.
//!
//! What may be read is the scope of what it reads, as for the socket.

use crate::listen::scope_for;
use jatayu_service::Service;
use jatayu_service::error::CommandError;
use jatayu_service::listen::ListenSource;
use jatayu_service::speech::listen::{ListenEvent, ListenInput, ListenLink, ListenOutput};
use jatayu_service::speech::render::{Recorder, at_rate, recording_rate};
use jatayu_service::speech::synth::Speech;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

/// Where the audio is.
pub const AUDIO_ROUTE: &str = crate::wire::path::LISTEN_AUDIO;
/// Where a stream's timeline is.
pub const TIMELINE_ROUTE: &str = crate::wire::path::LISTEN_TIMELINE;

/// How many pieces of audio may wait to be sent: a few sentences. What holds
/// the voice back when the browser has enough.
const QUEUED: usize = 4;

/// How long a paused listener's connection is held, waiting for them to read
/// on, before the reading is let go. A page that comes back after that asks
/// again from where it was.
const HELD: Duration = Duration::from_secs(30 * 60);

/// How long a timeline is kept once nothing has asked for it or written to
/// it.
const KEPT: Duration = Duration::from_secs(60 * 60);

/// What the page asks for.
#[derive(Debug, Deserialize)]
pub struct AudioQuery {
    /// `story`, `mailThread` or `brief`.
    #[serde(rename = "type")]
    pub kind: String,
    pub id: String,
    /// The sentence to begin at.
    #[serde(default)]
    pub from: Option<usize>,
    /// The page's own name for this stream, to ask for its timeline by:
    /// letters and digits, up to 40.
    #[serde(default)]
    pub stream: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct TimelineQuery {
    pub stream: String,
}

/// Where each sentence of a stream begins, and how the stream is going.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Timeline {
    pub title: String,
    /// The sentence the stream began at.
    pub from: usize,
    /// Each sentence said so far: its number over the whole text, and how
    /// far into the file it begins.
    pub sentences: Vec<Mark>,
    /// Something to tell the listener: a table read as written, an article
    /// read from its summary.
    pub notice: Option<String>,
    /// Why it stopped, when it did not reach the end.
    pub error: Option<String>,
    /// Everything there was to say has been sent.
    pub done: bool,
    #[serde(skip)]
    touched: Option<Instant>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Mark {
    pub index: u32,
    pub at_ms: u64,
}

/// The timelines, by person and stream. Indices and times only: nothing of
/// what is read is kept here.
static TIMELINES: LazyLock<Mutex<HashMap<String, Arc<Mutex<Timeline>>>>> =
    LazyLock::new(Default::default);

/// A stream's name, as the page gave it, when it is one.
pub fn stream_name(given: Option<&str>) -> Option<String> {
    let name = given?.trim();
    (!name.is_empty() && name.len() <= 40 && name.chars().all(|c| c.is_ascii_alphanumeric()))
        .then(|| name.to_string())
}

/// The timeline for `person`'s stream `name`, made if it is new. Old ones are
/// let go here.
pub fn timeline_for(person: &str, name: &str) -> Arc<Mutex<Timeline>> {
    let mut all = TIMELINES.lock().unwrap();
    all.retain(|_, t| t.lock().unwrap().touched.is_none_or(|at| at.elapsed() < KEPT));
    let line = all
        .entry(format!("{person}/{name}"))
        .or_insert_with(|| Arc::new(Mutex::new(Timeline::default())))
        .clone();
    line.lock().unwrap().touched = Some(Instant::now());
    line
}

/// What `person`'s stream `name` has to say, if there is one.
pub fn timeline(person: &str, name: &str) -> Option<Timeline> {
    let all = TIMELINES.lock().unwrap();
    let line = all.get(&format!("{person}/{name}"))?;
    let mut line = line.lock().unwrap();
    line.touched = Some(Instant::now());
    Some(line.clone())
}

/// The source the page asked for, or why it is not one.
pub fn source_of(q: &AudioQuery) -> Result<ListenSource, CommandError> {
    let bad = || CommandError::new("invalid", "not something that can be read aloud");
    Ok(match q.kind.as_str() {
        "story" => ListenSource::Story { story_id: q.id.parse().map_err(|_| bad())? },
        "mailThread" => ListenSource::MailThread { thread_id: q.id.parse().map_err(|_| bad())? },
        "brief" => ListenSource::Brief { run_id: q.id.parse().map_err(|_| bad())? },
        _ => return Err(bad()),
    })
}

/// The scope reading `source` needs: its own, as for the socket.
pub fn scope_of(source: &ListenSource) -> jatayu_service::ctx::Scope {
    scope_for(source)
}

/// One piece of the file.
pub type Chunk = Result<Vec<u8>, std::io::Error>;

/// Open the reading and start sending it: the session's audio into `out`, a
/// sentence at a time, until it ends, the page stops reading, or `stop`
/// fires (the vault locked, the browser signed out). Fails, before anything
/// is sent, when the reading cannot begin -- which the timeline says too.
pub async fn start(
    service: Arc<Service>,
    source: ListenSource,
    from: usize,
    timeline: Arc<Mutex<Timeline>>,
    stop: impl std::future::Future<Output = ()> + Send + 'static,
) -> Result<tokio::sync::mpsc::Receiver<Chunk>, CommandError> {
    if !Recorder::STREAMS {
        let e = CommandError::new("unsupported", "this build cannot send audio as it is made");
        timeline.lock().unwrap().error = Some(e.message.clone());
        return Err(e);
    }
    let opened = match service.listen_open_from(source, 1.0, from).await {
        Ok(opened) => opened,
        Err(e) => {
            timeline.lock().unwrap().error = Some(e.message.clone());
            return Err(e);
        }
    };
    {
        let mut line = timeline.lock().unwrap();
        line.title = opened.title.clone();
        line.from = from;
        line.notice = opened.notice;
        line.sentences.clear();
        line.error = None;
        line.done = false;
    }
    let (tx, rx) = tokio::sync::mpsc::channel(QUEUED);
    tokio::spawn(send(opened.link, opened.title, timeline, tx, stop));
    Ok(rx)
}

/// The session's audio into `out` as Ogg Opus, a page at each sentence's end.
async fn send(
    link: ListenLink,
    title: String,
    timeline: Arc<Mutex<Timeline>>,
    out: tokio::sync::mpsc::Sender<Chunk>,
    stop: impl std::future::Future<Output = ()> + Send + 'static,
) {
    let ListenLink { input, mut output } = link;
    let mut recorder: Option<Recorder> = None;
    // Where in the file each sentence sent and not yet announced begins: a
    // sentence's `Saying` follows its audio and comes before the next one's.
    let mut begun: VecDeque<u64> = VecDeque::new();
    tokio::pin!(stop);
    let mut finished = false;
    loop {
        let next = tokio::select! {
            next = output.recv() => next,
            () = &mut stop => break,
        };
        match next {
            None => break,
            Some(ListenOutput::Play { utterance, samples, sample_rate }) => {
                let made = match recorder.as_mut() {
                    Some(r) => Ok(r),
                    None => Recorder::new(recording_rate(sample_rate), &title)
                        .map(|r| recorder.insert(r)),
                };
                let recorder = match made {
                    Ok(r) => r,
                    Err(e) => {
                        timeline.lock().unwrap().error = Some(e.message);
                        break;
                    }
                };
                let rate = recorder.rate();
                let samples = match at_rate(Speech { samples, sample_rate }, rate) {
                    Ok(s) => s,
                    Err(e) => {
                        timeline.lock().unwrap().error = Some(e.message);
                        break;
                    }
                };
                begun.push_back(recorder.samples() * 1000 / u64::from(rate.max(1)));
                if let Err(e) = recorder.push(&samples).and_then(|()| recorder.flush()) {
                    timeline.lock().unwrap().error = Some(e.message);
                    break;
                }
                let bytes = recorder.take();
                // Waits while the browser has enough: that is what holds the
                // voice back. A page that went away, or one that has not read
                // anything for half an hour, ends it.
                match tokio::time::timeout(HELD, out.send(Ok(bytes))).await {
                    Ok(Ok(())) => {}
                    _ => break,
                }
                let _ = input.send(ListenInput::Played { utterance });
            }
            Some(ListenOutput::Event(ListenEvent::Saying { index, .. })) => {
                if let Some(at_ms) = begun.pop_front() {
                    timeline.lock().unwrap().sentences.push(Mark { index, at_ms });
                }
            }
            Some(ListenOutput::Event(ListenEvent::Trouble { message })) => {
                tracing::info!(%message, "a sentence read to a browser had trouble");
            }
            Some(ListenOutput::Event(ListenEvent::Ended { error })) => {
                finished = error.is_none();
                timeline.lock().unwrap().error = error;
                break;
            }
            Some(_) => {}
        }
    }
    let _ = input.send(ListenInput::Stop);
    // The end of the file, so the player knows it has heard all of it.
    if finished && let Some(recorder) = recorder {
        match recorder.finish() {
            Ok(rest) => {
                let _ = out.send(Ok(rest.bytes)).await;
            }
            Err(e) => tracing::info!(error = %e.message, "could not end a reading's file"),
        }
    }
    let mut line = timeline.lock().unwrap();
    line.done = finished;
    line.touched = Some(Instant::now());
}

#[cfg(test)]
mod tests {
    use super::*;

    fn query(kind: &str, id: &str) -> AudioQuery {
        AudioQuery { kind: kind.to_string(), id: id.to_string(), from: None, stream: None }
    }

    #[test]
    fn a_source_is_named_by_its_kind_and_id() {
        let story = jatayu_core::StoryId::new();
        assert_eq!(
            source_of(&query("story", &story.to_string())).unwrap(),
            ListenSource::Story { story_id: story }
        );
        assert!(source_of(&query("story", "not-an-id")).is_err());
        assert!(source_of(&query("file", &story.to_string())).is_err());
    }

    #[test]
    fn a_stream_name_is_a_few_letters_and_digits() {
        assert_eq!(stream_name(Some("s1a2")).as_deref(), Some("s1a2"));
        for refused in ["", "a/b", "has space", &"x".repeat(41), "ünï"] {
            assert_eq!(stream_name(Some(refused)), None, "{refused:?}");
        }
        assert_eq!(stream_name(None), None);
    }

    #[test]
    fn timelines_are_each_persons_own() {
        let mine = timeline_for("me", "s1");
        mine.lock().unwrap().sentences.push(Mark { index: 3, at_ms: 0 });
        assert_eq!(timeline("me", "s1").unwrap().sentences, [Mark { index: 3, at_ms: 0 }]);
        assert!(timeline("you", "s1").is_none(), "another person's stream of the same name");
        let again = timeline_for("me", "s1");
        assert!(Arc::ptr_eq(&mine, &again), "asking again is the same stream");
    }
}
