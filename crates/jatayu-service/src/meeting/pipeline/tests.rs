use std::sync::Arc;
use std::time::Duration;

use jatayu_core::meeting::{
    Attribution, ChunkMeta, EventRef, Recording, SAMPLE_RATE, Stage, Track, TrackSegment,
    TranscriberConfig, Voiceprint,
};
use jatayu_core::{RecordingId, Vault};
use jiff::Timestamp;

use crate::error::{CommandError, CommandResult, codes};
use crate::service::{Service, blocking};
use crate::speech::transcribe::{Hints, Limits, RawSegment, SpeechChunk, Transcriber};
use crate::supervisor::Outcome;

use super::adapters::*;
use super::drivers::*;
use super::enqueue::*;
use super::failure::*;
use super::retry::*;
use super::stages::*;
use super::turns::*;

use super::test_hooks;

use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};

// ---- group_turns / map_segment ----------------------------------------

fn samples(n: usize) -> Vec<i16> {
    (0..n).map(|i| (i % 100) as i16).collect()
}

fn ms_to_samples(ms: u64) -> usize {
    (ms * u64::from(SAMPLE_RATE) / 1000) as usize
}

#[test]
fn a_single_turn_maps_straight_back_with_the_chunk_offset() {
    let total_ms = 5_000;
    let sig = samples(ms_to_samples(total_ms));
    let turns = vec![(1_000, 3_000)];
    let limits = Limits { max_bytes: 100_000_000, max_seconds: 3_600 };
    let groups = group_turns(&turns, &sig, 30_000, limits);
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0].map.len(), 1);
    // The whole grouped buffer, reported by the backend, maps back to
    // the turn's real position: chunk offset (30s) + turn start (1s).
    let (start, end) = map_segment(&groups[0].map, 0, 2_000);
    assert_eq!(start, 31_000);
    assert_eq!(end, 33_000);
}

#[test]
fn two_turns_concatenated_map_back_to_their_own_separate_times() {
    let total_ms = 10_000;
    let sig = samples(ms_to_samples(total_ms));
    // Turn 1: 0-1s. Turn 2: 5-6s -- far apart in the recording, but
    // folded together with only GROUP_SILENCE_MS of padding between.
    let turns = vec![(0, 1_000), (5_000, 6_000)];
    let limits = Limits { max_bytes: 100_000_000, max_seconds: 3_600 };
    let groups = group_turns(&turns, &sig, 0, limits);
    assert_eq!(groups.len(), 1, "both turns fit comfortably under the limit");
    assert_eq!(groups[0].map.len(), 2);

    // A segment the backend reports at the very start of the buffer is
    // turn 1: maps to recording time 0.
    let (s0, e0) = map_segment(&groups[0].map, 0, 500);
    assert_eq!((s0, e0), (0, 500));

    // A segment reported after turn 1 (1000ms) + the silence pad lands
    // in turn 2's span, and must map back to *its* real time (5000ms
    // onward), not to 1000ms + delta as a naive offset-add would give.
    let turn2_local_start = 1_000 + GROUP_SILENCE_MS;
    let (s1, e1) = map_segment(&groups[0].map, turn2_local_start + 100, turn2_local_start + 300);
    assert_eq!(s1, 5_100, "must use turn 2's real recording time, not a flat offset");
    assert_eq!(e1, 5_300);
}

#[test]
fn turns_that_would_exceed_the_backend_limit_split_into_more_than_one_group() {
    let total_ms = 20_000;
    let sig = samples(ms_to_samples(total_ms));
    let turns = vec![(0, 5_000), (6_000, 11_000), (12_000, 17_000)];
    // A tight limit: the first turn alone (5s) fits, but adding the
    // second (5s + 300ms pad) would not.
    let limits = Limits { max_bytes: 100_000_000, max_seconds: 6 };
    let groups = group_turns(&turns, &sig, 0, limits);
    assert!(groups.len() >= 2, "expected the turns to split across groups: {}", groups.len());
    // Every turn is accounted for exactly once, across whichever groups
    // it landed in.
    let total_turns: usize = groups.iter().map(|g| g.map.len()).sum();
    assert_eq!(total_turns, 3);
}

#[test]
fn no_turns_at_all_produces_no_groups() {
    let limits = Limits { max_bytes: 100_000_000, max_seconds: 3_600 };
    assert!(group_turns(&[], &samples(1_000), 0, limits).is_empty());
}

#[test]
fn a_whole_chunk_with_no_vad_is_one_turn_that_maps_identically() {
    // The no-`speech` path: one turn spanning the whole chunk.
    let total_ms = 3_000;
    let sig = samples(ms_to_samples(total_ms));
    let turns = vec![(0, total_ms)];
    let limits = Limits { max_bytes: 100_000_000, max_seconds: 3_600 };
    let groups = group_turns(&turns, &sig, 60_000, limits);
    assert_eq!(groups.len(), 1);
    let (start, end) = map_segment(&groups[0].map, 500, 1_500);
    assert_eq!((start, end), (60_500, 61_500));
}

// ---- read_range ---------------------------------------------------------

struct FakeAudio {
    chunks: Mutex<HashMap<(RecordingId, Track, u32), Vec<i16>>>,
    removed: Mutex<Vec<RecordingId>>,
    /// How many chunks have been read, for a test about how often the audio
    /// is gone over.
    reads: AtomicU32,
}

impl FakeAudio {
    fn new() -> Self {
        Self {
            chunks: Mutex::new(HashMap::new()),
            removed: Mutex::new(Vec::new()),
            reads: AtomicU32::new(0),
        }
    }

    fn put(&self, id: RecordingId, track: Track, seq: u32, samples: Vec<i16>) {
        self.chunks.lock().unwrap().insert((id, track, seq), samples);
    }
}

impl AudioSource for FakeAudio {
    fn read_chunk(&self, id: RecordingId, track: Track, seq: u32) -> CommandResult<Vec<i16>> {
        self.reads.fetch_add(1, Ordering::SeqCst);
        self.chunks
            .lock()
            .unwrap()
            .get(&(id, track, seq))
            .cloned()
            .ok_or_else(|| CommandError::new(codes::NOT_FOUND, "no such chunk"))
    }

    fn remove_audio(&self, id: RecordingId) -> CommandResult<()> {
        self.removed.lock().unwrap().push(id);
        self.chunks.lock().unwrap().retain(|(rid, _, _), _| *rid != id);
        Ok(())
    }
}

fn meta(track: Track, seq: u32, start_ms: u64, dur_ms: u64) -> ChunkMeta {
    ChunkMeta {
        track,
        seq,
        start_ms,
        samples: ms_to_samples(dur_ms) as u64,
        transcribed: false,
        head_ms: 0,
    }
}

#[test]
fn read_range_spans_two_chunks() {
    let id = RecordingId::new();
    let audio = FakeAudio::new();
    audio.put(id, Track::System, 0, samples(ms_to_samples(30_000)));
    audio.put(id, Track::System, 1, samples(ms_to_samples(30_000)));
    let chunks = vec![meta(Track::System, 0, 0, 30_000), meta(Track::System, 1, 30_000, 30_000)];
    // A range spanning the boundary at 30s.
    let out = read_range(&audio, id, Track::System, &chunks, 29_000, 31_000).unwrap();
    assert_eq!(out.len(), ms_to_samples(2_000));
}

#[test]
fn read_range_ignores_chunks_of_the_other_track() {
    let id = RecordingId::new();
    let audio = FakeAudio::new();
    audio.put(id, Track::Mic, 0, samples(ms_to_samples(10_000)));
    let chunks = vec![meta(Track::Mic, 0, 0, 10_000)];
    let out = read_range(&audio, id, Track::System, &chunks, 0, 5_000).unwrap();
    assert!(out.is_empty());
}

// ---- candidates_for / owner_addresses -----------------------------------

fn event_with(attendees: Vec<&str>) -> EventRef {
    EventRef {
        calendar_id: jatayu_core::CalendarId::new(),
        uid: "u1".into(),
        title: "Design sync".into(),
        start: "2026-09-16T14:00:00Z".parse().unwrap(),
        end: "2026-09-16T14:30:00Z".parse().unwrap(),
        tz: "Europe/London".into(),
        organizer: String::new(),
        attendees: attendees.into_iter().map(String::from).collect(),
        guests: Vec::new(),
        join_url: String::new(),
        calendar_name: "Work".into(),
        series: None,
    }
}

#[test]
fn candidates_exclude_the_owners_own_address() {
    let event = event_with(vec!["Petra Raman <petra@x.com>", "me@example.com"]);
    let mut owner = jatayu_core::meeting::people::Owner::default();
    owner.addresses.insert("me@example.com".to_string());
    let invitees = invitees_of(Some(&event), &owner);
    let candidates = candidates_for(&invitees, &[], false, "model");
    assert_eq!(candidates.len(), 1);
    assert_eq!(candidates[0].attendee, "Petra Raman <petra@x.com>");
}

#[test]
fn no_event_means_no_candidates() {
    assert!(invitees_of(None, &Default::default()).is_empty());
    assert!(candidates_for(&[], &[], false, "model").is_empty());
}

fn voiceprint(name: &str, email: Option<&str>, model: &str) -> Voiceprint {
    Voiceprint {
        id: jatayu_core::VoiceprintId::new(),
        name: name.to_string(),
        email: email.map(String::from),
        is_owner: false,
        model: model.to_string(),
        centroids: vec![vec![1.0, 0.0]],
        samples: 1,
        voice_sample: None,
        created_at: Timestamp::now(),
        updated_at: Timestamp::now(),
    }
}

#[test]
fn a_voiceprint_from_a_different_model_is_never_matched() {
    let vp = voiceprint("Petra", Some("petra@x.com"), "old-model");
    let found = find_voiceprint("Petra Raman <petra@x.com>", &[vp], "new-model");
    assert!(found.is_none());
}

#[test]
fn a_voiceprint_matches_by_email_then_falls_back_to_name() {
    let by_email = voiceprint("Petra R", Some("petra@x.com"), "m");
    let found = find_voiceprint("Petra Raman <petra@x.com>", &[by_email], "m");
    assert_eq!(found.unwrap().name, "Petra R");

    let by_name = voiceprint("Bob", None, "m");
    let found = find_voiceprint("Bob", &[by_name], "m");
    assert_eq!(found.unwrap().name, "Bob");
}

#[test]
fn only_the_owners_addresses_on_the_invite_name_a_company() {
    let mut owner = jatayu_core::meeting::people::Owner::default();
    owner.addresses.insert("me@northwind.example".to_string());
    owner.addresses.insert("me@sideproject.io".to_string());
    let event = event_with(vec!["Petra Raman <petra@x.com>", "Me <me@northwind.example>"]);
    let present = owner_on_invite(&owner, Some(&event));
    assert_eq!(present.addresses.len(), 1);
    assert!(present.addresses.contains("me@northwind.example"));
    assert!(owner_on_invite(&owner, None).addresses.is_empty());
}

#[test]
fn a_room_voice_that_sounds_like_the_owner_is_folded_into_the_owner() {
    use jatayu_core::meeting::identify::Cluster;
    let mut owner = voiceprint("Sam", None, "m");
    owner.is_owner = true;
    owner.centroids = vec![vec![1.0, 0.0]];
    let petra = voiceprint("Petra", None, "m");
    let cluster = |turns: Vec<usize>, centroid: Vec<f32>, vp: Option<&Voiceprint>, how| Cluster {
        turns,
        centroid,
        label: String::new(),
        email: None,
        voiceprint_id: vp.map(|v| v.id),
        how,
    };
    let clusters = vec![
        cluster(vec![0, 3], vec![1.0, 0.0], Some(&owner), Attribution::Matched { score: 0.9 }),
        // The owner on a bad stretch: under the match threshold, still close.
        cluster(vec![1], vec![0.6, 0.8], None, Attribution::Unknown),
        // Somebody else entirely.
        cluster(vec![2], vec![0.0, 1.0], None, Attribution::Unknown),
        // Close to the owner, but another voiceprint matched it: stays apart.
        cluster(vec![4], vec![0.7, 0.7], Some(&petra), Attribution::Matched { score: 0.7 }),
    ];
    let folded = fold_into_owner(clusters, &owner);
    assert_eq!(folded.len(), 3);
    assert_eq!(folded[0].turns, vec![0, 1, 3]);
    assert_eq!(folded[1].turns, vec![2]);
    assert_eq!(folded[2].turns, vec![4]);
}

// ---- pipeline stage progression, against a fake transcriber and audio --

struct FakeTranscriber {
    limits: Limits,
    diarises: bool,
    reply: String,
}

impl Transcriber for FakeTranscriber {
    fn limits(&self) -> Limits {
        self.limits
    }

    fn diarises(&self) -> bool {
        self.diarises
    }

    fn transcribe<'a>(
        &'a self,
        chunk: &'a SpeechChunk,
        _hints: &'a Hints,
    ) -> crate::speech::transcribe::BoxFuture<'a, CommandResult<Vec<RawSegment>>> {
        let reply = self.reply.clone();
        let duration = chunk.duration_ms();
        Box::pin(async move {
            Ok(vec![RawSegment {
                start_ms: 0,
                end_ms: duration,
                text: reply,
                speaker_hint: None,
                no_speech_prob: None,
                avg_logprob: None,
            }])
        })
    }
}

