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

    /// The apps the person switched off -- interface section ids, `"mail"` --
    /// whose tools the assistant is not offered (see
    /// [`crate::agent::tools::Domain::app`]) and whose names its prompt leaves
    /// out. Never the journal, which cannot be switched off. Empty for a vault
    /// with no record, and for one whose record cannot be read: a switch that
    /// cannot be read switches nothing off.
    pub fn apps_off(&self) -> Vec<String> {
        match self.setup_progress() {
            Ok(Some(progress)) => {
                progress.apps_off.into_iter().filter(|app| app != "journal").collect()
            }
            _ => Vec::new(),
        }
    }

    /// Whether the person switched `app` (an interface section id) off.
    pub fn app_off(&self, app: &str) -> bool {
        self.apps_off().iter().any(|off| off == app)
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
