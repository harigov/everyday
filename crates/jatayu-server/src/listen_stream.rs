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
//!   GET /v1/listen/timeline?stream=s1&at=8400&playing=1      …and where the listener is
//! ```
//!
//! - **A minute ahead of the listener.** A browser reads a media file
//!   megabytes ahead of what it plays, so what it reads holds nothing back.
//!   The page says where it is and whether it is playing (`at`, `playing`)
//!   every few seconds and at each pause; a sentence is sent, and the session
//!   told it was played -- which is what lets it make the next, and the model
//!   write the next table -- only while it starts no more than [`AHEAD`] past
//!   that. Until the page has said, and between its words while it plays, the
//!   listener is taken to be moving at the fastest speed the player offers.
//!   A pause stops the voice a minute on; speed is the player's own.
//! - **Cut short is not the end.** A stream that stops before the reading's
//!   end -- the voice failed, the vault locked, nobody read on for half an
//!   hour -- breaks off with an error rather than ending as a file ends, so
//!   the player offers to carry on rather than taking the article as heard.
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
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

/// Where the audio is.
pub const AUDIO_ROUTE: &str = crate::wire::path::LISTEN_AUDIO;
/// Where a stream's timeline is.
pub const TIMELINE_ROUTE: &str = crate::wire::path::LISTEN_TIMELINE;

/// How many pieces of audio may wait to be sent: a few sentences. The
/// browser reads far ahead of what it plays; [`AHEAD`] is what holds the
/// voice back.
const QUEUED: usize = 4;

/// How long a paused listener's connection is held, waiting for them to read
/// on, before the reading is let go. A page that comes back after that asks
/// again from where it was.
const HELD: Duration = Duration::from_secs(30 * 60);

/// How far past the listener a sentence may begin and still be sent.
const AHEAD: Duration = Duration::from_secs(60);

/// The fastest the player plays (`PLAYER_SPEEDS`): how fast a listener the
/// page has not heard from lately is taken to be moving.
const FASTEST: f64 = 2.5;

/// How often a sentence waiting for the listener looks again.
const PACE: Duration = Duration::from_millis(250);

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
    /// Where the listener is, in milliseconds into the stream.
    #[serde(default)]
    pub at: Option<u64>,
    /// Whether they are playing it (`1`) or have paused (`0`).
    #[serde(default)]
    pub playing: Option<u8>,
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
    /// Which request for this stream is the live one: a second asking for
    /// the same name (a browser's probe, then its real request) starts its
    /// own reading, and the first's marks are not mixed into it.
    #[serde(skip)]
    generation: u64,
    /// What the page last said of the listener, and when.
    #[serde(skip)]
    heard: Option<Heard>,
}

#[derive(Debug, Clone, Copy)]
struct Heard {
    at_ms: u64,
    playing: bool,
    when: Instant,
}

impl Timeline {
    /// Where the listener is taken to be, a stream begun at `started`: what
    /// the page last said, moved on at the fastest speed while it plays.
    fn listener_ms(&self, started: Instant) -> u64 {
        let moved = |since: Instant| (since.elapsed().as_secs_f64() * 1000.0 * FASTEST) as u64;
        match self.heard {
            None => moved(started),
            Some(h) if h.playing => h.at_ms + moved(h.when),
            Some(h) => h.at_ms,
        }
    }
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

/// What `person`'s stream `name` has to say, if there is one; told, first,
/// where the listener is (`at`, in milliseconds into the stream) when the
/// page says.
pub fn timeline(person: &str, name: &str, at: Option<u64>, playing: bool) -> Option<Timeline> {
    let all = TIMELINES.lock().unwrap();
    let line = all.get(&format!("{person}/{name}"))?;
    let mut line = line.lock().unwrap();
    let now = Instant::now();
    line.touched = Some(now);
    if let Some(at_ms) = at {
        line.heard = Some(Heard { at_ms, playing, when: now });
    }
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

/// The file as the response's body: the pieces as they come, ending as a
/// file ends once the reading has reached its end, and breaking off with an
/// error when it stopped before that.
fn body(
    mut pieces: tokio::sync::mpsc::Receiver<Chunk>,
    finished: Arc<AtomicBool>,
) -> futures::stream::BoxStream<'static, Chunk> {
    use futures::StreamExt;
    futures::stream::poll_fn(move |cx| match pieces.poll_recv(cx) {
        std::task::Poll::Ready(None) if !finished.swap(true, Ordering::SeqCst) => {
            std::task::Poll::Ready(Some(Err(std::io::Error::other(
                "the reading stopped before its end",
            ))))
        }
        other => other,
    })
    .boxed()
}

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
) -> Result<futures::stream::BoxStream<'static, Chunk>, CommandError> {
    // Where this stream begins is known now, before the reading has opened
    // -- which can take seconds -- so a skip asked for meanwhile counts
    // from here and not from the top.
    let generation = {
        let mut line = timeline.lock().unwrap();
        line.generation += 1;
        line.from = from;
        line.sentences.clear();
        line.notice = None;
        line.error = None;
        line.done = false;
        line.heard = None;
        line.generation
    };
    let failed = |e: CommandError| {
        let mut line = timeline.lock().unwrap();
        if line.generation == generation {
            line.error = Some(e.message.clone());
        }
        e
    };
    if !Recorder::STREAMS {
        return Err(failed(CommandError::new(
            "unsupported",
            "this build cannot send audio as it is made",
        )));
    }
    let opened = service.listen_open_from(source, 1.0, from).await.map_err(failed)?;
    {
        let mut line = timeline.lock().unwrap();
        if line.generation == generation {
            line.title = opened.title.clone();
            line.notice = opened.notice;
        }
    }
    let (tx, rx) = tokio::sync::mpsc::channel(QUEUED);
    let finished = Arc::new(AtomicBool::new(false));
    let reading = Reading { title: opened.title, timeline, generation, finished: finished.clone() };
    tokio::spawn(send(opened.link, reading, tx, stop));
    Ok(body(rx, finished))
}

