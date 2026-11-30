//! Gemini's image models, `POST {base}/models/{model}:generateContent`,
//! asked for an image back.
//!
//! The one Google key serves it (the same address as speech and decisions).
//! The picture comes back inline as base64 in whichever format the model
//! likes, so [`super::picture_from_base64`] makes a PNG of it.

use crate::error::{CommandError, CommandResult, codes};
use crate::http;
use std::time::Duration;

const MAX_RESPONSE_BYTES: usize = 32 * 1024 * 1024;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(120);

pub struct GeminiPainter {
    base_url: String,
    key: String,
    model: String,
}

/// Where the request goes.
pub fn request_url(base_url: &str, model: &str) -> String {
    format!("{}/models/{}:generateContent", base_url.trim_end_matches('/'), model.trim())
}

/// The request body: the prompt, an image as the only thing to answer with,
/// in `aspect_ratio`.
pub fn request_body(prompt: &str, aspect_ratio: &str) -> serde_json::Value {
    serde_json::json!({
        "contents": [{ "parts": [{ "text": prompt }] }],
        "generationConfig": {
            "responseModalities": ["IMAGE"],
            "imageConfig": { "aspectRatio": aspect_ratio },
        },
    })
}

/// The first inline picture in the response, still base64.
pub fn first_picture(response: &serde_json::Value) -> Option<&str> {
    response
        .pointer("/candidates/0/content/parts")?
        .as_array()?
        .iter()
        .find_map(|p| p.pointer("/inlineData/data").or_else(|| p.pointer("/inline_data/data")))?
        .as_str()
}

impl GeminiPainter {
    pub fn new(
        base_url: impl Into<String>,
        key: impl Into<String>,
        model: impl Into<String>,
    ) -> Self {
        Self { base_url: base_url.into(), key: key.into(), model: model.into() }
    }

    pub async fn paint(&self, prompt: &str, aspect_ratio: &str) -> CommandResult<Vec<u8>> {
        let host = http::host_of(&self.base_url);
        let response = http::client()?
            .post(request_url(&self.base_url, &self.model))
            .timeout(REQUEST_TIMEOUT)
            .header("x-goog-api-key", &self.key)
            .json(&request_body(prompt, aspect_ratio))
            .send()
            .await
            .map_err(|e| http::transport_to(&host, &e))?;
        let status = response.status();
        if !status.is_success() {
            return Err(match status.as_u16() {
                404 => CommandError::new(
                    codes::NOT_FOUND,
                    format!("{host} does not know the model \"{}\"", self.model),
                ),
                // Gemini answers a bad key as a 400 too; the body is not
                // read, so a refusal is told by the status alone.
                400 | 422 => CommandError::new(
                    codes::INVALID,
                    format!(
                        "{host} did not accept the model \"{}\", the prompt or the key",
                        self.model
                    ),
                ),
                _ => http::status_error(&host, status, "image"),
            });
        }
        let bytes = http::read_capped(response, MAX_RESPONSE_BYTES, || {
            format!("{host} sent back more than this app will read")
        })
        .await?;
        let parsed: serde_json::Value = serde_json::from_slice(&bytes).map_err(|_| {
            CommandError::new(codes::UNREADABLE, format!("{host} did not send back a picture"))
        })?;
        super::picture_from_base64(&host, first_picture(&parsed))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_request_asks_for_an_image_in_a_shape() {
        assert_eq!(
            request_url("https://x/v1beta/", "gemini-image"),
            "https://x/v1beta/models/gemini-image:generateContent"
        );
        let body = request_body("a fox", "3:2");
        assert_eq!(body["contents"][0]["parts"][0]["text"], "a fox");
        assert_eq!(body["generationConfig"]["responseModalities"][0], "IMAGE");
        assert_eq!(body["generationConfig"]["imageConfig"]["aspectRatio"], "3:2");
    }

    #[test]
    fn the_first_inline_picture_is_taken_past_any_text() {
        let response = serde_json::json!({ "candidates": [{ "content": { "parts": [
            { "text": "Here you go" },
            { "inlineData": { "mimeType": "image/png", "data": "QUJD" } }
        ]}}]});
        assert_eq!(first_picture(&response), Some("QUJD"));
        assert_eq!(first_picture(&serde_json::json!({ "candidates": [] })), None);
    }
}
