//! The directory of people on a server holding several people's vaults.
//!
//! In the clear, by design, and holding nothing secret: who exists, what
//! they sign in as, whether they are active, which vault is theirs, when
//! they last signed in. Never a password, a key or a record. The one thing
//! address-like it may hold is a person's [`Contact`]: how to tell them the
//! server restarted while their vault is shut, which cannot be kept in the
//! vault because nothing in it can be read then.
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
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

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

fn is_false(b: &bool) -> bool {
    !*b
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
    /// They were once active -- joined, or adopted with a vault already
    /// made -- whatever their vault's id says. What separates somebody
    /// switched off from somebody who never joined, which a missing
    /// `vault_id` cannot: a vault adopted from before identities existed
    /// had none. Read through [`UserRecord::has_joined`].
    #[serde(default, skip_serializing_if = "is_false")]
    pub joined: bool,
    /// May administer the server (only through the admin socket or an
    /// admin token -- never through their own vault).
    #[serde(default)]
    pub is_admin: bool,
    pub created_at: Timestamp,
    #[serde(default)]
    pub last_login: Option<Timestamp>,
    /// How to reach them while their vault is shut. Left out of the file
    /// while empty, so a directory nobody set one in is written as before;
    /// an older build reading a newer file ignores it and drops it on its
    /// next write.
    #[serde(default, skip_serializing_if = "Contact::is_empty")]
    pub contact: Contact,
}

impl UserRecord {
    /// Whether they ever joined: an id, a sign-in, or the mark all say so.
    /// Files written before the mark existed carry the first two.
    pub fn has_joined(&self) -> bool {
        self.joined || self.vault_id.is_some() || self.last_login.is_some()
    }
}

/// How the server reaches somebody while their vault is locked. The one
/// place the directory holds anything address-like -- see the module docs.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Contact {
    /// A random topic the server made. A bearer secret: whoever knows it can
    /// read what is sent to it, so it is made here and never chosen.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ntfy_topic: Option<String>,
    /// One address.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
    /// This person's own interval between reminders, in hours; 0 for none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remind_hours: Option<u32>,
}

impl Contact {
    /// Nothing set at all.
    pub fn is_empty(&self) -> bool {
        self.ntfy_topic.is_none() && self.email.is_none() && self.remind_hours.is_none()
    }

    /// Refuse what could do harm further on: a topic is a path segment in a
    /// request the server makes, and an address ends up in a mail header, so
    /// neither may carry a slash, a space or a line break.
    ///
    /// A topic is 16 to 64 of letters, digits, dash and underscore. An
    /// address is at most 254 bytes with exactly one `@` and nothing among
    /// whitespace, control characters or `<>,;"`.
    pub fn validate(&self) -> Result<()> {
        if let Some(topic) = &self.ntfy_topic {
            let ok = (16..=64).contains(&topic.len())
                && topic.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
            if !ok {
                return Err(Error::Invalid(
                    "a notification topic is 16 to 64 of a-z, A-Z, 0-9, dash and underscore".into(),
                ));
            }
        }
        if let Some(email) = &self.email {
            let bad = |c: char| c.is_whitespace() || c.is_control() || "<>,;\"".contains(c);
            let at = email.matches('@').count();
            let (local, domain) = email.split_once('@').unwrap_or(("", ""));
            if email.len() > 254
                || at != 1
                || local.is_empty()
                || domain.is_empty()
                || email.chars().any(bad)
            {
                return Err(Error::Invalid("that is not an email address".into()));
            }
        }
        if self.remind_hours.is_some_and(|h| h > 24 * 31) {
            return Err(Error::Invalid("reminders are at most a month apart".into()));
        }
        Ok(())
    }

    /// A fresh topic: `jatayu-` and 26 characters from 128 random bits.
    pub fn new_topic() -> String {
        // The characters of a code, with the dashes left out.
        format!("jatayu-{}", new_code().replace('-', "").to_lowercase())
    }
}

/// How many people are in each state, for the administrator's overview.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PeopleCount {
    pub total: u32,
    pub active: u32,
    pub invited: u32,
    pub disabled: u32,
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

/// Bumped by every write this process makes, so a write that leaves the
/// file's modification time and length as they were (two in one clock tick,
/// of equal size) is still seen by the cache.
static GENERATION: AtomicU64 = AtomicU64::new(0);

/// What identifies one version of the file without reading it: this
/// process's write count, and the file's length, modification time and (where
/// there is one) inode, which an atomic replace always changes.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Stamp {
    generation: u64,
    len: u64,
    modified: Option<std::time::SystemTime>,
    inode: u64,
}

fn stamp_of(path: &Path, generation: u64) -> std::io::Result<Stamp> {
    let meta = std::fs::metadata(path)?;
    #[cfg(unix)]
    let inode = std::os::unix::fs::MetadataExt::ino(&meta);
    #[cfg(not(unix))]
    let inode = 0;
    Ok(Stamp { generation, len: meta.len(), modified: meta.modified().ok(), inode })
}

