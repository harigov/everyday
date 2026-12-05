//! The administrator's view of a server a person is connected to.
//!
//! A person's connection holds a device token, which is a key to that
//! person's vault and to nothing administrative; an administrator's token is a
//! key to the administrator's routes and to no vault. They are different
//! credentials and this client keeps them apart: the administrator's token is
//! sent only to `/v1/admin`, and the person's device token and the device's
//! id header are never sent there. It rides the same pinned connection, so
//! the certificate the person pinned is the one it trusts.

use super::{ErrorForBody, RemoteClient, transport};
use crate::admin::wire::{AdminOp, Whoami};
use crate::wire::protocol_headers;
use jatayu_service::error::{CommandError, CommandResult};
use serde_json::Value;
use std::time::Duration;

/// Longest an administrator's request may take.
const ADMIN_TIMEOUT: Duration = Duration::from_secs(30);

/// The administrator's requests over a connection. See the module doc.
pub struct AdminClient {
    http: reqwest::Client,
    base: String,
    token: String,
}

impl std::fmt::Debug for AdminClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Never the token.
        f.debug_struct("AdminClient").field("base", &self.base).finish_non_exhaustive()
    }
}

impl RemoteClient {
    /// An administrator's view of the same pinned connection, holding
    /// `token`: the same certificate and address, a different credential.
    pub fn admin(&self, token: String) -> AdminClient {
        AdminClient { http: self.http.clone(), base: self.base.clone(), token }
    }
}

impl AdminClient {
    fn request(&self, method: reqwest::Method, path: &str) -> reqwest::RequestBuilder {
        // The administrator's token, and nothing that names a device: this
        // client is not a window of anybody's.
        protocol_headers(self.http.request(method, format!("{}{path}", self.base)))
            .header("authorization", format!("Bearer {}", self.token))
            .timeout(ADMIN_TIMEOUT)
    }

    /// Ask the server `op`, and answer what it said, unchanged. An error the
    /// server gave -- `unauthorized`, `forbidden`, `not_found`, `conflict`,
    /// `locked` -- arrives as the code it was sent with.
    pub async fn send(&self, op: &AdminOp) -> CommandResult<Value> {
        let (method, path, body) = op.route().map_err(|m| CommandError::new("invalid", m))?;
        let method = reqwest::Method::from_bytes(method.as_str().as_bytes())
            .map_err(|e| CommandError::new("invalid", e.to_string()))?;
        let mut request = self.request(method, &path);
        if let Some(body) = body {
            request = request.json(&body);
        }
        let response = request.send().await.map_err(transport)?;
        let text = response.error_for_body().await?.text().await.map_err(transport)?;
        if text.trim().is_empty() {
            return Ok(Value::Null);
        }
        serde_json::from_str(&text)
            .map_err(|e| CommandError::new("network", format!("that computer's answer: {e}")))
    }

    /// Whether the token is good, and which server this is: the cheap call
    /// the app makes before it keeps a token.
    pub async fn whoami(&self) -> CommandResult<Whoami> {
        let answer = self.send(&AdminOp::Whoami).await?;
        serde_json::from_value(answer)
            .map_err(|e| CommandError::new("network", format!("that computer's answer: {e}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::{HeaderMap, StatusCode};
    use std::sync::{Arc, Mutex};

    type Seen = Arc<Mutex<Vec<(String, String, Vec<(String, String)>, String)>>>;

    /// An administrator's routes on this machine that record what they are sent
    /// and answer `status`.
    async fn stub(status: StatusCode, body: &'static str) -> (String, Seen) {
        let seen: Seen = Arc::default();
        let record = seen.clone();
        let app = axum::Router::new().fallback(
            move |method: axum::http::Method,
                  uri: axum::http::Uri,
                  headers: HeaderMap,
                  text: String| {
                let record = record.clone();
                async move {
                    let headers = headers
                        .iter()
                        .map(|(k, v)| (k.to_string(), v.to_str().unwrap_or("").to_string()))
                        .collect();
                    record.lock().unwrap().push((
                        method.to_string(),
                        uri.to_string(),
                        headers,
                        text,
                    ));
                    (status, body)
                }
            },
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        (base, seen)
    }

    fn client(base: &str) -> AdminClient {
        AdminClient { http: reqwest::Client::new(), base: base.into(), token: "admin-token".into() }
    }

    #[tokio::test]
    async fn a_request_carries_the_administrators_token_and_no_device() {
        let (base, seen) = stub(StatusCode::OK, r#"{"users":[]}"#).await;
        let answer = client(&base).send(&AdminOp::Users).await.unwrap();
        assert_eq!(answer, serde_json::json!({"users": []}));
        let seen = seen.lock().unwrap();
        let (method, uri, headers, _) = &seen[0];
        assert_eq!((method.as_str(), uri.as_str()), ("GET", "/v1/admin/users"));
        let header = |name: &str| {
            headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
        };
        assert_eq!(header("authorization"), Some("Bearer admin-token"));
        assert_eq!(header("x-jatayu-client"), None, "a device id went to the admin routes");
    }

    #[tokio::test]
    async fn a_body_goes_as_json_and_a_refusal_keeps_its_code() {
        let (base, seen) = stub(
            StatusCode::UNAUTHORIZED,
            r#"{"code":"unauthorized","message":"This token is not an administrator's."}"#,
        )
        .await;
        let invite = AdminOp::Invite {
            handle: "alma".into(),
            display_name: None,
            days: Some(3),
            host: None,
        };
        let refused = client(&base).send(&invite).await.unwrap_err();
        assert_eq!(refused.code, "unauthorized");
        let seen = seen.lock().unwrap();
        let (method, uri, _, body) = &seen[0];
        assert_eq!((method.as_str(), uri.as_str()), ("POST", "/v1/admin/users"));
        assert_eq!(
            serde_json::from_str::<Value>(body).unwrap(),
            serde_json::json!({"handle": "alma", "days": 3})
        );
    }

    #[tokio::test]
    async fn an_operation_that_is_not_a_request_is_never_sent() {
        let (base, seen) = stub(StatusCode::OK, "{}").await;
        let bad = AdminOp::Remove { handle: "../x".into() };
        assert_eq!(client(&base).send(&bad).await.unwrap_err().code, "invalid");
        assert!(seen.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn the_token_is_never_printed() {
        let c = client("http://x");
        assert!(!format!("{c:?}").contains("admin-token"));
    }
}