struct FakeSummariser;
impl Summariser for FakeSummariser {
    fn ask<'a>(
        &'a self,
        _system: &'a str,
        _user: &'a str,
    ) -> crate::speech::transcribe::BoxFuture<'a, CommandResult<String>> {
        Box::pin(async move {
            Ok("# Design sync\n\n## Summary\nWent well.\n\n## Decisions\nNone.\n\n## Action items\nNone.\n\n## Open questions\nNone.\n".to_string())
        })
    }
}

struct FailingSummariser;
impl Summariser for FailingSummariser {
    fn ask<'a>(
        &'a self,
        _system: &'a str,
        _user: &'a str,
    ) -> crate::speech::transcribe::BoxFuture<'a, CommandResult<String>> {
        Box::pin(async move { Err(CommandError::new(codes::AGENT, "the assistant is not usable")) })
    }
}

fn test_vault() -> (tempfile::TempDir, Arc<Vault>) {
    let dir = tempfile::tempdir().unwrap();
    let cfg = jatayu_core::VaultConfig {
        password: Some("correct horse battery".into()),
        kdf: jatayu_core::crypto::KdfParams::insecure_fast(),
        ..Default::default()
    };
    let vault = jatayu_vault::create(dir.path(), cfg).unwrap();
    (dir, Arc::new(vault))
}

/// The platform's speech model set to `transcriber`, as its card in
/// Settings → Models saves it -- where the pipeline reads how speech becomes
/// text from, rather than from meeting notes' own settings.
fn use_speech(vault: &Vault, transcriber: TranscriberConfig) {
    let mut models = vault.model_settings().unwrap();
    models.speech = Some(jatayu_core::speech::SpeechConfig::new(transcriber));
    vault.save_model_settings(&models).unwrap();
}

fn seed_recording(
    vault: &Vault,
    audio: &FakeAudio,
    mic_chunks: u32,
    system_chunks: u32,
) -> RecordingId {
    use_speech(
        vault,
        TranscriberConfig::Compatible {
            base_url: "http://127.0.0.1:1/v1".into(),
            model: "whisper-1".into(),
        },
    );
    let mut settings = vault.meeting_settings().unwrap();
    settings.voiceprints = false;
    vault.save_meeting_settings(&settings).unwrap();

    let event = EventRef {
        calendar_id: jatayu_core::CalendarId::new(),
        uid: "u1".into(),
        title: "Design sync".into(),
        start: "2026-09-16T14:00:00Z".parse().unwrap(),
        end: "2026-09-16T14:30:00Z".parse().unwrap(),
        tz: "Europe/London".into(),
        organizer: String::new(),
        attendees: vec!["Petra Raman <petra@example.com>".into()],
        guests: Vec::new(),
        join_url: String::new(),
        calendar_name: "Work".into(),
        series: None,
    };
    let mut recording = Recording::new("Design sync", Some(event), vault.meeting_template(None).id);
    recording.stage = Stage::Transcribing;
    for seq in 0..mic_chunks {
        audio.put(recording.id, Track::Mic, seq, samples(ms_to_samples(2_000)));
        recording.chunks.push(meta(Track::Mic, seq, u64::from(seq) * 30_000, 2_000));
    }
    for seq in 0..system_chunks {
        audio.put(recording.id, Track::System, seq, samples(ms_to_samples(2_000)));
        recording.chunks.push(meta(Track::System, seq, u64::from(seq) * 30_000, 2_000));
    }
    vault.save_recording(&recording).unwrap();
    recording.id
}

/// A recording whose audio has been transcribed, both tracks speaking, ready
/// for the voices to be told apart.
fn seed_identifying(vault: &Vault, audio: &FakeAudio) -> RecordingId {
    let id = seed_recording(vault, audio, 1, 1);
    let mut recording = vault.recording(id).unwrap();
    recording.stage = Stage::Identifying;
    for chunk in &mut recording.chunks {
        chunk.transcribed = true;
    }
    for (track, text) in [(Track::Mic, "hello there"), (Track::System, "the launch is in May")] {
        recording.partial.push(TrackSegment {
            track,
            start_ms: 100,
            end_ms: 1_900,
            text: text.into(),
            speaker_hint: None,
            hint_scope: 0,
        });
    }
    vault.save_recording(&recording).unwrap();
    id
}

/// A pass that tells the voices apart and then writes the note goes over the
/// call's audio once, not twice: what identifying found is what summarising
/// starts from. On an hour's call that second pass was a speaker embedding
/// for every turn all over again.
#[tokio::test]
async fn one_pass_tells_the_voices_apart_once() {
    let (_dir, vault) = test_vault();
    let audio = Arc::new(FakeAudio::new());
    let source: Arc<dyn AudioSource> = audio.clone();

    let alone = seed_identifying(&vault, &audio);
    do_identify(&vault, &source, alone).await.unwrap();
    let once = audio.reads.swap(0, Ordering::SeqCst);
    assert!(once > 0, "telling voices apart reads the audio");

    let id = seed_identifying(&vault, &audio);
    let events: Arc<dyn crate::events::EventSink> = Arc::new(crate::events::Silent);
    run_recording(vault.clone(), source, id, Some(Arc::new(FakeSummariser)), events).await.unwrap();

    assert_eq!(vault.recording(id).unwrap().stage, Stage::Done);
    assert_eq!(audio.reads.load(Ordering::SeqCst), once, "the audio was gone over once");
}

#[tokio::test]
async fn full_progression_reaches_done_with_a_note_and_a_transcript() {
    let (_dir, vault) = test_vault();
    let audio = Arc::new(FakeAudio::new());
    let id = seed_recording(&vault, &audio, 1, 1);

    let source: Arc<dyn AudioSource> = audio.clone();
    let transcriber = FakeTranscriber {
        limits: Limits { max_bytes: 100_000_000, max_seconds: 3_600 },
        diarises: false,
        reply: "hello there".into(),
    };
    do_transcribe_with(&vault, &source, id, &transcriber).await.unwrap();

    let recording = vault.recording(id).unwrap();
    assert_eq!(recording.stage, Stage::Identifying);
    assert!(recording.chunks.iter().all(|c| c.transcribed));

    do_identify(&vault, &source, id).await.unwrap();
    let recording = vault.recording(id).unwrap();
    assert_eq!(recording.stage, Stage::Summarising);

    let events = Arc::new(crate::events::Silent);
    do_summarise_and_write(&vault, &source, id, &FakeSummariser, events.as_ref()).await.unwrap();

    let recording = vault.recording(id).unwrap();
    assert_eq!(recording.stage, Stage::Done);
    assert!(recording.note_id.is_some());
    assert!(recording.chunks.is_empty());

    let note = vault.note(recording.note_id.unwrap()).unwrap();
    assert!(note.body.to_markdown().contains("**When:**"), "{}", note.body.to_markdown());
    assert!(note.body.to_markdown().contains("## Summary"));

    let transcript = vault.transcript_for_note(recording.note_id.unwrap()).unwrap();
    assert!(transcript.is_some());

    assert_eq!(audio.removed.lock().unwrap().as_slice(), &[id]);
}

#[tokio::test]
async fn retrying_transcription_skips_chunks_already_marked_done() {
    let (_dir, vault) = test_vault();
    let audio = Arc::new(FakeAudio::new());
    let id = seed_recording(&vault, &audio, 0, 1);
    let source: Arc<dyn AudioSource> = audio.clone();

    let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    struct Counting {
        calls: Arc<std::sync::atomic::AtomicUsize>,
    }
    impl Transcriber for Counting {
        fn limits(&self) -> Limits {
            Limits { max_bytes: 100_000_000, max_seconds: 3_600 }
        }
        fn diarises(&self) -> bool {
            false
        }
        fn transcribe<'a>(
            &'a self,
            chunk: &'a SpeechChunk,
            _hints: &'a Hints,
        ) -> crate::speech::transcribe::BoxFuture<'a, CommandResult<Vec<RawSegment>>> {
            self.calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let duration = chunk.duration_ms();
            Box::pin(async move {
                Ok(vec![RawSegment {
                    start_ms: 0,
                    end_ms: duration,
                    text: "hi".into(),
                    speaker_hint: None,
                    no_speech_prob: None,
                    avg_logprob: None,
                }])
            })
        }
    }
    let t = Counting { calls: calls.clone() };
    do_transcribe_with(&vault, &source, id, &t).await.unwrap();
    assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 1);

    // Reset stage and retry: the already-transcribed chunk must not be
    // sent again.
    let mut recording = vault.recording(id).unwrap();
    recording.stage = Stage::Transcribing;
    vault.save_recording(&recording).unwrap();
    do_transcribe_with(&vault, &source, id, &t).await.unwrap();
    assert_eq!(
        calls.load(std::sync::atomic::Ordering::SeqCst),
        1,
        "no new calls: the chunk was already transcribed"
    );
}

#[tokio::test]
async fn a_summariser_failure_leaves_the_recording_failed_with_the_spool_kept() {
    let (_dir, vault) = test_vault();
    let audio = Arc::new(FakeAudio::new());
    let id = seed_recording(&vault, &audio, 1, 1);
    let source: Arc<dyn AudioSource> = audio.clone();

    let transcriber = FakeTranscriber {
        limits: Limits { max_bytes: 100_000_000, max_seconds: 3_600 },
        diarises: false,
        reply: "hi".into(),
    };
    do_transcribe_with(&vault, &source, id, &transcriber).await.unwrap();
    do_identify(&vault, &source, id).await.unwrap();

    let events = Arc::new(crate::events::Silent);
    let err = do_summarise_and_write(&vault, &source, id, &FailingSummariser, events.as_ref())
        .await
        .unwrap_err();
    fail(&vault, id, Stage::Summarising, &err, events.as_ref()).await.unwrap();

    let recording = vault.recording(id).unwrap();
    match &recording.stage {
        Stage::Failed { at, reason } => {
            assert_eq!(**at, Stage::Summarising);
            assert!(!reason.is_empty());
        }
        other => panic!("expected Failed, got {other:?}"),
    }
    // The spool is kept on failure: nothing here called `remove_audio`.
    assert!(audio.removed.lock().unwrap().is_empty());
}

/// Speech-shaped audio: bursts of a tone at syllable pace, each a different
/// loudness, with gaps between -- enough like talking for the echo check's
/// loudness envelopes to have something to follow. Deterministic.
fn speechlike(ms: u64, seed: u32) -> Vec<i16> {
    let n = ms_to_samples(ms);
    let mut out = vec![0i16; n];
    let mut state = seed;
    let mut next = || {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (state >> 8) as usize
    };
    let mut i = 0;
    while i < n {
        let on = ms_to_samples(100) + next() % ms_to_samples(300);
        let off = ms_to_samples(50) + next() % ms_to_samples(200);
        let amp = 3_000.0 + (next() % 6_000) as f32;
        for (k, sample) in out.iter_mut().enumerate().skip(i).take(on) {
            let phase = 2.0 * std::f32::consts::PI * 220.0 * k as f32 / SAMPLE_RATE as f32;
            *sample = (amp * phase.sin()) as i16;
        }
        i += on + off;
    }
    out
}

/// `src` heard `delay_ms` later at `gain`: the speakers, through the air.
fn delayed(src: &[i16], delay_ms: u64, gain: f32) -> Vec<i16> {
    let shift = ms_to_samples(delay_ms);
    let mut out = vec![0i16; src.len()];
    for (i, s) in src.iter().enumerate() {
        if i + shift < out.len() {
            out[i + shift] = (f32::from(*s) * gain) as i16;
        }
    }
    out
}

/// A recording with one 30-second chunk per track holding `system` and
/// `mic`, and the same sentence transcribed on both tracks at once.
fn echo_recording(vault: &Vault, audio: &FakeAudio, system: Vec<i16>, mic: Vec<i16>) -> Recording {
    let id = seed_recording(vault, audio, 0, 0);
    let mut recording = vault.recording(id).unwrap();
    audio.put(id, Track::System, 0, system);
    audio.put(id, Track::Mic, 0, mic);
    recording.chunks = vec![meta(Track::Mic, 0, 0, 30_000), meta(Track::System, 0, 0, 30_000)];
    for (track, start_ms, end_ms) in [(Track::System, 1_000, 3_000), (Track::Mic, 1_200, 3_100)] {
        recording.partial.push(TrackSegment {
            track,
            start_ms,
            end_ms,
            text: "let's ship the pricing page on Friday".into(),
            speaker_hint: None,
            hint_scope: 0,
        });
    }
    vault.save_recording(&recording).unwrap();
    recording
}

async fn identify_without_speech(
    vault: &Arc<Vault>,
    audio: &Arc<FakeAudio>,
    recording: &Recording,
) -> Identified {
    let source: Arc<dyn AudioSource> = audio.clone();
    let settings = vault.meeting_settings().unwrap();
    identify_stage(
        vault,
        &source,
        recording,
        &settings,
        "test-model",
        #[cfg(feature = "speech")]
        None,
    )
    .await
    .unwrap()
}

#[tokio::test]
async fn echo_heard_in_the_audio_is_removed_before_identification() {
    let (_dir, vault) = test_vault();
    let audio = Arc::new(FakeAudio::new());
    let system = speechlike(30_000, 7);
    // No headphones: the mic hears the speakers 80 ms late, quieter.
    let mic = delayed(&system, 80, 0.3);
    let recording = echo_recording(&vault, &audio, system, mic);

    let identified = identify_without_speech(&vault, &audio, &recording).await;
    // The mic's copy was dropped: only the system segment's text survives.
    assert_eq!(identified.segments.iter().filter(|s| s.text.contains("on Friday")).count(), 1);
}

