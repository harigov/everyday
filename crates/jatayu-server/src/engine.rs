//! Hearing and speaking with a connected device's own engines, in a session
//! that runs here.
//!
//! A phone has a recogniser and voices of its own, and somebody may have
//! chosen them for it ([`DeviceSpeech`]). The session is this computer's all
//! the same -- where a sentence starts and ends, interruptions, pauses, the
//! turn itself -- and it asks the device for the two things it chose to do: to
//! turn a stretch of speech into words, and a sentence into audio. So nothing
//! about talking behaves differently with them, and a session asks them
//! exactly what it asks any engine ([`BuiltinSpeech`]).
//!
//! # On the wire
//!
//! The device says what it chose in the session's `open`, and then both ends
//! put these among the session's own frames, whichever of `/v1/voice`,
//! `/v1/dictation` and `/v1/listen` it is:
//!
//! ```text
//!   here -> device  {"type":"engine","id":n,"hear":{"pcm":..,"language":..,"expect":[..]}}
//!                   {"type":"engine","id":n,"say":{"text":..,"voice":..,"speed":1.0}}
//!   device -> here  {"type":"engine","id":n,"heard":[{"startMs":..,"endMs":..,"text":..}]}
//!                   {"type":"engine","id":n,"said":{"pcm":..,"sampleRate":..}}
//!                   {"type":"engine","id":n,"failed":".."}
//! ```
//!
//! They are taken out of the stream before the session's own protocol reads
//! it ([`asking`] here, [`answering`] on the device), so none of the three
//! knows about them. Audio is base64 of little-endian i16: a sentence is a
//! few hundred kilobytes, and one message that says what it belongs to is
//! worth more than the third it would save as binary.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use futures::future::BoxFuture;
use jatayu_core::speech::{DeviceSpeech, SynthesiserConfig, TranscriberConfig};
use jatayu_service::error::{CommandError, CommandResult, codes};
use jatayu_service::speech::access::ClientSpeech;
use jatayu_service::speech::builtin::{
    Availability, BuiltinSegment, BuiltinSpeech, BuiltinVoice, engines,
};
use jatayu_service::speech::synth::Speech;
use serde::{Deserialize, Serialize};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::sync::oneshot;

use crate::frames::{Frame, bytes_to_samples, samples_to_bytes, text};

/// What every one of these messages begins with, as serde writes it: what
/// tells them from the session's own without reading each frame twice.
const MARK: &str = r#"{"type":"engine","#;

/// How long a device has to answer. Longer than either takes, and shorter
/// than somebody waits for a reply without giving up: the session goes on
/// with the failure said.
const WAIT: Duration = Duration::from_secs(30);

/// 16-bit samples as base64 in JSON.
mod pcm {
    use super::*;
    use serde::{Deserializer, Serializer};

