//! What the server and an engine worker say to each other.
//!
//! Length-prefixed binary frames, each a small JSON header and a raw payload.
//! Audio never passes through JSON: a clip is the payload, as little-endian
//! `i16` (or `f32` where an operation says so), written with `to_le_bytes`
//! and read back with `from_le_bytes` -- never reinterpreted in place, so the
//! two ends agree on any machine.
//!
//! ```text
//! frame := len:u32le | kind:u8 | id:u64le | hlen:u32le | header[hlen] | payload[...]
//! len   := 1 + 8 + 4 + hlen + payload_len        (the bytes after `len` itself)
//! ```
//!
//! A frame over [`MAX_FRAME`] is refused by the reader and the connection is
//! counted as failed: a corrupt length must not make either end allocate
//! gigabytes.
//!
//! Model names go over the wire as the types the rest of the crate already
//! serialises ([`LocalModel`], [`LocalVoice`]) or, where it has no `serde`
//! form ([`jatayu_core::llm::LocalDecisionModel`]), as its `id()`. The
//! mirrors [`WireExpected`], [`WireOption`] and [`WireChoice`] stand in for
//! types that are not `Serialize`.
//!
//! Nothing in here is a secret: the worker is never given a key, a vault, a
//! password or a path to a vault. See `docs/plans/multi-user.md`.

use super::Kind;
use jatayu_core::documents::DocFormat;
use jatayu_core::meeting::LocalModel;
use jatayu_core::speech::LocalVoice;
use jatayu_core::speech::words::Expected;
use serde::{Deserialize, Serialize};
use std::io::{self, Read, Write};
use std::path::PathBuf;

/// The protocol both ends speak. The server and its worker are one binary,
/// so a mismatch cannot happen in practice; the hello still checks, so a
/// stray old worker is refused in a sentence rather than misread.
pub const VERSION: u16 = 1;

/// The largest frame either end will read or write: 320 MiB. The engines'
/// frames are a minute or so of 16 kHz audio at most; the size is for a
/// document sent to the parse worker, which may be up to
/// `documents::parse::MAX_DOCUMENT_BYTES` (256 MiB), with room over for the
/// parsed text coming back. It is still a bound: a corrupt length makes
/// neither end allocate more than this.
pub const MAX_FRAME: usize = 320 * 1024 * 1024;

/// Bytes of a frame after `len` that are not header or payload: kind, id and
/// header length.
const FIXED: usize = 1 + 8 + 4;

/// What a frame is for.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameKind {
    /// Server to worker, first: [`Hello`].
    Hello = 1,
    /// Worker to server: [`HelloOk`].
    HelloOk = 2,
    /// Server to worker: a [`Req`], and a payload.
    Request = 3,
    /// Worker to server: the request with this id has begun to run, not just
    /// been read. A crash after this is the request's own suspect.
    Started = 4,
    /// Worker to server: a [`ReplyHeader`], and a payload.
    Reply = 5,
    /// Server to worker: stop the request with this id if it has not begun.
    Cancel = 6,
    /// Worker to server, every second: a [`Pulse`].
    Pulse = 7,
    /// Worker to server, when it changes and every few seconds: a
    /// [`super::status::Status`].
    Status = 8,
    /// Either way: this end is going away.
    Bye = 9,
}

impl FrameKind {
    pub fn from_u8(byte: u8) -> Option<Self> {
        Some(match byte {
            1 => Self::Hello,
            2 => Self::HelloOk,
            3 => Self::Request,
            4 => Self::Started,
            5 => Self::Reply,
            6 => Self::Cancel,
            7 => Self::Pulse,
            8 => Self::Status,
            9 => Self::Bye,
            _ => return None,
        })
    }
}

/// One message on the socket.
#[derive(Debug, Clone, PartialEq)]
pub struct Frame {
    pub kind: FrameKind,
    /// Which request this belongs to; `0` for a frame that is about none. A
    /// request sent with id `0` is not answered.
    pub id: u64,
    /// UTF-8 JSON.
    pub header: Vec<u8>,
    pub payload: Vec<u8>,
}

