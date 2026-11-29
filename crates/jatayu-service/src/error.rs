//! The error type every command answers with.
//!
//! Commands reject with `{ code, message }` rather than a bare string, so a
//! caller can react to `locked` or `bad_password` structurally instead of
//! matching on English prose that translation would break. It crosses the
//! JavaScript bridge, and it crosses the wire: `Deserialize` is what lets a
//! remote client hand the interface the same error the server raised, rather
//! than flattening everything a network can do into `unknown`.

use jatayu_core::Error;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommandError {
    pub code: String,
    pub message: String,
}

impl From<Error> for CommandError {
    fn from(e: Error) -> Self {
        Self { code: e.code().to_string(), message: e.to_string() }
    }
}

impl CommandError {
    pub fn new(code: &str, message: impl Into<String>) -> Self {
        Self { code: code.into(), message: message.into() }
    }
}

impl std::fmt::Display for CommandError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

/// So that a caller can put this *behind* an error of its own rather than
/// flattening it into one.
///
/// The command line does exactly that: `jatayu do` reports a tool that
/// failed as a cause under `error:`, which needs a `source()` to hang it
/// from. Without this it had to `format!` the code and message into a string
/// and pick a variant to carry it, and the variant it picked said "invalid
/// data" over a disk that was full.
impl std::error::Error for CommandError {}

pub type CommandResult<T> = Result<T, CommandError>;

/// The answer for a request the meter refused before it was sent: the
/// quota's own sentence, under [`codes::QUOTA_REACHED`].
///
/// For the senders that are not a model conversation -- the decision model,
/// speech, voices, pictures -- which answer in [`CommandError`]s. A chat
/// request refused mid-turn cannot, since rig turns its error into text, and
/// is recognised by the marker in that text instead: see
/// [`jatayu_core::usage::is_quota_text`].
pub fn quota_reached(refused: jatayu_core::usage::QuotaReached) -> CommandError {
    CommandError::new(codes::QUOTA_REACHED, refused.to_string())
}

impl CommandError {
    /// Whether this is a refusal because a month's share is used up, from
    /// the door (its own code) or from a turn that rig reported as text.
    ///
    /// What background work asks before deciding to try again later instead
    /// of giving up: a cap that holds until the first of the month is not a
    /// failure to count, or to tell anyone about.
    pub fn is_quota(&self) -> bool {
        self.code == codes::QUOTA_REACHED || jatayu_core::usage::is_quota_text(&self.message)
    }
}

/// Refuse a change to the machine's models unless the caller is the server's
/// administrator, on a server holding several people.
///
/// The models, their files and the GPU time they take belong to the machine,
/// not to anybody's vault; one person deleting a model, or filling the disk
/// with a download, would be doing it to everyone else. On a personal
/// installation the person *is* the administrator, and this never refuses.
pub fn require_models_admin(ctx: &crate::ctx::Ctx) -> CommandResult<()> {
    if jatayu_core::host::is_multi_user() && !ctx.holds(crate::ctx::Scope::Admin) {
        return Err(CommandError::new(
            codes::FORBIDDEN,
            "models belong to the server; ask its administrator",
        ));
    }
    Ok(())
}

/// Every code a `CommandError` from this crate can carry.
///
/// `CommandError::new` took a bare string literal at each call site, so
/// `jatayu-server`'s HTTP status map -- the one other place that has to
/// know every code that exists -- could only cover the ones somebody had
/// remembered to add a case for. `bad_password`, `vault_in_use` and five
/// others were arriving as a bare 500 for want of a line in that match. This
/// is the list both sides now read from: every code [`jatayu_core::Error`]
/// produces, by its own [`Error::code`](jatayu_core::Error::code), and
/// every code this crate mints of its own. The literals inside this crate
/// still exist -- a constant does not stop meaning what it says -- but they
/// now spell the same word as `ALL`, so a new one is a compile error in the
/// status map's test rather than a silent 500.
pub mod codes {
    // ---- from `jatayu_core::Error::code` -------------------------------
    pub const LOCKED: &str = "locked";
    pub const BAD_PASSWORD: &str = "bad_password";
    pub const ALREADY_INITIALISED: &str = "already_initialised";
    pub const NO_VAULT: &str = "no_vault";
    pub const UNSUPPORTED_VERSION: &str = "unsupported_version";
    pub const UNKNOWN_BACKEND: &str = "unknown_backend";
    pub const UNKNOWN_CIPHER: &str = "unknown_cipher";
    pub const NOT_FOUND: &str = "not_found";
    pub const DECRYPT_FAILED: &str = "decrypt_failed";
    pub const UNSUPPORTED: &str = "unsupported";
    pub const VAULT_IN_USE: &str = "vault_in_use";
    pub const CONFLICT: &str = "conflict";
    pub const INVALID: &str = "invalid";
    pub const IO: &str = "io";
    pub const SERDE: &str = "serde";
    pub const BACKEND: &str = "backend";
    /// A person's month of the server's shared models, or of one kind of
    /// them, is used up. Not [`RATE_LIMITED`]: a client retries that, and
    /// nothing retried would change this until the month turns. The message
    /// is a sentence for a person, with the date it starts again.
    pub const QUOTA_REACHED: &str = "quota_reached";

