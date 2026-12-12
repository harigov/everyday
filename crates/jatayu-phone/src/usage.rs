//! App usage: which apps were in front, and from when to when.

use serde::{Deserialize, Serialize};
use tauri::Runtime;

use crate::{Phone, Result};

/// One unbroken run of one app in front, as the phone saw it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UsageRun {
    /// Android: the package (`com.instagram.android`); iOS: the bundle id.
    pub app: String,
    /// The name the phone shows for it ("Instagram"); empty when unknown.
    #[serde(default)]
    pub name: String,
    /// Milliseconds since the epoch.
    pub start_ms: i64,
    pub end_ms: i64,
}

/// What [`Phone::usage_since`] read.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UsageRead {
    #[serde(default)]
    pub runs: Vec<UsageRun>,
    /// Where the next read may start from, ms since the epoch. Android: the
    /// phone's clock when it read. iOS: the start of the hour it read in,
    /// since only hours that are over are read.
    pub now_ms: i64,
    /// Android: the earliest start of a run still open at `now_ms` (and so
    /// sent ending then), or none. The next read is given it back as
    /// `from_ms`, so that it sees where that run began however long ago, and
    /// sends it whole. Always none on iOS.
    #[serde(default)]
    pub open_from_ms: Option<i64>,
}

impl<R: Runtime> Phone<R> {
    /// The runs of apps in front since `since_ms`.
    ///
    /// Android: a run already open at `since_ms` comes back whole, and one
    /// still open comes back ending now. Events are read from an hour before
    /// `since_ms`, or from `from_ms` when that is earlier -- the last read's
    /// [`UsageRead::open_from_ms`], so that an app in front for longer than
    /// an hour is still seen to have started (Android keeps about ten days
    /// of events, and nothing older is read). So consecutive reads overlap,
    /// which the vault's merge takes as the same time, not more of it.
    ///
    /// iOS ignores `from_ms`: it reads the hours that are over since
    /// `since_ms`, each app's time in an hour laid end to end with the
    /// others' from the top of the hour.
    pub async fn usage_since(&self, since_ms: i64, from_ms: Option<i64>) -> Result<UsageRead> {
        let args = serde_json::json!({ "sinceMs": since_ms, "fromMs": from_ms });
        self.run("usageSince", args).await
    }
}
