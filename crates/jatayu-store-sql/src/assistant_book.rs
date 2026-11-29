//! What the assistant keeps -- see `jatayu_core::agent::proactive::AssistantBook`.
//!
//! A singleton with one sealed column and nothing in the clear, on the
//! pattern of `karma_book`.

use jatayu_core::agent::proactive::{AssistantBook, book_aad};
use jatayu_core::error::Result;

use crate::SqlStore;

impl SqlStore {
    pub(crate) fn read_assistant_book(&self) -> Result<Option<AssistantBook>> {
        self.get_singleton("assistant_book", &book_aad())
    }

    pub(crate) fn write_assistant_book(&self, book: &AssistantBook) -> Result<()> {
        self.put_singleton("assistant_book", &book_aad(), book)
    }
}
