//! Opus, which `symphonia` demuxes (Ogg, Matroska/WebM) but cannot decode:
//! a decoder for it over libopus, registered beside symphonia's own so a
//! voice memo, a WhatsApp note or a WebM film's sound can be transcribed.
//! Only with the `speech` feature, which is what brings libopus in. See
//! `docs/plans/extraction.md`.

use std::sync::{Mutex, PoisonError};
use symphonia::core::audio::{
    AsAudioBufferRef, AudioBuffer, AudioBufferRef, Channels, Signal, SignalSpec,
};
use symphonia::core::codecs::{
    CODEC_TYPE_OPUS, CodecDescriptor, CodecParameters, CodecRegistry, Decoder, DecoderOptions,
    FinalizeResult,
};
use symphonia::core::errors::{Error as Fault, Result as FaultResult, unsupported_error};
use symphonia::core::formats::Packet;

/// Opus is always decoded at this rate; what a file says it was recorded at
/// only says what a player might resample it to.
const OPUS_RATE: u32 = 48_000;

/// The most one packet can hold: 120 ms at 48 kHz (RFC 6716, section 3.2.5).
const MAX_PACKET_FRAMES: usize = 5_760;

/// Add Opus to `registry`, beside the codecs symphonia brings.
pub(crate) fn register(registry: &mut CodecRegistry) {
    registry.register(&DESCRIPTOR);
}

static DESCRIPTOR: CodecDescriptor = CodecDescriptor {
    codec: CODEC_TYPE_OPUS,
    short_name: "opus",
    long_name: "Opus (libopus)",
    inst_func: |params, options| Ok(Box::new(OpusDecoder::try_new(params, options)?)),
};

/// A symphonia decoder over libopus: mono or stereo Opus, which is what a
/// recording of a voice is.
pub(crate) struct OpusDecoder {
    params: CodecParameters,
    /// `opus::Decoder` is `Send` but not `Sync`, which symphonia's trait
    /// asks for; nothing else ever touches it.
    inner: Mutex<opus::Decoder>,
    channels: usize,
    /// Samples (per channel) still to drop from the front: the encoder's
    /// delay, which the file's header gives (the "pre-skip").
    skip: usize,
    out: AudioBuffer<f32>,
    scratch: Vec<f32>,
}

/// What an Opus stream's identification header says that a decoder needs:
/// `OpusHead`, version, channel count, pre-skip (RFC 7845 §5.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct OpusHead {
    channels: u8,
    pre_skip: u16,
}

impl OpusHead {
    fn of(bytes: Option<&[u8]>) -> Option<Self> {
        let bytes = bytes?;
        if bytes.len() < 19 || &bytes[..8] != b"OpusHead" {
            return None;
        }
        Some(Self { channels: bytes[9], pre_skip: u16::from_le_bytes([bytes[10], bytes[11]]) })
    }
}

impl Decoder for OpusDecoder {
    fn try_new(params: &CodecParameters, _: &DecoderOptions) -> FaultResult<Self> {
        // Ogg says how many channels there are; Matroska and WebM often leave
        // it to the stream's own header (`OpusHead`), which they carry as the
        // codec's private data.
        let head = OpusHead::of(params.extra_data.as_deref());
        let layout_of = match (params.channels, head) {
            (Some(layout), _) => layout,
            (None, Some(head)) if head.channels == 1 => Channels::FRONT_LEFT,
            (None, Some(head)) if head.channels == 2 => {
                Channels::FRONT_LEFT | Channels::FRONT_RIGHT
            }
            (None, Some(_)) => return unsupported_error("opus: only mono and stereo are read"),
            (None, None) => return unsupported_error("opus: the number of channels is not given"),
        };
        let channels = layout_of.count();
        let layout = match channels {
            1 => opus::Channels::Mono,
            2 => opus::Channels::Stereo,
            _ => return unsupported_error("opus: only mono and stereo are read"),
        };
        let inner = opus::Decoder::new(OPUS_RATE, layout)
            .map_err(|_| Fault::DecodeError("opus: the decoder could not be made"))?;
        let spec = SignalSpec::new(OPUS_RATE, layout_of);
        Ok(Self {
            params: params.clone(),
            inner: Mutex::new(inner),
            channels,
            // The encoder's lead-in: Ogg gives it as the delay, Matroska and
            // WebM only in the stream's header.
            skip: params.delay.or(head.map(|h| u32::from(h.pre_skip))).unwrap_or(0) as usize,
            out: AudioBuffer::new(MAX_PACKET_FRAMES as u64, spec),
            scratch: vec![0.0; MAX_PACKET_FRAMES * channels],
        })
    }