    // ---- minted by this crate ---------------------------------------------
    pub const AGENT: &str = "agent";
    pub const BUSY: &str = "busy";
    pub const CONFIRM_REQUIRED: &str = "confirm_required";
    pub const FORBIDDEN: &str = "forbidden";
    /// A paired desktop asked for an owner-only change that moves a secret
    /// without a fresh password proof. Answer: ask for the password, call
    /// `verify_password`, and try again. See `Ctx::require_trusted`.
    pub const PROOF_NEEDED: &str = "proof_needed";
    pub const INTERNAL: &str = "internal";
    pub const NETWORK: &str = "network";
    /// A request that never reached its server: no connection, or no answer in
    /// time. [`NETWORK`] is a server that answered and failed. What tells a
    /// machine that is offline from a server that is down -- see
    /// `crate::trouble`. Shown the same way.
    pub const UNREACHABLE: &str = "unreachable";
    pub const NOT_AN_IMAGE: &str = "not_an_image";
    /// `weather` (the command) was asked with no place and the profile has
    /// none either. Its own code, distinct from [`INVALID`], because the
    /// interface turns this one into a button -- "Set your location in
    /// Settings → About You" -- rather than a sentence; see
    /// `domains::weather`'s own doc.
    pub const NO_LOCATION: &str = "no_location";
    pub const PANIC: &str = "panic";
    pub const QUICK: &str = "quick";
    /// [`Service::check_mail_rate_limit`](crate::service::Service::check_mail_rate_limit)
    /// refused: this caller has enqueued too many mail ops this turn, or
    /// this minute.
    pub const RATE_LIMITED: &str = "rate_limited";
    pub const RETRY: &str = "retry";
    pub const TOO_LARGE: &str = "too_large";
    pub const UNKNOWN_COMMAND: &str = "unknown_command";
    pub const UNKNOWN_TOOL: &str = "unknown_tool";
    pub const UNREADABLE: &str = "unreadable";
    /// A device asked to unlock the vault, but the server holds no wrap for
    /// it: device unlock was never enabled for that device, or the device was
    /// revoked. The app falls back to the password.
    pub const NO_DEVICE_KEY: &str = "no_device_key";
    /// The device's key did not open the wrap it was sent. Distinct from a
    /// wrong password: the device's copy of the key is stale or damaged, and
    /// it should forget it and ask for the password once.
    pub const BAD_DEVICE_KEY: &str = "bad_device_key";

    // ---- OAuth sign-in (`domains::signin`, `jatayu_mail::oauth`) --------
    /// The authorization code or refresh token is no longer good. There is
    /// nothing to retry: the account has to sign in again.
    pub const INVALID_GRANT: &str = "invalid_grant";
    /// The client id or client secret is wrong. Shown to the user plainly --
    /// the fix is theirs, not a retry.
    pub const INVALID_CLIENT: &str = "invalid_client";
    /// The provider answered, but not with a token and not with one of the
    /// two errors above -- an unrecognised error code from the token
    /// endpoint, or the person declining consent at the authorization
    /// endpoint.
    pub const PROVIDER: &str = "provider";
    /// Nobody came back from the browser inside the sign-in's ten minutes.
    pub const TIMED_OUT: &str = "timed_out";
    /// `cancel_oauth_sign_in` was called on this flow before it finished.
    pub const CANCELLED: &str = "cancelled";

    /// Every constant above, for a test to check off against a status map or
    /// a match arm rather than trusting that this list and that one were
    /// kept in step by hand.
    pub const ALL: &[&str] = &[
        LOCKED,
        BAD_PASSWORD,
        ALREADY_INITIALISED,
        NO_VAULT,
        UNSUPPORTED_VERSION,
        UNKNOWN_BACKEND,
        UNKNOWN_CIPHER,
        NOT_FOUND,
        DECRYPT_FAILED,
        UNSUPPORTED,
        VAULT_IN_USE,
        CONFLICT,
        INVALID,
        IO,
        SERDE,
        BACKEND,
        QUOTA_REACHED,
        AGENT,
        BUSY,
        CONFIRM_REQUIRED,
        FORBIDDEN,
        INTERNAL,
        NETWORK,
        UNREACHABLE,
        NOT_AN_IMAGE,
        NO_LOCATION,
        PANIC,
        QUICK,
        RATE_LIMITED,
        RETRY,
        TOO_LARGE,
        UNKNOWN_COMMAND,
        UNKNOWN_TOOL,
        UNREADABLE,
        NO_DEVICE_KEY,
        BAD_DEVICE_KEY,
        INVALID_GRANT,
        INVALID_CLIENT,
        PROVIDER,
        TIMED_OUT,
        CANCELLED,
    ];
}

/// What a [`ToolContext::mail_rate_limit`](jatayu_core::agent::tools::ToolContext::mail_rate_limit)
/// hook maps [`Service::check_mail_rate_limit`](crate::service::Service::check_mail_rate_limit)'s
/// own [`CommandResult`] into -- the one place both `agent.rs` and
/// `domains::meta::run_tool` build that closure, so the mapping is written
/// once. [`codes::RATE_LIMITED`] survives the trip as
/// [`jatayu_core::error::Error::RateLimited`]; everything else becomes
/// [`jatayu_core::error::Error::Invalid`], which is the honest answer for
/// a refusal this function does not otherwise expect to see.
pub fn mail_rate_limit_error(e: CommandError) -> jatayu_core::error::Error {
    if e.code == codes::RATE_LIMITED {
        jatayu_core::error::Error::RateLimited(e.message)
    } else {
        jatayu_core::error::Error::Invalid(e.message)
    }
}
