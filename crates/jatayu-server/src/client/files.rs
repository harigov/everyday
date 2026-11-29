//! Files moved between this desktop and the computer holding its vault:
//! resuming an upload, streaming a download to disk.
//!
//! CONTRACT STUB (multi-user, wave 1b): the client owner writes these.

use super::RemoteClient;
use jatayu_service::Ctx;
use jatayu_service::error::{CommandError, CommandResult, codes};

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
    /// How many bytes of `upload` the other end holds, for resuming it.
    pub async fn upload_state(&self, ctx: &Ctx, upload: &str) -> CommandResult<UploadState> {
        let _ = (ctx, upload);
        Err(CommandError::new(codes::UNSUPPORTED, "resuming an upload is not built yet"))
    }

    /// Bytes `start..=end_incl` of file `id` written into `out` without
    /// holding them all; answers the start the server answered with and the
    /// file's total length.
    pub async fn file_to_writer(
        &self,
        id: &str,
        start: u64,
        end_incl: u64,
        out: &mut (dyn std::io::Write + Send),
    ) -> CommandResult<(u64, u64)> {
        let _ = (id, start, end_incl, out);
        Err(CommandError::new(codes::UNSUPPORTED, "streaming a download is not built yet"))
    }
}
