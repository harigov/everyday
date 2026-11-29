//! The directory of people on a server holding several people's vaults.
//!
//! In the clear, by design, and holding nothing secret: who exists, what
//! they sign in as, whether they are active, which vault is theirs, when
//! they last signed in. Never a password, a key, a record or an address.
//! One JSON file, written whole and atomically, by the one server process.
//!
//! Invitations are single-use codes of 128 random bits. Only a keyed BLAKE3
//! hash of the code is stored (the key is a salt made once per file), so the
//! file never holds anything that lets somebody join; checking one compares
//! every pending invitation's hash in constant time and never stops early.

use jatayu_core::error::{Error, Result};
use jatayu_core::fsutil;
use jatayu_core::id::UserId;
use jiff::{SignedDuration, Timestamp};
use rand::RngCore;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

/// Where somebody is in joining.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum UserState {
    /// Invited: a single-use code, by its hash, until it expires.
    Invited { code_hash: String, expires_at: Timestamp },
    /// Joined: has a vault and may sign in.
    Active,
    /// Switched off by the administrator: may not sign in, devices revoked.
    Disabled { since: Timestamp },
}

/// One person, as the directory knows them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UserRecord {
    pub id: UserId,
    /// What they sign in as. Unique, lower-case.
    pub handle: String,
    pub display_name: String,
    pub state: UserState,
    /// Their vault's identity, once they have one.
    #[serde(default)]
    pub vault_id: Option<uuid::Uuid>,
    /// May administer the server (only through the admin socket or an
    /// admin token -- never through their own vault).
    #[serde(default)]
    pub is_admin: bool,
    pub created_at: Timestamp,
    #[serde(default)]
    pub last_login: Option<Timestamp>,
}

/// What `UserDirectory::invite` hands back: the person's id and the code to
/// give them, shown once.
pub struct Invitation {
    pub user: UserId,
    pub code: String,
}

/// The file as written: a version, the salt the invitation hashes are keyed
/// with, and the people in the order they were added.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct File {
    version: u32,
    /// 32 random bytes, as hex. Keys the invitation hashes, so the same code
    /// hashes differently in every server's file.
    salt: String,
    users: Vec<UserRecord>,
}

const FILE_VERSION: u32 = 1;
/// The longest an invitation may be left open.
const MAX_INVITE_DAYS: u32 = 365;
/// Crockford's base32: no I, L, O or U, so a code read aloud or off a screen
/// is hard to mistype.
const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

/// One lock for every directory in the process, so two handles on the same
/// file (the server and an admin verb run in-process) cannot interleave a
/// read-modify-write. Another process is the admin CLI working on the files
/// directly, which it does only when the server is not running.
static WRITE: Mutex<()> = Mutex::new(());

fn lock() -> MutexGuard<'static, ()> {
    // A panic while holding it left nothing half-written: the file is only
    // ever replaced whole.
    WRITE.lock().unwrap_or_else(|e| e.into_inner())
}

/// See the module docs.
#[derive(Debug, Clone)]
pub struct UserDirectory {
    path: PathBuf,
}

/// The form of a handle: what people sign in as.
///
/// Lower-case letters, digits, dot, dash and underscore, one to thirty-two of
/// them. Deliberately plain: it appears in links, logs and file names the
/// admin reads, and must never be confusable with another handle.
pub fn normalise_handle(handle: &str) -> Result<String> {
    let handle = handle.trim().to_lowercase();
    let ok = !handle.is_empty()
        && handle.len() <= 32
        && handle
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"._-".contains(&b));
    if !ok {
        return Err(Error::Invalid(
            "a name to sign in as is one to 32 of a-z, 0-9, dot, dash and underscore".into(),
        ));
    }
    Ok(handle)
}

/// An invitation code as typed: upper-case, only letters and digits, and the
/// look-alikes Crockford's alphabet folds together folded.
fn normalise_code(code: &str) -> String {
    code.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| match c.to_ascii_uppercase() {
            'O' => '0',
            'I' | 'L' => '1',
            other => other,
        })
        .collect()
}

/// A fresh code, 128 random bits as 26 characters in groups of five.
fn new_code() -> String {
    let mut bytes = [0u8; 16];
    rand::rng().fill_bytes(&mut bytes);
    let mut n = u128::from_be_bytes(bytes);
    let mut chars = [0u8; 26];
    for slot in chars.iter_mut().rev() {
        *slot = ALPHABET[(n & 31) as usize];
        n >>= 5;
    }
    let mut out = String::with_capacity(31);
    for (i, c) in chars.iter().enumerate() {
        if i > 0 && i % 5 == 0 {
            out.push('-');
        }
        out.push(*c as char);
    }
    out
}

fn hash_code(salt: &blake3::Hash, code: &str) -> blake3::Hash {
    blake3::keyed_hash(salt.as_bytes(), normalise_code(code).as_bytes())
}

fn corrupt(what: &str) -> Error {
    Error::Invalid(format!("the directory of people is damaged: {what}"))
}