#[tokio::test]
async fn with_headphones_the_owners_own_words_are_never_taken_for_echo() {
    let (_dir, vault) = test_vault();
    let audio = Arc::new(FakeAudio::new());
    // Nothing of theirs reaches the mic: the owner repeating their words
    // back is the owner talking.
    let recording = echo_recording(&vault, &audio, speechlike(30_000, 7), speechlike(30_000, 99));

    let identified = identify_without_speech(&vault, &audio, &recording).await;
    assert_eq!(identified.segments.iter().filter(|s| s.text.contains("on Friday")).count(), 2);
    assert!(!identified.room);
}

#[tokio::test]
async fn a_meeting_heard_only_on_the_microphone_is_a_room() {
    let (_dir, vault) = test_vault();
    let audio = Arc::new(FakeAudio::new());
    let id = seed_recording(&vault, &audio, 1, 0);
    let mut recording = vault.recording(id).unwrap();
    for (i, text) in [
        "okay so the first thing on the list is the pricing page",
        "I think we can ship it on Friday if the copy is done",
        "the copy is done, design signed off yesterday",
    ]
    .into_iter()
    .enumerate()
    {
        recording.partial.push(TrackSegment {
            track: Track::Mic,
            start_ms: i as u64 * 5_000,
            end_ms: i as u64 * 5_000 + 4_000,
            text: text.into(),
            speaker_hint: None,
            hint_scope: 0,
        });
    }
    vault.save_recording(&recording).unwrap();

    let identified = identify_without_speech(&vault, &audio, &recording).await;
    assert!(identified.room);
    // No voices to tell apart without the speech kit: one label, the
    // owner's, on every line -- and the summary is told so.
    assert_eq!(identified.speakers.len(), 1);
    assert!(matches!(identified.speakers[0].how, Attribution::Owner));
}

#[tokio::test]
async fn the_recognisers_prompt_read_back_never_reaches_the_transcript() {
    let (_dir, vault) = test_vault();
    let audio = Arc::new(FakeAudio::new());
    let id = seed_recording(&vault, &audio, 0, 1);
    let source: Arc<dyn AudioSource> = audio.clone();
    let hints = Hints {
        language: None,
        prompt: "Design sync. With Petra Raman of Example.".into(),
        ..Hints::default()
    };
    for (reply, kept) in
        [("Design sync. With Petra Raman.", false), ("Petra, can you send the deck?", true)]
    {
        let mut recording = vault.recording(id).unwrap();
        recording.partial.clear();
        recording.chunks.iter_mut().for_each(|c| c.transcribed = false);
        recording.stage = Stage::Transcribing;
        vault.save_recording(&recording).unwrap();
        let transcriber = FakeTranscriber {
            limits: Limits { max_bytes: 100_000_000, max_seconds: 3_600 },
            diarises: false,
            reply: reply.into(),
        };
        transcribe_stage(
            &vault,
            &source,
            &transcriber,
            id,
            &hints,
            #[cfg(feature = "speech")]
            None,
        )
        .await
        .unwrap();
        let recording = vault.recording(id).unwrap();
        assert_eq!(!recording.partial.is_empty(), kept, "{reply}");
    }
}

/// Answers every request the same way, and keeps what it was asked.
struct Recorder {
    answer: String,
    asked: Mutex<Vec<(String, String)>>,
}

impl Summariser for Recorder {
    fn ask<'a>(
        &'a self,
        system: &'a str,
        user: &'a str,
    ) -> crate::speech::transcribe::BoxFuture<'a, CommandResult<String>> {
        self.asked.lock().unwrap().push((system.to_string(), user.to_string()));
        let answer = self.answer.clone();
        Box::pin(async move { Ok(answer) })
    }
}

#[tokio::test]
async fn a_note_is_written_by_topic_and_a_missing_section_asked_for_once() {
    let (_dir, vault) = test_vault();
    let audio = Arc::new(FakeAudio::new());
    let id = seed_recording(&vault, &audio, 1, 1);
    let source: Arc<dyn AudioSource> = audio.clone();
    let mut settings = vault.meeting_settings().unwrap();
    settings.vocabulary = vec!["Kubernetes".into()];
    vault.save_meeting_settings(&settings).unwrap();
    let transcriber = FakeTranscriber {
        limits: Limits { max_bytes: 100_000_000, max_seconds: 3_600 },
        diarises: false,
        reply: "we should move the cluster to Kubernetis next week".into(),
    };
    do_transcribe_with(&vault, &source, id, &transcriber).await.unwrap();
    do_identify(&vault, &source, id).await.unwrap();

    // Topics, but no "Next steps": the template's last section is owed.
    let summariser = Recorder {
        answer: "Here are the notes:\n\n## Cluster move\n- Moving to Kubernetes next week\n".into(),
        asked: Mutex::new(Vec::new()),
    };
    let events = Arc::new(crate::events::Silent);
    do_summarise_and_write(&vault, &source, id, &summariser, events.as_ref()).await.unwrap();

    let asked = summariser.asked.lock().unwrap();
    let summary =
        asked.iter().find(|(system, _)| system.contains("writing meeting notes")).unwrap();
    assert!(summary.0.contains("{{topics}}"), "the topic sections are explained");
    assert!(summary.1.contains("## {{topics}}"), "{}", summary.1);
    assert!(summary.1.contains("- Spelling:") && summary.1.contains("Kubernetes"), "{}", summary.1);
    // The transcript was respelled, and goes in as turns.
    assert!(summary.1.contains("move the cluster to Kubernetes next week"), "{}", summary.1);
    let follow_up: Vec<_> = asked.iter().filter(|(_, user)| user.contains("Write only")).collect();
    assert_eq!(follow_up.len(), 1, "asked once for what was missing");
    assert!(follow_up[0].1.contains("## Next steps"));

    let recording = vault.recording(id).unwrap();
    let note = vault.note(recording.note_id.unwrap()).unwrap().body.to_markdown();
    assert!(note.contains("## Cluster move"), "{note}");
    assert!(!note.contains("Here are the notes"), "{note}");
    assert!(!note.contains("{{topics}}"), "{note}");
    // The follow-up wrote nothing usable either: the gap shows.
    assert!(note.contains("## Next steps"), "{note}");
}

/// Keeps every notice it is given.
#[derive(Default)]
struct Notices(Mutex<Vec<crate::events::Notification>>);

impl crate::events::EventSink for Notices {
    fn notify(&self, notification: crate::events::Notification) {
        self.0.lock().unwrap().push(notification);
    }
}

/// What the person wrote down on the panel during the call: the model writing
/// the notes is told it, the note keeps it word for word, last, and the notice
/// that the notes are ready carries what the panel's card needs.
#[tokio::test]
async fn what_the_owner_wrote_down_reaches_the_summary_and_stays_in_the_note() {
    let (_dir, vault) = test_vault();
    let audio = Arc::new(FakeAudio::new());
    let id = seed_recording(&vault, &audio, 1, 1);
    let mut recording = vault.recording(id).unwrap();
    recording.notes =
        vec![jatayu_core::meeting::RecordingNote { at_ms: 180_000, text: "Budget is 40k".into() }];
    vault.save_recording(&recording).unwrap();
    let source: Arc<dyn AudioSource> = audio.clone();
    let transcriber = FakeTranscriber {
        limits: Limits { max_bytes: 100_000_000, max_seconds: 3_600 },
        diarises: false,
        reply: "so we agreed the budget".into(),
    };
    do_transcribe_with(&vault, &source, id, &transcriber).await.unwrap();
    do_identify(&vault, &source, id).await.unwrap();

    let summariser = Recorder {
        answer: "## Budget\n- Agreed at 40k\n\n## Next steps\n- **Unassigned:** book the room\n"
            .into(),
        asked: Mutex::new(Vec::new()),
    };
    let notices = Notices::default();
    do_summarise_and_write(&vault, &source, id, &summariser, &notices).await.unwrap();

    let asked = summariser.asked.lock().unwrap();
    let summary =
        asked.iter().find(|(system, _)| system.contains("writing meeting notes")).unwrap();
    let told = "What the owner wrote down during the meeting:\n- 3 min: Budget is 40k";
    assert!(summary.1.contains(told), "{}", summary.1);

    let recording = vault.recording(id).unwrap();
    assert_eq!(recording.notes.len(), 1, "the recording keeps them past Done");
    let note = vault.note(recording.note_id.unwrap()).unwrap().body.to_markdown();
    let yours = note.find("## Your notes").expect(&note);
    assert!(note[yours..].contains("Budget is 40k"), "{note}");
    assert!(note.find("## Next steps").expect(&note) < yours, "last: {note}");

    let notices = notices.0.lock().unwrap();
    let ready = notices.iter().find(|n| n.title.starts_with("Notes from")).expect("announced");
    assert_eq!(ready.key.as_deref(), Some(format!("meeting:{id}").as_str()));
    match &ready.card {
        Some(crate::events::NoticeCard::MeetingNotes(card)) => {
            assert_eq!(card.recording_id, id.to_string());
            assert_eq!(Some(card.note_id.clone()), recording.note_id.map(|n| n.to_string()));
            assert_eq!(
                card.summary.as_deref(),
                Some("Agreed at 40k\nUnassigned: book the room"),
                "the first lines, without headings or marks"
            );
            assert!(card.proposals.is_empty(), "a step nobody took is nobody's to accept");
        }
        other => panic!("expected the notes' card, got {other:?}"),
    }
}

#[tokio::test]
async fn a_calendars_area_becomes_the_notes_purpose() {
    let (_dir, vault) = test_vault();
    let audio = Arc::new(FakeAudio::new());
    let id = seed_recording(&vault, &audio, 1, 0);
    let mut recording = vault.recording(id).unwrap();
    let calendar_id = recording.event.as_ref().unwrap().calendar_id;
    let mut calendar = jatayu_core::Calendar::subscribed("Work", "https://example.com/w.ics");
    calendar.id = calendar_id;
    let area = jatayu_core::AreaId::new();
    calendar.area_id = Some(area);
    vault.save_calendar(&calendar).unwrap();

    recording.stage = Stage::Summarising;
    vault.save_recording(&recording).unwrap();

    let source: Arc<dyn AudioSource> = audio.clone();
    let events = Arc::new(crate::events::Silent);
    do_summarise_and_write(&vault, &source, id, &FakeSummariser, events.as_ref()).await.unwrap();

    let recording = vault.recording(id).unwrap();
    let note = vault.note(recording.note_id.unwrap()).unwrap();
    assert_eq!(note.purpose, Some(jatayu_core::Purpose::Area { id: area }));
}

/// Answers each of the pipeline's requests the way a model would, and keeps
/// what it was asked.
struct ScriptedSummariser {
    asked: Mutex<Vec<(String, String)>>,
}

impl Summariser for ScriptedSummariser {
    fn ask<'a>(
        &'a self,
        system: &'a str,
        user: &'a str,
    ) -> crate::speech::transcribe::BoxFuture<'a, CommandResult<String>> {
        self.asked.lock().unwrap().push((system.to_string(), user.to_string()));
        let answer = if system.contains("who is speaking") {
            // Odd labels are Petra, even ones Bob, and one guess at a
            // stranger the invite does not have.
            let mut list = Vec::new();
            for n in 1..=24 {
                let name = if n % 2 == 1 { "Petra Raman" } else { "Bob Lee" };
                list.push(format!(
                    r#"{{"label": "Unknown {n}", "name": "{name}", "confidence": "high"}}"#
                ));
            }
            list.push(r#"{"label": "Unknown 3", "name": "Zed", "confidence": "high"}"#.into());
            format!(r#"{{"speakers": [{}]}}"#, list.join(","))
        } else if system.contains("You name meeting notes") {
            "Pricing page slips to May.".to_string()
        } else {
            "## Summary\nThe pricing page moves to May.\n\n## Key points\n- Ready.\n\n\
             ## Decisions\n- May.\n\n## Action items\n| Owner | Action | Due |\n|---|---|---|\n\
             | Petra Raman | Ship it | |\n\n## Open questions\nNothing recorded.\n"
                .to_string()
        };
        Box::pin(async move { Ok(answer) })
    }
}

