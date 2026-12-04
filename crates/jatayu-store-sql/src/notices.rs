//! Notices: the person's standing requests and the router's log -- see
//! `jatayu_core::notice`.
//!
//! A singleton with two sealed columns and nothing in the clear, on
//! `connections`' pattern: the person's half and the router's half are
//! written by different hands, so neither write may carry a stale copy of
//! the other over it.

use jatayu_core::error::Result;
use jatayu_core::notice::{NoticeLog, NoticeSettings, log_aad, settings_aad};

use crate::conn::SqlExt;
use crate::{SqlStore, vals};

impl SqlStore {
    pub(crate) fn read_notice_settings(&self) -> Result<Option<NoticeSettings>> {
        match self
            .read()
            .sealed("SELECT settings FROM notices WHERE id = 1 AND settings IS NOT NULL", &[])?
        {
            Some(sealed) => Ok(Some(self.unseal(&settings_aad(), &sealed)?)),
            None => Ok(None),
        }
    }

    pub(crate) fn write_notice_settings(&self, settings: &NoticeSettings) -> Result<()> {
        let data = self.seal(&settings_aad(), settings)?;
        self.write().execute(
            "INSERT INTO notices (id, settings) VALUES (1, ?1)
             ON CONFLICT (id) DO UPDATE SET settings = ?1",
            &vals![data],
        )?;
        Ok(())
    }

    pub(crate) fn read_notice_log(&self) -> Result<Option<NoticeLog>> {
        match self.read().sealed("SELECT log FROM notices WHERE id = 1 AND log IS NOT NULL", &[])? {
            Some(sealed) => Ok(Some(self.unseal(&log_aad(), &sealed)?)),
            None => Ok(None),
        }
    }

    pub(crate) fn write_notice_log(&self, log: &NoticeLog) -> Result<()> {
        let data = self.seal(&log_aad(), log)?;
        self.write().execute(
            "INSERT INTO notices (id, log) VALUES (1, ?1)
             ON CONFLICT (id) DO UPDATE SET log = ?1",
            &vals![data],
        )?;
        Ok(())
    }
}
