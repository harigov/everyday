//! Unlock, lock, and the handful of settings that only make sense while a
//! vault is thought of as *open* or *closed*: the password, the backend
//! settings sealed under its key, and the two idle timers.
//!
//! See the module doc at the top of [`super`] for what locking actually
//! does and why the header's `key_check` exists.

use super::header::{
    cipher_for, from_hex, key_check_passes, open_settings, seal_key_check, seal_settings,
    write_header, write_rekeyed_header,
};
use super::index::IndexSlot;
use super::session::Unlocked;
use super::{STORE_DIRNAME, Vault};
use crate::crypto::{
    AeadCipher, Cipher, NullCipher, SUITE_XCHACHA20_POLY1305, SecretKey, derive_key, random_salt,
    unwrap_key, wrap_key,
};
use crate::error::{Error, Result};
use crate::store::{BackendSettings, StoreContext};
use std::sync::Arc;
use std::sync::atomic::Ordering;

impl Vault {
    // ---- locking --------------------------------------------------------

    pub fn is_unlocked(&self) -> bool {
        self.state_read().is_some()
    }

    /// Unlock with a password. Pass `None` for an unencrypted vault.
    ///
    /// Returns [`Error::BadPassword`] on the wrong password — the AEAD tag on
    /// the wrapped key is what detects this, so there is no separate
    /// password verifier to leak.
    pub fn unlock(&self, password: Option<&str>) -> Result<()> {
        if self.is_unlocked() {
            return Ok(());
        }
        super::refuse_unencrypted_on_server(&self.header_read())?;
        let dek = self.data_key(password)?;
        // Give a vault written before `key_check` existed one, now that we
        // are holding the key it describes. Best effort: a read-only session
        // simply carries on, and the only thing it costs is that this vault
        // cannot be told to open itself until somebody unlocks it writably.
        if let Some(key) = &dek
            && self.header_read().key_check.is_none()
            && self.writable().is_ok()
            && let Ok(check) = seal_key_check(key)
        {
            let mut header = self.header_write();
            header.key_check = Some(check);
            let _ = write_header(&self.root, &header);
        }
        self.activate(dek)
    }

    /// Check a password without opening or closing anything.
    ///
    /// This is what a *screen* lock asks. A client that has hidden what it
    /// was showing needs to know the person is who they were, and the vault
    /// behind it has stayed open the whole time -- for the other windows
    /// looking at it, and for the assistant. So this derives the key,
    /// compares the AEAD tag on the wrapped one, and throws the result away.
    ///
    /// It costs a full Argon2 derivation, which is the point: a screen
    /// unlock is exactly as expensive to guess at as a vault unlock, and the
    /// server puts both behind the same rate limit.
    pub fn verify_password(&self, password: Option<&str>) -> Result<()> {
        self.data_key(password).map(|_| ())
    }

    /// The vault's data key, hex-encoded, for a caller that means to keep it.
    ///
    /// Deliberately awkward to reach for, and named to say what it is. There
    /// is exactly one caller: the switch that lets a vault open itself when
    /// the machine starts, which puts this in the operating system's own
    /// keychain so that a routine set for seven in the morning happens on a
    /// laptop that rebooted overnight.
    ///
    /// That is a real trade and the interface states it where the switch is:
    /// a vault whose key is in the keychain is as safe as the login on that
    /// computer, rather than as safe as its password. Nothing else in this
    /// application ever asks for this, and nothing should: the key is not a
    /// value to pass around, it is the thing the whole envelope protects.
    pub fn export_data_key(&self, password: Option<&str>) -> Result<crate::crypto::KeyText> {
        match self.data_key(password)? {
            Some(key) => Ok(crate::crypto::KeyText::new(crate::hex::encode(key.expose()))),
            // A vault with no password has no key to keep, and opens by
            // itself already. Saying so is better than handing back an empty
            // string that would look like a key.
            None => Err(Error::Invalid(
                "this vault is not encrypted, so it already opens without a password".into(),
            )),
        }
    }