/// The note that prompted this: five people invited, and the audio split
/// the four on the other end into one voice per thirty-second chunk --
/// twenty-four "Unknown"s. The invite caps how many there can be, the model
/// names them from what was said, and the note comes out titled for what
/// was discussed and tagged as a meeting.
#[tokio::test]
async fn a_five_person_call_split_into_many_voices_comes_back_as_the_people_invited() {
    use jatayu_core::calendar::Attendee;
    use jatayu_core::mail::AttendeeResponse;

    let (_dir, vault) = test_vault();
    let mut settings = vault.meeting_settings().unwrap();
    settings.voiceprints = false;
    vault.save_meeting_settings(&settings).unwrap();

    let guest = |email: &str, name: &str, response| Attendee {
        email: email.into(),
        name: name.into(),
        response: Some(response),
    };
    let mut event = event_with(Vec::new());
    event.guests = vec![
        guest("petra@x.com", "Petra Raman", AttendeeResponse::Accepted),
        guest("bob@x.com", "Bob Lee", AttendeeResponse::Accepted),
        guest("dev@x.com", "Dev Patel", AttendeeResponse::Declined),
        guest("eve@x.com", "", AttendeeResponse::NeedsAction),
    ];
    let mut recording = Recording::new("Design sync", Some(event), vault.meeting_template(None).id);
    recording.stage = Stage::Summarising;
    for chunk in 0..12u32 {
        let at = u64::from(chunk) * 30_000;
        for (i, hint) in ["A", "B"].into_iter().enumerate() {
            recording.partial.push(TrackSegment {
                track: Track::System,
                start_ms: at + i as u64 * 10_000,
                end_ms: at + i as u64 * 10_000 + 5_000,
                text: format!("point {chunk}{hint} about the pricing page"),
                speaker_hint: Some(hint.into()),
                hint_scope: chunk,
            });
        }
        recording.partial.push(TrackSegment {
            track: Track::Mic,
            start_ms: at + 22_000,
            end_ms: at + 25_000,
            text: format!("my own reply {chunk}"),
            speaker_hint: None,
            hint_scope: chunk,
        });
    }
    vault.save_recording(&recording).unwrap();

    let audio = Arc::new(FakeAudio::new());
    let source: Arc<dyn AudioSource> = audio.clone();
    let summariser = ScriptedSummariser { asked: Mutex::new(Vec::new()) };
    let events = Arc::new(crate::events::Silent);
    do_summarise_and_write(&vault, &source, recording.id, &summariser, events.as_ref())
        .await
        .unwrap();

    let recording = vault.recording(recording.id).unwrap();
    let note_id = recording.note_id.unwrap();
    let transcript = vault.transcript_for_note(note_id).unwrap().unwrap();
    let labels: Vec<&str> = transcript.speakers.iter().map(|s| s.label.as_str()).collect();
    assert_eq!(labels, vec!["You", "Petra Raman", "Bob Lee"], "{:#?}", transcript.speakers);

    let asked = summariser.asked.lock().unwrap();
    let resolve = &asked.iter().find(|(system, _)| system.contains("who is speaking")).unwrap().1;
    assert!(resolve.contains("- Dev Patel (declined)"), "{resolve}");
    assert!(resolve.contains("- Eve (no answer)"), "{resolve}");
    assert!(resolve.contains("Unknown 24"), "the model reads the voices as the audio split them");
    let summary =
        &asked.iter().find(|(system, _)| system.contains("writing meeting notes")).unwrap().1;
    assert!(summary.contains("- Dev Patel -- declined; not heard"), "{summary}");
    assert!(!summary.contains("Unknown"), "{summary}");

    let note = vault.note(note_id).unwrap();
    assert_eq!(note.title, "Design sync: Pricing page slips to May");
    assert_eq!(note.tags, vec!["meeting".to_string()]);
    let body = note.body.to_markdown();
    assert!(body.contains("**Spoke:** Petra Raman, Bob Lee, You"), "{body}");
    assert!(body.contains("**Also invited:** Dev Patel (declined), Eve (no answer)"), "{body}");
    assert_eq!(body.matches("Petra Raman").count(), 2, "spoke once, owns one action: {body}");
}

/// Without local speech, everybody on the other end is one undifferentiated
/// voice, "Others", and stays that through the naming pass.
#[cfg(not(feature = "speech"))]
#[tokio::test]
async fn without_local_speech_the_other_end_stays_others() {
    let (_dir, vault) = test_vault();
    let mut recording = Recording::new(
        "Design sync",
        Some(event_with(vec!["Petra Raman <petra@x.com>", "Bob Lee <bob@x.com>"])),
        vault.meeting_template(None).id,
    );
    recording.stage = Stage::Summarising;
    recording.partial.push(TrackSegment {
        track: Track::System,
        start_ms: 0,
        end_ms: 5_000,
        text: "words".into(),
        speaker_hint: None,
        hint_scope: 0,
    });
    vault.save_recording(&recording).unwrap();

    let audio = Arc::new(FakeAudio::new());
    let source: Arc<dyn AudioSource> = audio.clone();
    let events = Arc::new(crate::events::Silent);
    do_summarise_and_write(&vault, &source, recording.id, &FakeSummariser, events.as_ref())
        .await
        .unwrap();
    let recording = vault.recording(recording.id).unwrap();
    let transcript = vault.transcript_for_note(recording.note_id.unwrap()).unwrap().unwrap();
    let labels: Vec<&str> = transcript.speakers.iter().map(|s| s.label.as_str()).collect();
    assert_eq!(labels, vec!["Others"]);
}

/// A meeting that repeats is tagged with its name -- the earlier notes too,
/// once the second one shows it is a series -- but a second recording of
/// the same occurrence is not a series.
#[tokio::test]
async fn a_repeating_meeting_tags_every_note_with_its_name() {
    let (_dir, vault) = test_vault();
    let event = event_with(vec!["Petra Raman <petra@x.com>"]);

    let first_note = jatayu_core::Note::written("Design sync", "earlier");
    vault.save_note(&first_note, None).unwrap();
    let mut first =
        Recording::new("Design sync", Some(event.clone()), vault.meeting_template(None).id);
    first.stage = Stage::Done;
    first.note_id = Some(first_note.id);
    vault.save_recording(&first).unwrap();

    let write = |start: &str| {
        let mut e = event.clone();
        e.start = start.parse().unwrap();
        let mut r = Recording::new("Design sync", Some(e), vault.meeting_template(None).id);
        r.stage = Stage::Summarising;
        r.partial.push(TrackSegment {
            track: Track::Mic,
            start_ms: 0,
            end_ms: 1_000,
            text: "hello".into(),
            speaker_hint: None,
            hint_scope: 0,
        });
        vault.save_recording(&r).unwrap();
        r.id
    };
    let audio = Arc::new(FakeAudio::new());
    let source: Arc<dyn AudioSource> = audio.clone();
    let events = Arc::new(crate::events::Silent);

    // The same occurrence again: not a series.
    let again = write("2026-09-16T14:00:00Z");
    do_summarise_and_write(&vault, &source, again, &FakeSummariser, events.as_ref()).await.unwrap();
    let note = vault.note(vault.recording(again).unwrap().note_id.unwrap()).unwrap();
    assert_eq!(note.tags, vec!["meeting".to_string()]);
    assert!(vault.note(first_note.id).unwrap().tags.is_empty());

    // A week later: a series, and the first week's note is tagged too.
    let next = write("2026-09-23T14:00:00Z");
    do_summarise_and_write(&vault, &source, next, &FakeSummariser, events.as_ref()).await.unwrap();
    let note = vault.note(vault.recording(next).unwrap().note_id.unwrap()).unwrap();
    assert_eq!(note.tags, vec!["meeting".to_string(), "design-sync".to_string()]);
    assert_eq!(vault.note(first_note.id).unwrap().tags, vec!["design-sync".to_string()]);
}

/// When the model cannot help, the voices still never outnumber the invite.
#[tokio::test]
async fn without_the_model_too_many_voices_fold_into_others() {
    let (_dir, vault) = test_vault();
    let mut recording = Recording::new(
        "Design sync",
        Some(event_with(vec!["Petra Raman <petra@x.com>", "Bob Lee <bob@x.com>"])),
        vault.meeting_template(None).id,
    );
    recording.stage = Stage::Summarising;
    for chunk in 0..6u32 {
        recording.partial.push(TrackSegment {
            track: Track::System,
            start_ms: u64::from(chunk) * 30_000,
            end_ms: u64::from(chunk) * 30_000 + 5_000,
            text: format!("words {chunk}"),
            speaker_hint: Some("A".into()),
            hint_scope: chunk,
        });
    }
    vault.save_recording(&recording).unwrap();

    let audio = Arc::new(FakeAudio::new());
    let source: Arc<dyn AudioSource> = audio.clone();
    let events = Arc::new(crate::events::Silent);
    do_summarise_and_write(&vault, &source, recording.id, &FakeSummariser, events.as_ref())
        .await
        .unwrap();
    let recording = vault.recording(recording.id).unwrap();
    let transcript = vault.transcript_for_note(recording.note_id.unwrap()).unwrap().unwrap();
    let labels: Vec<&str> = transcript.speakers.iter().map(|s| s.label.as_str()).collect();
    assert_eq!(labels, vec!["Others"], "{:#?}", transcript.speakers);
}

/// Wraps [`transcribe_stage`] the way [`do_transcribe`] does, minus the
/// settings lookup -- tests hand it a fake transcriber directly rather
/// than building one from `MeetingSettings::transcriber`.
async fn do_transcribe_with(
    vault: &Arc<Vault>,
    source: &Arc<dyn AudioSource>,
    id: RecordingId,
    transcriber: &dyn Transcriber,
) -> CommandResult<()> {
    let hints = Hints::default();
    transcribe_stage(
        vault,
        source,
        transcriber,
        id,
        &hints,
        #[cfg(feature = "speech")]
        None,
    )
    .await?;
    let vault = vault.clone();
    blocking(move || {
        crate::meeting::spool::mutate_recording(&vault, id, |recording| {
            recording.stage = Stage::Identifying;
            recording.updated_at = Timestamp::now();
            Ok(())
        })
    })
    .await
    .map(|_| ())
}

// ---- transient vs permanent errors, and the bounded retry -------------

/// Fails its first `fails_left` calls with `code`, then succeeds -- for
/// proving [`retry_transient`] keeps going through a transient error and
/// stops the moment it clears.
struct FlakyTranscriber {
    code: &'static str,
    fails_left: AtomicU32,
    calls: AtomicU32,
}

impl Transcriber for FlakyTranscriber {
    fn limits(&self) -> Limits {
        Limits { max_bytes: 100_000_000, max_seconds: 3_600 }
    }
    fn diarises(&self) -> bool {
        false
    }
    fn transcribe<'a>(
        &'a self,
        chunk: &'a SpeechChunk,
        _hints: &'a Hints,
    ) -> crate::speech::transcribe::BoxFuture<'a, CommandResult<Vec<RawSegment>>> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        let duration = chunk.duration_ms();
        Box::pin(async move {
            let mut remaining = self.fails_left.load(Ordering::SeqCst);
            while remaining > 0 {
                match self.fails_left.compare_exchange(
                    remaining,
                    remaining - 1,
                    Ordering::SeqCst,
                    Ordering::SeqCst,
                ) {
                    Ok(_) => return Err(CommandError::new(self.code, "not yet")),
                    Err(seen) => remaining = seen,
                }
            }
            Ok(vec![RawSegment {
                start_ms: 0,
                end_ms: duration,
                text: "hi".into(),
                speaker_hint: None,
                no_speech_prob: None,
                avg_logprob: None,
            }])
        })
    }
}

/// Always fails with `code` -- for proving a permanent error is never
/// retried, and that a transient one which never clears still gives up
/// once its budget is spent rather than retrying for ever.
struct AlwaysFails {
    code: &'static str,
    calls: AtomicU32,
}

impl Transcriber for AlwaysFails {
    fn limits(&self) -> Limits {
        Limits { max_bytes: 100_000_000, max_seconds: 3_600 }
    }
    fn diarises(&self) -> bool {
        false
    }
    fn transcribe<'a>(
        &'a self,
        _chunk: &'a SpeechChunk,
        _hints: &'a Hints,
    ) -> crate::speech::transcribe::BoxFuture<'a, CommandResult<Vec<RawSegment>>> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        Box::pin(async move { Err(CommandError::new(self.code, "still no")) })
    }
}

#[tokio::test]
async fn a_transient_error_is_retried_until_it_clears() {
    let (_dir, vault) = test_vault();
    let audio = Arc::new(FakeAudio::new());
    let id = seed_recording(&vault, &audio, 1, 0);
    let source: Arc<dyn AudioSource> = audio.clone();
    let transcriber = FlakyTranscriber {
        code: codes::NETWORK,
        fails_left: AtomicU32::new(2),
        calls: AtomicU32::new(0),
    };

    let result = retry_transient_from(
        || do_transcribe_with(&vault, &source, id, &transcriber),
        Duration::from_millis(1),
    )
    .await;

    assert!(result.is_ok(), "{result:?}");
    assert_eq!(
        transcriber.calls.load(Ordering::SeqCst),
        3,
        "two transient failures, then a third attempt that succeeded"
    );
    let recording = vault.recording(id).unwrap();
    assert_eq!(
        recording.stage,
        Stage::Identifying,
        "the stage still advanced once retried through"
    );
}

#[tokio::test]
async fn a_permanent_error_is_never_retried() {
    let (_dir, vault) = test_vault();
    let audio = Arc::new(FakeAudio::new());
    let id = seed_recording(&vault, &audio, 1, 0);
    let source: Arc<dyn AudioSource> = audio.clone();
    let transcriber = AlwaysFails { code: codes::FORBIDDEN, calls: AtomicU32::new(0) };

    let result = retry_transient_from(
        || do_transcribe_with(&vault, &source, id, &transcriber),
        Duration::from_millis(1),
    )
    .await;

    let err = result.unwrap_err();
    assert_eq!(err.code, codes::FORBIDDEN);
    assert_eq!(
        transcriber.calls.load(Ordering::SeqCst),
        1,
        "a permanent error must fail on the very first attempt, never retried"
    );
}

#[tokio::test]
async fn a_transient_error_that_never_clears_still_gives_up_eventually() {
    let (_dir, vault) = test_vault();
    let audio = Arc::new(FakeAudio::new());
    let id = seed_recording(&vault, &audio, 1, 0);
    let source: Arc<dyn AudioSource> = audio.clone();
    let transcriber = AlwaysFails { code: codes::NETWORK, calls: AtomicU32::new(0) };

    let result = retry_transient_from(
        || do_transcribe_with(&vault, &source, id, &transcriber),
        Duration::from_millis(1),
    )
    .await;

    let err = result.unwrap_err();
    assert_eq!(err.code, codes::NETWORK);
    assert_eq!(
        transcriber.calls.load(Ordering::SeqCst),
        TRANSIENT_RETRIES,
        "bounded: a transient error that never clears must not be retried for ever"
    );
}

