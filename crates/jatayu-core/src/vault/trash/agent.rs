//! Capture and restore for `crate::trash::agent`'s payloads. See the parent
//! module's contract.

use super::TrashPayload;
use crate::error::Result;
use crate::trash::agent::{TrashedConversation, TrashedMemory, TrashedRoutine, TrashedSkill};
use crate::vault::Vault;

impl TrashPayload for TrashedMemory {
    /// Written straight back rather than through `save_memory`: that trims
    /// its group to a ceiling, and putting one memory back must not delete
    /// another.
    fn restore(self, vault: &Vault) -> Result<()> {
        vault.writable()?;
        self.memory.validate()?;
        vault.with_agent(|a| a.put_memory(&self.memory))?;
        vault.wrote(crate::record::RecordKind::Memory, self.memory.id);
        Ok(())
    }
}

impl TrashPayload for TrashedSkill {
    fn restore(self, vault: &Vault) -> Result<()> {
        vault.save_skill(&self.skill)
    }
}

impl TrashPayload for TrashedRoutine {
    fn restore(self, vault: &Vault) -> Result<()> {
        vault.restore_routine(&self.routine)
    }
}

impl TrashPayload for TrashedConversation {
    fn restore(self, vault: &Vault) -> Result<()> {
        vault.save_conversation(&self.conversation)?;
        // Writing the messages re-tracks the files they held, which the
        // delete let go of.
        vault.save_messages(&self.messages)
    }
}