impl Frame {
    /// A frame whose header is `header` as JSON. A header that cannot be
    /// written (none of ours can) goes out as `{}`.
    pub fn json<T: Serialize>(kind: FrameKind, id: u64, header: &T, payload: Vec<u8>) -> Self {
        let header = serde_json::to_vec(header).unwrap_or_else(|_| b"{}".to_vec());
        Self { kind, id, header, payload }
    }

    /// An empty-headed frame: [`FrameKind::Bye`], [`FrameKind::Cancel`].
    pub fn bare(kind: FrameKind, id: u64) -> Self {
        Self { kind, id, header: b"{}".to_vec(), payload: Vec::new() }
    }

    /// The header read as `T`.
    pub fn header_as<T: serde::de::DeserializeOwned>(&self) -> Result<T, serde_json::Error> {
        serde_json::from_slice(&self.header)
    }
}

/// Write `frame` as one `write_all` of one buffer, so two threads that share a
/// socket behind a lock never interleave half a frame.
pub fn write_frame<W: Write>(w: &mut W, frame: &Frame) -> io::Result<()> {
    let len = FIXED + frame.header.len() + frame.payload.len();
    if len > MAX_FRAME {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "frame larger than the limit"));
    }
    let mut out = Vec::with_capacity(4 + len);
    out.extend_from_slice(&(len as u32).to_le_bytes());
    out.push(frame.kind as u8);
    out.extend_from_slice(&frame.id.to_le_bytes());
    out.extend_from_slice(&(frame.header.len() as u32).to_le_bytes());
    out.extend_from_slice(&frame.header);
    out.extend_from_slice(&frame.payload);
    w.write_all(&out)?;
    w.flush()
}

/// Read one frame. Refuses a length over [`MAX_FRAME`] or under the fixed
/// part, a header longer than the frame, and a kind it does not know -- before
/// allocating for any of them.
pub fn read_frame<R: Read>(r: &mut R) -> io::Result<Frame> {
    let bad = |what: &str| io::Error::new(io::ErrorKind::InvalidData, what.to_string());
    let mut head = [0u8; 4 + FIXED];
    r.read_exact(&mut head)?;
    let len = u32::from_le_bytes([head[0], head[1], head[2], head[3]]) as usize;
    let kind = head[4];
    let mut id = [0u8; 8];
    id.copy_from_slice(&head[5..13]);
    let id = u64::from_le_bytes(id);
    let hlen = u32::from_le_bytes([head[13], head[14], head[15], head[16]]) as usize;
    if !(FIXED..=MAX_FRAME).contains(&len) {
        return Err(bad("frame length out of range"));
    }
    if hlen > len - FIXED {
        return Err(bad("frame header longer than the frame"));
    }
    let kind = FrameKind::from_u8(kind).ok_or_else(|| bad("unknown frame kind"))?;
    let mut header = vec![0u8; hlen];
    r.read_exact(&mut header)?;
    let mut payload = vec![0u8; len - FIXED - hlen];
    r.read_exact(&mut payload)?;
    Ok(Frame { kind, id, header, payload })
}

// ---------------------------------------------------------------------------
// Audio payloads
// ---------------------------------------------------------------------------

/// `samples` as little-endian bytes.
pub fn i16s_to_bytes(samples: &[i16]) -> Vec<u8> {
    let mut out = Vec::with_capacity(samples.len() * 2);
    for s in samples {
        out.extend_from_slice(&s.to_le_bytes());
    }
    out
}

/// Little-endian bytes as samples; `None` for an odd number of bytes.
pub fn bytes_to_i16s(bytes: &[u8]) -> Option<Vec<i16>> {
    if !bytes.len().is_multiple_of(2) {
        return None;
    }
    Some(bytes.as_chunks::<2>().0.iter().map(|b| i16::from_le_bytes([b[0], b[1]])).collect())
}