    fn supported_codecs() -> &'static [CodecDescriptor] {
        std::slice::from_ref(&DESCRIPTOR)
    }

    fn reset(&mut self) {
        let _ = self.inner.get_mut().unwrap_or_else(PoisonError::into_inner).reset_state();
    }

    fn codec_params(&self) -> &CodecParameters {
        &self.params
    }

    fn decode(&mut self, packet: &Packet) -> FaultResult<AudioBufferRef<'_>> {
        self.out.clear();
        let frames = self
            .inner
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner)
            .decode_float(packet.buf(), &mut self.scratch, false)
            .map_err(|_| Fault::DecodeError("opus: a packet could not be decoded"))?;
        let dropped = self.skip.min(frames);
        self.skip -= dropped;
        self.out.render_reserved(Some(frames - dropped));
        for channel in 0..self.channels {
            let plane = self.out.chan_mut(channel);
            for (at, slot) in plane.iter_mut().enumerate() {
                *slot = self.scratch[(dropped + at) * self.channels + channel];
            }
        }
        Ok(self.out.as_audio_buffer_ref())
    }

    fn finalize(&mut self) -> FinalizeResult {
        FinalizeResult::default()
    }

    fn last_decoded(&self) -> AudioBufferRef<'_> {
        self.out.as_audio_buffer_ref()
    }
}

#[cfg(test)]
mod tests {
    use super::super::decode;
    use super::*;
    use ogg::{PacketWriteEndInfo, PacketWriter};
    use std::f32::consts::PI;
    use std::ops::ControlFlow;

    /// `seconds` of a 440 Hz tone, as a mono Ogg Opus file with a title.
    fn ogg_opus(seconds: usize, title: &str) -> Vec<u8> {
        let mut encoder =
            opus::Encoder::new(48_000, opus::Channels::Mono, opus::Application::Audio).unwrap();
        let pre_skip = encoder.get_lookahead().unwrap() as u16;
        let mut writer = PacketWriter::new(Vec::new());
        let mut head = b"OpusHead".to_vec();
        head.extend_from_slice(&[1, 1]);
        head.extend_from_slice(&pre_skip.to_le_bytes());
        head.extend_from_slice(&48_000u32.to_le_bytes());
        head.extend_from_slice(&0i16.to_le_bytes());
        head.push(0);
        writer.write_packet(head, 1, PacketWriteEndInfo::EndPage, 0).unwrap();
        let comment = format!("TITLE={title}");
        let mut tags = b"OpusTags".to_vec();
        tags.extend_from_slice(&4u32.to_le_bytes());
        tags.extend_from_slice(b"test");
        tags.extend_from_slice(&1u32.to_le_bytes());
        tags.extend_from_slice(&(comment.len() as u32).to_le_bytes());
        tags.extend_from_slice(comment.as_bytes());
        writer.write_packet(tags, 1, PacketWriteEndInfo::EndPage, 0).unwrap();
        let frames = seconds * 50;
        let mut out = vec![0u8; 4_000];
        for n in 0..frames {
            let pcm: Vec<i16> = (0..960)
                .map(|i| {
                    let t = (n * 960 + i) as f32 / 48_000.0;
                    ((2.0 * PI * 440.0 * t).sin() * 12_000.0) as i16
                })
                .collect();
            let len = encoder.encode(&pcm, &mut out).unwrap();
            let end = if n + 1 == frames {
                PacketWriteEndInfo::EndStream
            } else if n % 25 == 24 {
                PacketWriteEndInfo::EndPage
            } else {
                PacketWriteEndInfo::NormalPacket
            };
            let position = u64::from(pre_skip) + ((n + 1) * 960) as u64;
            writer.write_packet(out[..len].to_vec(), 1, end, position).unwrap();
        }
        writer.into_inner()
    }

    #[test]
    fn an_ogg_opus_recording_is_decoded_at_its_length_and_pitch() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("memo.opus");
        std::fs::write(&path, ogg_opus(2, "A memo")).unwrap();
        let mut all = Vec::new();
        let decoded = decode::decode_file(&path, 1_000, &mut |chunk| {
            all.extend_from_slice(chunk);
            ControlFlow::Continue(())
        })
        .unwrap();
        assert!(decoded.duration_ms.abs_diff(2_000) <= 60, "{} ms", decoded.duration_ms);
        let tone = &all[4_000..];
        let seconds = tone.len() as f32 / 16_000.0;
        let crossings = tone.windows(2).filter(|w| w[0] < 0 && w[1] >= 0).count();
        let hertz = crossings as f32 / seconds;
        assert!((hertz - 440.0).abs() < 10.0, "{hertz} Hz");
        let peak = tone.iter().map(|s| i32::from(*s).abs()).max().unwrap();
        assert!((peak - 12_000).abs() < 2_500, "peak {peak}");
    }

    #[test]
    fn opus_is_among_the_codecs_this_build_reads() {
        assert!(decode::can_decode(CODEC_TYPE_OPUS));
    }

    #[test]
    fn the_stream_header_gives_the_channels_and_the_lead_in() {
        let mut head = b"OpusHead".to_vec();
        head.extend_from_slice(&[1, 2, 0x38, 0x01, 0x80, 0xbb, 0, 0, 0, 0, 0]);
        assert_eq!(OpusHead::of(Some(&head)), Some(OpusHead { channels: 2, pre_skip: 312 }));
        assert_eq!(OpusHead::of(Some(b"OpusTags........")), None);
        assert_eq!(OpusHead::of(Some(&head[..12])), None);
        assert_eq!(OpusHead::of(None), None);
    }
}
