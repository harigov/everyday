//! What a system makes an audio engine do besides open devices.
//!
//! An iPhone records only in a category its app has chosen, and holds it for
//! as long as an engine runs (`ios`). Every other system has nothing to hold
//! (`none`). The same [`Hold`] with the same `take` either way, so the engine
//! reads the same on both.

#[cfg(target_os = "ios")]
mod ios;
#[cfg(target_os = "ios")]
use ios as platform;
#[cfg(not(target_os = "ios"))]
mod none;
#[cfg(not(target_os = "ios"))]
use none as platform;

pub use platform::Hold;
