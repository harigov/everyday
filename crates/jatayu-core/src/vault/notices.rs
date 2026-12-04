//! Notices, as the vault sees them: the person's standing requests and
//! choices, and the router's log. See [`crate::notice`].
//!
//! Neither half calls `wrote()`: the router's log is bookkeeping about how
//! the person was reached, written beside whatever raised the notice, and a
//! command that raised a notice must not be seen to touch a record it never
//! declared. The person's half is changed by commands that declare
//! `Kind::Notice` themselves.

use super::Vault;
use crate::error::Result;
use crate::notice::{NoticeLog, NoticeSettings};

impl Vault {
    /// The person's half: standing requests, choices per source, being away.
    /// Defaults until something is saved.
    pub fn notice_settings(&self) -> Result<NoticeSettings> {
        Ok(self.read(|u| u.store.notice_settings())?.unwrap_or_default())
    }

    /// Read the person's half, change it with `change`, and save it, with no
    /// other such change in between -- and answer with what was stored.
    /// Saves only when `change` changed something.
    pub fn update_notice_settings<T>(
        &self,
        change: impl FnOnce(&mut NoticeSettings) -> Result<T>,
    ) -> Result<(NoticeSettings, T)> {
        let _writing = self
            .edit_locks
            .notice_settings
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        self.writable()?;
        let mut settings = self.notice_settings()?;
        let before = settings.clone();
        let out = change(&mut settings)?;
        if settings != before {
            self.read(|u| u.store.put_notice_settings(&settings))?;
        }
        Ok((settings, out))
    }

    /// The router's half: every notice it has seen lately. Empty until the
    /// router first saves.
    pub fn notice_log(&self) -> Result<NoticeLog> {
        Ok(self.read(|u| u.store.notice_log())?.unwrap_or_default())
    }

    /// Replace the router's half. Only the router writes it, from the one
    /// copy it keeps in memory, so there is nothing to merge.
    pub fn save_notice_log(&self, log: &NoticeLog) -> Result<()> {
        self.writable()?;
        self.read(|u| u.store.put_notice_log(log))
    }
}
