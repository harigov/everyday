//! What the socket routes share: the frame channels, the ping cadence and the
//! byte layouts that `/v1/voice`, `/v1/dictation` and `/v1/listen` all speak.
//!
//! Each route's own module (`crate::voice`, `crate::dictation`,
//! `crate::listen`) works on channels of [`Frame`]s rather than on a WebSocket
//! library's types, so its two halves can be run against each other in a test
//! without a socket. The two functions here that do touch a socket,
//! [`axum_socket`] and [`tungstenite_socket`], turn one into those channels.
//! `crate::voice` re-exports the public names, which were its own before.

use std::future::Future;
use std::time::Duration;

use serde::Serialize;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

/// One WebSocket message, whichever library carried it.
#[derive(Debug, Clone, PartialEq)]
pub enum Frame {
    Text(String),
    Binary(Vec<u8>),
    Close,
}

/// How often each end pings the other, so a connection that died without a
/// word -- Wi-Fi gone, a computer asleep -- is noticed.
const PING_EVERY: Duration = Duration::from_secs(15);

/// How long without anything from the other end, not even an answer to a
/// ping, before its connection is taken for gone.
const SILENT_FOR: Duration = Duration::from_secs(45);

/// The fixed part of a binary frame of audio to play.
const PLAY_HEADER: usize = 12;

/// Samples as little-endian bytes, appended to `into`.
pub(crate) fn samples_to_bytes(samples: &[i16], into: &mut Vec<u8>) {
    into.reserve(samples.len() * 2);
    for s in samples {
        into.extend_from_slice(&s.to_le_bytes());
    }
}

/// Little-endian bytes as samples; a stray odd byte is dropped.
pub(crate) fn bytes_to_samples(bytes: &[u8]) -> Vec<i16> {
    bytes.as_chunks::<2>().0.iter().map(|b| i16::from_le_bytes(*b)).collect()
}

/// A message as a text frame.
pub(crate) fn text(message: &impl Serialize) -> Frame {
    Frame::Text(serde_json::to_string(message).unwrap_or_default())
}

/// A sentence or reply to play, as the binary frame that carries it to the
/// client: utterance (u64 LE), sample rate (u32 LE), then the samples (i16
/// LE). The same layout whether a voice session or a Listen one sent it.
pub(crate) fn play_frame(utterance: u64, sample_rate: u32, samples: &[i16]) -> Frame {
    let mut bytes = Vec::with_capacity(PLAY_HEADER + samples.len() * 2);
    bytes.extend_from_slice(&utterance.to_le_bytes());
    bytes.extend_from_slice(&sample_rate.to_le_bytes());
    samples_to_bytes(samples, &mut bytes);
    Frame::Binary(bytes)
}

/// [`play_frame`]'s bytes back into (utterance, sample rate, samples); `None`
/// for something too short to be one.
pub(crate) fn parse_play(bytes: &[u8]) -> Option<(u64, u32, Vec<i16>)> {
    if bytes.len() < PLAY_HEADER {
        return None;
    }
    let utterance = u64::from_le_bytes(bytes[0..8].try_into().ok()?);
    let sample_rate = u32::from_le_bytes(bytes[8..12].try_into().ok()?);
    Some((utterance, sample_rate, bytes_to_samples(&bytes[PLAY_HEADER..])))
}

/// This end's socket as two channels of frames, for the serving half.
pub fn axum_socket(
    socket: axum::extract::ws::WebSocket,
) -> (UnboundedReceiver<Frame>, UnboundedSender<Frame>) {
    use axum::extract::ws::Message;
    use futures::{SinkExt, StreamExt};
    let (mut sink, mut stream) = socket.split();
    let (frames, frames_rx) = unbounded_channel();
    let (out, mut out_rx) = unbounded_channel::<Frame>();
    tokio::spawn(async move {
        // Nothing for `SILENT_FOR`, or the end of the stream: the client is gone.
        while let Ok(Some(message)) = tokio::time::timeout(SILENT_FOR, stream.next()).await {
            let frame = match message {
                Ok(Message::Text(text)) => Frame::Text(text.to_string()),
                Ok(Message::Binary(bytes)) => Frame::Binary(bytes.to_vec()),
                Ok(Message::Ping(_) | Message::Pong(_)) => continue,
                Ok(Message::Close(_)) | Err(_) => Frame::Close,
            };
            let closing = frame == Frame::Close;
            if frames.send(frame).is_err() || closing {
                break;
            }
        }
    });
    tokio::spawn(async move {
        let mut ping = tokio::time::interval(PING_EVERY);
        loop {
            let (message, last) = tokio::select! {
                frame = out_rx.recv() => match frame {
                    None => break,
                    Some(Frame::Text(text)) => (Message::Text(text.into()), false),
                    Some(Frame::Binary(bytes)) => (Message::Binary(bytes.into()), false),
                    Some(Frame::Close) => (Message::Close(None), true),
                },
                _ = ping.tick() => (Message::Ping(Default::default()), false),
            };
            if sink.send(message).await.is_err() || last {
                break;
            }
        }
        let _ = sink.close().await;
    });
    (frames_rx, out)
}