    pub fn serialize<S: Serializer>(samples: &[i16], to: S) -> Result<S::Ok, S::Error> {
        let mut bytes = Vec::new();
        samples_to_bytes(samples, &mut bytes);
        to.serialize_str(&BASE64.encode(bytes))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(from: D) -> Result<Vec<i16>, D::Error> {
        let bytes = BASE64.decode(String::deserialize(from)?).map_err(serde::de::Error::custom)?;
        Ok(bytes_to_samples(&bytes))
    }
}

/// What is asked of the device.
#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "type", rename = "engine")]
struct Asked {
    id: u64,
    #[serde(flatten)]
    work: Work,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", rename_all_fields = "camelCase")]
enum Work {
    Hear {
        #[serde(with = "pcm")]
        pcm: Vec<i16>,
        #[serde(default)]
        language: Option<String>,
        #[serde(default)]
        expect: Vec<String>,
    },
    Say {
        text: String,
        #[serde(default)]
        voice: Option<String>,
        speed: f32,
    },
}

/// What the device answers.
#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "type", rename = "engine")]
struct Answered {
    id: u64,
    #[serde(flatten)]
    came: Came,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", rename_all_fields = "camelCase")]
enum Came {
    Heard(Vec<BuiltinSegment>),
    Said {
        #[serde(with = "pcm")]
        pcm: Vec<i16>,
        sample_rate: u32,
    },
    /// Why not, in words for the person.
    Failed(String),
}

/// Who is waiting for which answer; `None` once the device has gone, so that
/// nobody starts to.
type Waiting = Arc<Mutex<Option<HashMap<u64, oneshot::Sender<Came>>>>>;

fn nobody() -> Waiting {
    Arc::new(Mutex::new(Some(HashMap::new())))
}

/// This computer's end: `frames` without the device's answers, and what a
/// session `choice` was sent with hears and speaks with.
///
/// Fails as [`ClientSpeech::new`] does. A device that chose nothing costs
/// nothing: its frames are handed back as they came.
pub fn asking(
    frames: UnboundedReceiver<Frame>,
    out: &UnboundedSender<Frame>,
    choice: Option<DeviceSpeech>,
) -> CommandResult<(UnboundedReceiver<Frame>, ClientSpeech)> {
    let choice = choice.unwrap_or_default();
    let hears = matches!(&choice.speech, Some(s) if s.transcriber == TranscriberConfig::Builtin);
    let speaks = matches!(
        &choice.voice,
        Some(v) if matches!(v.synthesiser, SynthesiserConfig::Builtin { .. })
    );
    if !hears && !speaks {
        return Ok((frames, ClientSpeech::new(choice, None)?));
    }

    let waiting = nobody();
    let engines =
        DeviceEngines { out: out.clone(), waiting: waiting.clone(), next: AtomicU64::new(1) };
    let client = ClientSpeech::new(choice, Some(Arc::new(engines)))?;
    Ok((sifted(frames, waiting), client))
}

/// `frames` without the device's answers, each of which goes to whoever in
/// `waiting` asked.
fn sifted(mut frames: UnboundedReceiver<Frame>, waiting: Waiting) -> UnboundedReceiver<Frame> {
    let (rest, rest_rx) = unbounded_channel();
    tokio::spawn(async move {
        while let Some(frame) = frames.recv().await {
            if let Frame::Text(raw) = &frame
                && raw.starts_with(MARK)
            {
                match serde_json::from_str::<Answered>(raw) {
                    Ok(Answered { id, came }) => {
                        let mut waiting = waiting.lock().unwrap_or_else(|e| e.into_inner());
                        if let Some(asked) = waiting.as_mut().and_then(|w| w.remove(&id)) {
                            let _ = asked.send(came);
                        }
                    }
                    Err(e) => {
                        tracing::debug!(error = %e, "a device's engine answered something unreadable")
                    }
                }
                continue;
            }
            if rest.send(frame).is_err() {
                break;
            }
        }
        // The device is gone: whoever is waiting for it is told now.
        *waiting.lock().unwrap_or_else(|e| e.into_inner()) = None;
    });
    rest_rx
}

/// The device's engines, as the session here sees them.
struct DeviceEngines {
    out: UnboundedSender<Frame>,
    waiting: Waiting,
    next: AtomicU64,
}

impl DeviceEngines {
    async fn ask(&self, work: Work) -> CommandResult<Came> {
        let gone = || CommandError::new(codes::NETWORK, "the device is no longer connected");
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = oneshot::channel();
        let forget = Forget { id, waiting: &self.waiting };
        match self.waiting.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
            Some(waiting) => waiting.insert(id, tx),
            None => return Err(gone()),
        };
        self.out.send(text(&Asked { id, work })).map_err(|_| gone())?;
        let answer = tokio::time::timeout(WAIT, rx).await;
        drop(forget);
        match answer {
            Ok(Ok(Came::Failed(why))) => Err(CommandError::new(codes::UNSUPPORTED, why)),
            Ok(Ok(came)) => Ok(came),
            Ok(Err(_)) => Err(gone()),
            Err(_) => {
                Err(CommandError::new(codes::NETWORK, "the device's own speech did not answer"))
            }
        }
    }
}

/// Takes a question off the list when nobody waits for its answer any more:
/// it was answered, ran out of time, or the reply it was for was interrupted.
struct Forget<'a> {
    id: u64,
    waiting: &'a Waiting,
}

impl Drop for Forget<'_> {
    fn drop(&mut self) {
        let mut waiting = self.waiting.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(waiting) = waiting.as_mut() {
            waiting.remove(&self.id);
        }
    }
}

fn mixed_up() -> CommandError {
    CommandError::new(codes::INTERNAL, "the device answered something else")
}

impl BuiltinSpeech for DeviceEngines {
    // The device says so itself, in an answer, when it cannot.
    fn hearing(&self) -> Availability {
        Availability::yes()
    }

    fn speaking(&self) -> Availability {
        Availability::yes()
    }

