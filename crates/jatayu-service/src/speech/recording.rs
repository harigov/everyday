//! A recording's speech as timed text: the decode → voice detection →
//! batching → transcriber loop that the Feed's episodes and the Files
//! index's recordings share. Moved out of `news::transcribe` so neither owns
//! it. See `docs/plans/extraction.md`.

use std::ops::ControlFlow;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use jatayu_core::Vault;
use jatayu_core::files::FileEntry;
use jatayu_core::id::FileId;
use jatayu_core::meeting::hallucination::noise_floor;
use jatayu_core::news::transcript::TimedText;
use jatayu_core::speech::TranscriberConfig;
use tokio::sync::mpsc;

use super::decode;
use super::detect::{Detected, SpeechDetector, Tuning, build_detector};
use super::transcribe::{Hints, Limits, SpeechChunk, Transcriber, build_transcriber_for, is_faint};
use crate::error::{CommandError, CommandResult, codes};

/// How much sound the decoder hands over at a time. One second is small
/// enough that stopping is prompt and large enough that the voice detector
/// and the channel are not worked a thousand times a minute.
const CHUNK_MS: u32 = 1_000;

/// How much a request holds when there is no voice detector to say where
/// speech is: the recording cut in stretches, in milliseconds.
const WINDOW_MS: u64 = 25_000;

/// How much speech a request to the transcriber holds, at most, in
/// milliseconds. A recogniser is at its best on about half a minute, which is
/// what every one of them was trained on and what the meeting pipeline sends.
const GROUP_MS: u64 = 30_000;

/// How much silence is put between two turns folded into one request, so a
/// recogniser has a real gap to end a sentence at. The same the meeting
/// pipeline uses.
const GAP_MS: u64 = 300;

/// How many turns the decoder may be ahead of the recogniser.
const QUEUE: usize = 4;

/// How voice detection cuts a podcast. A shorter pause than a conversation's
/// ends a turn -- hosts do not wait for an answer -- because the requests are
/// gathered from turns again, and a turn is never longer than a recogniser
/// can take.
pub(crate) const TUNING: Tuning = Tuning {
    end_of_turn_seconds: 0.6,
    min_speech_seconds: 0.25,
    max_turn_seconds: 25.0,
    // A podcast is all speech, music between: nothing to tell from a
    // keyboard.
    min_voiced_seconds: 0.0,
};

/// How many times a request that failed for a reason that may pass -- the
/// network, a rate limit, a provider's bad minute -- is made.
pub(crate) const ATTEMPTS: u32 = 4;

/// A recogniser, and how to cut speech for it.
pub(crate) struct Hearing {
    pub(crate) transcriber: Box<dyn Transcriber>,
    pub(crate) language: Option<String>,
    /// What the recogniser is called, for "Transcribed by ...".
    pub(crate) label: String,
    /// A voice detector for one recording, when there is a way to have one.
    pub(crate) detect: Box<dyn Fn() -> Option<Box<dyn SpeechDetector>> + Send + Sync>,
}

impl Hearing {
    /// The speech model chosen in Settings → Models, which is refused in a
    /// sentence when there is not one -- or when the one chosen cannot be used.
    pub(crate) fn configured(vault: &Vault) -> CommandResult<Self> {
        let access = vault.speech_access().map_err(|e| match e {
            // A month's share used up has its own sentence, which is shown
            // as it is, and its own code.
            jatayu_core::Error::QuotaReached(_) => CommandError::from(e),
            e => CommandError::new(codes::INVALID, format!("This cannot be transcribed: {e}.")),
        })?;
        let language = access.config.language.clone();
        let label = match &access.config.transcriber {
            TranscriberConfig::Local { model } => model.as_str().to_string(),
            TranscriberConfig::OpenAi { model }
            | TranscriberConfig::Google { model }
            | TranscriberConfig::Compatible { model, .. } => model.clone(),
        };
        let transcriber = build_transcriber_for(access)?;
        Ok(Self {
            transcriber,
            language,
            label,
            detect: Box::new(|| match build_detector(TUNING) {
                Ok(detector) => Some(detector),
                Err(e) => {
                    tracing::info!(error = %e, "transcribing without voice detection");
                    None
                }
            }),
        })
    }
}