    /// Open the vault with a key rather than a password.
    ///
    /// The other half of [`Vault::export_data_key`]. A wrong key fails the
    /// same way a wrong password does -- the AEAD tag on the first record it
    /// reads -- so there is nothing here that a bad value can get past.
    pub fn unlock_with_key(&self, hex: &str) -> Result<()> {
        if self.is_unlocked() {
            return Ok(());
        }
        // Decoded into a buffer that is wiped whatever happens next, including
        // the failure paths: a value of the wrong length is still somebody's
        // key with a typo on the end, and `SecretKey`'s own zeroization does
        // not reach the `Vec` it was copied out of.
        let mut decoded = from_hex(hex)?;
        let taken = <[u8; crate::crypto::KEY_LEN]>::try_from(decoded.as_slice());
        zeroize::Zeroize::zeroize(&mut decoded);
        let bytes = taken.map_err(|_| Error::Invalid("that is not a key for this vault".into()))?;
        self.unlock_checked(SecretKey::from_bytes(bytes))
    }

    /// Open the vault with a key that arrived without a password -- from the
    /// keychain, or unwrapped by a device's own key -- after checking it
    /// against the header.
    ///
    /// Checked *before* anything is opened, and refused when there is nothing
    /// to check against. See `VaultHeader::key_check`: a wrong key on an
    /// empty vault would otherwise open it and seal everything written
    /// afterwards under a key the header does not hold.
    pub(super) fn unlock_checked(&self, key: SecretKey) -> Result<()> {
        if self.is_unlocked() {
            return Ok(());
        }
        let check = self.header_read().key_check.clone().ok_or_else(|| {
            Error::Invalid(
                "this vault has nothing to check a key against; unlock it with its password \
                 once and it will"
                    .into(),
            )
        })?;
        if !key_check_passes(&key, &check) {
            return Err(Error::BadPassword);
        }
        self.activate(Some(key))
    }

    /// Unwrap the data key with `password`, without opening anything.
    ///
    /// Separate from [`Vault::unlock`] because unlocking is two steps that
    /// fail for unrelated reasons -- the password is wrong, or the backend
    /// cannot be reached -- and the repair path needs the first without the
    /// second. `None` for an unencrypted vault, which has no key.
    pub(super) fn data_key(&self, password: Option<&str>) -> Result<Option<SecretKey>> {
        let header = self.header_read().clone();
        super::data_key_from(&header, password)
    }