/// A client's socket -- `tokio-tungstenite` over whatever connection it
/// upgraded -- as two channels of frames, for the client half.
pub fn tungstenite_socket<S>(
    socket: tokio_tungstenite::WebSocketStream<S>,
) -> (UnboundedReceiver<Frame>, UnboundedSender<Frame>)
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static,
{
    use futures::{SinkExt, StreamExt};
    use tokio_tungstenite::tungstenite::Message;
    let (mut sink, mut stream) = socket.split();
    let (frames, frames_rx) = unbounded_channel();
    let (out, mut out_rx) = unbounded_channel::<Frame>();
    tokio::spawn(async move {
        // Nothing for `SILENT_FOR`, or the end of the stream: the computer is
        // gone.
        while let Ok(Some(message)) = tokio::time::timeout(SILENT_FOR, stream.next()).await {
            let frame = match message {
                Ok(Message::Text(text)) => Frame::Text(text.to_string()),
                Ok(Message::Binary(bytes)) => Frame::Binary(bytes.to_vec()),
                Ok(Message::Ping(_) | Message::Pong(_) | Message::Frame(_)) => continue,
                Ok(Message::Close(_)) | Err(_) => Frame::Close,
            };
            let closing = frame == Frame::Close;
            if frames.send(frame).is_err() || closing {
                break;
            }
        }
    });
    tokio::spawn(async move {
        let mut ping = tokio::time::interval(PING_EVERY);
        loop {
            let (message, last) = tokio::select! {
                frame = out_rx.recv() => match frame {
                    None => break,
                    Some(Frame::Text(text)) => (Message::Text(text.into()), false),
                    Some(Frame::Binary(bytes)) => (Message::Binary(bytes.into()), false),
                    Some(Frame::Close) => (Message::Close(None), true),
                },
                _ = ping.tick() => (Message::Ping(Default::default()), false),
            };
            if sink.send(message).await.is_err() || last {
                break;
            }
        }
        let _ = sink.close().await;
    });
    (frames_rx, out)
}

/// `frames`, closed when `end` finishes first: how a session is ended from
/// outside -- its device revoked, sharing switched off -- the same way as
/// when the client hangs up.
pub fn until(
    mut frames: UnboundedReceiver<Frame>,
    end: impl Future<Output = ()> + Send + 'static,
) -> UnboundedReceiver<Frame> {
    let (tx, rx) = unbounded_channel();
    tokio::spawn(async move {
        tokio::pin!(end);
        loop {
            tokio::select! {
                frame = frames.recv() => {
                    let Some(frame) = frame else { break };
                    if tx.send(frame).is_err() {
                        break;
                    }
                }
                () = &mut end => {
                    let _ = tx.send(Frame::Close);
                    break;
                }
            }
        }
    });
    rx
}

/// What a client tells its session when the connection goes without the
/// session having said it ended.
pub const LOST: &str = "The connection to your computer was lost.";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_play_frame_reads_back() {
        let Frame::Binary(bytes) = play_frame(9, 24_000, &[1, -2, i16::MAX]) else {
            panic!("a play frame is binary");
        };
        assert_eq!(parse_play(&bytes), Some((9, 24_000, vec![1, -2, i16::MAX])));
        assert_eq!(parse_play(&bytes[..PLAY_HEADER - 1]), None);
        // Nothing to play is still a frame.
        let Frame::Binary(empty) = play_frame(1, 16_000, &[]) else { panic!() };
        assert_eq!(parse_play(&empty), Some((1, 16_000, vec![])));
    }

    #[test]
    fn samples_round_trip_and_an_odd_byte_is_dropped() {
        let mut bytes = Vec::new();
        samples_to_bytes(&[0, 1, -1, i16::MIN], &mut bytes);
        assert_eq!(bytes_to_samples(&bytes), vec![0, 1, -1, i16::MIN]);
        bytes.push(7);
        assert_eq!(bytes_to_samples(&bytes), vec![0, 1, -1, i16::MIN]);
    }

    /// A session ended from outside -- its device revoked -- hears the same
    /// close as when the client hangs up, after what was already said.
    #[tokio::test]
    async fn a_session_ended_from_outside_reads_as_the_client_going() {
        let (client, frames) = unbounded_channel();
        let (end, ended) = tokio::sync::oneshot::channel::<()>();
        let mut frames = until(frames, async {
            let _ = ended.await;
        });
        client.send(Frame::Text("said".into())).unwrap();
        assert_eq!(frames.recv().await, Some(Frame::Text("said".into())));
        end.send(()).unwrap();
        assert_eq!(frames.recv().await, Some(Frame::Close));
        assert_eq!(frames.recv().await, None);
    }
}
