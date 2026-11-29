//! What the coach keeps -- see `jatayu_core::coach::CoachBook`.
//!
//! A singleton with one sealed column and nothing in the clear, on the
//! pattern of `karma_book`.

use jatayu_core::coach::{CoachBook, book_aad};
use jatayu_core::error::Result;

use crate::SqlStore;

impl SqlStore {
    pub(crate) fn read_coach_book(&self) -> Result<Option<CoachBook>> {
        self.get_singleton("coach_book", &book_aad())
    }

    pub(crate) fn write_coach_book(&self, book: &CoachBook) -> Result<()> {
        self.put_singleton("coach_book", &book_aad(), book)
    }
}