    /// Open the backend and build the search index. Assumes the key is right.
    pub(super) fn activate(&self, dek: Option<SecretKey>) -> Result<()> {
        self.stamp_vault_id();
        let header = self.header_read().clone();
        // The cipher owns the only copy of the key material from here on;
        // `dek` is dropped (and zeroized) at the end of this function.
        let cipher: Arc<dyn Cipher> = match &dek {
            Some(k) => Arc::new(AeadCipher::new(k)),
            None => Arc::new(NullCipher),
        };

        let store_root = self.root.join(STORE_DIRNAME);
        std::fs::create_dir_all(&store_root).map_err(|e| Error::io(&store_root, e))?;
        let settings = open_settings(cipher.as_ref(), header.backend_settings.as_deref())?;
        // Before the store opens: from here until it closes again, a process
        // that dies leaves the next opening something to check. Dropped --
        // the stamp put back -- if anything below fails.
        let (vouched, stamp) = self.hold_integrity_stamp();
        let store = self.registry.open(
            &header.backend,
            StoreContext {
                root: store_root,
                cipher: cipher.clone(),
                settings,
                exclusive: self.write_lock.is_some(),
            },
        )?;

        // Checked beside the unlock rather than in it: the check reads every
        // page, which for a vault holding mail is gigabytes.
        self.start_integrity_check(store.as_ref(), vouched);

        // Read here, so a store that cannot be read still fails the unlock;
        // filed into the index on a thread of its own -- see `super::index`.
        let notes = match store.notes() {
            Some(n) => n.all_notes()?,
            None => Vec::new(),
        };
        let entries = store.all_entries()?;
        // A transcript lives in its own table, reached through a
        // recording's `note_id` rather than off the note itself; its words
        // are filed with the note they belong to. See
        // `super::meetings::transcript_texts`.
        let extras = super::meetings::transcript_texts(store.as_ref(), &notes)?;
        let index = IndexSlot::build(entries, notes, extras);

        *self.state_write() =
            Some(Unlocked { store, index, cipher, templates_moved: false, _stamp: stamp });
        self.touch();

        // A vault from before the models were application settings has them
        // in the assistant's record; moved now, once, so that reading them is
        // never also writing them -- see `super::llm`. Best-effort: a failure
        // leaves the old record and key where every reader still finds them,
        // and the next unlock tries again.
        if self.is_writable()
            && let Err(e) = self.carry_over_models()
        {
            tracing::warn!(error = %e, "could not carry the models over from the assistant's settings");
        }
        // The same for the speech model, from where meeting notes kept it,
        // and after the models so there is a record to move it into. A
        // failure leaves the old transcriber and key where `super::llm`'s
        // readers still find them.
        if self.is_writable()
            && let Err(e) = self.carry_over_speech()
        {
            tracing::warn!(error = %e, "could not move the speech model over from meeting notes");
        }
        // Best-effort for the same reason: a calendar left on the old interval
        // still refreshes, and the next unlock tries again.
        if self.is_writable()
            && let Err(e) = self.carry_over_account_refresh()
        {
            tracing::warn!(error = %e, "could not move account calendars to their own refresh interval");
        }
        // Best-effort too: a calendar whose old cursor stays only goes on
        // without its events' own alerts, and the next unlock tries again.
        if self.is_writable()
            && let Err(e) = self.carry_over_alert_resync()
        {
            tracing::warn!(error = %e, "could not ask account calendars to read their alerts");
        }
        // The person's zone, read once now -- outside every lock -- so that
        // `Vault::zone` never has to read the store, wherever it is called
        // from. Only a server holding several people's vaults reads it.
        self.prefill_person_zone();
        Ok(())
    }

    /// Give a vault written before vaults had identities one, now that this
    /// build holds it writable. Best effort, and only ever once: a vault that
    /// has an id keeps it, and a read-only handle writes nothing.
    fn stamp_vault_id(&self) {
        if self.write_lock.is_none() || self.header_read().vault_id.is_some() {
            return;
        }
        let mut header = self.header_write();
        if header.vault_id.is_some() {
            return;
        }
        header.vault_id = Some(uuid::Uuid::new_v4());
        if let Err(e) = write_header(&self.root, &header) {
            // Put back, so what is held matches what is on disk; the next
            // unlock tries again.
            header.vault_id = None;
            tracing::warn!(error = %e, "could not give this vault its identity");
        }
    }

    /// This vault's identity, minted and written into its header now if it
    /// has none, without a password and without unlocking anything: for
    /// adopting a vault made before identities existed, offline, where the
    /// directory must record the id the header will keep. The header goes
    /// through [`write_header`], so the write is atomic and the previous
    /// header is kept as the spare. Refused on a read-only handle -- another
    /// process holds the vault for writing, and a second writer of the header
    /// loses the first one's changes.
    pub fn ensure_vault_id(&self) -> Result<uuid::Uuid> {
        if self.write_lock.is_none() {
            return Err(Error::Invalid(
                "this vault is open for writing elsewhere; close it there first".into(),
            ));
        }
        let mut header = self.header_write();
        if let Some(id) = header.vault_id {
            return Ok(id);
        }
        let id = uuid::Uuid::new_v4();
        let mut next = header.clone();
        next.vault_id = Some(id);
        write_header(&self.root, &next)?;
        *header = next;
        Ok(id)
    }

