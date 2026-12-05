//! The one error type this crate returns, and the [`Result`] alias over it.
//!
//! Flat rather than nested per domain, and deliberately: a caller almost never
//! wants to know *which* layer failed, it wants to know whether to ask for a
//! password, show a conflict, or say something went wrong. The variants are
//! therefore named after what the reader must do about them -- [`Error::Locked`],
//! [`Error::Conflict`], [`Error::BadPassword`] -- rather than after where they
//! were raised.

use std::path::PathBuf;

/// Every fallible operation in the Jatayu core returns this error.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("vault is locked")]
    Locked,

    #[error("incorrect password")]
    BadPassword,

    #[error("vault at {0} is already initialised")]
    AlreadyInitialised(PathBuf),

    #[error("no vault found at {0}")]
    NoVault(PathBuf),

    #[error(
        "unsupported vault version {found} (this build reads version {supported}){}",
        if *found < *supported {
            "; this vault was made before Jatayu 1.0 -- upgrade it once with `jatayu-upgrade`, \
             built from the source (see the README; vaults kept in SQLite only)"
        } else {
            "; it was made by a newer Jatayu"
        }
    )]
    UnsupportedVaultVersion { found: u32, supported: u32 },

    #[error("unknown storage backend {0:?}")]
    UnknownBackend(String),

    #[error("unknown cipher suite {0:?}")]
    UnknownCipher(String),

    #[error("{kind} {id} not found")]
    NotFound { kind: &'static str, id: String },

    #[error("decryption failed: the data is corrupt or the wrong key was used")]
    Decrypt,

    #[error("this backend does not support {0}")]
    Unsupported(&'static str),

    #[error("this vault is open for writing by {holder}; this copy is read-only")]
    VaultInUse { holder: String },

    #[error("{kind} was changed elsewhere since you loaded it")]
    Conflict { kind: &'static str },

    #[error("invalid data: {0}")]
    Invalid(String),

    /// A caller has enqueued too many mail ops this turn, or this minute --
    /// see `jatayu_service::Service::check_mail_rate_limit`, the one
    /// place this is ever constructed. Its own variant rather than another
    /// [`Error::Invalid`], so the distinct code survives the trip from a
    /// [`crate::agent::tools::ToolContext::mail_rate_limit`] hook, through
    /// [`crate::agent::tools::dispatch`], to the command layer that turns
    /// this into `codes::RATE_LIMITED` rather than `codes::INVALID` --
    /// which matters to a model reading the refusal exactly as much as a
    /// person does: "slow down" and "that was wrong" are different things
    /// to do next.
    #[error("too many mail actions: {0}")]
    RateLimited(String),

    /// A person's share of the server's models is used up for the month.
    /// Built only by the shared door on a multi-user server
    /// ([`crate::usage::QuotaReached`]); the text already carries the
    /// `quota_reached:` mark and a plain sentence, so it is shown as it is.
    #[error("{0}")]
    QuotaReached(String),

    #[error("io error at {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    #[error(transparent)]
    RawIo(#[from] std::io::Error),

    #[error("serialisation error: {0}")]
    Serde(#[from] serde_json::Error),

    #[error("storage backend error: {0}")]
    Backend(#[source] Box<dyn std::error::Error + Send + Sync>),
}

impl Error {
    /// Attach a path to an [`std::io::Error`] for a much friendlier message.
    pub fn io(path: impl Into<PathBuf>, source: std::io::Error) -> Self {
        Error::Io { path: path.into(), source }
    }

    pub fn not_found(kind: &'static str, id: impl std::fmt::Display) -> Self {
        Error::NotFound { kind, id: id.to_string() }
    }

    pub fn backend<E>(e: E) -> Self
    where
        E: std::error::Error + Send + Sync + 'static,
    {
        Error::Backend(Box::new(e))
    }

    /// Stable machine-readable code, surfaced to the UI so it can react to
    /// e.g. `locked` without string-matching human prose.
    pub fn code(&self) -> &'static str {
        match self {
            Error::Locked => "locked",
            Error::BadPassword => "bad_password",
            Error::AlreadyInitialised(_) => "already_initialised",
            Error::NoVault(_) => "no_vault",
            Error::UnsupportedVaultVersion { .. } => "unsupported_version",
            Error::UnknownBackend(_) => "unknown_backend",
            Error::UnknownCipher(_) => "unknown_cipher",
            Error::NotFound { .. } => "not_found",
            Error::Decrypt => "decrypt_failed",
            Error::Unsupported(_) => "unsupported",
            Error::VaultInUse { .. } => "vault_in_use",
            Error::Conflict { .. } => "conflict",
            Error::Invalid(_) => "invalid",
            // Matches `jatayu_service::error::codes::RATE_LIMITED`
            // exactly -- see `Error::RateLimited`'s own doc for why that
            // has to be true.
            Error::RateLimited(_) => "rate_limited",
            Error::QuotaReached(_) => "quota_reached",
            Error::Io { .. } | Error::RawIo(_) => "io",
            Error::Serde(_) => "serde",
            Error::Backend(_) => "backend",
        }
    }
}

pub type Result<T, E = Error> = std::result::Result<T, E>;