// ---- the same classification against a real transcriber over HTTP -----

async fn spawn_flaky_server(
    fail_times: usize,
    status: axum::http::StatusCode,
) -> (String, Arc<AtomicU32>) {
    let calls = Arc::new(AtomicU32::new(0));
    let calls_for_route = calls.clone();
    let app = axum::Router::new().route(
        "/audio/transcriptions",
        axum::routing::post(move |_body: axum::body::Bytes| {
            let calls = calls_for_route.clone();
            async move {
                use axum::response::IntoResponse;
                let n = calls.fetch_add(1, Ordering::SeqCst) as usize;
                if n < fail_times {
                    (status, "server trouble").into_response()
                } else {
                    axum::Json(serde_json::json!({"text": "hello from the fake server"}))
                        .into_response()
                }
            }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.ok();
    });
    (format!("http://{addr}"), calls)
}

/// The same retry this module promises, proven against the real
/// [`build_transcriber`]/`do_transcribe` path rather than a fake
/// `Transcriber` -- a 500 is exactly what `OpenAiTranscriber::status_error`
/// classifies as [`codes::NETWORK`], so this is what a real, flaky
/// compatible server looks like from here.
#[tokio::test]
async fn a_real_transcribers_500_is_retried_and_the_recording_is_never_failed() {
    let (_dir, vault) = test_vault();
    let audio = Arc::new(FakeAudio::new());
    let id = seed_recording(&vault, &audio, 1, 0);
    test_hooks::skip_vad(id);
    let (base, calls) = spawn_flaky_server(2, axum::http::StatusCode::INTERNAL_SERVER_ERROR).await;
    use_speech(&vault, TranscriberConfig::Compatible { base_url: base, model: "whisper-1".into() });
    let source: Arc<dyn AudioSource> = audio.clone();

    let result =
        retry_transient_from(|| do_transcribe(&vault, &source, id), Duration::from_millis(1)).await;

    assert!(result.is_ok(), "{result:?}");
    assert_eq!(calls.load(Ordering::SeqCst), 3, "two 500s, then a third request that succeeded");
    let recording = vault.recording(id).unwrap();
    assert_eq!(recording.stage, Stage::Identifying);
}

/// The permanent half of the same proof: a 401 is
/// `OpenAiTranscriber::status_error`'s [`codes::FORBIDDEN`], and must
/// cost exactly one request.
#[tokio::test]
async fn a_real_transcribers_401_is_never_retried() {
    let (_dir, vault) = test_vault();
    let audio = Arc::new(FakeAudio::new());
    let id = seed_recording(&vault, &audio, 1, 0);
    test_hooks::skip_vad(id);
    let (base, calls) = spawn_flaky_server(usize::MAX, axum::http::StatusCode::UNAUTHORIZED).await;
    use_speech(&vault, TranscriberConfig::Compatible { base_url: base, model: "whisper-1".into() });
    let source: Arc<dyn AudioSource> = audio.clone();

    let result =
        retry_transient_from(|| do_transcribe(&vault, &source, id), Duration::from_millis(1)).await;

    let err = result.unwrap_err();
    assert_eq!(err.code, codes::FORBIDDEN);
    assert_eq!(calls.load(Ordering::SeqCst), 1);
}

// ---- early transcription while a call is still live --------------------

/// A local, immediate fake server -- `spawn_flaky_server(0, ..)` always
/// succeeds, standing in for a healthy remote transcriber that early
/// transcription talks to while a call is still going.
async fn spawn_ok_server() -> String {
    spawn_flaky_server(0, axum::http::StatusCode::OK).await.0
}

/// The regression this finding is about: before `run_recording`'s
/// `Stage::Recording` arm ran early transcription, a chunk closed
/// mid-call was never transcribed until the call ended -- see
/// `chunk_closed`'s own doc. Proven against [`transcribe_pending`], the
/// shared engine [`transcribe_live`] calls once its own check has passed:
/// every base URL reachable from inside a test is loopback, which that check
/// leaves for the end of the call, so `transcribe_live` itself is exercised
/// separately, by `a_model_on_this_computer_transcribes_live_only_with_cores_to_spare`
/// and `early_transcription_does_nothing_without_a_speech_model` below and by
/// the supervisor-race test.
#[tokio::test]
async fn early_transcription_marks_chunks_transcribed_without_advancing_the_stage() {
    let (_dir, vault) = test_vault();
    let audio = Arc::new(FakeAudio::new());
    let id = seed_recording(&vault, &audio, 1, 0);
    test_hooks::skip_vad(id);
    // `seed_recording` leaves the row at `Stage::Transcribing`; put it
    // back to `Stage::Recording`, the state a still-live call is
    // actually in when `chunk_closed` fires.
    let mut recording = vault.recording(id).unwrap();
    recording.stage = Stage::Recording;
    vault.save_recording(&recording).unwrap();

    let base = spawn_ok_server().await;
    use_speech(&vault, TranscriberConfig::Compatible { base_url: base, model: "whisper-1".into() });
    let source: Arc<dyn AudioSource> = audio.clone();

    transcribe_pending(&vault, &source, id).await.unwrap();

    let recording = vault.recording(id).unwrap();
    assert_eq!(recording.stage, Stage::Recording, "the call is still live; nothing advances it");
    assert!(
        recording.chunks.iter().all(|c| c.transcribed),
        "the closed chunk was transcribed early"
    );
    assert!(!recording.partial.is_empty(), "the early transcript text was saved");
}

/// The other half of `chunk_closed`'s own gate: our own speech model
/// transcribes while the call is going only where there are physical cores to
/// spare for it, and only in a build that can run it. A server on loopback
/// waits for the end of the call, whatever the machine.
#[test]
fn a_model_on_this_computer_transcribes_live_only_with_cores_to_spare() {
    use jatayu_core::speech::SpeechConfig;
    let ours = SpeechConfig::new(TranscriberConfig::Local {
        model: jatayu_core::meeting::LocalModel::ParakeetV3,
    });
    let loopback = SpeechConfig::new(TranscriberConfig::Compatible {
        base_url: "http://127.0.0.1:8080/v1".into(),
        model: "whisper".into(),
    });
    let elsewhere = SpeechConfig::new(TranscriberConfig::Compatible {
        base_url: "https://speech.example.com/v1".into(),
        model: "whisper-1".into(),
    });

    assert!(live_for(Some(&ours), 12, true), "a desktop with cores to spare");
    assert!(!live_for(Some(&ours), 4, true), "a four-core laptop waits for the end of the call");
    assert!(!live_for(Some(&ours), 12, false), "a build that cannot run it");
    assert!(!live_for(Some(&loopback), 64, true), "a server here sets its own pace");
    assert!(live_for(Some(&elsewhere), 1, false), "elsewhere costs this computer nothing");
    assert!(!live_for(None, 12, true), "no speech model, nothing early");
}

/// `transcribe_live` asks again rather than trusting whoever enqueued it: with
/// no speech model chosen any more, it does nothing.
#[tokio::test]
async fn early_transcription_does_nothing_without_a_speech_model() {
    let (_dir, vault) = test_vault();
    let audio = Arc::new(FakeAudio::new());
    let id = seed_recording(&vault, &audio, 1, 0);
    let mut recording = vault.recording(id).unwrap();
    recording.stage = Stage::Recording;
    vault.save_recording(&recording).unwrap();
    let mut models = vault.model_settings().unwrap();
    models.speech = None;
    vault.save_model_settings(&models).unwrap();
    let source: Arc<dyn AudioSource> = audio.clone();

    transcribe_live(&vault, &source, id).await.unwrap();

    let recording = vault.recording(id).unwrap();
    assert!(recording.chunks.iter().all(|c| !c.transcribed), "nothing was asked to transcribe");
}

// ---- the supervisor race: `finish` landing while an early attempt is --
// ---- still mid-flight ---------------------------------------------------

/// The same shape [`enqueue`] gives the supervisor, with `summariser`
/// injected directly instead of built from `vault.agent_settings()` --
/// this test's own seam for driving the real `Supervisor::ensure`/
/// `chunk_closed`/`finish` wiring (and the race
/// `supervisor::Entry::rerun_requested` closes) all the way to
/// `Stage::Done` without a real assistant answering. Everything else is
/// exactly what `enqueue` itself does.
fn enqueue_test(
    svc: &Arc<Service>,
    vault: Arc<Vault>,
    source: Arc<dyn AudioSource>,
    id: RecordingId,
    summariser: Arc<dyn Summariser>,
) {
    let events = svc.events();
    svc.supervisor().ensure(task_key(id), move |_stop| {
        let vault = vault.clone();
        let source = source.clone();
        let summariser = summariser.clone();
        let events = events.clone();
        Box::pin(async move {
            match run_recording(vault, source, id, Some(summariser), events).await {
                Ok(()) => Ok(Outcome::Done),
                Err(e) => {
                    Err(Box::new(std::io::Error::other(e.message)) as crate::supervisor::TaskError)
                }
            }
        }) as crate::supervisor::TaskFuture
    });
}

/// Poll `f` against real wall-clock time rather than a virtual one --
/// this test drives real scheduling (and a real TCP round trip over
/// loopback), which a paused clock cannot stand in for.
async fn settle_real(f: impl Fn() -> bool) {
    for _ in 0..500 {
        if f() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert!(f(), "did not settle");
}

/// The regression finding 2 is about: `chunk_closed` enqueues the
/// pipeline for a still-live recording; that early attempt reaches
/// `Stage::Recording`'s early transcription and is genuinely still
/// running -- parked on `test_hooks`'s gate, standing in for the network
/// call a remote transcriber would actually be mid-flight on -- the
/// instant `finish` lands, simulated here by flipping the stage and
/// calling `enqueue` again exactly as `spool::finish` itself does.
/// Before `Entry::rerun_requested` existed, the supervisor's own
/// idempotency check silently dropped that second `enqueue`, and the
/// recording sat in `Stage::Transcribing` for good (until an unrelated
/// unlock's `recover` swept it up). Now it reaches `Stage::Done` here,
/// in the same attempt, once the gate is released.
#[tokio::test]
async fn finish_landing_while_the_early_attempt_is_still_running_still_reaches_done() {
    // Built directly, rather than through `test_vault`, so the vault is
    // owned by a real `Service` from the start -- this test needs
    // `svc.supervisor()`, which `test_vault`'s bare `Arc<Vault>` has no
    // way to reach.
    let _dir = tempfile::tempdir().unwrap();
    let cfg = jatayu_core::VaultConfig {
        password: Some("correct horse battery".into()),
        kdf: jatayu_core::crypto::KdfParams::insecure_fast(),
        ..Default::default()
    };
    let vault = jatayu_vault::create(_dir.path(), cfg).unwrap();
    let svc = Arc::new(Service::new());
    let vault = svc.set(vault);

    let audio = Arc::new(FakeAudio::new());
    let id = seed_recording(&vault, &audio, 1, 0);
    let mut recording = vault.recording(id).unwrap();
    recording.stage = Stage::Recording;
    vault.save_recording(&recording).unwrap();

    // A real, immediate fake server: `transcribe_live` will not reach it (a
    // server on loopback waits for the end of the call -- see
    // `drivers::transcribes_live`), but `do_transcribe` will, for real, once
    // the recording is woken back up at `Stage::Transcribing` below.
    let base = spawn_ok_server().await;
    use_speech(&vault, TranscriberConfig::Compatible { base_url: base, model: "whisper-1".into() });

    let source: Arc<dyn AudioSource> = audio.clone();
    let gate = test_hooks::arm(id);

    // Stands in for `chunk_closed`'s own `enqueue`: the call is still
    // live, so this attempt reaches `Stage::Recording`'s early
    // transcription and, immediately after, parks on the gate.
    enqueue_test(&svc, vault.clone(), source.clone(), id, Arc::new(FakeSummariser));
    settle_real(|| gate.reached()).await;

    // Stands in for `spool::finish`: the call has now genuinely ended,
    // while the early attempt above is still parked, its own `handle`
    // still registered with the supervisor.
    crate::meeting::spool::mutate_recording(&vault, id, |r| {
        r.stage = Stage::Transcribing;
        r.ended_at = Some(Timestamp::now());
        Ok(())
    })
    .unwrap();
    enqueue_test(&svc, vault.clone(), source.clone(), id, Arc::new(FakeSummariser));

    // Let the parked attempt notice it has been asked to run again
    // rather than simply retiring.
    gate.release();

    settle_real(|| matches!(vault.recording(id).map(|r| r.stage), Ok(Stage::Done))).await;
    let recording = vault.recording(id).unwrap();
    assert_eq!(recording.stage, Stage::Done);
    assert!(recording.note_id.is_some());
}

// ---- the draft note, and a meeting put back together ---------------------

/// Keeps every change and every notice, so a test can say what was announced
/// and in which order.
#[derive(Default)]
struct Seen {
    changes: Mutex<Vec<String>>,
    notices: Mutex<Vec<crate::events::Notification>>,
}

impl Seen {
    fn changes(&self) -> Vec<String> {
        self.changes.lock().unwrap().clone()
    }

    fn count(&self, what: &str) -> usize {
        self.changes().iter().filter(|c| c.starts_with(what)).count()
    }
}

impl crate::events::EventSink for Seen {
    fn notify(&self, notification: crate::events::Notification) {
        self.notices.lock().unwrap().push(notification);
    }

    fn changed(&self, change: crate::events::Change) {
        self.changes.lock().unwrap().push(format!(
            "{:?}/{:?}/{}",
            change.kind,
            change.op,
            change.id.unwrap_or_default()
        ));
    }
}

/// Run the whole pipeline over `id` with `summariser`.
async fn run_all(
    vault: &Arc<Vault>,
    audio: &Arc<FakeAudio>,
    id: RecordingId,
    summariser: Arc<dyn Summariser>,
    seen: &Arc<Seen>,
) -> CommandResult<()> {
    let source: Arc<dyn AudioSource> = audio.clone();
    let events: Arc<dyn crate::events::EventSink> = seen.clone();
    run_recording(vault.clone(), source, id, Some(summariser), events).await
}

/// The person types into the note: their text added at the end, and a title
/// of their own, saved the way the editor saves.
fn edit_note(vault: &Vault, note_id: jatayu_core::NoteId, title: &str, added: &str) {
    let mut note = vault.note(note_id).unwrap();
    let read = note.updated_at;
    note.title = title.into();
    note.body =
        jatayu_core::RichDoc::from_markdown(&format!("{}\n\n{added}", note.body.to_markdown()));
    note.updated_at = Timestamp::now();
    vault.save_note(&note, Some(read)).unwrap();
}

#[tokio::test]
async fn a_draft_appears_the_moment_the_call_ends_and_is_made_once() {
    let (_dir, vault) = test_vault();
    let audio = Arc::new(FakeAudio::new());
    let id = seed_identifying(&vault, &audio);
    let seen = Seen::default();

    super::draft::ensure_draft(&vault, id, &seen).await.unwrap();

    let recording = vault.recording(id).unwrap();
    assert_eq!(recording.stage, Stage::Identifying, "the pipeline has not moved on");
    let note_id = recording.note_id.expect("the note exists while the work is still to do");
    let note = vault.note(note_id).unwrap();
    let body = note.body.to_markdown();
    assert_eq!(note.title, "Design sync");
    assert_eq!(note.tags, vec!["meeting".to_string()]);
    assert!(body.contains("**When:**"), "{body}");
    assert!(super::draft::has_marker(&body), "{body}");
    assert_eq!(recording.note_written_at, Some(note.updated_at));

    let transcript = vault.transcript_for_note(note_id).unwrap().expect("and its transcript");
    let lines = transcript.as_lines();
    assert!(lines.contains("You: hello there"), "{lines}");
    assert!(lines.contains("Others: the launch is in May"), "{lines}");

    assert_eq!(seen.count("Note/Created"), 1);
    assert_eq!(seen.count("Transcript/Updated"), 1);
    assert_eq!(seen.count("Recording/Updated"), 1);

    // Asked again, nothing is made a second time.
    super::draft::ensure_draft(&vault, id, &seen).await.unwrap();
    assert_eq!(vault.recording(id).unwrap().note_id, Some(note_id));
    assert_eq!(seen.count("Note/Created"), 1);
    assert_eq!(vault.transcript_for_note(note_id).unwrap().unwrap().id, transcript.id);
}

#[tokio::test]
async fn the_final_write_fills_in_the_same_note_and_keeps_its_one_transcript() {
    let (_dir, vault) = test_vault();
    let audio = Arc::new(FakeAudio::new());
    let id = seed_identifying(&vault, &audio);
    let seen = Arc::new(Seen::default());

    super::draft::ensure_draft(&vault, id, seen.as_ref()).await.unwrap();
    let draft = vault.recording(id).unwrap().note_id.unwrap();
    let draft_transcript = vault.transcript_for_note(draft).unwrap().unwrap().id;

    run_all(&vault, &audio, id, Arc::new(FakeSummariser), &seen).await.unwrap();

    let recording = vault.recording(id).unwrap();
    assert_eq!(recording.stage, Stage::Done);
    assert_eq!(recording.note_id, Some(draft), "the draft was filled in, not replaced");
    let note = vault.note(draft).unwrap();
    let body = note.body.to_markdown();
    assert!(body.contains("## Summary"), "{body}");
    assert!(!super::draft::has_marker(&body), "{body}");
    assert_eq!(recording.note_written_at, Some(note.updated_at));
    let transcript = vault.transcript_for_note(draft).unwrap().unwrap();
    assert_eq!(transcript.id, draft_transcript, "one transcript to the note");
    assert!(!transcript.speakers.is_empty());

    assert_eq!(seen.count("Note/Created"), 1, "{:?}", seen.changes());
    assert!(seen.count("Note/Updated") >= 1, "{:?}", seen.changes());
    let notices = seen.notices.lock().unwrap();
    let ready = notices.iter().filter(|n| n.title.starts_with("Notes from")).count();
    assert_eq!(ready, 1);
}

#[tokio::test]
async fn a_draft_the_person_wrote_in_keeps_their_title_and_their_words() {
    let (_dir, vault) = test_vault();
    let audio = Arc::new(FakeAudio::new());
    let id = seed_identifying(&vault, &audio);
    let seen = Arc::new(Seen::default());
    super::draft::ensure_draft(&vault, id, seen.as_ref()).await.unwrap();
    let draft = vault.recording(id).unwrap().note_id.unwrap();
    edit_note(&vault, draft, "My own title", "Ask Petra about the launch date");
    let spoken = vault.recording(id).unwrap().partial;

    run_all(&vault, &audio, id, Arc::new(FakeSummariser), &seen).await.unwrap();

    let note = vault.note(draft).unwrap();
    let body = note.body.to_markdown();
    assert_eq!(note.title, "My own title");
    assert!(body.contains("Ask Petra about the launch date"), "{body}");
    assert!(!super::draft::has_marker(&body), "{body}");
    let summary = body.find("## Summary").expect(&body);
    let rule = body.find("\n---\n").expect(&body);
    let theirs = body.find("Ask Petra").unwrap();
    assert!(summary < rule && rule < theirs, "summary, a rule, then their text: {body}");
    assert_eq!(vault.recording(id).unwrap().note_id, Some(draft));

    // Written a second time -- a transient error sends the stage round again
    // -- nothing is added, and nothing of theirs is lost.
    let source: Arc<dyn AudioSource> = audio.clone();
    let mut recording = vault.recording(id).unwrap();
    recording.stage = Stage::Summarising;
    recording.partial = spoken;
    vault.save_recording(&recording).unwrap();
    do_summarise_and_write(&vault, &source, id, &FakeSummariser, seen.as_ref()).await.unwrap();
    let again = vault.note(draft).unwrap().body.to_markdown();
    assert_eq!(again.matches("## Summary").count(), 1, "{again}");
    assert_eq!(again.matches("Ask Petra about the launch date").count(), 1, "{again}");
}

#[tokio::test]
async fn a_note_deleted_while_the_summary_was_written_is_made_again() {
    let (_dir, vault) = test_vault();
    let audio = Arc::new(FakeAudio::new());
    let id = seed_identifying(&vault, &audio);
    let seen = Arc::new(Seen::default());
    super::draft::ensure_draft(&vault, id, seen.as_ref()).await.unwrap();
    let draft = vault.recording(id).unwrap().note_id.unwrap();
    vault.delete_note(draft).unwrap();
    // The recording is still at Identifying: a draft's pointer goes with it
    // at any stage, not only at Done.
    let after = vault.recording(id).unwrap();
    assert_eq!(after.stage, Stage::Identifying);
    assert_eq!(after.note_id, None, "the pointer went with it");
    assert_eq!(after.note_written_at, None);

    run_all(&vault, &audio, id, Arc::new(FakeSummariser), &seen).await.unwrap();

    let recording = vault.recording(id).unwrap();
    let note_id = recording.note_id.expect("a note was written");
    assert_ne!(note_id, draft);
    assert!(vault.note(note_id).unwrap().body.to_markdown().contains("## Summary"));
    assert!(vault.transcript_for_note(note_id).unwrap().is_some());
}

#[tokio::test]
async fn a_failure_leaves_the_draft_saying_so_in_place_of_the_marker() {
    let (_dir, vault) = test_vault();
    let audio = Arc::new(FakeAudio::new());
    let id = seed_identifying(&vault, &audio);
    let seen = Arc::new(Seen::default());

    let err = run_all(&vault, &audio, id, Arc::new(FailingSummariser), &seen).await.unwrap_err();
    assert!(!err.message.is_empty());

    let recording = vault.recording(id).unwrap();
    assert!(matches!(recording.stage, Stage::Failed { .. }), "{:?}", recording.stage);
    let note_id = recording.note_id.expect("the draft is kept");
    let note = vault.note(note_id).unwrap();
    let body = note.body.to_markdown();
    assert!(body.contains("The summary could not be written:"), "{body}");
    assert!(body.contains("Retry it from the recording"), "{body}");
    assert!(!super::draft::has_marker(&body), "{body}");
    assert_eq!(recording.note_written_at, Some(note.updated_at), "still the pipeline's own");
    let transcript = vault.transcript_for_note(note_id).unwrap().expect("the transcript stays");
    assert!(transcript.as_lines().contains("the launch is in May"));
    assert!(!recording.partial.is_empty(), "a retry still has what it needs");

    // A retry puts the marker back and fills the same note in.
    crate::meeting::spool::mutate_recording(&vault, id, |r| {
        r.stage = Stage::Summarising;
        Ok(())
    })
    .unwrap();
    run_all(&vault, &audio, id, Arc::new(FakeSummariser), &seen).await.unwrap();
    let recording = vault.recording(id).unwrap();
    assert_eq!(recording.stage, Stage::Done);
    assert_eq!(recording.note_id, Some(note_id));
    let body = vault.note(note_id).unwrap().body.to_markdown();
    assert!(body.contains("## Summary") && !body.contains("could not be written"), "{body}");
}

#[tokio::test]
async fn a_failure_never_touches_a_note_the_person_has_written_in() {
    let (_dir, vault) = test_vault();
    let audio = Arc::new(FakeAudio::new());
    let id = seed_identifying(&vault, &audio);
    let seen = Seen::default();
    super::draft::ensure_draft(&vault, id, &seen).await.unwrap();
    let note_id = vault.recording(id).unwrap().note_id.unwrap();
    edit_note(&vault, note_id, "Mine", "A thought of mine");
    let before = vault.note(note_id).unwrap();

    let e = CommandError::new(codes::AGENT, "the assistant is not usable");
    fail(&vault, id, Stage::Summarising, &e, &seen).await.unwrap();

    assert_eq!(vault.note(note_id).unwrap(), before);
}

#[tokio::test]
async fn the_assistant_being_off_still_leaves_the_draft_and_its_transcript() {
    let (_dir, vault) = test_vault();
    let audio = Arc::new(FakeAudio::new());
    let id = seed_identifying(&vault, &audio);
    let source: Arc<dyn AudioSource> = audio.clone();
    let events: Arc<dyn crate::events::EventSink> = Arc::new(crate::events::Silent);

    let err = run_recording(vault.clone(), source, id, None, events).await.unwrap_err();
    assert_eq!(err.code, codes::AGENT);

    let note_id = vault.recording(id).unwrap().note_id.expect("a draft was written");
    let body = vault.note(note_id).unwrap().body.to_markdown();
    assert!(body.contains("the assistant is not configured"), "{body}");
    assert!(vault.transcript_for_note(note_id).unwrap().is_some());
}

#[tokio::test]
async fn a_step_given_to_nobody_who_was_there_is_unassigned() {
    let (_dir, vault) = test_vault();
    let audio = Arc::new(FakeAudio::new());
    let id = seed_identifying(&vault, &audio);
    let seen = Arc::new(Seen::default());
    let summariser = Arc::new(Recorder {
        answer: "## Next steps\n- **Zed Zane:** book the room\n- **Petra:** send the deck\n".into(),
        asked: Mutex::new(Vec::new()),
    });

    run_all(&vault, &audio, id, summariser, &seen).await.unwrap();

    let note_id = vault.recording(id).unwrap().note_id.unwrap();
    let body = vault.note(note_id).unwrap().body.to_markdown();
    assert!(
        body.contains("Unassigned: book the room") || body.contains("**Unassigned:**"),
        "{body}"
    );
    assert!(!body.contains("Zed Zane"), "{body}");
    assert!(body.contains("Petra"), "an invitee keeps their step: {body}");
}

/// Two recordings of one meeting: the second, `later_by` after the first
/// began, carries it on.
fn seed_rejoin(vault: &Vault, audio: &FakeAudio, later_by: Duration) -> (RecordingId, RecordingId) {
    let first = seed_identifying(vault, audio);
    let second = seed_identifying(vault, audio);
    let started = vault.recording(first).unwrap().started_at;
    crate::meeting::spool::mutate_recording(vault, second, |r| {
        r.started_at = started + later_by;
        r.continues = Some(first);
        r.partial[0].text = "sorry my microphone died".into();
        Ok(())
    })
    .unwrap();
    (first, second)
}

#[tokio::test]
async fn a_rejoin_waits_for_the_part_before_it_and_then_writes_into_its_note() {
    let (_dir, vault) = test_vault();
    let audio = Arc::new(FakeAudio::new());
    let (first, second) = seed_rejoin(&vault, &audio, Duration::from_secs(20 * 60));
    let seen = Arc::new(Seen::default());

    // The later part reaches its summary first, and waits: the earlier one
    // is still at work.
    run_all(&vault, &audio, second, Arc::new(FakeSummariser), &seen).await.unwrap();
    let waiting = vault.recording(second).unwrap();
    assert_eq!(waiting.stage, Stage::Summarising, "parked, not done");
    assert!(waiting.note_id.is_some(), "it has its draft meanwhile");
    assert_eq!(super::combine::followers_of(&vault, first), vec![second]);
    assert!(super::combine::followers_of(&vault, second).is_empty());
    let own_draft = waiting.note_id.unwrap();

    run_all(&vault, &audio, first, Arc::new(FakeSummariser), &seen).await.unwrap();
    assert_eq!(vault.recording(first).unwrap().stage, Stage::Done);
    // The earlier part's note is the meeting's; the later one is still owed.
    assert_eq!(vault.recording(second).unwrap().stage, Stage::Summarising);

    run_all(&vault, &audio, second, Arc::new(FakeSummariser), &seen).await.unwrap();

    let first = vault.recording(first).unwrap();
    let second = vault.recording(second).unwrap();
    assert_eq!(second.stage, Stage::Done);
    assert_eq!(second.note_id, first.note_id, "one meeting, one note");
    let note_id = first.note_id.unwrap();
    assert!(vault.note(own_draft).is_err() || own_draft == note_id, "the spare draft is gone");
    let body = vault.note(note_id).unwrap().body.to_markdown();
    assert!(body.contains("## Summary") && !super::draft::has_marker(&body), "{body}");

    let transcript = vault.transcript_for_note(note_id).unwrap().unwrap();
    let lines = transcript.as_lines();
    assert!(lines.contains("hello there"), "{lines}");
    assert!(lines.contains("sorry my microphone died"), "both parts: {lines}");
    // The draft put the later part in, and the final write did too: once.
    let once = |t: &jatayu_core::meeting::Transcript, text: &str| {
        t.segments.iter().filter(|s| s.text.contains(text)).count()
    };
    assert_eq!(once(&transcript, "sorry my microphone died"), 1, "{lines}");
    assert_eq!(once(&transcript, "hello there"), 1, "{lines}");
    // The later part is on the same clock, twenty minutes in.
    let late = transcript.segments.iter().find(|s| s.text.contains("microphone died")).unwrap();
    assert!(late.start_ms >= 20 * 60_000, "{}", late.start_ms);
    assert_eq!(
        transcript.speakers.iter().filter(|s| matches!(s.how, Attribution::Owner)).count(),
        1,
        "the owner is one speaker across the parts: {:?}",
        transcript.speakers
    );
    assert_eq!(second.note_written_at, vault.note(note_id).unwrap().updated_at.into());
}

#[tokio::test]
async fn running_a_rejoins_final_write_again_does_not_double_its_words() {
    let (_dir, vault) = test_vault();
    let audio = Arc::new(FakeAudio::new());
    let (first, second) = seed_rejoin(&vault, &audio, Duration::from_secs(20 * 60));
    let seen = Arc::new(Seen::default());
    let partial = vault.recording(second).unwrap().partial;

    run_all(&vault, &audio, second, Arc::new(FakeSummariser), &seen).await.unwrap();
    run_all(&vault, &audio, first, Arc::new(FakeSummariser), &seen).await.unwrap();
    run_all(&vault, &audio, second, Arc::new(FakeSummariser), &seen).await.unwrap();
    let note_id = vault.recording(second).unwrap().note_id.unwrap();
    let before = vault.transcript_for_note(note_id).unwrap().unwrap().segments.len();

    // A transient failure ran the stage round again: the later part is owed
    // its summary once more.
    crate::meeting::spool::mutate_recording(&vault, second, |r| {
        r.stage = Stage::Summarising;
        r.partial = partial.clone();
        Ok(())
    })
    .unwrap();
    run_all(&vault, &audio, second, Arc::new(FakeSummariser), &seen).await.unwrap();

    let transcript = vault.transcript_for_note(note_id).unwrap().unwrap();
    assert_eq!(transcript.segments.len(), before, "{}", transcript.as_lines());
    let heard = transcript.segments.iter().filter(|s| s.text.contains("microphone died")).count();
    assert_eq!(heard, 1);
}

fn blank_part(id: RecordingId) -> jatayu_core::meeting::Transcript {
    let now = Timestamp::now();
    jatayu_core::meeting::Transcript {
        id: jatayu_core::id::TranscriptId::new(),
        note_id: jatayu_core::NoteId::new(),
        recording_id: Some(id),
        language: None,
        backend: String::new(),
        speakers: Vec::new(),
        segments: Vec::new(),
        room: false,
        created_at: now,
        updated_at: now,
    }
}

#[tokio::test]
async fn a_pipeline_racing_a_discard_does_not_bring_the_note_back() {
    let (_dir, vault) = test_vault();
    let audio = Arc::new(FakeAudio::new());
    let id = seed_identifying(&vault, &audio);
    let fill = super::draft::Fill {
        title: "T".into(),
        body: "## Summary\n\nx".into(),
        tags: Vec::new(),
        purpose: None,
    };
    let before = vault.all_notes().unwrap().len();
    vault.delete_recording(id).unwrap();

    let Err(err) = super::draft::commit(&vault, id, None, &fill, blank_part(id)) else {
        panic!("the note was written for a recording that is gone");
    };
    assert_eq!(err.code, codes::NOT_FOUND);
    assert_eq!(vault.all_notes().unwrap().len(), before, "no note was made");
}

#[tokio::test]
async fn a_rejoin_after_a_failed_part_takes_its_words_and_finishes_it() {
    let (_dir, vault) = test_vault();
    let audio = Arc::new(FakeAudio::new());
    let (first, second) = seed_rejoin(&vault, &audio, Duration::from_secs(5 * 60));
    let seen = Arc::new(Seen::default());

    let err = run_all(&vault, &audio, first, Arc::new(FailingSummariser), &seen).await.unwrap_err();
    assert!(!err.message.is_empty());
    assert!(matches!(vault.recording(first).unwrap().stage, Stage::Failed { .. }));

    run_all(&vault, &audio, second, Arc::new(FakeSummariser), &seen).await.unwrap();

    let first = vault.recording(first).unwrap();
    let second = vault.recording(second).unwrap();
    assert_eq!(second.stage, Stage::Done);
    assert_eq!(first.stage, Stage::Done, "its words are in the note now");
    assert_eq!(first.note_id, second.note_id);
    assert!(first.partial.is_empty() && first.chunks.is_empty());
    assert!(audio.removed.lock().unwrap().contains(&first.id));
    let body = vault.note(second.note_id.unwrap()).unwrap().body.to_markdown();
    assert!(body.contains("## Summary") && !body.contains("could not be written"), "{body}");
}

#[tokio::test]
async fn a_rejoin_whose_earlier_note_was_deleted_is_written_up_alone() {
    let (_dir, vault) = test_vault();
    let audio = Arc::new(FakeAudio::new());
    let (first, second) = seed_rejoin(&vault, &audio, Duration::from_secs(5 * 60));
    let seen = Arc::new(Seen::default());
    run_all(&vault, &audio, first, Arc::new(FakeSummariser), &seen).await.unwrap();
    let gone = vault.recording(first).unwrap().note_id.unwrap();
    vault.delete_note(gone).unwrap();

    run_all(&vault, &audio, second, Arc::new(FakeSummariser), &seen).await.unwrap();

    let second = vault.recording(second).unwrap();
    assert_eq!(second.stage, Stage::Done);
    let note_id = second.note_id.expect("a note of its own");
    assert_ne!(note_id, gone);
    let lines = vault.transcript_for_note(note_id).unwrap().unwrap().as_lines();
    assert!(
        lines.contains("sorry my microphone died") && !lines.contains("hello there"),
        "{lines}"
    );
}

#[tokio::test]
async fn a_draft_the_person_wrote_in_is_not_folded_into_the_earlier_note() {
    let (_dir, vault) = test_vault();
    let audio = Arc::new(FakeAudio::new());
    let (first, second) = seed_rejoin(&vault, &audio, Duration::from_secs(5 * 60));
    let seen = Arc::new(Seen::default());
    run_all(&vault, &audio, first, Arc::new(FakeSummariser), &seen).await.unwrap();
    // The later part made a draft of its own before it was known to carry
    // on the earlier one; the person wrote in it.
    crate::meeting::spool::mutate_recording(&vault, second, |r| {
        r.continues = None;
        Ok(())
    })
    .unwrap();
    super::draft::ensure_draft(&vault, second, seen.as_ref()).await.unwrap();
    let own = vault.recording(second).unwrap().note_id.unwrap();
    edit_note(&vault, own, "Mine", "My own paragraph");
    crate::meeting::spool::mutate_recording(&vault, second, |r| {
        r.continues = Some(first);
        Ok(())
    })
    .unwrap();

    run_all(&vault, &audio, second, Arc::new(FakeSummariser), &seen).await.unwrap();

    let second = vault.recording(second).unwrap();
    assert_eq!(second.continues, None, "it stands alone now");
    assert_eq!(second.note_id, Some(own));
    assert_ne!(second.note_id, vault.recording(first).unwrap().note_id);
    assert!(vault.note(own).unwrap().body.to_markdown().contains("My own paragraph"));
}

#[tokio::test]
async fn a_rejoin_settles_a_failed_earlier_part_even_with_audio_never_transcribed() {
    let (_dir, vault) = test_vault();
    let audio = Arc::new(FakeAudio::new());
    let (first, second) = seed_rejoin(&vault, &audio, Duration::from_secs(5 * 60));
    let seen = Arc::new(Seen::default());
    run_all(&vault, &audio, first, Arc::new(FailingSummariser), &seen).await.unwrap_err();
    crate::meeting::spool::mutate_recording(&vault, first, |r| {
        r.chunks.push(meta(Track::System, 99, 0, 1_000));
        Ok(())
    })
    .unwrap();

    run_all(&vault, &audio, second, Arc::new(FakeSummariser), &seen).await.unwrap();

    let first = vault.recording(first).unwrap();
    assert_eq!(first.stage, Stage::Done, "no banner with a Retry that always errors");
    assert!(first.chunks.is_empty() && first.partial.is_empty());
    assert!(audio.removed.lock().unwrap().contains(&first.id));
}

#[tokio::test]
async fn releasing_a_later_part_takes_its_lines_and_marker_out_of_the_earlier_ones_note() {
    let (_dir, vault) = test_vault();
    let audio = Arc::new(FakeAudio::new());
    let (first, second) = seed_rejoin(&vault, &audio, Duration::from_secs(20 * 60));
    let seen = Arc::new(Seen::default());
    run_all(&vault, &audio, first, Arc::new(FakeSummariser), &seen).await.unwrap();
    let note_id = vault.recording(first).unwrap().note_id.unwrap();
    let finished = vault.note(note_id).unwrap().body.to_markdown();
    assert!(!super::draft::has_marker(&finished), "{finished}");

    // The later part is drafted into the finished note, marker and all.
    super::draft::ensure_draft(&vault, second, seen.as_ref()).await.unwrap();
    let adopted = vault.recording(second).unwrap();
    assert_eq!(adopted.note_id, Some(note_id));
    assert!(super::draft::has_marker(&vault.note(note_id).unwrap().body.to_markdown()));
    let lines = vault.transcript_for_note(note_id).unwrap().unwrap().as_lines();
    assert!(lines.contains("sorry my microphone died"), "{lines}");

    let changes = super::draft::release_note(&vault, &adopted).unwrap();

    let body = vault.note(note_id).unwrap().body.to_markdown();
    assert!(!super::draft::has_marker(&body), "{body}");
    assert!(body.contains("## Summary"), "{body}");
    let lines = vault.transcript_for_note(note_id).unwrap().unwrap().as_lines();
    assert!(!lines.contains("sorry my microphone died"), "{lines}");
    assert!(lines.contains("hello there"), "{lines}");
    assert!(changes.iter().any(|c| matches!(c.kind, crate::events::Kind::Note)), "{changes:?}");
    assert!(
        changes.iter().any(|c| matches!(c.kind, crate::events::Kind::Transcript)),
        "{changes:?}"
    );
    // The earlier part still sees the note as the pipeline's own.
    let note = vault.note(note_id).unwrap();
    assert_eq!(vault.recording(first).unwrap().note_written_at, Some(note.updated_at));
}

// ---- calls back to back: was the later one the earlier carried on? --------

/// What the later call's words say, kept after the earlier's: neutral words
/// that settle nothing on their own, so the verdict is the model's or a rule's.
const NEUTRAL_BEFORE: &str = "so that is the budget for the quarter";
const NEUTRAL_AFTER: &str = "and the budget for the next quarter";

/// Answers every request with `answer`, and counts what it was asked.
struct Answers {
    answer: &'static str,
    asked: AtomicU32,
}

impl Answers {
    fn new(answer: &'static str) -> Self {
        Self { answer, asked: AtomicU32::new(0) }
    }

    fn asked(&self) -> u32 {
        self.asked.load(Ordering::SeqCst)
    }
}

impl Summariser for Answers {
    fn ask<'a>(
        &'a self,
        _system: &'a str,
        _user: &'a str,
    ) -> crate::speech::transcribe::BoxFuture<'a, CommandResult<String>> {
        self.asked.fetch_add(1, Ordering::SeqCst);
        let answer = self.answer;
        Box::pin(async move { Ok(answer.to_string()) })
    }
}