/// A recording as a file on disk that can be read: its own, when it is
/// plain, and a decrypted copy of this task's own when it is sealed, which is
/// taken away again when this is dropped, however the listening ended.
///
/// Not [`Vault::open_file_copy`]: that is the copy "Open in another program"
/// hands out, one folder to a file, emptied when it is made again and
/// something a person may have open. This one is named for nothing but itself
/// and nobody else is told where it is, so ending it cannot take anything from
/// anybody.
pub(crate) struct PlainCopy {
    pub(crate) path: PathBuf,
    /// A copy made here, to be removed.
    pub(crate) scratch: bool,
}

/// How old a copy left in the scratch place must be before the next
/// transcription takes it for one a crash left: longer than any recording takes
/// to hear.
pub(crate) const STALE_SCRATCH: Duration = Duration::from_secs(12 * 60 * 60);

impl PlainCopy {
    pub(crate) fn of(vault: &Vault, entry: &FileEntry) -> CommandResult<Self> {
        if !entry.is_sealed() {
            return Ok(Self { path: vault.plain_path(entry.id)?, scratch: false });
        }
        let path = scratch_path(vault, &entry.name)?;
        vault.export_file(entry.id, &path)?;
        Ok(Self { path, scratch: true })
    }
}

/// A new name in the private scratch place, with the extension of `name`:
/// the decoder is told the format by it. Somebody else's name never gets
/// further than its last few letters and digits.
fn scratch_path(vault: &Vault, name: &str) -> CommandResult<PathBuf> {
    let dir = scratch_dir(vault);
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    // What a recording is called says what somebody listens to, and it is
    // sealed so that it is not left for others to read.
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(&dir).map_err(|e| {
        CommandError::new(
            codes::IO,
            format!("Could not make room to listen to the recording: {e}."),
        )
    })?;
    clear_stale_scratch(&dir);
    // The folder a build under a former name decrypted recordings into
    // (`karmayoga-transcripts`) goes whole: what is in it is somebody's
    // recording in the clear, which nothing of today's would ever find.
    crate::scratch::remove_former(&scratch_root(vault), SCRATCH_NAME);
    let extension = Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .filter(|e| !e.is_empty() && e.len() <= 8 && e.chars().all(|c| c.is_ascii_alphanumeric()))
        .unwrap_or("audio");
    Ok(dir.join(format!("{}.{extension}", FileId::new())))
}

