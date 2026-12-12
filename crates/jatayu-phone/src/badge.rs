//! The number on the app's icon.

#[cfg(not(target_os = "android"))]
use serde_json::Value;
use tauri::Runtime;

#[cfg(target_os = "android")]
use crate::Error;
use crate::{Phone, Result};

impl<R: Runtime> Phone<R> {
    /// iOS: the number on the app's icon on the Home Screen, 0 for none. The
    /// person is asked to let the app badge the first time there is a
    /// number; refused, nothing shows and nothing fails. Android answers
    /// [`Error::Unsupported`]: its launchers count notifications themselves.
    pub async fn set_badge(&self, count: u64) -> Result<()> {
        #[cfg(target_os = "android")]
        {
            let _ = count;
            Err(Error::Unsupported("an Android launcher counts notifications itself".into()))
        }
        #[cfg(not(target_os = "android"))]
        {
            let count = i64::try_from(count).unwrap_or(i64::MAX);
            let _: Value = self.run("setBadge", serde_json::json!({ "count": count })).await?;
            Ok(())
        }
    }
}
