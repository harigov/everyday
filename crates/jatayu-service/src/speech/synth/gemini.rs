//! A voice from Gemini's `generateContent`, asked for audio.
//!
//! The same request shape as Gemini's transcriber
//! ([`crate::speech::transcribe::gemini`]) turned round: text goes in, and the
//! answer's first part is audio, inline as base64. The words are a verbatim
//! transcript -- the model reads what it is given and is sent no instruction
//! about how to sound, since anything beside the words may be read aloud.
//!
//! Gemini 3.8 answers a plain request with a WAV; the older speech models
//! answered with bare 24 kHz 16-bit mono PCM, which is still read.

use super::{Speech, Synthesiser, nothing_to_say};
use crate::error::{CommandError, CommandResult, codes};
use crate::http;
use crate::speech::script;
use crate::speech::transcribe::BoxFuture;
use crate::speech::wav;
use base64::Engine;
use jatayu_core::speech::GOOGLE_ENDPOINT;
use std::time::Duration;

/// The rate Gemini's bare PCM is at: what an older model sends with no header.
const PCM_RATE: u32 = 24_000;

/// Headroom against a server gone wrong, as the other voices' is; the audio
/// is base64 inside JSON, a third larger than itself.
const MAX_RESPONSE_BYTES: usize = 48 * 1024 * 1024;

/// As [`OpenAiSynthesiser`](super::OpenAiSynthesiser)'s: somebody is waiting.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(60);

/// One of Google's prebuilt voices, speaking at [`GOOGLE_ENDPOINT`].
///
/// Gemini has no speed setting, so `speed` is not sent: the delivery layer
/// still shortens the pauses between sentences at a faster speed, which is
/// all the other remote voices' speed amounts to beyond what they are asked.
pub struct GeminiSynthesiser {
    base_url: String,
    key: Option<String>,
    model: String,
    voice: String,
}

impl GeminiSynthesiser {
    pub fn new(key: Option<String>, model: impl Into<String>, voice: impl Into<String>) -> Self {
        Self {
            base_url: GOOGLE_ENDPOINT.to_string(),
            key,
            model: model.into(),
            voice: voice.into(),
        }
    }

    #[cfg(test)]
    fn at(mut self, base_url: impl Into<String>) -> Self {
        self.base_url = base_url.into();
        self
    }

    fn url(&self) -> String {
        format!("{}/models/{}:generateContent", self.base_url.trim_end_matches('/'), self.model)
    }

    fn host(&self) -> String {
        http::host_of(&self.base_url)
    }

    fn body(&self, text: &str) -> serde_json::Value {
        serde_json::json!({
            "contents": [{ "role": "user", "parts": [{ "text": text }] }],
            "generationConfig": {
                "responseModalities": ["AUDIO"],
                "speechConfig": { "voiceConfig": { "voice": self.voice } },
            },
        })
    }

    /// As the transcriber's: a 400 naming `API_KEY_INVALID` is a refused key,
    /// a 404 an unknown model. The body is read only to look for that reason
    /// and never repeated.
    fn status_error(&self, status: reqwest::StatusCode, body: &[u8]) -> CommandError {
        let host = self.host();
        if status.as_u16() == 400 && String::from_utf8_lossy(body).contains("API_KEY_INVALID") {
            return CommandError::new(codes::FORBIDDEN, "the voice key was refused");
        }
        match status.as_u16() {
            404 => CommandError::new(
                codes::NOT_FOUND,
                format!("{host} does not know the model \"{}\"", self.model),
            ),
            400 | 422 => CommandError::new(
                codes::INVALID,
                format!(
                    "{host} did not accept the model \"{}\" or the voice \"{}\"",
                    self.model, self.voice
                ),
            ),
            _ => http::status_error(&host, status, "voice"),
        }
    }

    async fn speak(&self, text: &str) -> CommandResult<Speech> {
        let text = script::as_read(text);
        if text.trim().is_empty() {
            return Err(nothing_to_say());
        }
        let host = self.host();
        let mut request =
            http::client()?.post(self.url()).timeout(REQUEST_TIMEOUT).json(&self.body(&text));
        if let Some(key) = &self.key {
            request = request.header("x-goog-api-key", key);
        }
        let response = request.send().await.map_err(|e| http::transport_to(&host, &e))?;
        let status = response.status();
        let too_large = || format!("{host} sent back more audio than this app will read");
        if !status.is_success() {
            // An error body is small; one too big to read is read as nothing.
            let body = http::read_capped(response, 64 * 1024, too_large).await.unwrap_or_default();
            return Err(self.status_error(status, &body));
        }
        let body = http::read_capped(response, MAX_RESPONSE_BYTES, too_large).await?;
        audio_of(&body).map_err(|why| CommandError::new(codes::UNREADABLE, format!("{host} {why}")))
    }
}