/// `values` as little-endian bytes.
pub fn f32s_to_bytes(values: &[f32]) -> Vec<u8> {
    let mut out = Vec::with_capacity(values.len() * 4);
    for v in values {
        out.extend_from_slice(&v.to_le_bytes());
    }
    out
}

/// Little-endian bytes as floats; `None` when the length is not a multiple of
/// four.
pub fn bytes_to_f32s(bytes: &[u8]) -> Option<Vec<f32>> {
    if !bytes.len().is_multiple_of(4) {
        return None;
    }
    Some(
        bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
            .collect(),
    )
}

// ---------------------------------------------------------------------------
// Handshake and housekeeping
// ---------------------------------------------------------------------------

/// How many threads each engine family may use, `0` for its own default. Two
/// workers over the same cores would otherwise each take what one process
/// used to.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Threads {
    /// Speech recognisers, the speech kit and voices.
    #[serde(default)]
    pub speech: u32,
    /// Decision models.
    #[serde(default)]
    pub decisions: u32,
}

/// The server's first frame.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Hello {
    pub version: u16,
    pub kind: Kind,
    /// Whether the server is a multi-user one. The engines read it (the
    /// decision model's turnstile, what "idle" means), so the worker is told.
    pub host_multi_user: bool,
    /// Where the models are. A worker has no other say in it.
    pub models_dir: PathBuf,
    #[serde(default)]
    pub threads: Threads,
}

/// The worker's answer: what it is and what it was built to run.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HelloOk {
    pub pid: u32,
    pub speech: bool,
    pub decisions: bool,
}

/// What the worker's heartbeat says. Sent from a thread of its own, so it
/// carries on while an engine thread is stuck: that is how a hang is told
/// from a quiet worker.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pulse {
    /// Requests running now.
    #[serde(default)]
    pub busy: u32,
    /// How long the oldest of them has been running, in milliseconds.
    #[serde(default)]
    pub oldest_running_ms: u64,
}

// ---------------------------------------------------------------------------
// Requests
// ---------------------------------------------------------------------------

/// Whether a person is waiting on a decision: the server computes it, since
/// the task-local that says so does not cross the socket.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Class {
    Interactive,
    Background,
}

/// How a recogniser is run over a clip.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecMode {
    /// `Recogniser::transcribe_expecting`.
    Plain,
    /// `Recogniser::transcribe_utterance`.
    Utterance,
    /// `Recogniser::transcribe_timed`: run it, say nothing of what it wrote.
    Timed,
}

/// [`Expected`], which is not `Serialize`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireExpected {
    #[serde(default)]
    pub prompt: String,
    #[serde(default)]
    pub boosted: Vec<String>,
}

impl From<&Expected> for WireExpected {
    fn from(e: &Expected) -> Self {
        Self { prompt: e.prompt.clone(), boosted: e.boosted.clone() }
    }
}

impl From<WireExpected> for Expected {
    fn from(e: WireExpected) -> Self {
        Self { prompt: e.prompt, boosted: e.boosted }
    }
}

/// A decision's option: its name and, perhaps, when it applies.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireOption {
    pub name: String,
    #[serde(default)]
    pub description: String,
}

/// A decision's answer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WireChoice {
    pub name: String,
    #[serde(default)]
    pub confidence: Option<f64>,
    #[serde(default)]
    pub probability: Option<f64>,
}

/// What `local::decide::DecisionBenchmark` carries.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireBenchmark {
    #[serde(default)]
    pub load_ms: Option<u64>,
    pub ms_per_message: u64,
    #[serde(default)]
    pub gpu: Option<String>,
}

/// `speech::detect::Tuning`, which is not `Serialize`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct WireTuning {
    pub end_of_turn_seconds: f32,
    pub min_speech_seconds: f32,
    pub max_turn_seconds: f32,
    pub min_voiced_seconds: f32,
}