/// Says SAME to the question whether a call carried on the one before, and
/// writes notes for everything else.
struct SameThenNotes;

impl Summariser for SameThenNotes {
    fn ask<'a>(
        &'a self,
        system: &'a str,
        user: &'a str,
    ) -> crate::speech::transcribe::BoxFuture<'a, CommandResult<String>> {
        if system.contains("SAME") && system.contains("NEW") {
            return Box::pin(async move { Ok("SAME".to_string()) });
        }
        FakeSummariser.ask(system, user)
    }
}

fn said(text: &str) -> TrackSegment {
    TrackSegment {
        track: Track::System,
        start_ms: 100,
        end_ms: 1_900,
        text: text.into(),
        speaker_hint: None,
        hint_scope: 0,
    }
}

/// A shared calendar meeting: 14:30 to 15:00 on a fixed day.
fn shared_meeting(start: &str, join_url: &str) -> EventRef {
    let mut event = event_with(vec![]);
    event.calendar_id = jatayu_core::CalendarId::new();
    event.uid = "shared".into();
    event.title = "Design sync".into();
    event.start = start.parse().unwrap();
    event.end = event.start + Duration::from_secs(30 * 60);
    event.join_url = join_url.into();
    event
}

/// Two calls, both with their words in and neither on a meeting: the first
/// 14:00 to 14:20 on a fixed day, the second begun half a minute after it
/// ended and following it, as the shell begins one it cannot judge.
fn seed_follow(
    vault: &Vault,
    audio: &FakeAudio,
    apps: (Option<&str>, Option<&str>),
    words: (&str, &str),
) -> (RecordingId, RecordingId) {
    let first = seed_identifying(vault, audio);
    let second = seed_identifying(vault, audio);
    let began: Timestamp = "2026-09-16T14:00:00Z".parse().unwrap();
    let ended = began + Duration::from_secs(20 * 60);
    crate::meeting::spool::mutate_recording(vault, first, |r| {
        r.event = None;
        r.title = "Call".into();
        r.started_at = began;
        r.ended_at = Some(ended);
        r.app = apps.0.map(str::to_string);
        r.partial = vec![said(words.0)];
        Ok(())
    })
    .unwrap();
    crate::meeting::spool::mutate_recording(vault, second, |r| {
        r.event = None;
        r.title = "Call".into();
        r.started_at = ended + Duration::from_secs(30);
        r.ended_at = Some(ended + Duration::from_secs(10 * 60));
        r.app = apps.1.map(str::to_string);
        r.follows = Some(first);
        r.partial = vec![said(words.1)];
        Ok(())
    })
    .unwrap();
    (first, second)
}