impl File {
    fn fresh() -> Self {
        let mut salt = [0u8; 32];
        rand::rng().fill_bytes(&mut salt);
        Self {
            version: FILE_VERSION,
            salt: blake3::Hash::from_bytes(salt).to_hex().to_string(),
            users: Vec::new(),
        }
    }

    fn salt(&self) -> Result<blake3::Hash> {
        blake3::Hash::from_hex(&self.salt).map_err(|_| corrupt("its salt is not a key"))
    }

    fn find_mut(&mut self, user: &UserId) -> Result<&mut UserRecord> {
        self.users.iter_mut().find(|u| &u.id == user).ok_or_else(|| Error::not_found("user", user))
    }
}

impl UserDirectory {
    /// Open the directory at `path`, creating an empty one if there is none.
    pub fn open(path: &Path) -> Result<Self> {
        let _g = lock();
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            fsutil::create_private_dir(parent)?;
        }
        let dir = Self { path: path.to_path_buf() };
        match std::fs::metadata(path) {
            Ok(_) => {
                dir.read()?; // refuse a damaged file now rather than later
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => dir.write(&File::fresh())?,
            Err(e) => return Err(Error::io(path, e)),
        }
        Ok(dir)
    }

    fn read(&self) -> Result<File> {
        let bytes = std::fs::read(&self.path).map_err(|e| Error::io(&self.path, e))?;
        let file: File = serde_json::from_slice(&bytes)?;
        if file.version > FILE_VERSION {
            return Err(corrupt("it was written by a newer version"));
        }
        file.salt()?;
        Ok(file)
    }

    fn write(&self, file: &File) -> Result<()> {
        let bytes = serde_json::to_vec_pretty(file)?;
        // Temp file, fsync, rename, fsync of the directory; born 0600.
        fsutil::write_atomic_private(&self.path, &bytes, &fsutil::unique_tag())
    }

    /// Read, change, write -- under the lock, and only written if `f` says
    /// it changed something by returning `Ok`.
    fn edit<T>(&self, f: impl FnOnce(&mut File) -> Result<T>) -> Result<T> {
        let _g = lock();
        let mut file = self.read()?;
        let out = f(&mut file)?;
        self.write(&file)?;
        Ok(out)
    }

    /// Everybody, in the order they were added.
    pub fn list(&self) -> Result<Vec<UserRecord>> {
        let _g = lock();
        Ok(self.read()?.users)
    }

    pub fn by_id(&self, id: &UserId) -> Result<Option<UserRecord>> {
        Ok(self.list()?.into_iter().find(|u| &u.id == id))
    }

    /// The person who signs in as `handle` (compared case-insensitively).
    pub fn by_handle(&self, handle: &str) -> Result<Option<UserRecord>> {
        let wanted = handle.trim().to_lowercase();
        Ok(self.list()?.into_iter().find(|u| u.handle == wanted))
    }

    /// Invite somebody to join as `handle`, valid for `days`.
    ///
    /// A handle already taken by somebody who has joined, or who has been
    /// switched off after joining, is refused. One that was invited and never
    /// joined is simply invited again: the old code stops working, which is
    /// what an administrator who lost the first one wants.
    pub fn invite(&self, handle: &str, display_name: &str, days: u32) -> Result<Invitation> {
        let handle = normalise_handle(handle)?;
        if days == 0 || days > MAX_INVITE_DAYS {
            return Err(Error::Invalid(format!(
                "an invitation lasts from 1 to {MAX_INVITE_DAYS} days"
            )));
        }
        let now = Timestamp::now();
        let expires_at = now
            .checked_add(SignedDuration::from_hours(i64::from(days) * 24))
            .map_err(|e| Error::Invalid(format!("that date is out of range: {e}")))?;
        let display = display_name.trim();
        let display = if display.is_empty() { handle.clone() } else { display.to_string() };
        self.edit(|file| {
            let code = new_code();
            let state = UserState::Invited {
                code_hash: hash_code(&file.salt()?, &code).to_hex().to_string(),
                expires_at,
            };
            if let Some(existing) = file.users.iter_mut().find(|u| u.handle == handle) {
                let never_joined = existing.vault_id.is_none()
                    && matches!(
                        existing.state,
                        UserState::Invited { .. } | UserState::Disabled { .. }
                    );
                if !never_joined {
                    return Err(Error::Invalid(format!("{handle} is already somebody here")));
                }
                existing.state = state;
                existing.display_name = display;
                return Ok(Invitation { user: existing.id, code });
            }
            let id = UserId::new();
            file.users.push(UserRecord {
                id,
                handle,
                display_name: display,
                state,
                vault_id: None,
                is_admin: false,
                created_at: now,
                last_login: None,
            });
            Ok(Invitation { user: id, code })
        })
    }

    /// The invited person whose code is `code`, if it is current. Does not
    /// use it up -- [`UserDirectory::activate`] does.
    pub fn redeem(&self, code: &str) -> Result<Option<UserRecord>> {
        self.redeem_at(code, Timestamp::now())
    }

