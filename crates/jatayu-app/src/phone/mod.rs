//! The phone's own half: what only the phone can see or do, sent to the
//! computer it is paired with.
//!
//! The phone app is a remote client (`docs/mobile.md`): the vault, its
//! Screen time and its Health app are on the computer. Three things are not,
//! because only the phone has them, and this module is the shell's side of
//! them -- the native side is the `jatayu-phone` plugin, Kotlin on Android and
//! Swift on iOS, which reads and applies and never talks to the computer:
//!
//! - **App usage**, read from the phone and sent to Screen time as heartbeats
//!   from a device named after the phone (`beats`, and the sync's first step).
//! - **The focus guard**, Screen time's limits kept on the phone. The sync
//!   fetches the limits and hands them to the native side, which enforces
//!   them by itself -- a foreground service on Android, Screen Time itself on
//!   an iPhone -- whether this process runs or not.
//! - **Health data**, Health Connect's or HealthKit's, read a batch at a time
//!   and sent to the Health app as a source of the phone's own (`health`,
//!   and the sync's last step).
//!
//! Only Rust talks to the computer, over the connection the app already holds
//! ([`crate::remote`]): no second HTTP client, and no copy of the token or the
//! pinned certificate anywhere native code could reach. What the person
//! chose here, and where each feature had got to, is `phone.json`
//! ([`config`]); what the settings page is shown is [`status`]. The sync runs
//! at most one at a time, shortly after start, every ten minutes while the
//! process lives, and whenever the interface comes back to the front and asks
//! (`phone_sync`). See `docs/plans/phone.md`, which is the contract.
//!
//! The parts, one file each: `config` is the settings file, `beats` cuts
//! usage into heartbeats, `health` cuts a health read into calls, `status`
//! is what the settings page shows, and on the phone alone `sync` is the
//! sync, `commands` the settings page's way in, `badge` the icon's number,
//! `native` the one way every call reaches the plugin, and `platform` what
//! this phone is called and says on each system (`platform/android.rs`,
//! `platform/ios.rs`).
//!
//! The pure parts -- the settings file, runs cut into heartbeats, a health
//! read cut into calls, the shape of the status -- are compiled into the
//! desktop's tests as well, which is where they are tested; everything that
//! touches Tauri, the plugin or the connection is the phone's alone.

pub(crate) mod beats;
pub(crate) mod config;
pub(crate) mod health;
pub(crate) mod status;

#[cfg(mobile)]
pub(crate) mod badge;
#[cfg(mobile)]
pub(crate) mod commands;
#[cfg(mobile)]
pub(crate) mod native;
#[cfg(mobile)]
mod platform;
#[cfg(mobile)]
pub(crate) mod sync;

#[cfg(mobile)]
pub(crate) use sync::start;