    // Chosen and got ready on the device, where its settings are.
    fn voices(&self) -> BoxFuture<'_, CommandResult<Vec<BuiltinVoice>>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn prepare<'a>(&'a self, _: Option<&'a str>) -> BoxFuture<'a, CommandResult<()>> {
        Box::pin(async { Ok(()) })
    }

    fn hear<'a>(
        &'a self,
        samples: &'a [i16],
        language: Option<&'a str>,
        expect: &'a [String],
    ) -> BoxFuture<'a, CommandResult<Vec<BuiltinSegment>>> {
        Box::pin(async move {
            let work = Work::Hear {
                pcm: samples.to_vec(),
                language: language.map(str::to_string),
                expect: expect.to_vec(),
            };
            match self.ask(work).await? {
                Came::Heard(segments) => Ok(segments),
                _ => Err(mixed_up()),
            }
        })
    }

    fn say<'a>(
        &'a self,
        text: &'a str,
        voice: Option<&'a str>,
        speed: f32,
    ) -> BoxFuture<'a, CommandResult<Speech>> {
        Box::pin(async move {
            let work =
                Work::Say { text: text.to_string(), voice: voice.map(str::to_string), speed };
            match self.ask(work).await? {
                // A rate of nothing would be divided by.
                Came::Said { pcm, sample_rate } if sample_rate > 0 => {
                    Ok(Speech { samples: pcm, sample_rate })
                }
                _ => Err(mixed_up()),
            }
        })
    }
}

/// The device's end: `frames` without the computer's questions, each of
/// which is answered with this device's own engines as it comes. Several may
/// be answered at once; the engines take their turns themselves.
pub fn answering(
    frames: UnboundedReceiver<Frame>,
    out: UnboundedSender<Frame>,
) -> UnboundedReceiver<Frame> {
    answering_with(frames, out, engines())
}

fn answering_with(
    mut frames: UnboundedReceiver<Frame>,
    out: UnboundedSender<Frame>,
    engines: Option<Arc<dyn BuiltinSpeech>>,
) -> UnboundedReceiver<Frame> {
    let (rest, rest_rx) = unbounded_channel();
    tokio::spawn(async move {
        while let Some(frame) = frames.recv().await {
            let asked = match &frame {
                Frame::Text(raw) if raw.starts_with(MARK) => serde_json::from_str::<Asked>(raw),
                _ => {
                    if rest.send(frame).is_err() {
                        break;
                    }
                    continue;
                }
            };
            match asked {
                Ok(Asked { id, work }) => {
                    let (out, engines) = (out.clone(), engines.clone());
                    tokio::spawn(async move {
                        let came = do_work(engines, work).await;
                        let came = came.unwrap_or_else(|e| Came::Failed(e.message));
                        let _ = out.send(text(&Answered { id, came }));
                    });
                }
                Err(e) => {
                    tracing::debug!(error = %e, "the computer asked something unreadable of this device")
                }
            }
        }
    });
    rest_rx
}