    /// [`UserDirectory::redeem`] against a given clock, so expiry can be
    /// tested without waiting for it.
    ///
    /// Every pending invitation's hash is compared, in constant time, and
    /// the loop never stops at a match, so how long this takes says nothing
    /// about which invitation a guess came near.
    pub fn redeem_at(&self, code: &str, now: Timestamp) -> Result<Option<UserRecord>> {
        if normalise_code(code).is_empty() {
            return Ok(None);
        }
        let _g = lock();
        let file = self.read()?;
        let guess = hash_code(&file.salt()?, code);
        let mut found: Option<&UserRecord> = None;
        for user in &file.users {
            if let UserState::Invited { code_hash, expires_at } = &user.state {
                let same = blake3::Hash::from_hex(code_hash).map(|h| h == guess).unwrap_or(false);
                // `Hash`'s equality is constant-time; combine without branching on it.
                if same & (now < *expires_at) {
                    found = Some(user);
                }
            }
        }
        Ok(found.cloned())
    }

    /// `user` joined: their vault is `vault_id`; the code is spent.
    pub fn activate(&self, user: &UserId, vault_id: uuid::Uuid) -> Result<()> {
        self.edit(|file| {
            let rec = file.find_mut(user)?;
            if !matches!(rec.state, UserState::Invited { .. }) {
                return Err(Error::Invalid("that invitation has already been used".into()));
            }
            rec.state = UserState::Active;
            rec.vault_id = Some(vault_id);
            Ok(())
        })
    }

    /// Switch somebody off: they may not sign in. (Revoking their devices is
    /// the caller's, the registry's, to do.) Switching off somebody already
    /// off changes nothing.
    pub fn disable(&self, user: &UserId) -> Result<()> {
        self.edit(|file| {
            let rec = file.find_mut(user)?;
            if !matches!(rec.state, UserState::Disabled { .. }) {
                rec.state = UserState::Disabled { since: Timestamp::now() };
            }
            Ok(())
        })
    }

    /// Switch somebody back on. Somebody who never joined has nothing to
    /// come back to; they are invited again instead.
    pub fn enable(&self, user: &UserId) -> Result<()> {
        self.edit(|file| {
            let rec = file.find_mut(user)?;
            match rec.state {
                UserState::Active => Ok(()),
                UserState::Disabled { .. } if rec.vault_id.is_some() => {
                    rec.state = UserState::Active;
                    Ok(())
                }
                _ => Err(Error::Invalid("that person never joined; invite them again".into())),
            }
        })
    }

    /// Take `user` out of the directory (their files are the caller's to
    /// delete or keep).
    pub fn remove(&self, user: &UserId) -> Result<()> {
        self.edit(|file| {
            let before = file.users.len();
            file.users.retain(|u| &u.id != user);
            if file.users.len() == before {
                return Err(Error::not_found("user", user));
            }
            Ok(())
        })
    }

    /// Record a sign-in. Somebody removed in the meantime is not an error.
    pub fn signed_in(&self, user: &UserId, at: Timestamp) -> Result<()> {
        self.edit(|file| {
            if let Ok(rec) = file.find_mut(user) {
                rec.last_login = Some(at);
            }
            Ok(())
        })
    }

    /// Add an already-made vault as an active person -- the server's first
    /// person, adopting an existing installation's vault in place.
    pub fn adopt(
        &self,
        handle: &str,
        display_name: &str,
        vault_id: Option<uuid::Uuid>,
        is_admin: bool,
    ) -> Result<UserRecord> {
        let handle = normalise_handle(handle)?;
        let display = display_name.trim();
        let display = if display.is_empty() { handle.clone() } else { display.to_string() };
        self.edit(|file| {
            if file.users.iter().any(|u| u.handle == handle) {
                return Err(Error::Invalid(format!("{handle} is already somebody here")));
            }
            let rec = UserRecord {
                id: UserId::new(),
                handle,
                display_name: display,
                state: UserState::Active,
                vault_id,
                is_admin,
                created_at: Timestamp::now(),
                last_login: None,
            };
            file.users.push(rec.clone());
            Ok(rec)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_are_grouped_and_fold_look_alikes() {
        let code = new_code();
        assert_eq!(code.len(), 26 + 5);
        assert_eq!(normalise_code(&code).len(), 26);
        assert_eq!(normalise_code("ab-0O1iL"), "AB00111");
        assert_eq!(normalise_code(&code.to_lowercase()), normalise_code(&code));
    }

    #[test]
    fn two_codes_differ() {
        assert_ne!(new_code(), new_code());
    }

    #[test]
    fn handles_are_lower_cased_and_plain() {
        assert_eq!(normalise_handle(" Asha.K_1-x ").unwrap(), "asha.k_1-x");
        assert!(normalise_handle("").is_err());
        assert!(normalise_handle("a b").is_err());
        assert!(normalise_handle("../x").is_err());
        assert!(normalise_handle(&"a".repeat(33)).is_err());
        assert!(normalise_handle(&"a".repeat(32)).is_ok());
        assert!(normalise_handle("jos\u{e9}").is_err());
    }
}