    /// Lock the vault: close the backend, drop the index, zeroize the key,
    /// and -- where this process holds the vault's write lock -- delete the
    /// decrypted copies of sealed files and the staged sealed uploads this
    /// vault keeps in the cache directory.
    ///
    /// The copies go here, in the one place every way of locking passes
    /// through -- the lock screen, the idle timer, the service closing the
    /// vault to open another, and the window closing on the way out, which
    /// locks the vault itself and never reaches the service's `close` --
    /// because a locked vault is a promise that nothing readable is left,
    /// and a passport scan that stays on disk in the clear after the key is
    /// gone breaks it. They would otherwise wait for the hourly sweep, which
    /// only runs while the vault is unlocked.
    ///
    /// Only the process that holds the write lock deletes them. The folders
    /// are named by the vault's path, so a read-only handle -- `jatayu
    /// serve`, or a second window that fell back to reading -- shares them
    /// with the process that can write, and locking *its* handle must not pull
    /// a viewer's file, or a phone's upload half way through, from under that
    /// one. What a read-only process opened for itself is left for the sweeps
    /// (the hourly one, and the next start by a process that can write).
    pub fn lock(&self) {
        // Take the state out and drop it outside the lock so that a slow
        // backend shutdown does not hold every reader.
        let previous = self.state_write().take();
        self.forget_person_zone();
        if self.is_writable() {
            self.remove_plaintext_scratch();
        }
        drop(previous); // SecretKey zeroizes here; SearchIndex frees plaintext
    }

    /// Change the password of an encrypted vault.
    ///
    /// Only the *wrapped data key* is rewritten, so this is instant even for
    /// a vault with tens of thousands of entries.
    ///
    /// A vault made without a password is refused, before anything is read or
    /// written. Its records are on disk unsealed, so adding a password would
    /// mean sealing every one of them (and every blob, and the search
    /// index's cache) under a new data key. Minting the key and marking the
    /// header encrypted without doing that -- which is what this once did --
    /// leaves a vault whose own records no longer read, with the old
    /// plaintext still on disk.
    pub fn change_password(&self, current: Option<&str>, new: Option<&str>) -> Result<()> {
        self.writable()?;
        let header = self.header_read().clone();
        if !header.is_encrypted() {
            return Err(Error::Invalid(
                "this vault has no password, and one cannot be added to it: every record in it \
                 would have to be sealed again, which this version cannot do. Export what it \
                 holds and import it into a new vault made with a password"
                    .into(),
            ));
        }

        // Verify the current password by unwrapping, whether or not the
        // vault happens to be unlocked already.
        let dek = {
            let current = current.ok_or(Error::BadPassword)?;
            let kdf = header.kdf.ok_or_else(|| Error::Invalid("missing KDF params".into()))?;
            let salt = from_hex(header.salt.as_deref().unwrap_or_default())?;
            let kek = derive_key(current, &salt, kdf)?;
            unwrap_key(&kek, &from_hex(header.wrapped_key.as_deref().unwrap_or_default())?)?
        };

        let mut next = header.clone();
        match new {
            Some(password) if !password.is_empty() => {
                let kdf = header.kdf.unwrap_or_default();
                let salt = random_salt();
                let kek = derive_key(password, &salt, kdf)?;
                next.cipher = SUITE_XCHACHA20_POLY1305.into();
                next.kdf = Some(kdf);
                next.salt = Some(crate::hex::encode(&salt));
                next.wrapped_key = Some(crate::hex::encode(&wrap_key(&kek, &dek)?));
                // The data key survives a password change, so the existing
                // check value stays true. A vault old enough to have none
                // gets one now.
                if next.key_check.is_none() {
                    next.key_check = Some(seal_key_check(&dek)?);
                }
            }
            _ => {
                // Removing the password would leave the on-disk records
                // sealed under a key nobody holds. Rewriting the whole vault
                // is a different, much heavier operation than this one.
                return Err(Error::Unsupported(
                    "removing a vault password (re-encrypting the whole vault)",
                ));
            }
        }

        // The derivations above ran without the header's lock -- each is a
        // second of Argon2 -- so anything else that wrote the header in the
        // meantime (a new auto-lock time, say) is in the copy held now, not
        // in `header`. Only the key's own fields come from `next`; and if the
        // key itself moved, this answer was to a question nobody is asking
        // any more.
        let mut held = self.header_write();
        if held.salt != header.salt || held.wrapped_key != header.wrapped_key {
            return Err(Error::Invalid(
                "the password was changed somewhere else at the same time; try again".into(),
            ));
        }
        let mut rekeyed = held.clone();
        rekeyed.cipher = next.cipher;
        rekeyed.kdf = next.kdf;
        rekeyed.salt = next.salt;
        rekeyed.wrapped_key = next.wrapped_key;
        rekeyed.key_check = next.key_check;

        // Not `write_header`, whose spare would be the header this replaces
        // -- the same data key, wrapped under the old password. See
        // `write_rekeyed_header`, which also brings the header in memory up
        // to date.
        write_rekeyed_header(&self.root, &mut held, rekeyed)?;

        // Same data key, so an unlocked session stays valid.
        Ok(())
    }

