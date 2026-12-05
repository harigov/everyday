//! The 1.0 header: format 2, the data key wrapped under the 1.0 wrap label,
//! a 1.0 key check, backend settings re-sealed, and the pins.

use crate::key::{self, Header};
use crate::{Result, fail, old};
use jatayu_core::crypto::{AeadCipher, Cipher, Pins, SecretKey, derive_key, wrap_key};
use jatayu_core::vault::{FORMAT_VERSION, seal_pins};
use serde_json::{Map, Value};
use std::path::Path;

/// The label 1.0 asks with for the Gmail thread-id namespace.
const GMAIL_THREAD_LABEL: &str = "jatayu.mail.gmailthread.v1";
/// 1.0's key-check plaintext and AAD (`vault/header.rs`).
const KEY_CHECK: &[u8] = b"jatayu.key-check.v1";
/// 1.0's AAD for the sealed backend settings (`vault/header.rs`).
const SETTINGS_AAD: &[u8] = b"jatayu.backend-settings.v1";

/// Format-1 labels whose derived bytes are NOT baked into stored data, so
/// nothing is pinned for them: the mail search index and the documents cache
/// are rebuilt, and no backup repository carries over (a pinned backup key
/// would break restore). A label already spelled `jatayu.*` pins nothing.
fn is_pinned(old_label: &str, new_label: &str) -> bool {
    old_label != new_label
        && !matches!(
            new_label,
            "jatayu.mail.searchindex.v1"
                | "jatayu.documents.cache.v1"
                | "jatayu.documents.cache.names.v1"
                | "jatayu.documents.cache.index.v1"
                | "jatayu.backup.seal.v1"
                | "jatayu.backup.name.v1"
        )
}

/// What format 1 derived that is baked into stored data, by the label the
/// 1.0 code asks with: every subkey in `old::KDF_LABELS` whose bytes end up in
/// clear columns, file names or keys of stored data, and the Gmail thread-id
/// namespace (`old::GMAIL_THREAD_PREFIX` under "jatayu.mail.gmailthread.v1").
pub fn pins(dek: &Option<SecretKey>) -> Pins {
    let mut pins = Pins::new();
    for (old_label, new_label) in old::KDF_LABELS {
        if is_pinned(old_label, new_label) {
            pins.insert(
                (*new_label).to_string(),
                zeroize::Zeroizing::new(key::subkey(dek, old_label).expose().to_vec()),
            );
        }
    }
    pins.insert(
        GMAIL_THREAD_LABEL.to_string(),
        zeroize::Zeroizing::new(old::GMAIL_THREAD_PREFIX.as_bytes().to_vec()),
    );
    pins
}

