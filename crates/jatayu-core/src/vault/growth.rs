//! Feedback, kept in the assistant's book -- see [`crate::agent::growth`].
//!
//! Every write goes through [`Vault::update_assistant_book`], so the person's
//! answers, the assistant's notes and its loop never write a stale book over
//! one another.

use jiff::Timestamp;
use jiff::civil::Date;

use super::Vault;
use crate::agent::AgentSettings;
use crate::agent::growth::{GrowthFocus, GrowthResponse, GrowthSettings, GrowthView};
use crate::error::Result;

impl Vault {
    /// Feedback as the interface draws it on the owner's day `today`.
    pub fn growth_view(&self, today: Date) -> Result<GrowthView> {
        let settings = self.agent_settings()?;
        let book = self.assistant_book()?;
        let on = settings.enabled && settings.dreaming;
        Ok(GrowthView::of(&book.growth, &settings.growth, on, today))
    }

    /// The person's answer to note `id` on `today`; answers with the view as
    /// it then reads.
    pub fn respond_growth(
        &self,
        id: &str,
        response: GrowthResponse,
        today: Date,
        at: Timestamp,
    ) -> Result<GrowthView> {
        self.update_assistant_book(|book| book.growth.respond(id, response, today, at))?;
        self.growth_view(today)
    }

    /// Replace what the person is working on, in their words, as said on
    /// `today`.
    pub fn save_growth_focus(&self, texts: &[String], today: Date) -> Result<Vec<GrowthFocus>> {
        let (book, ()) = self.update_assistant_book(|book| book.growth.set_focus(texts, today))?;
        Ok(book.growth.focus)
    }

    /// Mark feedback nobody answered in time as ignored. Answers whether any
    /// was.
    pub fn lapse_growth(&self, today: Date, at: Timestamp) -> Result<bool> {
        let (_, changed) = self.update_assistant_book(|book| Ok(book.growth.lapse(today, at)))?;
        Ok(changed)
    }

    /// Set how often feedback may come and where the assistant may look, and
    /// answer with the assistant's settings as stored. Its own write: a whole
    /// settings save from a pane opened earlier keeps what is stored here
    /// rather than putting back its own copy (see `save_agent_settings`).
    pub fn save_growth_settings(&self, growth: GrowthSettings) -> Result<AgentSettings> {
        self.update_agent_settings(|stored| {
            stored.growth = growth;
            Ok(())
        })
    }
}
