//! How far the setup wizard has got. See [`crate::setup`].

use super::Vault;
use crate::error::Result;
use crate::setup::SetupProgress;
use jiff::Timestamp;

impl Vault {
    /// The wizard's record, or `None` for a vault that never had one (made
    /// before there was a wizard), which is never walked through it.
    pub fn setup_progress(&self) -> Result<Option<SetupProgress>> {
        self.read(|u| u.store.setup_progress())
    }

    /// Write the wizard's record whole, stamped.
    pub fn save_setup_progress(&self, progress: &SetupProgress) -> Result<SetupProgress> {
        self.writable()?;
        progress.validate()?;
        let mut stamped = progress.clone();
        stamped.updated_at = Some(Timestamp::now());
        self.write(|u| u.store.put_setup_progress(&stamped))?;
        Ok(stamped)
    }
}