/// Write `<new_root>/vault.json` (and its `.bak` twin) for the upgraded vault.
/// `password` re-wraps the data key; `None` (a dry run with the key from the
/// keychain) keeps the old wrapped key, which the 1.0 code cannot open, and
/// marks the header `"upgradeDryRun": true`: such a tree opens only by key.
pub fn write(
    old: &Header,
    dek: &Option<SecretKey>,
    password: Option<&str>,
    pins: &Pins,
    new_root: &Path,
) -> Result<()> {
    if old.format != 1 {
        return Err(fail!("the header is format {}, not 1", old.format));
    }
    let mut raw: Map<String, Value> = old.raw.clone();
    raw.insert("format".into(), Value::from(FORMAT_VERSION));
    raw.remove("slots");
    // Format 1's mark that the old single lock timeout had been split in two;
    // 1.0 has no such step and no such field.
    raw.remove("migratedLock");
    if !old.slots.is_empty() {
        eprintln!(
            "  note: the recovery code of the original does not carry over; make a new recovery code after the upgrade"
        );
    }

    let cipher = key::cipher(dek);
    if old.is_encrypted() {
        let dek = dek.as_ref().ok_or_else(|| fail!("an encrypted vault needs its data key"))?;
        let check =
            AeadCipher::new(dek).seal(KEY_CHECK, KEY_CHECK).map_err(|e| fail!("key check: {e}"))?;
        raw.insert("keyCheck".into(), Value::from(key::to_hex(&check)));
        match password {
            Some(password) => {
                let salt =
                    old.salt.as_ref().ok_or_else(|| fail!("encrypted vault without a salt"))?;
                let kdf = old.kdf.ok_or_else(|| fail!("encrypted vault without KDF parameters"))?;
                let wrapped = old
                    .wrapped_key
                    .as_ref()
                    .ok_or_else(|| fail!("encrypted vault without a wrapped key"))?;
                let kek = derive_key(password, salt, kdf)
                    .map_err(|e| fail!("key derivation failed: {e}"))?;
                // A wrong password must never write a header.
                let unwrapped =
                    key::unwrap_dek(&kek, wrapped).ok_or_else(|| fail!("wrong password"))?;
                if unwrapped.expose() != dek.expose() {
                    return Err(fail!(
                        "the password unwraps a different data key than the one in hand"
                    ));
                }
                let new_wrapped =
                    wrap_key(&kek, dek).map_err(|e| fail!("cannot wrap the data key: {e}"))?;
                raw.insert("wrappedKey".into(), Value::from(key::to_hex(&new_wrapped)));
                raw.remove("upgradeDryRun");
            }
            None => {
                raw.insert("upgradeDryRun".into(), Value::Bool(true));
            }
        }
    } else if password.is_some() {
        return Err(fail!("this vault is not encrypted; there is no password to wrap a key with"));
    }

    if let Some(sealed) = &old.backend_settings {
        let plain = key::open(&cipher, old::BACKEND_SETTINGS_AAD, sealed)
            .map_err(|e| fail!("backendSettings do not open: {e}"))?;
        let resealed = key::seal(&cipher, SETTINGS_AAD, &plain)?;
        raw.insert("backendSettings".into(), Value::from(key::to_hex(&resealed)));
    }

    match seal_pins(dek.as_ref(), pins).map_err(|e| fail!("cannot seal the pins: {e}"))? {
        Some(sealed) => raw.insert("pins".into(), Value::from(sealed)),
        None => raw.remove("pins"),
    };

    let json = serde_json::to_vec_pretty(&Value::Object(raw)).map_err(|e| fail!("header: {e}"))?;
    std::fs::create_dir_all(new_root)
        .map_err(|e| fail!("cannot create {}: {e}", new_root.display()))?;
    for name in [crate::key::HEADER_FILE, "vault.json.bak"] {
        let path = new_root.join(name);
        write_synced(&path, &json)?;
    }
    Ok(())
}

/// Give the new header files the file mode of the original's.
pub fn copy_mode(old_root: &Path, new_root: &Path) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let from = old_root.join(crate::key::HEADER_FILE);
        let mode = std::fs::metadata(&from)
            .map_err(|e| fail!("cannot stat {}: {e}", from.display()))?
            .permissions()
            .mode();
        for name in [crate::key::HEADER_FILE, "vault.json.bak"] {
            let to = new_root.join(name);
            std::fs::set_permissions(&to, std::fs::Permissions::from_mode(mode & 0o7777))
                .map_err(|e| fail!("cannot set the mode of {}: {e}", to.display()))?;
        }
    }
    #[cfg(not(unix))]
    let _ = (old_root, new_root);
    Ok(())
}