/// See the module docs.
///
/// Reads are served from a copy kept in memory and re-read only when the file
/// has changed, because every authenticated request asks who somebody is.
/// Writes always start from the file itself.
#[derive(Debug, Clone)]
pub struct UserDirectory {
    path: PathBuf,
    cache: Arc<Mutex<Option<Cached>>>,
}

/// The last good reading of the file, and what it looked like on disk then.
type Cached = (Stamp, Arc<File>);

/// Whether `handle` is already in its plain form: what the administrator
/// pages and the command line check as it is typed.
pub fn valid_handle(handle: &str) -> bool {
    normalise_handle(handle).is_ok_and(|h| h == handle)
}

/// The form of a handle: what people sign in as.
///
/// Lower-case letters, digits, dot, dash and underscore, one to thirty-two of
/// them, beginning with a letter or digit -- the rule the command line and the
/// admin page check too.
/// Deliberately plain: it appears in links, logs and file names the
/// admin reads, and must never be confusable with another handle.
pub fn normalise_handle(handle: &str) -> Result<String> {
    let handle = handle.trim().to_lowercase();
    // Beginning with a letter or digit: "." and ".." are directory names,
    // "-x" reads as an option on a command line, and none of them is
    // anybody's name.
    let ok = handle.len() <= 32
        && handle.bytes().next().is_some_and(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        && handle
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"._-".contains(&b));
    if !ok {
        return Err(Error::Invalid(
            "a name to sign in as is one to 32 of a-z, 0-9, dot, dash and underscore, \
             starting with a letter or digit"
                .into(),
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
        let dir = Self { path: path.to_path_buf(), cache: Arc::default() };
        match std::fs::metadata(path) {
            Ok(_) => {
                dir.cached()?; // refuse a damaged file now rather than later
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
        fsutil::write_atomic_private(&self.path, &bytes, &fsutil::unique_tag())?;
        GENERATION.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }

    /// The directory as of now, from memory unless the file changed. When the
    /// file cannot be read -- a failing disk, a damaged half-edit by hand --
    /// the last good copy is served and the trouble logged, so a hiccup reads
    /// as the people it knew rather than as nobody; only a directory never
    /// read at all is an error.
    fn cached(&self) -> Result<Arc<File>> {
        let mut held = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        let generation = GENERATION.load(Ordering::SeqCst);
        let fresh = stamp_of(&self.path, generation);
        if let (Ok(stamp), Some((was, file))) = (&fresh, held.as_ref())
            && stamp == was
        {
            return Ok(file.clone());
        }
        let read = match &fresh {
            Ok(_) => self.read(),
            Err(e) => Err(Error::io(&self.path, std::io::Error::new(e.kind(), e.to_string()))),
        };
        match read {
            Ok(file) => {
                let file = Arc::new(file);
                // The stamp taken before the read: a write landing during it
                // makes the next look re-read, never the reverse.
                if let Ok(stamp) = fresh {
                    *held = Some((stamp, file.clone()));
                }
                Ok(file)
            }
            Err(e) => match held.as_ref() {
                Some((_, file)) => {
                    tracing::warn!(error = %e, "the directory of people could not be read; using the last good copy");
                    Ok(file.clone())
                }
                None => Err(e),
            },
        }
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
        Ok(self.cached()?.users.clone())
    }

    pub fn by_id(&self, id: &UserId) -> Result<Option<UserRecord>> {
        Ok(self.cached()?.users.iter().find(|u| &u.id == id).cloned())
    }

    /// The person who signs in as `handle` (compared case-insensitively).
    pub fn by_handle(&self, handle: &str) -> Result<Option<UserRecord>> {
        let wanted = handle.trim().to_lowercase();
        Ok(self.cached()?.users.iter().find(|u| u.handle == wanted).cloned())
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
                let never_joined = !existing.has_joined()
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
                joined: false,
                is_admin: false,
                created_at: now,
                last_login: None,
                contact: Contact::default(),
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
            rec.joined = true;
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
                // Active before: remembered, so switching them back on works
                // whatever their vault's id says.
                rec.joined |= matches!(rec.state, UserState::Active);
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
                UserState::Disabled { .. } if rec.has_joined() => {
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

    /// How many people there are in each state.
    pub fn counts(&self) -> Result<PeopleCount> {
        let mut out = PeopleCount::default();
        for user in self.list()? {
            out.total += 1;
            match user.state {
                UserState::Active => out.active += 1,
                UserState::Invited { .. } => out.invited += 1,
                UserState::Disabled { .. } => out.disabled += 1,
            }
        }
        Ok(out)
    }

    /// How to reach `user` while their vault is shut: nothing set if there
    /// is nothing, or no such person.
    pub fn contact_of(&self, user: &UserId) -> Result<Contact> {
        Ok(self.by_id(user)?.map(|u| u.contact).unwrap_or_default())
    }

    /// Replace `user`'s contact, after checking it. An empty one clears it.
    pub fn set_contact(&self, user: &UserId, contact: Contact) -> Result<()> {
        contact.validate()?;
        self.edit(|file| {
            file.find_mut(user)?.contact = contact;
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
                joined: true,
                is_admin,
                created_at: Timestamp::now(),
                last_login: None,
                contact: Contact::default(),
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
    fn reads_follow_writes_from_any_handle_and_survive_an_unreadable_file() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("server").join("users.json");
        let one = UserDirectory::open(&path).unwrap();
        let two = UserDirectory::open(&path).unwrap();
        assert!(one.list().unwrap().is_empty());
        let invitation = two.invite("asha", "Asha", 7).unwrap();
        // Written through another handle: seen at once through this one.
        let seen = one.by_handle("asha").unwrap().expect("the new person");
        assert_eq!(seen.id, invitation.user);
        // The file goes away: the last good copy is served, not "nobody".
        std::fs::remove_file(&path).unwrap();
        assert_eq!(one.by_id(&seen.id).unwrap().map(|r| r.handle), Some("asha".to_string()));
    }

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
    fn a_valid_handle_is_one_that_needs_no_changing() {
        assert!(valid_handle("asha.k_1-x"));
        assert!(!valid_handle("Asha"));
        assert!(!valid_handle(" asha"));
        assert!(!valid_handle(""));
        assert!(!valid_handle("a/b"));
    }

    #[test]
    fn a_topic_is_made_valid_and_unlike_the_last() {
        let topic = Contact::new_topic();
        assert!(topic.starts_with("jatayu-"));
        assert_eq!(topic.len(), 7 + 26);
        let contact = Contact { ntfy_topic: Some(topic.clone()), ..Contact::default() };
        contact.validate().unwrap();
        assert_ne!(topic, Contact::new_topic());
    }

    #[test]
    fn a_contact_that_could_inject_is_refused() {
        let topic = |t: &str| Contact { ntfy_topic: Some(t.into()), ..Contact::default() };
        let mail = |m: &str| Contact { email: Some(m.into()), ..Contact::default() };
        assert!(topic("short").validate().is_err());
        assert!(topic("jatayu-aaaaaaaaaaaaaaaa/../x").validate().is_err());
        assert!(topic(&"a".repeat(65)).validate().is_err());
        assert!(topic(&"a".repeat(64)).validate().is_ok());
        assert!(mail("a@b.example").validate().is_ok());
        assert!(mail("a@b@c").validate().is_err());
        assert!(mail("nobody").validate().is_err());
        assert!(mail("a b@c.example").validate().is_err());
        assert!(mail("a@c.example\r\nBcc: x@y").validate().is_err());
        assert!(mail("a@c.example,d@e.example").validate().is_err());
        assert!(mail("\"a\"@c.example").validate().is_err());
        assert!(mail(&format!("a@{}", "b".repeat(260))).validate().is_err());
        assert!(Contact { remind_hours: Some(100_000), ..Contact::default() }.validate().is_err());
        assert!(Contact::default().is_empty());
    }

    #[test]
    fn an_empty_contact_is_left_out_of_the_file() {
        let rec = UserRecord {
            id: UserId::new(),
            handle: "a".into(),
            display_name: "A".into(),
            state: UserState::Active,
            vault_id: None,
            joined: false,
            is_admin: false,
            created_at: Timestamp::now(),
            last_login: None,
            contact: Contact::default(),
        };
        let json = serde_json::to_string(&rec).unwrap();
        assert!(!json.contains("contact"), "{json}");
        // A file written before contacts existed reads as nobody having one.
        let back: UserRecord = serde_json::from_str(&json).unwrap();
        assert!(back.contact.is_empty());
    }

    #[test]
    fn an_adopted_person_with_no_vault_id_can_be_switched_off_and_on() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = UserDirectory::open(&tmp.path().join("users.json")).unwrap();
        let rec = dir.adopt("asha", "Asha", None, false).unwrap();
        assert!(rec.has_joined());
        dir.disable(&rec.id).unwrap();
        // Not somebody who never joined: no re-invitation replaces them.
        assert!(dir.invite("asha", "Asha", 7).is_err());
        dir.enable(&rec.id).unwrap();
        assert!(matches!(dir.by_id(&rec.id).unwrap().unwrap().state, UserState::Active));
    }

    #[test]
    fn handles_are_lower_cased_and_plain() {
        assert_eq!(normalise_handle(" Asha.K_1-x ").unwrap(), "asha.k_1-x");
        assert!(normalise_handle("").is_err());
        assert!(normalise_handle("a b").is_err());
        assert!(normalise_handle("../x").is_err());
        assert!(normalise_handle("_a").is_err());
        assert!(normalise_handle("-a").is_err());
        assert!(normalise_handle(&"a".repeat(33)).is_err());
        assert!(normalise_handle(&"a".repeat(32)).is_ok());
        assert!(normalise_handle("jos\u{e9}").is_err());
    }
}
