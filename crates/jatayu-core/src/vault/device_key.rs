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
//! The wrap is bound to the vault, the person and the device by its
//! associated data, so one device's wrap does not open under another's key,
//! nor a vault's under a different vault's, nor a person's under another
//! person's row. What comes out is checked against the header's key check
//! exactly as a key from the keychain is, before anything is opened.

use super::Vault;
use super::header::from_hex;
use crate::crypto::{AeadCipher, Cipher, KEY_LEN, SecretKey};
use crate::error::{Error, Result};
use zeroize::Zeroize;

/// What a device's wrap is sealed under, ahead of the vault, person and
/// device it is for. Pinned.
pub const DEVICE_UNLOCK_LABEL: &str = "jatayu.device-unlock.v1";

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

/// The associated data a wrap is sealed against:
/// `jatayu.device-unlock.v1:{vault_id}:{user}:{device_id}`.
///
/// `user` is `""` on a personal server. Neither `user` nor `device_id` may
/// hold a colon, or two different pairs could spell the same bytes; callers
/// check that first (see [`Vault::wrap_for_device`]).
pub fn device_unlock_aad(vault_id: uuid::Uuid, user: &str, device_id: &str) -> Vec<u8> {
    format!("{DEVICE_UNLOCK_LABEL}:{vault_id}:{user}:{device_id}").into_bytes()
}

/// A device key from its hex, in a buffer that is wiped whatever happens.
fn device_key(hex: &str) -> Result<SecretKey> {
    let not_a_key = || Error::Invalid("that is not a device key".into());
    let mut decoded = from_hex(hex).map_err(|_| not_a_key())?;
    let taken = <[u8; KEY_LEN]>::try_from(decoded.as_slice());
    decoded.zeroize();
    taken.map(SecretKey::from_bytes).map_err(|_| not_a_key())
}

/// Refuse the names that would make two bindings spell the same bytes, and a
/// device with no name at all.
fn check_binding(user: &str, device_id: &str) -> Result<()> {
    if device_id.is_empty() || user.contains(':') || device_id.contains(':') {
        return Err(Error::Invalid("that device cannot be bound to an unlock key".into()));
    }
    Ok(())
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
        check_binding(user, device_id)?;
        let kd = device_key(device_key_hex)?;
        let Some(vault_id) = self.vault_id() else {
            return Err(Error::Invalid(
                "this vault has no identity yet; unlock it once on the server and try again".into(),
            ));
        };
        let dek = self.data_key(Some(password))?.ok_or_else(|| {
            Error::Invalid(
                "this vault is not encrypted, so it already opens without a password".into(),
            )
        })?;
        let wrapped = AeadCipher::new(&kd)
            .seal(&device_unlock_aad(vault_id, user, device_id), dek.expose())?;
        Ok(DeviceWrap { wrapped: crate::hex::encode(&wrapped), vault_id })
    }

    /// Unwrap `wrapped` with the device's key and unlock, checking the key
    /// against the header before trusting it.
    ///
    /// A wrap made for another vault is refused outright; one opened with the
    /// wrong key, or for another person or device, fails as a wrong password
    /// does, since that is all the tag can say.
    pub fn unlock_with_device_wrap(
        &self,
        wrapped: &DeviceWrap,
        device_key_hex: &str,
        user: &str,
        device_id: &str,
    ) -> Result<()> {
        if self.is_unlocked() {
            return Ok(());
        }
        check_binding(user, device_id)?;
        match self.vault_id() {
            Some(mine) if mine == wrapped.vault_id => {}
            _ => return Err(Error::Invalid("that unlock key is for a different vault".into())),
        }
        let kd = device_key(device_key_hex)?;
        let sealed = from_hex(&wrapped.wrapped)
            .map_err(|_| Error::Invalid("that unlock key is damaged".into()))?;
        let mut bytes = AeadCipher::new(&kd)
            .open(&device_unlock_aad(wrapped.vault_id, user, device_id), &sealed)
            .map_err(|_| Error::BadPassword)?;
        let taken = <[u8; KEY_LEN]>::try_from(bytes.as_slice());
        bytes.zeroize();
        let key = SecretKey::from_bytes(taken.map_err(|_| Error::Decrypt)?);
        self.unlock_checked(key)
    }
}

#[cfg(test)]
mod tests {
    use super::super::{VaultConfig, VaultHeader};
    use super::*;
    use crate::crypto::KdfParams;
    use crate::store::BackendSettings;
    use crate::testing::registry;
    use std::path::Path;

    fn made(dir: &Path) -> Vault {
        Vault::create(
            dir,
            VaultConfig {
                name: "Test".into(),
                backend: "memory".into(),
                settings: BackendSettings::default(),
                password: Some("the pw".into()),
                kdf: KdfParams::insecure_fast(),
                auto_lock_seconds: 0,
                forget_key_seconds: 0,
            },
            registry(),
        )
        .unwrap()
    }

    fn kd(byte: u8) -> String {
        crate::hex::encode(&[byte; KEY_LEN])
    }