/// What the sending task keeps of its stream.
struct Reading {
    title: String,
    timeline: Arc<Mutex<Timeline>>,
    generation: u64,
    /// Set once the whole reading has been sent, before the sender goes.
    finished: Arc<AtomicBool>,
}

impl Reading {
    /// Change the timeline, if this is still the stream it shows.
    fn note(&self, change: impl FnOnce(&mut Timeline)) {
        let mut line = self.timeline.lock().unwrap();
        if line.generation == self.generation {
            change(&mut line);
        }
    }
}

/// The session's audio into `out` as Ogg Opus, a page at each sentence's end,
/// each no further ahead of the listener than [`AHEAD`].
async fn send(
    link: ListenLink,
    reading: Reading,
    out: tokio::sync::mpsc::Sender<Chunk>,
    stop: impl std::future::Future<Output = ()> + Send + 'static,
) {
    let ListenLink { input, mut output } = link;
    let started = Instant::now();
    let mut recorder: Option<Recorder> = None;
    // Where in the file each sentence sent and not yet announced begins: a
    // sentence's `Saying` follows its audio and comes before the next one's.
    let mut begun: VecDeque<u64> = VecDeque::new();
    tokio::pin!(stop);
    let mut finished = false;
    'reading: loop {
        // A stop -- the vault locked, the browser signed out -- is heard
        // before anything else, and at every wait below.
        let next = tokio::select! {
            biased;
            () = &mut stop => break,
            next = output.recv() => next,
        };
        match next {
            None => break,
            Some(ListenOutput::Play { utterance, samples, sample_rate }) => {
                let made = match recorder.as_mut() {
                    Some(r) => Ok(r),
                    None => Recorder::new(recording_rate(sample_rate), &reading.title)
                        .map(|r| recorder.insert(r)),
                };
                let recorder = match made {
                    Ok(r) => r,
                    Err(e) => {
                        reading.note(|line| line.error = Some(e.message));
                        break;
                    }
                };
                let rate = u64::from(recorder.rate().max(1));
                let samples = match at_rate(Speech { samples, sample_rate }, recorder.rate()) {
                    Ok(s) => s,
                    Err(e) => {
                        reading.note(|line| line.error = Some(e.message));
                        break;
                    }
                };
                let at_ms = recorder.samples() * 1000 / rate;
                begun.push_back(at_ms);
                if let Err(e) = recorder.push(&samples).and_then(|()| recorder.flush()) {
                    reading.note(|line| line.error = Some(e.message));
                    break;
                }
                let bytes = recorder.take();
                // No further ahead of the listener than a minute: until then
                // the session is not told this was played, so it makes no
                // more. A page that has not moved for half an hour is let go.
                let waiting = Instant::now();
                loop {
                    let listener = reading.timeline.lock().unwrap().listener_ms(started);
                    if at_ms <= listener + AHEAD.as_millis() as u64 {
                        break;
                    }
                    if waiting.elapsed() > HELD {
                        break 'reading;
                    }
                    tokio::select! {
                        biased;
                        () = &mut stop => break 'reading,
                        () = tokio::time::sleep(PACE) => {}
                    }
                }
                let sent = tokio::select! {
                    biased;
                    () = &mut stop => false,
                    sent = tokio::time::timeout(HELD, out.send(Ok(bytes))) => matches!(sent, Ok(Ok(()))),
                };
                if !sent {
                    break;
                }
                let _ = input.send(ListenInput::Played { utterance });
            }
            Some(ListenOutput::Event(ListenEvent::Saying { index, .. })) => {
                if let Some(at_ms) = begun.pop_front() {
                    reading.note(|line| line.sentences.push(Mark { index, at_ms }));
                }
            }
            Some(ListenOutput::Event(ListenEvent::Trouble { message })) => {
                tracing::info!(%message, "a sentence read to a browser had trouble");
            }
            Some(ListenOutput::Event(ListenEvent::Ended { error })) => {
                finished = error.is_none();
                reading.note(|line| line.error = error);
                break;
            }
            Some(_) => {}
        }
    }
    let _ = input.send(ListenInput::Stop);
    // The end of the file, so the player knows it has heard all of it.
    if finished && let Some(recorder) = recorder {
        match recorder.finish() {
            Ok(rest) => finished = out.send(Ok(rest.bytes)).await.is_ok(),
            Err(e) => {
                tracing::info!(error = %e.message, "could not end a reading's file");
                finished = false;
            }
        }
    }
    // Read by the body once `out` is gone: a file's end, or a break.
    reading.finished.store(finished, Ordering::SeqCst);
    reading.note(|line| {
        line.done = finished;
        line.touched = Some(Instant::now());
    });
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
        assert_eq!(
            timeline("me", "s1", None, false).unwrap().sentences,
            [Mark { index: 3, at_ms: 0 }]
        );
        assert!(
            timeline("you", "s1", None, false).is_none(),
            "another person's stream of the same name"
        );
        let again = timeline_for("me", "s1");
        assert!(Arc::ptr_eq(&mine, &again), "asking again is the same stream");
    }

    #[test]
    fn the_listener_is_where_the_page_said_moved_on_while_playing() {
        let started = Instant::now() - Duration::from_secs(10);
        let mut line = Timeline::default();
        let unheard = line.listener_ms(started);
        assert!(unheard >= 25_000, "not heard from: the fastest speed since the start ({unheard})");
        line.heard = Some(Heard {
            at_ms: 4_000,
            playing: false,
            when: Instant::now() - Duration::from_secs(60),
        });
        assert_eq!(line.listener_ms(started), 4_000, "paused: where it was left");
        line.heard = Some(Heard {
            at_ms: 4_000,
            playing: true,
            when: Instant::now() - Duration::from_secs(2),
        });
        let moving = line.listener_ms(started);
        assert!((8_900..=9_200).contains(&moving), "playing: on at the fastest speed ({moving})");
    }

    #[test]
    fn a_report_of_where_the_listener_is_is_kept_with_the_stream() {
        let line = timeline_for("reporter", "s9");
        assert!(timeline("reporter", "s9", Some(1_234), false).is_some());
        let heard = line.lock().unwrap().heard.expect("kept");
        assert_eq!((heard.at_ms, heard.playing), (1_234, false));
    }

    #[tokio::test]
    async fn a_stream_cut_short_breaks_off_and_one_heard_to_the_end_ends() {
        use futures::StreamExt;
        let (tx, rx) = tokio::sync::mpsc::channel(4);
        let finished = Arc::new(AtomicBool::new(false));
        let mut cut = body(rx, finished);
        tx.send(Ok(vec![1])).await.unwrap();
        drop(tx);
        assert_eq!(cut.next().await.unwrap().unwrap(), [1]);
        assert!(cut.next().await.unwrap().is_err(), "an error, not an end");
        assert!(cut.next().await.is_none());

        let (tx, rx) = tokio::sync::mpsc::channel(4);
        let finished = Arc::new(AtomicBool::new(true));
        let mut whole = body(rx, finished);
        tx.send(Ok(vec![2])).await.unwrap();
        drop(tx);
        assert_eq!(whole.next().await.unwrap().unwrap(), [2]);
        assert!(whole.next().await.is_none(), "the end of the file");
    }
}