    /// The cipher that seals this vault's records, from whichever source is
    /// available: the live one if it is unlocked, `password` if it is not.
    ///
    /// This is what lets the two methods below work on a vault opened with
    /// [`Vault::open_dormant`] -- the case they exist for, since a vault
    /// whose backend cannot be reached is exactly the one whose backend
    /// settings need changing.
    fn settings_cipher(&self, password: Option<&str>) -> Result<Arc<dyn Cipher>> {
        if let Some(unlocked) = self.state_read().as_ref() {
            return Ok(unlocked.cipher.clone());
        }
        Ok(cipher_for(self.data_key(password)?.as_ref()))
    }

    /// What this vault's backend was configured with.
    ///
    /// `password` is used only when the vault is locked; an unlocked one
    /// already holds the key and ignores it. Callers that mean to *show*
    /// these must remember what tends to be in them: a connection URL is a
    /// credential, and this is the one part of a header that is sealed
    /// precisely because it is one. See
    /// [`VaultHeader::backend_settings`].
    pub fn backend_settings(&self, password: Option<&str>) -> Result<BackendSettings> {
        let sealed = self.header_read().backend_settings.clone();
        open_settings(self.settings_cipher(password)?.as_ref(), sealed.as_deref())
    }

    /// Reconfigure the backend: a moved database, a rotated password.
    ///
    /// Takes effect the next time the store is opened rather than now.
    /// Swapping the connection under a live store would leave the search
    /// index -- and everything the interface has already loaded -- describing
    /// a database this vault is no longer talking to, so the honest thing is
    /// to write the header and let the caller lock and unlock.
    pub fn set_backend_settings(
        &self,
        password: Option<&str>,
        settings: BackendSettings,
    ) -> Result<()> {
        self.writable()?;
        let sealed = seal_settings(&self.settings_cipher(password)?, &settings)?;
        let mut header = self.header_write();
        header.backend_settings = sealed;
        write_header(&self.root, &header)
    }

    /// Set how long before this window hides what it is showing. 0 means
    /// never; the vault stays open either way.
    pub fn set_auto_lock(&self, seconds: u64) -> Result<()> {
        self.writable()?;
        let mut header = self.header_write();
        header.auto_lock_seconds = seconds;
        // Setting either half of the split is a choice about both, so the
        // migration in `open_inner` must not run afterwards. Without this, a
        // vault whose `auto_lock_seconds` was 0 -- so the migration's `> 0`
        // guard never fired and the flag was never stamped -- would have the
        // *screen* timeout chosen here copied into `forget_key_seconds` on the
        // next open. The machine would then start dropping the key on a timer
        // nobody asked for: the seven o'clock routine finds a locked vault,
        // and anything being served to a phone is shut out.
        header.migrated_lock = Some(true);
        write_header(&self.root, &header)
    }

