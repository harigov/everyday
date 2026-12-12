//! The app lock: who is holding this device, asked before Jatayu shows
//! anything. Face ID or Touch ID on an iPhone, a fingerprint or a face on an
//! Android phone, and the phone's own passcode on either.
//!
//! A lock on the app and not on the vault, which stays open on the computer
//! that holds it: see `docs/plans/app-lock.md`, which is the contract between
//! the three parts. The native side (`jatayu_phone`'s `lock`) shows the
//! prompt, times how long the app was away and hides the app switcher's
//! picture. This module decides ([`gate`]) and keeps the setting. The page
//! (`ui/src/lib/applock.svelte.ts`) covers itself and asks.
//!
//! Decided here and not by the page, which is suspended in the background:
//! what it sends as it is put away may arrive only once it is back, when the
//! time it was gone can no longer be told.
//!
//! [`gate`] is all arithmetic, and is tested with the desktop's tests; the
//! commands are the phone's alone. A computer has the same to offer -- Touch
//! ID, Windows Hello -- and would add its own way of asking here, beside the
//! phone's.

mod gate;

#[cfg(mobile)]
pub(crate) mod commands;

#[cfg(mobile)]
pub(crate) use commands::start;