impl Drop for PlainCopy {
    fn drop(&mut self) {
        if self.scratch {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

/// What the folder of decrypted recordings is called, in the cache folder.
const SCRATCH_NAME: &str = "jatayu-transcripts";

/// The folder scratch is made in: the person's own scratch directory on a
/// server holding several people (memory-backed, wiped at lock), and where it
/// always was on a personal installation.
fn scratch_root(vault: &Vault) -> PathBuf {
    match vault.layout() {
        Some(layout) => layout.scratch,
        None => jatayu_core::files::disk::scratch_base(vault.path()),
    }
}

/// Where decrypted recordings are put to be listened to: outside the files
/// folder, which a sync tool may be carrying to every device.
pub(crate) fn scratch_dir(vault: &Vault) -> PathBuf {
    scratch_root(vault).join(SCRATCH_NAME)
}

/// Remove what a crash left: copies nobody is reading any more. Only those
/// old enough that no listening of this run can be one.
pub(crate) fn clear_stale_scratch(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let old = entry
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|at| at.elapsed().ok())
            .is_some_and(|age| age >= STALE_SCRATCH);
        if old {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// One stretch of speech, and where in the recording it began.
pub(crate) struct Turn {
    pub(crate) start_ms: u64,
    pub(crate) samples: Vec<i16>,
}

/// How often a listener that is waiting for the decoder looks up to see
/// whether it was told to stop: a long silence sends no turns.
const STOP_LOOK: Duration = Duration::from_millis(250);

/// Read `path` from `from_ms` and hear what it says: its speech cut out,
/// gathered into requests, and sent to the recogniser a request at a time.
/// The segments are in the recording's own time, not the request's.
///
/// `progress` is kept at how far the decoder has got (the recording's own
/// milliseconds). After each request `on_segments` is handed what it came to
/// and how far into the recording everything recognised so far reaches --
/// the place a later run can carry on from with nothing said twice or
/// missed, which is behind where the decoder is. It may answer `Break` to
/// end the listening there, which is not an error: what had been said so
/// far is the answer. `stop` ends it at the next turn with
/// [`codes::CANCELLED`].
pub(crate) async fn listen(
    hearing: &Arc<Hearing>,
    hints: &Hints,
    path: &Path,
    from_ms: u64,
    progress: &AtomicU64,
    stop: &AtomicBool,
    on_segments: &mut (dyn FnMut(&[TimedText], u64) -> ControlFlow<()> + Send),
) -> CommandResult<Vec<TimedText>> {
    let (send, mut heard) = mpsc::channel::<Turn>(QUEUE);
    let position = Arc::new(AtomicU64::new(from_ms));
    progress.store(from_ms, Ordering::Relaxed);
    // The detector is made on the thread that is to use it: loading its model
    // is not for a runtime worker.
    let reading = {
        let (path, hearing, position) = (path.to_path_buf(), hearing.clone(), position.clone());
        tokio::task::spawn_blocking(move || {
            read(
                &path,
                from_ms,
                Cutter::new((hearing.detect)()).starting_at(from_ms),
                send,
                &position,
            )
        })
    };

    let limits = hearing.transcriber.limits();
    let mut batch = Batch::new(limits);
    let mut words: Vec<TimedText> = Vec::new();
    let mut requests = 0u32;
    let mut stopped: Option<CommandError> = None;
    let mut ended = false;
    loop {
        let turn = tokio::select! {
            turn = heard.recv() => turn,
            () = tokio::time::sleep(STOP_LOOK) => {
                progress.store(position.load(Ordering::Relaxed), Ordering::Relaxed);
                if stop.load(Ordering::Relaxed) {
                    stopped = Some(told_to_stop());
                    break;
                }
                continue;
            }
        };
        let Some(turn) = turn else { break };
        progress.store(position.load(Ordering::Relaxed), Ordering::Relaxed);
        if stop.load(Ordering::Relaxed) {
            stopped = Some(told_to_stop());
            break;
        }
        let Some(full) = batch.add(turn) else { continue };
        let reaches = full.reaches_ms();
        match recognise(hearing, hints, full, &mut requests).await {
            Ok(said) => {
                let go_on = on_segments(&said, reaches);
                words.extend(said);
                if go_on.is_break() {
                    ended = true;
                    break;
                }
            }
            Err(e) => {
                stopped = Some(e);
                break;
            }
        }
    }
    // Whoever is reading stops at its next turn, if it has not already.
    drop(heard);
    let read = reading.await.map_err(|e| {
        CommandError::new(codes::INTERNAL, format!("Reading the recording failed: {e}."))
    })?;
    if let Some(e) = stopped {
        return Err(e);
    }
    read?;
    if ended {
        return Ok(words);
    }
    if stop.load(Ordering::Relaxed) {
        return Err(told_to_stop());
    }
    if !batch.is_empty() {
        let reaches = batch.reaches_ms();
        let said = recognise(hearing, hints, batch, &mut requests).await?;
        // Nothing is left to end, whatever it answers.
        let _ = on_segments(&said, reaches);
        words.extend(said);
    }
    progress.store(position.load(Ordering::Relaxed), Ordering::Relaxed);
    Ok(words)
}

fn told_to_stop() -> CommandError {
    CommandError::new(codes::CANCELLED, "Listening to the recording was stopped.")
}

/// Decode `path` from `from_ms` and send what `cutter` cuts of it. On the
/// blocking pool: the decoder and the detector are the two things in this
/// that keep a core busy.
///
/// How far the decoder has got is written straight to `position`, and not sent
/// with the turns: the channel is how the decoder is held back to a few turns
/// ahead of the recogniser, and a message for every second of sound would
/// have it held to a few seconds, with each waiting for the other.
fn read(
    path: &Path,
    from_ms: u64,
    mut cutter: Cutter,
    send: mpsc::Sender<Turn>,
    position: &AtomicU64,
) -> CommandResult<()> {
    decode::decode_file_from(path, from_ms, CHUNK_MS, &mut |samples| {
        // The listener drops its end when it stops or is told to end: a long
        // stretch with no speech sends no turn, so this is the only place the
        // decoder would find out before it reached the end of the file.
        if send.is_closed() {
            return ControlFlow::Break(());
        }
        for turn in cutter.push(samples) {
            if send.blocking_send(turn).is_err() {
                return ControlFlow::Break(());
            }
        }
        position.store(cutter.position_ms(), Ordering::Relaxed);
        ControlFlow::Continue(())
    })?;
    if send.is_closed() {
        return Ok(());
    }
    for turn in cutter.finish() {
        if send.blocking_send(turn).is_err() {
            break;
        }
    }
    Ok(())
}

/// Cuts a stream of samples into turns of speech: by the voice detector
/// when there is one, and in fixed stretches when there is not.
pub(crate) struct Cutter {
    detector: Option<Box<dyn SpeechDetector>>,
    /// Samples handed to it: where in the recording the reader is.
    fed: usize,
    /// Without a detector, the stretch being gathered and where it began.
    window: Vec<i16>,
    window_start_ms: u64,
    /// Where in the recording the first sample is: a listening that carries
    /// on from partway is handed sound that begins there.
    origin_ms: u64,
}

impl Cutter {
    pub(crate) fn new(detector: Option<Box<dyn SpeechDetector>>) -> Self {
        Self { detector, fed: 0, window: Vec::new(), window_start_ms: 0, origin_ms: 0 }
    }

    /// Say that the first sample is `origin_ms` into the recording.
    fn starting_at(mut self, origin_ms: u64) -> Self {
        self.origin_ms = origin_ms;
        self.window_start_ms = origin_ms;
        self
    }

    pub(crate) fn position_ms(&self) -> u64 {
        self.origin_ms + crate::speech::pcm::duration_ms(self.fed)
    }

    pub(crate) fn push(&mut self, samples: &[i16]) -> Vec<Turn> {
        let before = self.fed;
        self.fed += samples.len();
        if let Some(detector) = self.detector.as_mut() {
            return turns_of(detector.push(samples), self.origin_ms);
        }
        if self.window.is_empty() {
            self.window_start_ms = self.origin_ms + crate::speech::pcm::duration_ms(before);
        }
        self.window.extend_from_slice(samples);
        let whole = crate::speech::pcm::sample_count(WINDOW_MS);
        let mut out = Vec::new();
        while self.window.len() >= whole {
            let rest = self.window.split_off(whole);
            let samples = std::mem::replace(&mut self.window, rest);
            out.push(Turn { start_ms: self.window_start_ms, samples });
            self.window_start_ms += WINDOW_MS;
        }
        out
    }

    /// The end of the recording: whatever speech is still open, which a
    /// detector only closes when it hears quiet.
    pub(crate) fn finish(&mut self) -> Vec<Turn> {
        if let Some(detector) = self.detector.as_mut() {
            let quiet = (TUNING.end_of_turn_seconds + 0.5) * crate::speech::SAMPLE_RATE as f32;
            return turns_of(detector.push(&vec![0i16; quiet as usize]), self.origin_ms);
        }
        let samples = std::mem::take(&mut self.window);
        // A last stub that is not a quarter of a second is not worth a request.
        if crate::speech::pcm::duration_ms(samples.len()) < 250 {
            return Vec::new();
        }
        vec![Turn { start_ms: self.window_start_ms, samples }]
    }
}

/// The turns among what a detector found: the ends of speech that had
/// something in it.
///
/// A detector counts from the sound it was given, so `origin_ms` -- where in
/// the recording that began -- is added to say where each turn really was.
fn turns_of(found: Vec<Detected>, origin_ms: u64) -> Vec<Turn> {
    found
        .into_iter()
        .filter_map(|d| match d {
            Detected::Ended { samples, start_ms } if !samples.is_empty() => {
                Some(Turn { start_ms: origin_ms + start_ms, samples })
            }
            _ => None,
        })
        .collect()
}

/// Turns gathered into one request, with where each really was.
pub(crate) struct Batch {
    pub(crate) samples: Vec<i16>,
    pub(crate) placed: Vec<Placed>,
    limit_ms: u64,
    limit_samples: usize,
}

/// Where one turn sits in a request, and where it was in the recording.
pub(crate) struct Placed {
    local_start_ms: u64,
    local_end_ms: u64,
    at_ms: u64,
}

impl Batch {
    /// An empty request that may hold what `limits` allow, and no more than
    /// [`GROUP_MS`].
    pub(crate) fn new(limits: Limits) -> Self {
        Self {
            samples: Vec::new(),
            placed: Vec::new(),
            limit_ms: GROUP_MS.min(u64::from(limits.max_seconds) * 1000),
            limit_samples: limits.max_bytes / 2,
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.placed.is_empty()
    }

    /// Add `turn`. When it does not fit, answers the request that was
    /// held -- full, and ready to send -- and begins the next with `turn`. A
    /// turn that is longer than a request may be goes in one of its own.
    pub(crate) fn add(&mut self, turn: Turn) -> Option<Batch> {
        use crate::speech::pcm::{duration_ms, sample_count};
        let gap = if self.is_empty() { 0 } else { GAP_MS };
        let fits = self.is_empty()
            || (duration_ms(self.samples.len()) + gap + duration_ms(turn.samples.len())
                <= self.limit_ms
                && self.samples.len() + sample_count(gap) + turn.samples.len()
                    <= self.limit_samples);
        let full = (!fits).then(|| {
            std::mem::replace(
                self,
                Batch {
                    samples: Vec::new(),
                    placed: Vec::new(),
                    limit_ms: self.limit_ms,
                    limit_samples: self.limit_samples,
                },
            )
        });
        if !self.is_empty() {
            self.samples.extend(std::iter::repeat_n(0i16, sample_count(GAP_MS)));
        }
        let local_start_ms = duration_ms(self.samples.len());
        self.samples.extend_from_slice(&turn.samples);
        self.placed.push(Placed {
            local_start_ms,
            local_end_ms: duration_ms(self.samples.len()),
            at_ms: turn.start_ms,
        });
        full
    }

    /// How far into the recording what this request holds reaches: the end
    /// of its last turn.
    pub(crate) fn reaches_ms(&self) -> u64 {
        self.placed.iter().map(|t| t.at_ms + (t.local_end_ms - t.local_start_ms)).max().unwrap_or(0)
    }

    /// A segment's times, which are the request's, as the recording's: by the
    /// turn the segment's middle fell in, or the nearest to it when the
    /// recogniser's own idea of where a segment ends has drifted into a gap.
    pub(crate) fn at(&self, start_ms: u64, end_ms: u64) -> (u64, u64) {
        let end_ms = end_ms.max(start_ms);
        let middle = start_ms + (end_ms - start_ms) / 2;
        let Some(turn) = self
            .placed
            .iter()
            .find(|t| t.local_start_ms <= middle && middle < t.local_end_ms)
            .or_else(|| {
                self.placed.iter().min_by_key(|t| {
                    middle.abs_diff(t.local_start_ms).min(middle.abs_diff(t.local_end_ms))
                })
            })
        else {
            return (start_ms, end_ms);
        };
        let start = turn.at_ms + start_ms.saturating_sub(turn.local_start_ms);
        (start, start + (end_ms - start_ms))
    }
}

/// One request, and what it came to as the recording's words.
async fn recognise(
    hearing: &Hearing,
    hints: &Hints,
    mut batch: Batch,
    requests: &mut u32,
) -> CommandResult<Vec<TimedText>> {
    *requests += 1;
    let chunk =
        SpeechChunk { samples: std::mem::take(&mut batch.samples), offset_ms: 0, scope: *requests };
    // Judged against the request's own sound: all there is, since only speech
    // was sent.
    let faint = is_faint(&chunk.samples, noise_floor(&chunk.samples));
    let raw = ask_with_retries(hearing.transcriber.as_ref(), &chunk, hints).await?;
    Ok(raw
        .iter()
        .filter_map(|segment| {
            let text = segment.cleaned(&hints.prompt, faint)?;
            let (start_ms, end_ms) = batch.at(segment.start_ms, segment.end_ms);
            Some(TimedText { start_ms, end_ms, text, speaker: None })
        })
        .collect())
}

/// How long to wait before a request that failed for a reason that may pass
/// is made again, the first time, and the longest wait.
const RETRY_BASE: Duration = Duration::from_secs(10);
const RETRY_CAP: Duration = Duration::from_secs(2 * 60);

/// One request, made again while what went wrong is the network, a rate limit
/// or a provider's bad minute, as the meeting pipeline does -- the same
/// classifier -- and never for a refused key or a model the endpoint does not
/// know.
pub(crate) async fn ask_with_retries(
    transcriber: &dyn Transcriber,
    chunk: &SpeechChunk,
    hints: &Hints,
) -> CommandResult<Vec<crate::speech::transcribe::RawSegment>> {
    let policy =
        crate::retry::RetryPolicy::exponential(RETRY_BASE, RETRY_CAP, false, Some(ATTEMPTS));
    let mut failures = 0;
    loop {
        match transcriber.transcribe(chunk, hints).await {
            Err(e) if crate::meeting::pipeline::retry::is_transient(&e.code) => {
                failures += 1;
                if policy.gives_up_after(failures) {
                    return Err(e);
                }
                tokio::time::sleep(policy.delay_for(failures)).await;
            }
            other => return other,
        }
    }
}