    /// Set how long an idle vault keeps its key. 0 means until the process
    /// ends or somebody locks it.
    pub fn set_forget_key(&self, seconds: u64) -> Result<()> {
        self.writable()?;
        let mut header = self.header_write();
        header.forget_key_seconds = seconds;
        // Whatever was chosen here is a choice, including zero. Marked so the
        // migration in `open_inner` does not overrule it on the next open.
        header.migrated_lock = Some(true);
        write_header(&self.root, &header)
    }

    /// Record activity, deferring [`Vault::forget_key_if_idle`].
    ///
    /// Deliberately *not* called from [`Vault::read`] and [`Vault::write`],
    /// which is where it used to live. The assistant's scheduler reads and
    /// writes this vault every minute of every day; if that counted as
    /// activity, a vault with one routine on it would never let go of its
    /// key no matter what the timeout said. The service calls this after a
    /// command from a person -- a window, a phone, a script -- and not after
    /// one from the assistant.
    pub fn touch(&self) {
        let ms = self.epoch.elapsed().as_millis() as u64;
        self.last_activity_ms.store(ms, Ordering::Relaxed);
    }

    /// Record whether this vault's key is being kept in this computer's
    /// keychain right now, so the idle timer below can skip it without ever
    /// asking the keychain itself.
    ///
    /// Set by whoever already knows the answer because they just acted on
    /// it: `jatayu-app`'s `bootstrap` after an auto-unlock succeeds, the
    /// `unlock` command after an explicit one finds the switch already on,
    /// `set_opens_itself` the moment the switch is flipped either way, and
    /// `jatayu serve --keychain`'s startup. Never computed in here -- this
    /// crate has no keychain of its own to ask, and the idle timer polls
    /// every few seconds, which the keychain itself is too slow for. See
    /// `jatayu_vault::autounlock`'s module doc.
    pub fn set_key_in_keychain(&self, on: bool) {
        self.key_in_keychain.store(on, Ordering::Relaxed);
    }

    /// Record whether a chat link is switched on, so the idle timer below
    /// leaves the key alone for it.
    ///
    /// The bot answers a phone, and a phone is used exactly when nobody is at
    /// this machine: a vault that dropped its key after a quiet spell would
    /// meet every message sent from the sofa with a locked vault. So while any
    /// link is on, the key is kept past `forget_key_seconds`, the way it is
    /// when the keychain holds it. Set by `jatayu_service::chat::reconcile`
    /// -- on unlock, and after every save or removal of a link -- from
    /// [`ChatSettings::any_enabled`](crate::chat::ChatSettings::any_enabled);
    /// never computed in here, where reading the links would cost a store
    /// round trip every few seconds.
    ///
    /// Nothing else about locking changes. The window's own screen lock is a
    /// different timer, on the interface, and still hides the window when it
    /// fires; the bot does not need the window. And an explicit lock still
    /// stops everything, bot included, because it calls [`Vault::lock`]
    /// directly and never asks this flag: someone who locked a vault by hand
    /// meant it. The bot starts again when the vault is next unlocked. See
    /// `docs/plans/chat.md`, "The idle timer does not stop the bot".
    pub fn set_kept_for_chat(&self, on: bool) {
        self.kept_for_chat.store(on, Ordering::Relaxed);
    }