    #[test]
    fn the_label_and_the_binding_are_spelled_out() {
        assert_eq!(DEVICE_UNLOCK_LABEL, "jatayu.device-unlock.v1");
        let id = uuid::Uuid::parse_str("01234567-89ab-cdef-0123-456789abcdef").unwrap();
        assert_eq!(
            device_unlock_aad(id, "u1", "d1"),
            b"jatayu.device-unlock.v1:01234567-89ab-cdef-0123-456789abcdef:u1:d1".to_vec()
        );
    }

    #[test]
    fn a_device_key_opens_a_locked_vault_it_was_wrapped_for() {
        let dir = tempfile::tempdir().unwrap();
        let v = made(dir.path());
        let wrap = v.wrap_for_device("the pw", &kd(7), "user-1", "dev-1").unwrap();
        assert_eq!(Some(wrap.vault_id), v.vault_id());
        v.lock();
        assert!(!v.is_unlocked());
        v.unlock_with_device_wrap(&wrap, &kd(7), "user-1", "dev-1").unwrap();
        assert!(v.is_unlocked());
        // The same data key as the password's, so the vault reads as before.
        v.lock();
        v.unlock(Some("the pw")).unwrap();
    }

    #[test]
    fn a_personal_server_binds_to_no_user() {
        let dir = tempfile::tempdir().unwrap();
        let v = made(dir.path());
        let wrap = v.wrap_for_device("the pw", &kd(7), "", "dev-1").unwrap();
        v.lock();
        v.unlock_with_device_wrap(&wrap, &kd(7), "", "dev-1").unwrap();
        v.lock();
        assert!(v.unlock_with_device_wrap(&wrap, &kd(7), "user-1", "dev-1").is_err());
    }

    #[test]
    fn the_wrong_key_device_user_or_vault_opens_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let v = made(dir.path());
        let wrap = v.wrap_for_device("the pw", &kd(7), "user-1", "dev-1").unwrap();
        v.lock();

        let wrong_key = v.unlock_with_device_wrap(&wrap, &kd(8), "user-1", "dev-1");
        assert_eq!(wrong_key.unwrap_err().code(), "bad_password");
        let wrong_device = v.unlock_with_device_wrap(&wrap, &kd(7), "user-1", "dev-2");
        assert_eq!(wrong_device.unwrap_err().code(), "bad_password");
        let wrong_user = v.unlock_with_device_wrap(&wrap, &kd(7), "user-2", "dev-1");
        assert_eq!(wrong_user.unwrap_err().code(), "bad_password");

        let elsewhere = DeviceWrap { vault_id: uuid::Uuid::new_v4(), ..wrap.clone() };
        let wrong_vault = v.unlock_with_device_wrap(&elsewhere, &kd(7), "user-1", "dev-1");
        assert_eq!(wrong_vault.unwrap_err().code(), "invalid");
        assert!(!v.is_unlocked());

        // Damage to the wrap is no way in either.
        let mut damaged = wrap.clone();
        let first = damaged.wrapped.remove(0);
        damaged.wrapped.insert(0, if first == '0' { '1' } else { '0' });
        assert!(v.unlock_with_device_wrap(&damaged, &kd(7), "user-1", "dev-1").is_err());
        assert!(!v.is_unlocked());
    }

    #[test]
    fn a_wrap_of_another_vaults_key_is_refused_even_with_the_right_device_key() {
        // The same device key, user and device, wrapped by a second vault
        // that is then claimed to be the first's: the id check turns it away,
        // and so would the key check had the id been forged to match.
        let one = tempfile::tempdir().unwrap();
        let two = tempfile::tempdir().unwrap();
        let a = made(one.path());
        let b = made(two.path());
        let wrap_b = b.wrap_for_device("the pw", &kd(7), "u", "d").unwrap();
        a.lock();
        assert!(a.unlock_with_device_wrap(&wrap_b, &kd(7), "u", "d").is_err());
        let forged = DeviceWrap { vault_id: a.vault_id().unwrap(), ..wrap_b };
        assert!(a.unlock_with_device_wrap(&forged, &kd(7), "u", "d").is_err());
        assert!(!a.is_unlocked());
    }

    #[test]
    fn wrapping_needs_the_password_and_a_well_formed_key() {
        let dir = tempfile::tempdir().unwrap();
        let v = made(dir.path());
        let wrong = v.wrap_for_device("not it", &kd(7), "u", "d").unwrap_err();
        assert_eq!(wrong.code(), "bad_password");
        assert_eq!(v.wrap_for_device("the pw", "abcd", "u", "d").unwrap_err().code(), "invalid");
        assert_eq!(v.wrap_for_device("the pw", "zz", "u", "d").unwrap_err().code(), "invalid");
        assert!(v.wrap_for_device("the pw", &kd(7), "u:x", "d").is_err());
        assert!(v.wrap_for_device("the pw", &kd(7), "u", "").is_err());
    }

    #[test]
    fn the_wrap_is_not_in_the_header_and_the_key_is_not_in_the_wrap() {
        let dir = tempfile::tempdir().unwrap();
        let v = made(dir.path());
        let wrap = v.wrap_for_device("the pw", &kd(7), "u", "d").unwrap();
        let header: VaultHeader = v.header();
        let text = serde_json::to_string(&header).unwrap();
        assert!(!text.contains(&wrap.wrapped));
        // The hex of the device key itself appears nowhere in what is stored.
        assert!(!wrap.wrapped.contains(&kd(7)));
    }
}
