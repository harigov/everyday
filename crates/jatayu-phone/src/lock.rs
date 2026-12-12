//! The app lock: asking who is holding the phone, and noting how long the app
//! was out of sight.
//!
//! The system does the asking (Face ID or Touch ID on an iPhone, the
//! biometric prompt on Android), with the phone's passcode as the way out, so
//! nothing here sees a face, a finger or a passcode. The shell decides what a
//! yes, a no or a long absence means; see `docs/plans/app-lock.md`.

use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use tauri::Runtime;

use crate::{NO_ARGS, Phone, Result};

/// How this phone can ask who is holding it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LockMethod {
    FaceId,
    TouchId,
    OpticId,
    /// Android, which does not say whether it is a face or a finger.
    Biometrics,
    /// No face or finger set up, or not allowed: the passcode alone.
    Passcode,
}

/// What the phone can ask with, as the native side sees it now.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LockStatus {
    /// None when the phone cannot ask at all.
    #[serde(default)]
    pub method: Option<LockMethod>,
    /// Why it cannot, in a sentence for a person ("Set a passcode on this
    /// iPhone first"); none when it can.
    #[serde(default)]
    pub reason: Option<String>,
}

/// How an asking ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LockOutcome {
    /// It is the phone's owner, or somebody who knows its passcode.
    Yes,
    /// The person gave up, or the app was put away, or another asking ended
    /// this one.
    Cancelled,
    /// Refused, or the phone cannot ask.
    No,
}

/// What [`Phone::lock_ask`] was answered.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LockAnswer {
    pub outcome: LockOutcome,
    /// In a sentence, when there is something to say.
    #[serde(default)]
    pub why: Option<String>,
}

#[derive(Deserialize)]
struct AwayAnswer {
    ms: i64,
}

impl<R: Runtime> Phone<R> {
    /// What the phone can ask with, and when it cannot, why.
    pub async fn lock_status(&self) -> Result<LockStatus> {
        self.run("lockStatus", NO_ARGS).await
    }

    /// Show the system's prompt, with `reason` as what it says it is for, and
    /// answer when it ends. Asking while a prompt is up ends that prompt,
    /// which answers [`LockOutcome::Cancelled`]. Asked before the app is in
    /// front, it waits until it is, so it must not be given a limit that
    /// stops waiting for the person.
    pub async fn lock_ask(&self, reason: &str) -> Result<LockAnswer> {
        self.run("lockAsk", serde_json::json!({ "reason": reason })).await
    }

    /// From now on (`on`) note when the app leaves the front, and cover the
    /// app switcher's picture of it; or (off) stop both.
    pub async fn lock_watch(&self, on: bool) -> Result<()> {
        let _: Value = self.run("lockWatch", serde_json::json!({ "on": on })).await?;
        Ok(())
    }

    /// How long the app was away since this was last asked, which is then
    /// forgotten; nothing if it was not. Away is the app off the screen, not
    /// a notification pulled down over it.
    pub async fn lock_away(&self) -> Result<Duration> {
        let answer: AwayAnswer = self.run("lockAway", NO_ARGS).await?;
        Ok(Duration::from_millis(u64::try_from(answer.ms).unwrap_or(0)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_reads_what_the_phone_sends() {
        let can: LockStatus = serde_json::from_str(r#"{"method":"faceId","reason":null}"#).unwrap();
        assert_eq!(can.method, Some(LockMethod::FaceId));
        assert!(can.reason.is_none());
        let cannot: LockStatus = serde_json::from_str(
            r#"{"method":null,"reason":"Set a passcode on this iPhone first"}"#,
        )
        .unwrap();
        assert_eq!(cannot.method, None);
        assert_eq!(cannot.reason.as_deref(), Some("Set a passcode on this iPhone first"));
        let android: LockStatus = serde_json::from_str(r#"{"method":"biometrics"}"#).unwrap();
        assert_eq!(android.method, Some(LockMethod::Biometrics));
    }

    #[test]
    fn answers_read_what_the_phone_sends() {
        let cancelled: LockAnswer = serde_json::from_str(r#"{"outcome":"cancelled"}"#).unwrap();
        assert_eq!(cancelled.outcome, LockOutcome::Cancelled);
        assert!(cancelled.why.is_none());
        let refused: LockAnswer =
            serde_json::from_str(r#"{"outcome":"no","why":"Too many tries"}"#).unwrap();
        assert_eq!(refused.outcome, LockOutcome::No);
        assert_eq!(refused.why.as_deref(), Some("Too many tries"));
    }

    #[test]
    fn away_reads_milliseconds() {
        let away: AwayAnswer = serde_json::from_str(r#"{"ms":1500}"#).unwrap();
        assert_eq!(away.ms, 1500);
        assert_eq!(Duration::from_millis(u64::try_from(-5_i64).unwrap_or(0)), Duration::ZERO);
    }
}