    /// Seconds until the key is dropped for idleness, or `None` if that is
    /// disabled, the vault is already locked, its key is being kept in this
    /// computer's keychain, or a chat link needs it.
    ///
    /// The keychain case is what makes signing in to the computer count as
    /// unlocking: a vault whose key the keychain already holds will have it
    /// back the moment the machine starts, so a timer that forgot it while
    /// idle would only make the assistant's routines wait for somebody to
    /// notice and unlock it again -- the exact gap `autounlock` exists to
    /// close. This is the key alone; the window's screen timer is suspended on
    /// the same condition by the interface, which knows it as `opensItself`
    /// (see `startLockTimers` in `ui/src/lib/state.svelte.ts`).
    ///
    /// The chat case is the same promise made for a different reason: the bot
    /// is only useful while nobody is at the machine, so the key it needs may
    /// not go on a timer. It suspends *only* this one. The screen timer is
    /// still the interface's to run, and the window still hides what it was
    /// showing; only the vault behind it stays open. Explicitly locking the
    /// vault -- Ctrl/Cmd+L on through to the tray -- always works regardless
    /// of either flag, because none of those call this method at all; they
    /// call [`Vault::lock`] directly.
    pub fn seconds_until_forget_key(&self) -> Option<u64> {
        let timeout = self.header_read().forget_key_seconds;
        if timeout == 0
            || !self.is_unlocked()
            || self.key_in_keychain.load(Ordering::Relaxed)
            || self.kept_for_chat.load(Ordering::Relaxed)
        {
            return None;
        }
        // Saturating, because the two loads are a moment apart and the
        // scheduler now polls this from its own thread while a request thread
        // is calling `touch`. Read `elapsed` first and `touch` lands after it,
        // and the plain subtraction underflows: a debug build panics, a
        // release build wraps to something enormous, `saturating_sub` then
        // answers `Some(0)`, and the vault locks in the instant somebody used
        // it.
        let idle_ms = (self.epoch.elapsed().as_millis() as u64)
            .saturating_sub(self.last_activity_ms.load(Ordering::Relaxed));
        Some(timeout.saturating_sub(idle_ms / 1000))
    }

