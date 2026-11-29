//! Files moved between this desktop and the computer holding its vault:
//! resuming an upload, streaming a download to disk.
//!
//! Both are for a desktop that reads and writes its own files: it uploads what
//! it picked, and downloads to its own disk, rather than asking the computer
//! holding the vault to reach into it.

use super::{ErrorForBody, RemoteClient, parse_content_range, transport};
use jatayu_service::Ctx;
use jatayu_service::error::{CommandError, CommandResult};

/// How far an upload got: what `upload_status` answers.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct UploadState {
    pub upload: String,
    pub received: u64,
    pub size: u64,
    pub name: String,
}

impl RemoteClient {
    /// How many bytes of `upload` the other end holds, for resuming it: ask
    /// where it got to rather than guess, because a chunk that landed while
    /// its answer was lost is the one a blind retry would send twice.
    pub async fn upload_state(&self, ctx: &Ctx, upload: &str) -> CommandResult<UploadState> {
        let value =
            self.call(ctx, "upload_status", serde_json::json!({ "upload": upload })).await?;
        serde_json::from_value(value)
            .map_err(|e| CommandError::new("network", format!("that computer's answer: {e}")))
    }

    /// Bytes `start..=end_incl` of file `id` written into `out` as they
    /// arrive, so a large file is never held whole; answers the start the
    /// server answered with and the file's total length.
    ///
    /// The start is the server's word, not the caller's: a server that
    /// answered the whole file (`200`, no range) answers `(0, length)`, and a
    /// caller resuming at an offset sees that it was given more than it asked
    /// for. Not cached, as [`RemoteClient::file_range`] is not.
    pub async fn file_to_writer(
        &self,
        id: &str,
        start: u64,
        end_incl: u64,
        out: &mut (dyn std::io::Write + Send),
    ) -> CommandResult<(u64, u64)> {
        let mut response = self
            .request(reqwest::Method::GET, &crate::wire::path::file(id))
            .header("range", format!("bytes={start}-{end_incl}"))
            .send()
            .await
            .map_err(transport)?
            .error_for_body()
            .await?;
        let partial = response.status() == reqwest::StatusCode::PARTIAL_CONTENT;
        let placed = response
            .headers()
            .get(reqwest::header::CONTENT_RANGE)
            .and_then(|v| v.to_str().ok())
            .and_then(parse_content_range);
        let announced = response.content_length();
        let mut written = 0u64;
        while let Some(chunk) = response.chunk().await.map_err(transport)? {
            out.write_all(&chunk)
                .map_err(|e| CommandError::new("io", format!("could not write the file: {e}")))?;
            written += chunk.len() as u64;
        }
        match (partial, placed) {
            (true, Some(placed)) => Ok(placed),
            (true, None) => Err(CommandError::new("network", "that file had no length")),
            // A `200` is the whole file.
            (false, _) => Ok((0, announced.unwrap_or(written))),
        }
    }
}