async fn settle(vault: &Arc<Vault>, summariser: Option<&dyn Summariser>, id: RecordingId) {
    super::follow::settle_follow(vault, summariser, &Seen::default(), id).await.unwrap();
}

#[tokio::test]
async fn goodbyes_and_then_hellos_are_two_calls_and_nobody_is_asked() {
    let (_dir, vault) = test_vault();
    let audio = FakeAudio::new();
    let (first, second) = seed_follow(
        &vault,
        &audio,
        (None, None),
        ("okay that is everything thanks everyone bye", "hi hello how are you doing today"),
    );
    let model = Answers::new("SAME");

    settle(&vault, Some(&model), second).await;

    let later = vault.recording(second).unwrap();
    assert_eq!(later.apart_from, Some(first));
    assert_eq!(later.continues, None);
    assert_eq!(later.follows, Some(first), "kept as the history of where it began");
    assert_eq!(model.asked(), 0);
}

#[tokio::test]
async fn calls_on_different_applications_are_two_calls_and_nobody_is_asked() {
    let (_dir, vault) = test_vault();
    let audio = FakeAudio::new();
    let (first, second) = seed_follow(
        &vault,
        &audio,
        (Some("Slack"), Some("zoom.us")),
        (NEUTRAL_BEFORE, NEUTRAL_AFTER),
    );
    let model = Answers::new("SAME");

    settle(&vault, Some(&model), second).await;

    assert_eq!(vault.recording(second).unwrap().apart_from, Some(first));
    assert_eq!(model.asked(), 0);
}