    /// Lock the vault if nobody has used it for `forget_key_seconds`.
    /// Polled by a window and by the assistant's scheduler, so a machine
    /// serving a vault with no window attached still honours it. Returns
    /// whether it locked.
    pub fn forget_key_if_idle(&self) -> bool {
        if self.seconds_until_forget_key() == Some(0) {
            self.lock();
            return true;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::super::{HEADER_BACKUP_FILENAME, HEADER_FILENAME, VaultConfig, VaultHeader};
    use super::*;
    use crate::crypto::KdfParams;
    use crate::testing::registry;
    use std::path::Path;

    fn cfg(password: Option<&str>) -> VaultConfig {
        VaultConfig {
            name: "Test".into(),
            backend: "memory".into(),
            settings: BackendSettings::default(),
            password: password.map(str::to_string),
            kdf: KdfParams::insecure_fast(),
            auto_lock_seconds: 0,
            forget_key_seconds: 0,
        }
    }

    /// Both header files that are on disk, by name. The spare is optional:
    /// a vault without one has nothing in it to leak.
    fn headers_on_disk(root: &Path) -> Vec<(&'static str, VaultHeader)> {
        [HEADER_FILENAME, HEADER_BACKUP_FILENAME]
            .into_iter()
            .filter_map(|name| {
                let bytes = std::fs::read(root.join(name)).ok()?;
                Some((name, serde_json::from_slice(&bytes).unwrap()))
            })
            .collect()
    }

    /// Does `password` unwrap the data key in `header`? Asked of the file
    /// directly, the way somebody holding a copy of the directory would.
    fn unwraps_with(header: &VaultHeader, password: &str) -> bool {
        let (Some(kdf), Some(salt), Some(wrapped)) =
            (header.kdf, header.salt.as_deref(), header.wrapped_key.as_deref())
        else {
            return false;
        };
        let kek = derive_key(password, &from_hex(salt).unwrap(), kdf).unwrap();
        unwrap_key(&kek, &from_hex(wrapped).unwrap()).is_ok()
    }

    #[test]
    fn a_password_change_leaves_no_copy_of_the_key_under_the_old_password() {
        let dir = tempfile::tempdir().unwrap();
        let reg = registry();
        let v = Vault::create(dir.path(), cfg(Some("old pw")), reg.clone()).unwrap();
        // A setting changed first, so the spare is a header of its own one
        // write behind -- the state an ordinary vault is in.
        v.set_auto_lock(60).unwrap();
        v.change_password(Some("old pw"), Some("new pw")).unwrap();

        let headers = headers_on_disk(dir.path());
        assert!(headers.iter().any(|(name, _)| *name == HEADER_FILENAME));
        for (name, header) in &headers {
            assert!(!unwraps_with(header, "old pw"), "{name} still opens with the old password");
            assert!(unwraps_with(header, "new pw"), "{name} does not open with the new one");
        }

        // The spare still does the job it is there for.
        drop(v);
        std::fs::remove_file(dir.path().join(HEADER_FILENAME)).unwrap();
        let v = Vault::open(dir.path(), reg).unwrap();
        assert_eq!(v.unlock(Some("old pw")).unwrap_err().code(), "bad_password");
        v.unlock(Some("new pw")).unwrap();
    }

    #[test]
    fn the_next_setting_change_after_a_password_change_keeps_the_new_key_in_the_spare() {
        let dir = tempfile::tempdir().unwrap();
        let v = Vault::create(dir.path(), cfg(Some("old pw")), registry()).unwrap();
        v.change_password(Some("old pw"), Some("new pw")).unwrap();
        v.set_forget_key(300).unwrap();

        for (name, header) in &headers_on_disk(dir.path()) {
            assert!(!unwraps_with(header, "old pw"), "{name} still opens with the old password");
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_new_vault_directory_is_private_and_an_existing_one_is_left_alone() {
        use std::os::unix::fs::PermissionsExt;
        let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        let dir = tempfile::tempdir().unwrap();

        let made = dir.path().join("jatayu");
        Vault::create(&made, cfg(Some("pw")), registry()).unwrap();
        assert_eq!(mode(&made) & 0o077, 0, "a vault directory made here is open to others");

        let picked = dir.path().join("picked");
        std::fs::create_dir(&picked).unwrap();
        std::fs::set_permissions(&picked, std::fs::Permissions::from_mode(0o750)).unwrap();
        Vault::create(&picked, cfg(Some("pw")), registry()).unwrap();
        assert_eq!(mode(&picked), 0o750);
    }

    #[test]
    fn a_vault_with_no_password_is_refused_a_new_one_and_left_exactly_as_it_was() {
        let dir = tempfile::tempdir().unwrap();
        let reg = registry();
        let v = Vault::create(dir.path(), cfg(None), reg.clone()).unwrap();
        v.save_journal(&crate::model::Journal::new("Daily")).unwrap();
        // A setting changed first, so there is a spare header to compare too.
        v.set_auto_lock(60).unwrap();
        let on_disk = |root: &Path| -> Vec<(&'static str, Option<Vec<u8>>)> {
            [HEADER_FILENAME, HEADER_BACKUP_FILENAME]
                .into_iter()
                .map(|name| (name, std::fs::read(root.join(name)).ok()))
                .collect()
        };
        let before = on_disk(dir.path());
        assert!(before[0].1.is_some(), "the live header is on disk");

        // Whatever is asked of it: with a current password it has not got, or
        // with none.
        for current in [None, Some("anything")] {
            let err = v.change_password(current, Some("a new password")).unwrap_err();
            assert_eq!(err.code(), "invalid");
            assert!(err.to_string().contains("no password"), "{err}");
        }

        assert_eq!(on_disk(dir.path()), before, "a refused change wrote a header");
        let header = v.header();
        assert!(!header.is_encrypted());
        assert!(
            header.salt.is_none() && header.wrapped_key.is_none() && header.key_check.is_none()
        );
        // Its own records still read, and it still opens with no password.
        assert_eq!(v.journals().unwrap()[0].name, "Daily");
        drop(v);
        let again = Vault::open(dir.path(), reg).unwrap();
        assert!(again.is_unlocked(), "a vault with no password opens by itself");
        assert!(!again.status().encrypted);
    }
}
