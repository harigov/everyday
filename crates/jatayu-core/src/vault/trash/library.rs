//! Capture and restore for `crate::trash::library`'s payloads. See the parent
//! module's contract.

use super::TrashPayload;
use crate::error::Result;
use crate::record::RecordKind;
use crate::trash::library::{TrashedAlbum, TrashedItem, TrashedLog, TrashedShelf};
use crate::vault::Vault;

impl TrashPayload for TrashedShelf {
    /// The shelf first, then what stood on it: an item cannot be saved on a
    /// shelf that is not there.
    fn restore(self, vault: &Vault) -> Result<()> {
        vault.save_kind(&self.shelf)?;
        vault.save_items(&self.items)?;
        for log in &self.logs {
            vault.save_log(log)?;
        }
        Ok(())
    }
}

impl TrashPayload for TrashedItem {
    fn restore(self, vault: &Vault) -> Result<()> {
        vault.save_item(&self.item)?;
        for log in &self.logs {
            vault.save_log(log)?;
        }
        Ok(())
    }
}

impl TrashPayload for TrashedLog {
    fn restore(self, vault: &Vault) -> Result<()> {
        vault.save_log(&self.log)
    }
}

impl TrashPayload for TrashedAlbum {
    /// The album under its own id with its dates as they were (`save_album`
    /// would stamp them anew), then the files it still has a place for: one
    /// the catalog has since let go of is left out rather than failing the
    /// whole album.
    fn restore(self, vault: &Vault) -> Result<()> {
        vault.writable()?;
        let id = self.album.id;
        vault.with_files(|s| {
            s.put_album(&self.album)?;
            let held: Vec<_> = s.get_files(&self.files)?.into_iter().map(|f| f.id).collect();
            let members: Vec<_> = self.files.iter().copied().filter(|f| held.contains(f)).collect();
            if members.is_empty() {
                return Ok(());
            }
            s.add_to_album(id, &members)
        })?;
        vault.wrote(RecordKind::Album, id);
        Ok(())
    }
}
