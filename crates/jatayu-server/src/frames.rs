//! What the socket routes share: the frame channels, the ping cadence and the
//! byte layouts that `/v1/voice`, `/v1/dictation` and `/v1/listen` all speak.
//!
//! CONTRACT STUB (multi-user, wave 1b): the streams owner moves the shared
//! helpers here from `crate::voice` (keeping `crate::voice`'s public names as
//! re-exports, so nothing that uses them breaks).
