//! How far the setup wizard has got -- see `jatayu_core::setup::SetupProgress`.
//!
//! A singleton with one sealed column and nothing in the clear, on the
//! pattern of `assistant_book`.

use jatayu_core::error::Result;
use jatayu_core::setup::{SetupProgress, setup_aad};

use crate::SqlStore;

impl SqlStore {
    pub(crate) fn read_setup_progress(&self) -> Result<Option<SetupProgress>> {
        self.get_singleton("setup_progress", &setup_aad())
    }

    pub(crate) fn write_setup_progress(&self, progress: &SetupProgress) -> Result<()> {
        self.put_singleton("setup_progress", &setup_aad(), progress)
    }
}