/// One finished stretch of speech a voice-detector session hands back: where
/// it began, on that session's clock, and how many samples of the reply's
/// payload are it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireSegment {
    pub start: u64,
    pub len: u64,
}

/// What `vad_accept` answers: whether the detector is inside speech, and the
/// segments it finished with this window; their samples (as `f32`, one after
/// another) are the payload.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct VadAnswer {
    pub speaking: bool,
    #[serde(default)]
    pub segments: Vec<WireSegment>,
}

/// Everything the server may ask a worker. Tagged by `op`, in snake case:
/// `{"op":"kit_vad"}`.
///
/// The last group is for the tests: a worker only honours it when it was
/// started with `JATAYU_INFER_FAKE=1` (see `worker::fake`), which the server
/// never sets, so none of it does anything on a real one.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Req {
    /// Ask a decision model which option fits. Answers a [`WireChoice`].
    DecideChoose {
        /// A `LocalDecisionModel::id()`.
        model: String,
        instructions: String,
        state: String,
        options: Vec<WireOption>,
        class: Class,
    },
    /// Load a decision model now. Answers `{}`.
    DecideWarm { model: String },
    /// Let go of a decision model. Answers `{"freed": bool}`.
    DecideUnload { model: String },
    /// Time a decision model. Answers a [`WireBenchmark`].
    DecideBenchmark { model: String },
    /// Load a recogniser and hold it for this server. Answers
    /// `{"handle": u64, "gpu": string|null}`.
    RecOpen { model: LocalModel },
    /// Run a held recogniser over the `i16` payload. Answers
    /// `{"text": string, "token_timestamps_ms": [u64]|null,
    /// "confidence": number|null}` -- `confidence` how sure the recogniser
    /// was, from 0 to 1, when it says (a worker from before it was sent
    /// leaves it out, which reads as not known).
    RecTranscribe {
        handle: u64,
        #[serde(default)]
        language: Option<String>,
        #[serde(default)]
        expected: WireExpected,
        mode: RecMode,
    },
    /// Let go of a held recogniser or voice. Not answered.
    Close { handle: u64 },
    /// Speech turns in the `i16` payload. Answers `[[start_ms, end_ms], ..]`.
    KitVad,
    /// A speaker embedding of the `i16` payload. Answers `{"found": bool}`,
    /// the embedding as the `f32` payload.
    KitEmbed,
    /// Who spoke when in the `i16` payload. Answers
    /// `[[start_ms, end_ms, speaker], ..]`.
    KitDiarise,
    /// Open a streaming voice detector. Answers `{}`; the session is the id
    /// of this request.
    VadOpen { tuning: WireTuning },
    /// Feed it one window of `f32` samples. Answers a [`VadAnswer`].
    VadAccept { session: u64 },
    /// Forget what it has heard and count from zero again. Answers `{}`.
    VadReset { session: u64 },
    /// End the session. Not answered.
    VadClose { session: u64 },
    /// Get a voice ready. Answers `{"handle": u64}`.
    SayOpen { voice: LocalVoice, speaker: u32, speed: f32 },
    /// Say `text` with a held voice. Answers `{"sample_rate": u32}`, the clip
    /// as the `i16` payload.
    Say { handle: u64, text: String },
    /// Let go of whatever of this catalogue id is in memory, before its file
    /// is deleted. Answers `{"freed": bool}`.
    UnloadAll { what: String },
    /// Read the payload (a document's bytes) as `format`. Answers `{}`, the
    /// parsed `DocText` as JSON in the payload, or an `invalid` error that
    /// says in words for the person why it could not be read. Only the
    /// [`Kind::Parse`] worker answers it.
    Parse { format: DocFormat },
    /// The file at `path` inside the payload (an EPUB's picture). Answers
    /// `{"found": bool, "mime": string}`, the file's bytes as the payload.
    /// Only the [`Kind::Parse`] worker answers it.
    ParseResource { format: DocFormat, path: String },

    /// Test: answer with `text`.
    Echo { text: String },
    /// Test: wait `ms` milliseconds, then answer `{}`.
    Slow { ms: u64 },
    /// Test: `std::process::abort()`.
    Abort,
    /// Test: write through a null pointer.
    Segv,
    /// Test: never come back, on an engine thread.
    Hang,
    /// Test: panic, for `catch_unwind` to turn into an error.
    Panic,
    /// Test: answer with a payload of this many mebibytes.
    Big { mb: u32 },
    /// Test: whether the worker's environment has this variable set.
    EnvHas { name: String },
}