async fn do_work(engines: Option<Arc<dyn BuiltinSpeech>>, work: Work) -> CommandResult<Came> {
    let Some(engines) = engines else {
        return Err(CommandError::new(
            codes::UNSUPPORTED,
            "this device has no speech recognition or voices of its own",
        ));
    };
    Ok(match work {
        Work::Hear { pcm, language, expect } => {
            Came::Heard(engines.hear(&pcm, language.as_deref(), &expect).await?)
        }
        Work::Say { text, voice, speed } => {
            let said = engines.say(&text, voice.as_deref(), speed).await?;
            Came::Said { pcm: said.samples, sample_rate: said.sample_rate }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use jatayu_core::speech::SpeechConfig;

    /// Hears how long the audio was and speaks a sample for each letter.
    struct Phone;

    impl BuiltinSpeech for Phone {
        fn hearing(&self) -> Availability {
            Availability::yes()
        }
        fn speaking(&self) -> Availability {
            Availability::yes()
        }
        fn voices(&self) -> BoxFuture<'_, CommandResult<Vec<BuiltinVoice>>> {
            Box::pin(async { Ok(Vec::new()) })
        }
        fn prepare<'a>(&'a self, _: Option<&'a str>) -> BoxFuture<'a, CommandResult<()>> {
            Box::pin(async { Ok(()) })
        }
        fn hear<'a>(
            &'a self,
            samples: &'a [i16],
            language: Option<&'a str>,
            expect: &'a [String],
        ) -> BoxFuture<'a, CommandResult<Vec<BuiltinSegment>>> {
            let words = format!("{samples:?} {language:?} {expect:?}");
            Box::pin(
                async move { Ok(vec![BuiltinSegment { start_ms: 0, end_ms: 9, text: words }]) },
            )
        }
        fn say<'a>(
            &'a self,
            text: &'a str,
            voice: Option<&'a str>,
            _speed: f32,
        ) -> BoxFuture<'a, CommandResult<Speech>> {
            Box::pin(async move {
                if voice == Some("gone") {
                    return Err(CommandError::new(codes::INVALID, "that voice is gone"));
                }
                Ok(Speech { samples: vec![-7; text.len()], sample_rate: 22_050 })
            })
        }
    }

    /// A session's end and its device's, against each other.
    struct Joined {
        device: DeviceEngines,
        /// What the device sends, and what of it reaches the session.
        up: UnboundedSender<Frame>,
        for_session: UnboundedReceiver<Frame>,
        /// What of the computer's frames reaches the device's own protocol.
        for_device: UnboundedReceiver<Frame>,
    }

    fn joined(engines: Option<Arc<dyn BuiltinSpeech>>) -> Joined {
        let (up, at_computer) = unbounded_channel();
        let (down, at_device) = unbounded_channel();
        let waiting = nobody();
        Joined {
            for_device: answering_with(at_device, up.clone(), engines),
            for_session: sifted(at_computer, waiting.clone()),
            device: DeviceEngines { out: down, waiting, next: AtomicU64::new(1) },
            up,
        }
    }

    #[tokio::test]
    async fn what_is_asked_of_the_device_comes_back_whole() {
        let mut ends = joined(Some(Arc::new(Phone)));
        let expect = ["Siobhan".to_string()];
        let heard = ends.device.hear(&[1, -2, i16::MIN], Some("en-GB"), &expect).await.unwrap();
        assert_eq!(heard[0].text, r#"[1, -2, -32768] Some("en-GB") ["Siobhan"]"#);
        assert_eq!(heard[0].end_ms, 9);

        let said = ends.device.say("hello", None, 1.0).await.unwrap();
        assert_eq!(said, Speech { samples: vec![-7; 5], sample_rate: 22_050 });
        let refused = ends.device.say("hello", Some("gone"), 1.0).await.unwrap_err();
        assert_eq!(refused.message, "that voice is gone");
        assert!(ends.device.waiting.lock().unwrap().as_ref().unwrap().is_empty());

        // The session's own frames go past as they were, and none of the
        // questions or answers does.
        let stop = Frame::Text(r#"{"type":"stop"}"#.into());
        ends.up.send(stop.clone()).unwrap();
        ends.device.out.send(Frame::Binary(vec![1, 2])).unwrap();
        assert_eq!(ends.for_session.recv().await, Some(stop));
        assert_eq!(ends.for_device.recv().await, Some(Frame::Binary(vec![1, 2])));
        assert!(ends.for_session.try_recv().is_err() && ends.for_device.try_recv().is_err());
    }

    #[tokio::test]
    async fn a_device_without_engines_says_so() {
        let ends = joined(None);
        let refused = ends.device.hear(&[0; 4], None, &[]).await.unwrap_err();
        assert_eq!(refused.code, codes::UNSUPPORTED);
    }

    /// A device that hangs up leaves nobody waiting out the half minute, and
    /// nobody asking it again.
    #[tokio::test]
    async fn a_device_that_goes_is_not_waited_for() {
        let (up, at_computer) = unbounded_channel();
        let (down, mut at_device) = unbounded_channel();
        let waiting = nobody();
        let mut for_session = sifted(at_computer, waiting.clone());
        let device = DeviceEngines { out: down, waiting, next: AtomicU64::new(1) };
        let asking = device.say("hello", None, 1.0);
        let going = async {
            at_device.recv().await.unwrap();
            drop(up);
        };
        let (refused, ()) = tokio::join!(asking, going);
        assert!(refused.unwrap_err().message.contains("no longer connected"));
        assert_eq!(for_session.recv().await, None);
        assert!(device.hear(&[0; 4], None, &[]).await.is_err());
    }

    #[tokio::test]
    async fn a_device_that_chose_nothing_is_left_alone() {
        let (up, at_computer) = unbounded_channel();
        let (down, _at_device) = unbounded_channel();
        let (mut frames, _) = asking(at_computer, &down, None).unwrap();
        up.send(Frame::Binary(vec![3])).unwrap();
        assert_eq!(frames.recv().await, Some(Frame::Binary(vec![3])));
    }

    #[test]
    fn a_device_may_not_send_this_computer_to_a_server_of_its_choosing() {
        let (_up, frames) = unbounded_channel();
        let (out, _at_device) = unbounded_channel();
        let elsewhere = DeviceSpeech {
            speech: Some(SpeechConfig::new(TranscriberConfig::Compatible {
                base_url: "http://127.0.0.1:9/v1".into(),
                model: "whisper-1".into(),
            })),
            voice: None,
        };
        assert!(asking(frames, &out, Some(elsewhere)).is_err());
    }
}
