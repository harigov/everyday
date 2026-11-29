//! Unlocking from a device of the person's own after the server restarted,
//! without typing the password -- and without the server keeping anything
//! that opens the vault on its own.
//!
//! The device makes a random key `K_d` and keeps it in its keychain. The
//! server keeps only the vault's data key wrapped under `K_d`, beside the
//! device's row (never in the vault header, which every backup copies). The
//! device sends `K_d` back over the pinned connection when it finds the vault
//! locked; neither half opens anything alone, and revoking the device deletes
//! the wrap.
//!
//! CONTRACT STUB (multi-user, wave 2): the core owner writes the wrap.

use super::Vault;
use crate::error::{Error, Result};

/// The vault's data key wrapped for one device: what the server stores
/// beside the device's row.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceWrap {
    /// Hex of the wrapped key.
    pub wrapped: String,
    /// The vault the wrap is for.
    pub vault_id: uuid::Uuid,
}

impl Vault {
    /// Wrap this vault's data key under `device_key_hex` (32 bytes the device
    /// generated) for `device_id` of `user` (`""` on a personal server).
    /// Needs the password, like exporting the key does.
    pub fn wrap_for_device(
        &self,
        password: &str,
        device_key_hex: &str,
        user: &str,
        device_id: &str,
    ) -> Result<DeviceWrap> {
        let _ = (password, device_key_hex, user, device_id);
        Err(Error::Unsupported("device unlock is not built yet"))
    }

    /// Unwrap `wrapped` with the device's key and unlock, checking the key
    /// against the header before trusting it.
    pub fn unlock_with_device_wrap(
        &self,
        wrapped: &DeviceWrap,
        device_key_hex: &str,
        user: &str,
        device_id: &str,
    ) -> Result<()> {
        let _ = (wrapped, device_key_hex, user, device_id);
        Err(Error::Unsupported("device unlock is not built yet"))
    }
}
