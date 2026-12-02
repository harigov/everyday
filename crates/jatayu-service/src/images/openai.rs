//! OpenAI's Images API, `POST /v1/images/generations`, at OpenAI or at any
//! base URL that speaks it -- OpenRouter's unified Image API, a server on
//! this machine.

use crate::error::{CommandError, CommandResult, codes};
use crate::http;
use std::time::Duration;

/// A picture is a few megabytes. This is headroom against a server that
/// answers with something that is not one.
const MAX_RESPONSE_BYTES: usize = 32 * 1024 * 1024;

/// OpenAI's own ceiling for a complex prompt is two minutes.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(120);

pub struct OpenAiPainter {
    base_url: String,
    /// `None` for a server on this machine that wants none: no bearer
    /// header is sent at all.
    key: Option<String>,
    model: String,
}

/// Where the request goes at `base_url`: `{base}/images/generations`, except
/// at OpenRouter, whose unified Image API is `{base}/images`.
pub fn images_url(base_url: &str) -> String {
    let base = base_url.trim_end_matches('/');
    if http::host_of(base).eq_ignore_ascii_case("openrouter.ai") {
        format!("{base}/images")
    } else {
        format!("{base}/images/generations")
    }
}

/// The request body, for `size` as the API takes it.
pub fn request_body(model: &str, prompt: &str, size: &str) -> serde_json::Value {
    serde_json::json!({
        "model": model,
        "prompt": prompt,
        "size": size,
        "n": 1,
        "output_format": "png",
    })
}

impl OpenAiPainter {
    pub fn new(base_url: impl Into<String>, key: Option<String>, model: impl Into<String>) -> Self {
        Self { base_url: base_url.into(), key, model: model.into() }
    }

    fn url(&self) -> String {
        images_url(&self.base_url)
    }

    fn host(&self) -> String {
        http::host_of(&self.base_url)
    }

    /// A 404 or 400 as something about this request; the rest as any model
    /// service's.
    fn status_error(&self, status: reqwest::StatusCode) -> CommandError {
        let host = self.host();
        match status.as_u16() {
            404 => CommandError::new(
                codes::NOT_FOUND,
                format!("{host} does not know the model \"{}\"", self.model),
            ),
            400 | 422 => CommandError::new(
                codes::INVALID,
                format!("{host} did not accept the model \"{}\" or the prompt", self.model),
            ),
            _ => http::status_error(&host, status, "image"),
        }
    }

    /// `size` is one the API takes as it is -- see
    /// [`super::Shape::openai_size`].
    pub async fn paint(&self, prompt: &str, size: &str) -> CommandResult<Vec<u8>> {
        let body = request_body(&self.model, prompt, size);
        let mut request = http::model_client(&self.base_url)?
            .post(self.url())
            .timeout(REQUEST_TIMEOUT)
            .json(&body);
        if let Some(key) = &self.key {
            request = request.bearer_auth(key);
        }
        let response = request.send().await.map_err(|e| http::transport_to(&self.host(), &e))?;
        let status = response.status();
        if !status.is_success() {
            return Err(self.status_error(status));
        }
        let host = self.host();
        let bytes = http::read_capped(response, MAX_RESPONSE_BYTES, || {
            format!("{host} sent back more than this app will read")
        })
        .await?;
        let parsed: serde_json::Value = serde_json::from_slice(&bytes).map_err(|_| {
            CommandError::new(codes::UNREADABLE, format!("{host} did not send back a picture"))
        })?;
        let b64 = parsed.pointer("/data/0/b64_json").and_then(|v| v.as_str());
        let png = super::picture_from_base64(&host, b64)?;
        Ok(png)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::extract::State;
    use axum::response::IntoResponse;
    use axum::routing::post;
    use std::sync::{Arc, Mutex};

    const PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";

    #[derive(Clone, Default)]
    struct Captured {
        body: Arc<Mutex<Option<serde_json::Value>>>,
        auth: Arc<Mutex<Option<String>>>,
    }

    async fn serve(
        State(captured): State<Captured>,
        headers: axum::http::HeaderMap,
        axum::Json(body): axum::Json<serde_json::Value>,
    ) -> impl IntoResponse {
        *captured.auth.lock().unwrap() =
            headers.get("authorization").and_then(|v| v.to_str().ok()).map(str::to_string);
        *captured.body.lock().unwrap() = Some(body);
        axum::Json(serde_json::json!({ "data": [{ "b64_json": PNG }] }))
    }

    async fn spawn(captured: Captured) -> String {
        let app =
            axum::Router::new().route("/v1/images/generations", post(serve)).with_state(captured);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(listener, app).await.ok();
        });
        format!("http://{addr}/v1")
    }

    #[tokio::test]
    async fn the_request_names_the_model_and_the_png_comes_back() {
        let captured = Captured::default();
        let base = spawn(captured.clone()).await;
        let painter = OpenAiPainter::new(base, Some("sk-secret".into()), "gpt-image-2.6-flare");
        let png = painter.paint("a red fox", "1024x1024").await.unwrap();
        assert!(png.starts_with(b"\x89PNG"));

        let body = captured.body.lock().unwrap().clone().unwrap();
        assert_eq!(body["model"], "gpt-image-2.6-flare");
        assert_eq!(body["prompt"], "a red fox");
        assert_eq!(body["size"], "1024x1024");
        assert_eq!(body["output_format"], "png");
        assert_eq!(captured.auth.lock().unwrap().as_deref(), Some("Bearer sk-secret"));
    }

    #[tokio::test]
    async fn a_keyless_server_is_sent_no_bearer() {
        let captured = Captured::default();
        let base = spawn(captured.clone()).await;
        OpenAiPainter::new(base, None, "local").paint("a fox", "1024x1024").await.unwrap();
        assert_eq!(captured.auth.lock().unwrap().as_deref(), None);
    }

    #[test]
    fn openrouter_has_its_own_path() {
        assert_eq!(
            images_url("https://openrouter.ai/api/v1/"),
            "https://openrouter.ai/api/v1/images"
        );
        assert_eq!(
            images_url("http://127.0.0.1:8080/v1"),
            "http://127.0.0.1:8080/v1/images/generations"
        );
        assert_eq!(request_body("m", "p", "1536x1024")["size"], "1536x1024");
    }
}