/// The audio in a `generateContent` answer.
fn audio_of(body: &[u8]) -> Result<Speech, String> {
    let json: serde_json::Value = serde_json::from_slice(body)
        .map_err(|_| "sent back something that is not JSON".to_string())?;
    let data = json
        .pointer("/candidates/0/content/parts/0/inlineData/data")
        .or_else(|| json.pointer("/candidates/0/content/parts/0/inline_data/data"))
        .and_then(serde_json::Value::as_str)
        .ok_or_else(|| "sent back no audio".to_string())?;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(data)
        .map_err(|_| "sent back audio that is not base64".to_string())?;
    if bytes.starts_with(b"RIFF") {
        return wav::decode(&bytes);
    }
    if bytes.len() < 2 {
        return Err("sent back no audio".to_string());
    }
    let samples = bytes.as_chunks::<2>().0.iter().map(|&b| i16::from_le_bytes(b)).collect();
    Ok(Speech { samples, sample_rate: PCM_RATE })
}

impl Synthesiser for GeminiSynthesiser {
    fn synthesise<'a>(&'a self, text: &'a str) -> BoxFuture<'a, CommandResult<Speech>> {
        Box::pin(self.speak(text))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer(bytes: &[u8]) -> Vec<u8> {
        let data = base64::engine::general_purpose::STANDARD.encode(bytes);
        serde_json::to_vec(&serde_json::json!({
            "candidates": [{ "content": { "parts": [{ "inlineData": { "mimeType": "audio/wav", "data": data } }] } }]
        }))
        .unwrap()
    }

    #[test]
    fn the_request_is_the_words_and_a_voice_and_nothing_about_how_to_say_them() {
        let voice = GeminiSynthesiser::new(None, "gemini-3.8-flash-tts", "Kore");
        assert_eq!(
            voice.url(),
            "https://generativelanguage.googleapis.com/v1beta/models/gemini-3.8-flash-tts:generateContent"
        );
        let body = voice.body("Hello there.");
        assert_eq!(body["contents"][0]["parts"][0]["text"], "Hello there.");
        assert_eq!(body["contents"][0]["parts"].as_array().unwrap().len(), 1);
        assert_eq!(body["generationConfig"]["responseModalities"][0], "AUDIO");
        assert_eq!(body["generationConfig"]["speechConfig"]["voiceConfig"]["voice"], "Kore");
    }

    #[test]
    fn a_wav_is_read_as_one_and_bare_pcm_as_24_khz_mono() {
        let samples = [0i16, 1000, -1000, 2000];
        let speech = audio_of(&answer(&wav::encode(&samples, 24_000))).unwrap();
        assert_eq!(speech.samples, samples);
        assert_eq!(speech.sample_rate, 24_000);

        let raw: Vec<u8> = samples.iter().flat_map(|s| s.to_le_bytes()).collect();
        let speech = audio_of(&answer(&raw)).unwrap();
        assert_eq!(speech.samples, samples);
        assert_eq!(speech.sample_rate, 24_000);
    }

    #[test]
    fn an_answer_without_audio_is_said_so() {
        assert!(audio_of(b"{}").unwrap_err().contains("no audio"));
        assert!(audio_of(b"nope").unwrap_err().contains("not JSON"));
    }

    #[test]
    fn a_refused_key_and_an_unknown_model_are_told_apart() {
        let voice = GeminiSynthesiser::new(None, "nope", "Kore").at("http://127.0.0.1:1");
        let bad = br#"{"error":{"details":[{"reason":"API_KEY_INVALID"}]}}"#;
        let err = voice.status_error(reqwest::StatusCode::BAD_REQUEST, bad);
        assert_eq!(err.code, codes::FORBIDDEN);
        assert_eq!(voice.status_error(reqwest::StatusCode::NOT_FOUND, b"").code, codes::NOT_FOUND);
        assert_eq!(
            voice.status_error(reqwest::StatusCode::BAD_REQUEST, b"{}").code,
            codes::INVALID
        );
        assert_eq!(voice.status_error(reqwest::StatusCode::FORBIDDEN, b"").code, codes::FORBIDDEN);
    }
}
