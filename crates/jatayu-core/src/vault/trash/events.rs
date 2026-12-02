//! Capture and restore for `crate::trash::events`'s payloads. See the parent
//! module's contract.
//!
//! The vault only ever writes an event back to a calendar that is not an
//! account's. An account's calendar is the server's to hold: an event written
//! only here would be swept away by the next sync, so putting one back goes
//! through the server first, in `jatayu_service::accountcal::restore`, which
//! is also where the event is kept (the delete that removes it is the
//! server's, not the vault's).

use super::{TrashPayload, untitled};
use crate::calendar::CalendarOrigin;
use crate::error::{Error, Result};
use crate::trash::TrashKind;
use crate::trash::events::TrashedEvent;
use crate::vault::Vault;

impl TrashedEvent {
    /// What a list shows for this event.
    pub fn title(&self) -> String {
        let title = self.event.title.trim();
        if title.is_empty() { untitled(TrashKind::Event) } else { title.to_string() }
    }

    /// What went with it: the day it was on.
    pub fn detail(&self) -> String {
        format!("on {}", self.event.local_date)
    }
}

impl TrashPayload for TrashedEvent {
    fn restore(self, vault: &Vault) -> Result<()> {
        let calendar = vault.calendar(self.event.calendar_id)?;
        if matches!(calendar.origin, CalendarOrigin::Account { .. }) {
            return Err(Error::Invalid(
                "an event on an account's calendar is put back through its server, from \
                 Recently deleted in the app"
                    .into(),
            ));
        }
        vault.put_back_event(&self.event)
    }
}