fn write_synced(path: &Path, bytes: &[u8]) -> Result<()> {
    use std::io::Write;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600); // widened to the original's mode by `copy_mode`
    }
    let mut f = options.open(path).map_err(|e| fail!("cannot write {}: {e}", path.display()))?;
    f.write_all(bytes)
        .and_then(|()| f.sync_all())
        .map_err(|e| fail!("cannot write {}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::key::{Source, read_header, unlock};

    const PASSWORD: &str = "fixture-vault-password";

    fn fixture(which: &str) -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/format1").join(which)
    }

    /// A tempdir holding just the fixture's header, as the "old" vault.
    fn old_vault(which: &str) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        std::fs::copy(fixture(which).join("vault.json"), dir.path().join("vault.json")).unwrap();
        dir
    }

    #[test]
    fn pins_cover_what_is_baked_in_and_nothing_else() {
        let dek = Some(SecretKey::from_bytes([9u8; 32]));
        let pins = pins(&dek);
        let labels: Vec<&str> = pins.keys().map(String::as_str).collect();
        assert_eq!(
            labels,
            [
                "jatayu 2026-10 blob address v1",
                "jatayu.files.token.v1",
                "jatayu.health.key.v1",
                "jatayu.mail.gmailthread.v1",
                "jatayu.mail.message-id.v1",
                "jatayu.mail.packstore.v1",
                "jatayu.money.key.v1",
                "jatayu.news.key.v1",
                "jatayu.screentime.stream.v1",
            ]
        );
        assert_eq!(
            *pins["jatayu.news.key.v1"],
            blake3::derive_key("everyday.news.key.v1", &[9u8; 32]).to_vec()
        );
        assert_eq!(pins["jatayu.mail.gmailthread.v1"].as_slice(), b"everyday.mail.gmailthread.v1");
        // An unencrypted vault's keys derive from zeros, as they always did.
        let plain = super::pins(&None);
        assert_eq!(
            *plain["jatayu.mail.packstore.v1"],
            blake3::derive_key("everyday.mail.packstore.v1", &[0u8; 32]).to_vec()
        );
    }

    #[test]
    fn the_new_header_opens_with_the_password_and_keeps_the_old_derivations() {
        let old_dir = old_vault("encrypted");
        let old = read_header(old_dir.path()).unwrap();
        let dek = unlock(old_dir.path(), &old, &Source::Password(PASSWORD.into())).unwrap();
        let new_dir = tempfile::tempdir().unwrap();
        let pins = pins(&dek);
        write(&old, &dek, Some(PASSWORD), &pins, new_dir.path()).unwrap();
        copy_mode(old_dir.path(), new_dir.path()).unwrap();
        assert_eq!(
            std::fs::read(new_dir.path().join("vault.json")).unwrap(),
            std::fs::read(new_dir.path().join("vault.json.bak")).unwrap()
        );

        let vault = jatayu_vault::open(new_dir.path()).unwrap();
        vault.unlock(Some(PASSWORD)).unwrap();
        let old_news = key::subkey(&dek, "everyday.news.key.v1");
        assert_eq!(vault.derive_subkey("jatayu.news.key.v1").unwrap().expose(), old_news.expose());
        assert_eq!(
            vault.derivation_input("jatayu.mail.gmailthread.v1").unwrap(),
            b"everyday.mail.gmailthread.v1"
        );
        // A wrong password does not open it.
        let again = jatayu_vault::open(new_dir.path()).unwrap();
        assert!(again.unlock(Some("not the password")).is_err());
    }

    #[test]
    fn a_wrong_password_writes_no_header() {
        let old_dir = old_vault("encrypted");
        let old = read_header(old_dir.path()).unwrap();
        let dek = unlock(old_dir.path(), &old, &Source::Password(PASSWORD.into())).unwrap();
        let new_dir = tempfile::tempdir().unwrap();
        let err = write(&old, &dek, Some("wrong"), &pins(&dek), new_dir.path()).unwrap_err();
        assert!(err.to_string().contains("wrong password"), "{err}");
        assert!(!new_dir.path().join("vault.json").exists());
    }

    #[test]
    fn a_dry_run_header_opens_by_key_only() {
        let old_dir = old_vault("encrypted");
        let old = read_header(old_dir.path()).unwrap();
        let dek = unlock(old_dir.path(), &old, &Source::Password(PASSWORD.into())).unwrap();
        let new_dir = tempfile::tempdir().unwrap();
        write(&old, &dek, None, &pins(&dek), new_dir.path()).unwrap();
        let text = std::fs::read_to_string(new_dir.path().join("vault.json")).unwrap();
        assert!(text.contains("\"upgradeDryRun\": true"));

        let vault = jatayu_vault::open(new_dir.path()).unwrap();
        vault.unlock_with_key(&key::to_hex(dek.as_ref().unwrap().expose())).unwrap();
        assert!(vault.derive_subkey("jatayu.money.key.v1").is_ok());
    }

    #[test]
    fn an_unencrypted_header_round_trips() {
        let old_dir = old_vault("plaintext");
        let old = read_header(old_dir.path()).unwrap();
        let new_dir = tempfile::tempdir().unwrap();
        write(&old, &None, None, &pins(&None), new_dir.path()).unwrap();
        let vault = jatayu_vault::open(new_dir.path()).unwrap();
        vault.unlock(None).unwrap();
        assert_eq!(
            vault.derive_subkey("jatayu.news.key.v1").unwrap().expose(),
            &blake3::derive_key("everyday.news.key.v1", &[0u8; 32])
        );
    }
}
