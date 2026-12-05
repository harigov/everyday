//! Progress lines on stderr, and the totals every phase reports.

use std::time::Instant;

/// Counts one phase reports when it is done.
#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct Totals {
    /// Rows (database), files (blobs, packs, extracts) carried.
    pub items: u64,
    /// Sealed values (database) or chunks/frames (files) re-sealed.
    pub sealed: u64,
    /// Plaintext bytes that passed through.
    pub bytes: u64,
    /// Values a transform rewrote, by transform name.
    pub transformed: std::collections::BTreeMap<String, u64>,
}

/// A progress line every `every` ticks, with elapsed seconds.
pub struct Progress {
    started: Instant,
    every: u64,
    count: u64,
    what: &'static str,
}

impl Progress {
    pub fn new(what: &'static str, every: u64) -> Self {
        Self { started: Instant::now(), every: every.max(1), count: 0, what }
    }

    pub fn tick(&mut self, at: &str) {
        self.count += 1;
        if self.count.is_multiple_of(self.every) {
            eprintln!(
                "  {} {} ({} s, {at})",
                self.count,
                self.what,
                self.started.elapsed().as_secs()
            );
        }
    }
}