/// What the worker puts in a [`FrameKind::Reply`]'s header: an answer, or why
/// there is none.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ReplyHeader {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ok: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub err: Option<WireError>,
}

/// An error across the socket: the same `{code, message}` a command's error
/// has, as plain strings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WireError {
    pub code: String,
    pub message: String,
}

impl From<crate::error::CommandError> for WireError {
    fn from(e: crate::error::CommandError) -> Self {
        Self { code: e.code, message: e.message }
    }
}

impl From<WireError> for crate::error::CommandError {
    fn from(e: WireError) -> Self {
        Self { code: e.code, message: e.message }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn round_trip(frame: &Frame) -> Frame {
        let mut bytes = Vec::new();
        write_frame(&mut bytes, frame).unwrap();
        read_frame(&mut Cursor::new(bytes)).unwrap()
    }

    #[test]
    fn a_frame_survives_the_wire() {
        let frame = Frame {
            kind: FrameKind::Request,
            id: 0xDEAD_BEEF_0123,
            header: br#"{"op":"kit_vad"}"#.to_vec(),
            payload: vec![1, 2, 3, 4, 5],
        };
        assert_eq!(round_trip(&frame), frame);
        let bare = Frame::bare(FrameKind::Bye, 0);
        assert_eq!(round_trip(&bare), bare);
        let empty_payload = Frame::json(FrameKind::Reply, 7, &ReplyHeader::default(), Vec::new());
        assert_eq!(round_trip(&empty_payload), empty_payload);
    }

    #[test]
    fn two_frames_in_a_row_are_read_one_at_a_time() {
        let a = Frame::bare(FrameKind::Cancel, 1);
        let b = Frame { payload: vec![9; 10], ..Frame::bare(FrameKind::Started, 2) };
        let mut bytes = Vec::new();
        write_frame(&mut bytes, &a).unwrap();
        write_frame(&mut bytes, &b).unwrap();
        let mut cursor = Cursor::new(bytes);
        assert_eq!(read_frame(&mut cursor).unwrap(), a);
        assert_eq!(read_frame(&mut cursor).unwrap(), b);
        assert!(read_frame(&mut cursor).is_err(), "nothing is left to read");
    }

    #[test]
    fn a_frame_over_the_limit_is_refused_by_the_reader() {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&((MAX_FRAME as u32) + 1).to_le_bytes());
        bytes.push(FrameKind::Reply as u8);
        bytes.extend_from_slice(&1u64.to_le_bytes());
        bytes.extend_from_slice(&0u32.to_le_bytes());
        let err = read_frame(&mut Cursor::new(bytes)).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
    }

    #[test]
    fn a_frame_over_the_limit_is_refused_by_the_writer() {
        let frame = Frame {
            kind: FrameKind::Reply,
            id: 1,
            header: b"{}".to_vec(),
            payload: vec![0; MAX_FRAME],
        };
        let err = write_frame(&mut Vec::new(), &frame).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
    }

    #[test]
    fn a_header_longer_than_its_frame_is_refused() {
        let mut bytes = Vec::new();
        // len = fixed + 2, but the header claims 50 bytes.
        bytes.extend_from_slice(&((FIXED + 2) as u32).to_le_bytes());
        bytes.push(FrameKind::Reply as u8);
        bytes.extend_from_slice(&1u64.to_le_bytes());
        bytes.extend_from_slice(&50u32.to_le_bytes());
        bytes.extend_from_slice(b"{}");
        let err = read_frame(&mut Cursor::new(bytes)).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
    }