#[tokio::test]
async fn the_model_saying_same_puts_the_later_call_on_the_earlier_ones_note() {
    let (_dir, vault) = test_vault();
    let audio = FakeAudio::new();
    let (first, second) = seed_follow(
        &vault,
        &audio,
        (None, None),
        (NEUTRAL_BEFORE, "sorry my microphone died where were we"),
    );
    crate::meeting::spool::mutate_recording(&vault, first, |r| {
        r.title = "Weekly with Bob".into();
        Ok(())
    })
    .unwrap();
    let model = Answers::new("SAME");

    settle(&vault, Some(&model), second).await;

    let later = vault.recording(second).unwrap();
    assert_eq!(later.continues, Some(first));
    assert_eq!(later.apart_from, None);
    assert_eq!(later.title, "Weekly with Bob", "a made-up title gives way to the call's own");
    assert_eq!(model.asked(), 1);
}

#[tokio::test]
async fn the_model_saying_new_keeps_the_later_call_apart() {
    let (_dir, vault) = test_vault();
    let audio = FakeAudio::new();
    let (first, second) =
        seed_follow(&vault, &audio, (None, None), (NEUTRAL_BEFORE, NEUTRAL_AFTER));
    let model = Answers::new("NEW");

    settle(&vault, Some(&model), second).await;

    let later = vault.recording(second).unwrap();
    assert_eq!((later.continues, later.apart_from), (None, Some(first)));
}

#[tokio::test]
async fn a_model_that_fails_still_leaves_the_call_settled_one_way_or_the_other() {
    let (_dir, vault) = test_vault();
    let audio = FakeAudio::new();
    let (_first, second) =
        seed_follow(&vault, &audio, (None, None), (NEUTRAL_BEFORE, NEUTRAL_AFTER));

    settle(&vault, Some(&FailingSummariser), second).await;
    let later = vault.recording(second).unwrap();
    assert!(later.continues.is_some() ^ later.apart_from.is_some(), "the rule decided");

    // No model at all is the same.
    let (_first, second) =
        seed_follow(&vault, &audio, (None, None), (NEUTRAL_BEFORE, NEUTRAL_AFTER));
    settle(&vault, None, second).await;
    let later = vault.recording(second).unwrap();
    assert!(later.continues.is_some() ^ later.apart_from.is_some());
}

#[tokio::test]
async fn a_note_kept_apart_by_the_person_first_is_left_alone() {
    let (_dir, vault) = test_vault();
    let audio = FakeAudio::new();
    let (first, second) =
        seed_follow(&vault, &audio, (None, None), (NEUTRAL_BEFORE, NEUTRAL_AFTER));
    // "Separate note", pressed while the call was on.
    crate::meeting::spool::mutate_recording(&vault, second, |r| {
        r.apart_from = Some(first);
        Ok(())
    })
    .unwrap();
    let model = Answers::new("SAME");

    settle(&vault, Some(&model), second).await;

    let later = vault.recording(second).unwrap();
    assert_eq!((later.continues, later.apart_from), (None, Some(first)));
    assert_eq!(model.asked(), 0);
}

#[tokio::test]
async fn a_followed_call_that_has_been_deleted_leaves_the_later_one_alone() {
    let (_dir, vault) = test_vault();
    let audio = FakeAudio::new();
    let (_first, second) =
        seed_follow(&vault, &audio, (None, None), (NEUTRAL_BEFORE, NEUTRAL_AFTER));
    crate::meeting::spool::mutate_recording(&vault, second, |r| {
        r.follows = Some(RecordingId::new());
        Ok(())
    })
    .unwrap();
    let model = Answers::new("SAME");

    settle(&vault, Some(&model), second).await;

    let later = vault.recording(second).unwrap();
    assert_eq!((later.continues, later.apart_from), (None, None));
    assert_eq!(model.asked(), 0);
}

/// Both calls were filed under one meeting. The one begun at the meeting's
/// time keeps it when the other was held before; the other is not on it.
#[tokio::test]
async fn a_new_call_that_began_at_the_meetings_time_keeps_it_and_the_earlier_one_gives_it_up() {
    let (_dir, vault) = test_vault();
    let audio = FakeAudio::new();
    let (first, second) = seed_follow(
        &vault,
        &audio,
        (None, None),
        ("okay that is everything thanks everyone bye", "hi hello how are you doing today"),
    );
    // The call at 14:00 was a huddle; the meeting is at 14:20.
    let meeting = shared_meeting("2026-09-16T14:20:00Z", "");
    for id in [first, second] {
        crate::meeting::spool::mutate_recording(&vault, id, |r| {
            r.event = Some(meeting.clone());
            r.title = meeting.title.clone();
            Ok(())
        })
        .unwrap();
    }

    settle(&vault, None, second).await;

    let (a, b) = (vault.recording(first).unwrap(), vault.recording(second).unwrap());
    assert_eq!(b.apart_from, Some(first));
    assert!(b.event.is_some(), "the later call is the meeting");
    assert!(a.event.is_none(), "the earlier was a call of its own");
    assert!(a.link_checked, "so linking does not put it straight back");
    assert_eq!(a.title, "Recording");
}

#[tokio::test]
async fn a_new_call_begun_after_the_meeting_was_on_gives_it_up_to_the_earlier_one() {
    let (_dir, vault) = test_vault();
    let audio = FakeAudio::new();
    let (first, second) = seed_follow(
        &vault,
        &audio,
        (None, None),
        ("okay that is everything thanks everyone bye", "hi hello how are you doing today"),
    );
    // The meeting began with the first call, which ran on past it.
    let meeting = shared_meeting("2026-09-16T14:00:00Z", "");
    for id in [first, second] {
        crate::meeting::spool::mutate_recording(&vault, id, |r| {
            r.event = Some(meeting.clone());
            r.title = meeting.title.clone();
            Ok(())
        })
        .unwrap();
    }

    settle(&vault, None, second).await;

    let (a, b) = (vault.recording(first).unwrap(), vault.recording(second).unwrap());
    assert!(a.event.is_some());
    assert!(b.event.is_none());
    assert!(!b.link_checked, "linking looks again, for the meeting it was");
    assert_eq!(b.title, "Recording");
    assert_eq!(b.apart_from, Some(first));
}

#[tokio::test]
async fn a_finished_earlier_note_stays_under_a_meeting_it_gave_up() {
    let (_dir, vault) = test_vault();
    let audio = FakeAudio::new();
    let (first, second) = seed_follow(
        &vault,
        &audio,
        (None, None),
        ("okay that is everything thanks everyone bye", "hi hello how are you doing today"),
    );
    let meeting = shared_meeting("2026-09-16T14:20:00Z", "");
    for id in [first, second] {
        crate::meeting::spool::mutate_recording(&vault, id, |r| {
            r.event = Some(meeting.clone());
            Ok(())
        })
        .unwrap();
    }
    crate::meeting::spool::mutate_recording(&vault, first, |r| {
        r.stage = Stage::Done;
        Ok(())
    })
    .unwrap();

    settle(&vault, None, second).await;

    assert!(vault.recording(first).unwrap().event.is_some(), "final: both are filed under it");
    assert!(vault.recording(second).unwrap().event.is_some());
}

/// Who keeps a shared meeting, by what each call was before the time.
#[test]
fn the_application_that_cannot_be_the_meeting_gives_it_up() {
    let zoom = shared_meeting("2026-09-16T14:00:00Z", "https://acme.zoom.us/j/123456789");
    let call = |app: &str, started: &str| {
        let mut r = Recording::new("Call", None, jatayu_core::TemplateId::new());
        r.app = Some(app.into());
        r.started_at = started.parse().unwrap();
        r
    };
    // A Slack huddle at 13:56, the Zoom meeting at 14:00: the Zoom call keeps it,
    // though both began inside the five minutes before.
    let huddle = call("Slack", "2026-09-16T13:56:00Z");
    let meeting = call("zoom.us", "2026-09-16T14:00:00Z");
    assert!(super::follow::keeps_meeting(&huddle, &meeting, &zoom));
    // And the other way about: the Zoom call first, then a huddle.
    let huddle = call("Slack", "2026-09-16T14:20:00Z");
    let meeting = call("zoom.us", "2026-09-16T13:58:00Z");
    assert!(!super::follow::keeps_meeting(&meeting, &huddle, &zoom));
}

/// The whole of it through the pipeline: a call that said it carried on the
/// one before is written into that one's note, once the earlier is done.
#[tokio::test]
async fn a_call_found_to_be_the_one_before_carried_on_ends_in_its_note() {
    let (_dir, vault) = test_vault();
    let audio = Arc::new(FakeAudio::new());
    let (first, second) = seed_follow(
        &vault,
        &audio,
        (None, None),
        (NEUTRAL_BEFORE, "sorry my microphone died where were we"),
    );
    let seen = Arc::new(Seen::default());

    run_all(&vault, &audio, second, Arc::new(SameThenNotes), &seen).await.unwrap();
    let waiting = vault.recording(second).unwrap();
    assert_eq!(waiting.continues, Some(first));
    assert_eq!(waiting.stage, Stage::Summarising, "parked until the earlier part is written");

    run_all(&vault, &audio, first, Arc::new(SameThenNotes), &seen).await.unwrap();
    run_all(&vault, &audio, second, Arc::new(SameThenNotes), &seen).await.unwrap();

    let first = vault.recording(first).unwrap();
    let second = vault.recording(second).unwrap();
    assert_eq!(second.stage, Stage::Done);
    assert_eq!(second.note_id, first.note_id, "one call, one note");
    let transcript = vault.transcript_for_note(first.note_id.unwrap()).unwrap().unwrap();
    assert!(transcript.as_lines().contains("sorry my microphone died"));
}