    #[test]
    fn a_length_under_the_fixed_part_is_refused() {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&3u32.to_le_bytes());
        bytes.push(FrameKind::Reply as u8);
        bytes.extend_from_slice(&1u64.to_le_bytes());
        bytes.extend_from_slice(&0u32.to_le_bytes());
        assert!(read_frame(&mut Cursor::new(bytes)).is_err());
    }

    #[test]
    fn an_unknown_kind_is_refused() {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&(FIXED as u32).to_le_bytes());
        bytes.push(200);
        bytes.extend_from_slice(&1u64.to_le_bytes());
        bytes.extend_from_slice(&0u32.to_le_bytes());
        let err = read_frame(&mut Cursor::new(bytes)).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
    }

    #[test]
    fn a_frame_cut_short_is_an_error_not_a_hang() {
        let frame = Frame { payload: vec![7; 100], ..Frame::bare(FrameKind::Reply, 3) };
        let mut bytes = Vec::new();
        write_frame(&mut bytes, &frame).unwrap();
        bytes.truncate(bytes.len() - 10);
        let err = read_frame(&mut Cursor::new(bytes)).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::UnexpectedEof);
    }

    #[test]
    fn every_frame_kind_has_its_byte() {
        for kind in [
            FrameKind::Hello,
            FrameKind::HelloOk,
            FrameKind::Request,
            FrameKind::Started,
            FrameKind::Reply,
            FrameKind::Cancel,
            FrameKind::Pulse,
            FrameKind::Status,
            FrameKind::Bye,
        ] {
            assert_eq!(FrameKind::from_u8(kind as u8), Some(kind));
        }
        assert_eq!(FrameKind::from_u8(0), None);
        assert_eq!(FrameKind::from_u8(10), None);
    }

    #[test]
    fn pcm_round_trips_through_little_endian_bytes() {
        let samples = [0i16, 1, -1, i16::MAX, i16::MIN, 12345];
        let bytes = i16s_to_bytes(&samples);
        assert_eq!(bytes.len(), 12);
        assert_eq!(&bytes[2..4], &[1, 0], "little-endian, whatever this machine is");
        assert_eq!(bytes_to_i16s(&bytes).unwrap(), samples);
        assert_eq!(bytes_to_i16s(&bytes[..11]), None);

        let floats = [0.0f32, 1.0, -0.5, 0.123_456_79];
        let bytes = f32s_to_bytes(&floats);
        assert_eq!(bytes_to_f32s(&bytes).unwrap(), floats);
        assert_eq!(bytes_to_f32s(&bytes[..15]), None);
    }

    fn all_requests() -> Vec<Req> {
        vec![
            Req::DecideChoose {
                model: "d3Nano".into(),
                instructions: "Which?".into(),
                state: "hello".into(),
                options: vec![
                    WireOption { name: "A".into(), description: "first".into() },
                    WireOption { name: "B".into(), description: String::new() },
                ],
                class: Class::Interactive,
            },
            Req::DecideWarm { model: "d3Lite".into() },
            Req::DecideUnload { model: "d3Mini".into() },
            Req::DecideBenchmark { model: "d3Nano".into() },
            Req::RecOpen { model: LocalModel::Qwen3Asr17b },
            Req::RecTranscribe {
                handle: 42,
                language: Some("en".into()),
                expected: WireExpected {
                    prompt: "Names: Hari".into(),
                    boosted: vec!["Hari".into()],
                },
                mode: RecMode::Utterance,
            },
            Req::RecTranscribe {
                handle: 1,
                language: None,
                expected: WireExpected::default(),
                mode: RecMode::Timed,
            },
            Req::Close { handle: 9 },
            Req::KitVad,
            Req::KitEmbed,
            Req::KitDiarise,
            Req::VadOpen {
                tuning: WireTuning {
                    end_of_turn_seconds: 1.2,
                    min_speech_seconds: 0.15,
                    max_turn_seconds: 30.0,
                    min_voiced_seconds: 0.064,
                },
            },
            Req::VadAccept { session: 5 },
            Req::VadReset { session: 5 },
            Req::VadClose { session: 5 },
            Req::SayOpen { voice: LocalVoice::Kokoro, speaker: 3, speed: 1.25 },
            Req::Say { handle: 2, text: "Hello there.".into() },
            Req::UnloadAll { what: "speechKit".into() },
            Req::Parse { format: DocFormat::Pdf },
            Req::ParseResource { format: DocFormat::Epub, path: "OEBPS/cover.jpg".into() },
            Req::Echo { text: "hi".into() },
            Req::Slow { ms: 10 },
            Req::Abort,
            Req::Segv,
            Req::Hang,
            Req::Panic,
            Req::Big { mb: 3 },
            Req::EnvHas { name: "JATAYU_PASSWORD".into() },
        ]
    }

    #[test]
    fn every_request_round_trips_through_json() {
        for req in all_requests() {
            let json = serde_json::to_vec(&req).unwrap();
            let back: Req = serde_json::from_slice(&json).unwrap();
            assert_eq!(back, req, "{}", String::from_utf8_lossy(&json));
        }
    }

    #[test]
    fn requests_are_tagged_by_a_snake_case_op() {
        let json = serde_json::to_value(Req::KitVad).unwrap();
        assert_eq!(json, serde_json::json!({"op": "kit_vad"}));
        let json = serde_json::to_value(Req::DecideWarm { model: "d3Nano".into() }).unwrap();
        assert_eq!(json["op"], "decide_warm");
        let json = serde_json::to_value(Req::Close { handle: 3 }).unwrap();
        assert_eq!(json, serde_json::json!({"op": "close", "handle": 3}));
    }

    #[test]
    fn an_unknown_op_does_not_parse() {
        let parsed: Result<Req, _> = serde_json::from_str(r#"{"op":"make_coffee"}"#);
        assert!(parsed.is_err());
    }

    #[test]
    fn replies_and_the_handshake_round_trip() {
        let ok = ReplyHeader { ok: Some(serde_json::json!({"a": 1})), err: None };
        let back: ReplyHeader = serde_json::from_slice(&serde_json::to_vec(&ok).unwrap()).unwrap();
        assert_eq!(back, ok);
        let err = ReplyHeader {
            ok: None,
            err: Some(WireError { code: "invalid".into(), message: "no".into() }),
        };
        let json = serde_json::to_string(&err).unwrap();
        assert!(!json.contains("\"ok\""), "an absent answer is left out: {json}");
        let back: ReplyHeader = serde_json::from_str(&json).unwrap();
        assert_eq!(back, err);

        let hello = Hello {
            version: VERSION,
            kind: Kind::Onnx,
            host_multi_user: true,
            models_dir: PathBuf::from("/srv/models"),
            threads: Threads { speech: 2, decisions: 0 },
        };
        let back: Hello = serde_json::from_slice(&serde_json::to_vec(&hello).unwrap()).unwrap();
        assert_eq!(back, hello);
        // A hello from a server that did not know of `threads` still parses.
        let old: Hello = serde_json::from_str(
            r#"{"version":1,"kind":"llama","host_multi_user":false,"models_dir":"/m"}"#,
        )
        .unwrap();
        assert_eq!(old.threads, Threads::default());
    }

    #[test]
    fn the_wire_mirrors_convert_back_to_what_they_stand_for() {
        let expected = Expected { prompt: "p".into(), boosted: vec!["a".into(), "b".into()] };
        let wire = WireExpected::from(&expected);
        assert_eq!(Expected::from(wire), expected);
    }

    #[test]
    fn an_error_keeps_its_code_across_the_wire() {
        let e = crate::error::CommandError::new(crate::error::codes::INVALID, "too long");
        let wire = WireError::from(e.clone());
        assert_eq!(crate::error::CommandError::from(wire), e);
    }
}
