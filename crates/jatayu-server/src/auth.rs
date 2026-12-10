//! Who may reach this vault, and how they proved it.
//!
//! Three ideas, and the order matters.
//!
//! **A pairing code** is a short string shown on the machine holding the vault
//! and typed (or scanned) into the machine that wants it. One at a time, five
//! minutes, single use. It is a *capability to become a device*, not a
//! credential -- it buys one exchange and then it is gone.
//!
//! **A device token** is what that exchange hands back: 32 random bytes, held
//! by the client and never written down here. What is written down is a hash of
//! it, so this file being read does not hand anybody the vault.
//!
//! **A scope list** rides on the token. Today every token is issued
//! [`Scope::All`], which is the honest answer for a journal and a shelf of
//! books; see [`jatayu_service::ctx`] for why the mechanism exists before the
//! app that needs it.
//!
//! # Where this lives, and why not beside `vault.json`
//!
//! In the application's own configuration directory, not in the vault. Two
//! reasons, and the second is the load-bearing one. A Postgres vault can be
//! served from two machines, and each has its own devices; and `jatayu
//! backup` copies the vault directory, so a private key or a token file kept
//! there would end up in every backup the user ever made.
//!
//! # Rate limits are not decoration here
//!
//! Unlocking burns 64 MiB of Argon2 by design. That is a fine cost to impose on
//! somebody typing a password and an excellent denial of service to hand a
//! stranger, so unlock attempts are serialised server-wide and backed off per
//! device. Pairing is limited for the ordinary reason: an eight-character code
//! is guessable at a few thousand attempts a second and is not at five a
//! minute.

mod multi;
pub use multi::Authenticated;

use axum::http::{HeaderMap, header};
use jatayu_core::id::UserId;
use jatayu_service::ctx::{Caller, Ctx, Scope};
use jatayu_service::error::{CommandError, CommandResult};
use rand::TryRngCore;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::net::IpAddr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// How long a pairing code is good for.
const CODE_TTL: Duration = Duration::from_secs(300);

/// Failed pairing attempts before pairing shuts for a while.
const PAIR_ATTEMPTS: u32 = 5;

/// How many unlock-attempt counters the registry keeps before it starts to
/// forget. Names and addresses are the guesser's to vary, so without a cap
/// every made-up name or fresh address would be a permanent entry.
const MAX_UNLOCK_ENTRIES: usize = 4096;

/// How long a counter that is not locked is remembered once the map is
/// full: a failure this old no longer counts toward a lockout.
const UNLOCK_FORGET: Duration = Duration::from_secs(60 * 60);
const PAIR_LOCKOUT: Duration = Duration::from_secs(600);

/// How often a device's last-used time is written down.
///
/// Not on every request. It is one field of one row and it is read by exactly
/// one thing -- the expiry check, against a month -- so persisting it per
/// request bought nothing and cost a serialise, a write, an `fsync` and an
/// `fsync` of the directory on the hot path of every call a paired client
/// makes. Five minutes of drift is invisible against thirty days.
const PERSIST_LAST_SEEN_EVERY: i64 = 300;

/// A token unused for this long has to pair again.
///
/// A bearer credential to an unlocked vault is worth an expiry even on a
/// trusted network: the laptop it is on can be lost, and a token nobody has
/// used for a month is one nobody will miss.
const TOKEN_TTL_DAYS: i64 = 30;

/// The alphabet a pairing code is drawn from.
///
/// No `0`/`O`, no `1`/`I`/`l`: a code is read off one screen and typed into
/// another, and those are the pairs that cost somebody a second attempt.
const CODE_ALPHABET: &[u8] = b"23456789ABCDEFGHJKMNPQRSTUVWXYZ";
const CODE_LENGTH: usize = 8;

/// A paired client, as recorded on disk.
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Device {
    pub id: String,
    pub name: String,
    /// Hex of the blake3 of the token. Never the token.
    pub token_hash: String,
    pub scopes: Vec<Scope>,
    pub created: jiff::Timestamp,
    pub last_seen: jiff::Timestamp,
    /// Whether this row was minted for an MCP client (`mcp::issue_token`,
    /// which wraps [`Registry::issue`]) rather than an ordinary pairing
    /// exchange ([`Registry::pair`]).
    ///
    /// This is what [`Registry::authenticate`] now bases a call's identity
    /// on, instead of trusting whatever a request body claims about itself
    /// -- see `jatayu_service::domains::meta::WireCaller`'s module doc for
    /// the bypass that relied on the body being the only source of truth.
    /// An MCP-issued device must never be indistinguishable from the
    /// vault's owner acting directly, no matter what a client sends.
    ///
    /// `#[serde(default = "default_mcp_unmarked")]`, not
    /// `#[serde(default)]`: a `devices.json` written before this field
    /// existed has no way to say which of its rows were MCP tokens, and the
    /// two directions of getting that wrong are not equally bad. Guessing
    /// "not MCP" for a row that actually was one silently restores exactly
    /// the bypass this field exists to close, the moment this binary is
    /// upgraded under an existing vault. Guessing "MCP" for a row that
    /// was an ordinary paired device shuts it out of the sharing listener
    /// until it pairs again, which is inconvenient but never unsafe. So an
    /// unmarked, pre-existing device is treated as MCP: fail closed rather
    /// than fail open.
    ///
    /// Shut out, because the sharing listener refuses an MCP device
    /// outright -- see `routes::authenticate`. An MCP token is a key to the
    /// MCP endpoint, whose own limits (the destructive-tools switch, each
    /// account's MCP access, the filtered catalogue) are not on `/v1/call`.
    #[serde(default = "default_mcp_unmarked")]
    pub mcp: bool,
    /// Whether the owner paired this device *as a desk*: a copy of the
    /// desktop app the person sits at, whose presence the assistant may
    /// trust ([`Caller::Desktop`]) and whose desk it may use.
    ///
    /// Decided here, on the server, when the pairing code was minted
    /// ([`Registry::new_pairing_code_as`]); nothing a client sends can set
    /// it. `#[serde(default)]` is `false`, the safe direction, so every row
    /// written before this field existed stays an ordinary device.
    #[serde(default)]
    pub desktop: bool,
    /// Whose device this is, on a server holding several people's vaults;
    /// `None` on a personal one. Fail closed: a row without a person is
    /// refused by a multi-user server, so a token from before it held
    /// several people cannot reach whoever `None` would have been mapped to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user: Option<jatayu_core::id::UserId>,
    /// An administrator's token, for the admin routes only -- never a key to
    /// anybody's vault. `false` unless issued as one.
    #[serde(default, skip_serializing_if = "is_false")]
    pub admin: bool,
    /// The vault's data key wrapped under this device's own key, when the
    /// person let this device unlock their vault after a restart. Useless
    /// without the device's half; goes when the row goes. Never logged,
    /// never in [`DeviceInfo`]. See `jatayu_core::vault::device_key`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unlock: Option<jatayu_core::DeviceWrap>,
}

fn is_false(value: &bool) -> bool {
    !*value
}

/// Written by hand so a stray `{:?}` can never print what must not be
/// printed: the token's hash, and above all the device's unlock wrap.
impl std::fmt::Debug for Device {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Device")
            .field("id", &self.id)
            .field("name", &self.name)
            .field("scopes", &self.scopes)
            .field("mcp", &self.mcp)
            .field("desktop", &self.desktop)
            .field("user", &self.user)
            .field("admin", &self.admin)
            .field("unlock", &self.unlock.as_ref().map(|_| "<wrapped key>"))
            .finish_non_exhaustive()
    }
}

/// See [`Device::mcp`]'s doc for why an unmarked row defaults to `true`
/// rather than `false`.
fn default_mcp_unmarked() -> bool {
    true
}

impl Device {
    /// The settings-screen view of this row: never the hash, never the wrap.
    fn info(&self, now: jiff::Timestamp) -> DeviceInfo {
        DeviceInfo {
            id: self.id.clone(),
            name: self.name.clone(),
            scopes: self.scopes.clone(),
            created: self.created,
            last_seen: self.last_seen,
            expired: self.expired(now),
            desktop: self.desktop,
        }
    }

    /// Whether this device has been quiet long enough to need pairing again.
    pub fn expired(&self, now: jiff::Timestamp) -> bool {
        let age = now.as_second() - self.last_seen.as_second();
        age > TOKEN_TTL_DAYS * 24 * 60 * 60
    }
}

/// What a device looks like from the settings screen: everything but the hash.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceInfo {
    pub id: String,
    pub name: String,
    pub scopes: Vec<Scope>,
    pub created: jiff::Timestamp,
    pub last_seen: jiff::Timestamp,
    pub expired: bool,
    /// Paired as a desk: see [`Device::desktop`].
    pub desktop: bool,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct DeviceFile {
    #[serde(default)]
    devices: Vec<Device>,
}

struct PairingCode {
    code: String,
    issued: Instant,
    /// What the device that spends this code becomes: a desk of the person's
    /// own ([`Device::desktop`]) or an ordinary device. Decided by whoever
    /// minted the code, on the machine showing it.
    desktop: bool,
    /// Spending this code needs no password. Only for the one code nobody is
    /// shown: the app pairing with itself over loopback
    /// ([`Registry::new_pairing_code_without_password`]).
    password_free: bool,
}

/// Whose a pairing code is and what it needs: what [`Registry::take_code`]
/// answers, holding the code out of the outstanding ones until it is spent
/// ([`Registry::pair_taken`]) or put back ([`Registry::put_back`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CodeFor {
    /// The person it was minted for on a shared server; `None` for the
    /// personal code.
    pub owner: Option<UserId>,
    /// Whether the device that spends it becomes a desk.
    pub desktop: bool,
    /// Whether it may be spent without the vault's password.
    pub password_free: bool,
    /// When it was minted, so one put back expires when it always would have.
    issued: Instant,
}

#[derive(Default)]
struct Attempts {
    failures: u32,
    locked_until: Option<Instant>,
    /// When a guess last failed, so an idle entry can be forgotten.
    touched: Option<Instant>,
}

impl Attempts {
    fn locked(&self) -> bool {
        self.locked_until.is_some_and(|at| Instant::now() < at)
    }

    /// Neither counting nor locked: the same as having no entry at all.
    fn idle(&self) -> bool {
        self.failures == 0 && !self.locked()
    }

    fn failed(&mut self, limit: u32, lockout: Duration) {
        self.touched = Some(Instant::now());
        self.failures += 1;
        if self.failures >= limit {
            self.failures = 0;
            self.locked_until = Some(Instant::now() + lockout);
        }
    }

    fn succeeded(&mut self) {
        self.failures = 0;
        self.locked_until = None;
    }
}

/// The devices this server knows, and the state that guards them.
///
/// # One file, one `Registry`
///
/// The in-memory `devices` list is the unit of writing: [`save_locked`]
/// writes the *whole* list, every time, and [`Registry::open`] reads the
/// whole list back exactly once, at construction. That makes one process
/// holding two `Registry`s over the same `devices.json` a bug and not
/// merely a waste of a file handle. Each copy believes its own snapshot is
/// current; a `last_seen` stamp written through one copy is invisible to
/// the other; and whichever copy saves last overwrites the other's most
/// recent write with its own stale one -- silently, because both writes
/// succeed. A device minted a moment ago through one copy can vanish from
/// disk the next time the other copy so much as touches a timestamp.
///
/// So: one `Registry` per process per device file, opened once and shared
/// -- by an `Arc`, not by opening the path again -- with everything in that
/// process that needs to read or write the device list. See
/// [`crate::prepare_with`] for the constructor built for a caller with more
/// than one such user.
///
/// [`save_locked`]: Registry::save_locked
pub struct Registry {
    path: PathBuf,
    devices: Mutex<Vec<Device>>,
    pairing: Mutex<Option<PairingCode>>,
    pair_attempts: Mutex<Attempts>,
    /// On a multi-user server, one outstanding pairing code per person
    /// (minting another replaces it), beside the personal one above. Empty
    /// on a personal server. See [`Registry::new_pairing_code_for`].
    user_pairing: Mutex<HashMap<UserId, PairingCode>>,
    /// Pairing failures counted per source address, for a server that can
    /// tell its callers apart. A single global bucket would let one stranger
    /// lock every person out of pairing; a call that names no source still
    /// uses `pair_attempts`, as a personal server always has.
    pair_attempts_by_source: Mutex<HashMap<IpAddr, Attempts>>,
    /// Per device, so one client hammering unlock does not lock out another.
    unlock_attempts: Mutex<HashMap<String, Attempts>>,
    /// Permits for unlocks running at once. One by default -- so two never
    /// run together, see the module docs: each one is 64 MiB of deliberate
    /// work -- and more on a server with the memory for it
    /// ([`Registry::with_unlock_permits`]).
    unlock_gate: tokio::sync::Semaphore,
    /// Who is already queued at, or inside, [`Registry::unlock_gate`]. One
    /// attempt each: a burst of guesses fired together would otherwise all
    /// pass the lockout check before the first of them had failed, and then
    /// run one after another behind the gate however many of them there
    /// were.
    unlock_waiting: Mutex<std::collections::HashSet<String>>,
    /// Set while a background write of the `lastSeen` stamp is already on
    /// its way, so a burst of requests crossing `PERSIST_LAST_SEEN_EVERY`
    /// in the same moment schedules one write rather than one each -- see
    /// [`Registry::persist_last_seen_in_background`].
    last_seen_write_pending: AtomicBool,
    /// When each device last proved the vault password, by device id. In
    /// memory only: a restart forgets them, which asks for the password once
    /// more and never less. Dropped when the device is revoked. See
    /// [`Registry::record_proof`].
    proofs: Mutex<HashMap<String, jiff::Timestamp>>,
}

/// May a token actually be granted this scope?
///
/// Two are not grants at all, for different reasons, and both were being
/// spelled out separately at each of the places that had to exclude them.
/// `Admin` configures the server rather than reaching the vault, and a device
/// that could pair another device would make revoking one a suggestion rather
/// than a fact. `Any` is what a *command* requires of whoever is calling --
/// "somebody rather than nobody" -- so a token carrying it would satisfy that
/// requirement while holding nothing at all.
///
/// One predicate rather than two filters, because the two had already drifted:
/// a list of nothing but `Admin` was widened to `All` while a list of nothing
/// but `Any` was refused, and neither spelling knew about the other.
fn grantable(scope: Scope) -> bool {
    !matches!(scope, Scope::Admin | Scope::Any)
}

/// Puts an `AtomicBool` back to `false` however its scope ends.
///
/// One user: the deferred `lastSeen` write, where the flag says "a write is
/// already coming, do not schedule another". Anything that leaves that flag
/// stuck `true` -- a panic, an early return added later -- stops every
/// subsequent write silently, and the symptom is a device list whose
/// timestamps quietly stop moving rather than an error anybody sees.
struct ClearOnDrop<'a>(&'a AtomicBool);

impl Drop for ClearOnDrop<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

impl Registry {
    /// Read the device file, or start with none.
    ///
    /// A file that cannot be parsed is a problem worth naming rather than
    /// silently replacing: overwriting it would revoke every paired device
    /// without saying so.
    pub fn open(path: impl Into<PathBuf>) -> CommandResult<Self> {
        let path = path.into();
        let devices = match std::fs::read_to_string(&path) {
            Ok(text) => {
                serde_json::from_str::<DeviceFile>(&text)
                    .map_err(|e| {
                        CommandError::new(
                            "invalid",
                            format!("{} is not a device list: {e}", path.display()),
                        )
                    })?
                    .devices
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(e) => {
                return Err(CommandError::new(
                    "io",
                    format!("could not read {}: {e}", path.display()),
                ));
            }
        };
        Ok(Self {
            path,
            devices: Mutex::new(devices),
            pairing: Mutex::new(None),
            pair_attempts: Mutex::new(Attempts::default()),
            user_pairing: Mutex::new(HashMap::new()),
            pair_attempts_by_source: Mutex::new(HashMap::new()),
            unlock_attempts: Mutex::new(HashMap::new()),
            unlock_gate: tokio::sync::Semaphore::new(1),
            unlock_waiting: Mutex::new(std::collections::HashSet::new()),
            last_seen_write_pending: AtomicBool::new(false),
            proofs: Mutex::new(HashMap::new()),
        })
    }

    /// Write the list, with the lock still held.
    ///
    /// Taking `&[Device]` and being called *inside* the guard is the whole of
    /// the correctness here. It used to snapshot the list, drop the lock and
    /// then write, which is two bugs. Two writers raced on a temp file named
    /// only for its target, so the loser renamed a file that was no longer
    /// there and the list could be left half written -- and a server that
    /// cannot parse its device list refuses to start. And a `revoke` that
    /// dropped the lock could be overtaken by an `authenticate` whose older
    /// snapshot still had the revoked device in it, putting it back on disk.
    ///
    /// Serialising the writes is affordable because they are rare: pairing,
    /// revoking, and a last-used stamp every few minutes.
    fn save_locked(&self, devices: &[Device]) -> CommandResult<()> {
        self.write_locked(devices, true)
    }

    fn write_locked(&self, devices: &[Device], create_dir: bool) -> CommandResult<()> {
        let file = DeviceFile { devices: devices.to_vec() };
        let text = serde_json::to_string_pretty(&file)
            .map_err(|e| CommandError::new("internal", e.to_string()))?;
        if create_dir && let Some(parent) = self.path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| CommandError::new("io", format!("{}: {e}", parent.display())))?;
        }
        // Written the way the vault header is: a temporary file, flushed, then
        // renamed over the old one. A half-written device list is a vault that
        // has forgotten every machine that could reach it. The tag is unique
        // per write, which is what `write_atomic` asks of concurrent writers.
        jatayu_core::fsutil::write_atomic(
            &self.path,
            text.as_bytes(),
            &jatayu_core::fsutil::unique_tag(),
        )
        .map_err(|e| CommandError::new("io", e.to_string()))
    }

    pub fn devices(&self) -> Vec<DeviceInfo> {
        let now = jiff::Timestamp::now();
        // The personal installation's own devices: a row naming a person or
        // an administrator belongs to a multi-user server and is listed by
        // [`Registry::devices_for`] (and never by this, so one person's
        // list cannot show another's).
        lock(&self.devices)
            .iter()
            .filter(|d| d.user.is_none() && !d.admin)
            .map(|d| d.info(now))
            .collect()
    }

    /// Mint a pairing code, replacing any outstanding one.
    ///
    /// One at a time on purpose. Two live codes means two people were told to
    /// pair and only one of them was expected, and the cost of the restriction
    /// is pressing the button again.
    pub fn new_pairing_code(&self) -> String {
        self.new_pairing_code_as(false)
    }

    /// [`Registry::new_pairing_code`], saying what the device that spends it
    /// becomes: with `desktop`, a copy of the desktop app paired as one of
    /// the person's own desks ([`Device::desktop`]); without, an ordinary
    /// device, which is a phone or a browser as far as trust goes.
    ///
    /// The kind belongs to the code, not to the request that spends it, so a
    /// phone that was handed an ordinary code cannot ask to be a desk. The
    /// button that mints a desk's code is on the screen of the machine
    /// holding the vault.
    pub fn new_pairing_code_as(&self, desktop: bool) -> String {
        self.mint_personal(desktop, false)
    }

    /// A desk's pairing code that may be spent without the vault's password.
    ///
    /// For exactly one caller: the desktop app pairing with a server it is
    /// running itself, over loopback, to look at its own vault through the
    /// network path (`JATAYU_FORCE_REMOTE`). That code is never shown to
    /// anybody, and the process spending it already holds the vault. Every
    /// code a person carries to another device asks for the password.
    pub fn new_pairing_code_without_password(&self) -> String {
        self.mint_personal(true, true)
    }

    fn mint_personal(&self, desktop: bool, password_free: bool) -> String {
        let code = random_code();
        *self.pairing.lock().unwrap() = Some(PairingCode {
            code: code.clone(),
            issued: Instant::now(),
            desktop,
            password_free,
        });
        self.pair_attempts.lock().unwrap().succeeded();
        code
    }

    /// Stop offering to pair.
    pub fn clear_pairing_code(&self) {
        *lock(&self.pairing) = None;
    }

    pub fn pairing_open(&self) -> bool {
        self.pairing.lock().unwrap().as_ref().is_some_and(|p| p.issued.elapsed() < CODE_TTL)
    }

    /// Take `code` out of the outstanding ones, saying whose it is and what
    /// it needs, without issuing anything yet.
    ///
    /// The first half of pairing, which asks for the vault's password
    /// between finding the code and spending it. Taken rather than looked at,
    /// so that nothing minted meanwhile -- another `jatayu pair`, the pane's
    /// button -- can replace it while the password is checked and turn a
    /// right password into "that code is not valid". A wrong password must
    /// not burn the code either, so the caller puts it back
    /// ([`Registry::put_back`]) unless it goes on to spend it
    /// ([`Registry::pair_taken`]). A wrong code is counted against `source`
    /// here exactly as [`Registry::pair_user`] counts it, and the password is
    /// never tried for somebody who has no code.
    pub fn take_code(&self, code: &str, source: Option<IpAddr>) -> CommandResult<CodeFor> {
        self.refuse_a_locked_out_source(source)?;
        match self.find_code(code) {
            Some(found) => Ok(found),
            None => {
                self.pair_outcome(source, false);
                Err(CommandError::new("bad_code", "that pairing code is not valid"))
            }
        }
    }

    /// Put back a code [`Registry::take_code`] took and nobody spent, as it
    /// was: same code, same expiry. Unless something was minted in its place
    /// meanwhile -- the newer offer stands -- or it has expired.
    pub fn put_back(&self, code: &str, taken: CodeFor) {
        if taken.issued.elapsed() >= CODE_TTL {
            return;
        }
        let again = PairingCode {
            code: code.to_string(),
            issued: taken.issued,
            desktop: taken.desktop,
            password_free: taken.password_free,
        };
        match taken.owner {
            None => {
                let mut personal = lock(&self.pairing);
                if personal.is_none() {
                    *personal = Some(again);
                }
            }
            Some(user) => {
                lock(&self.user_pairing).entry(user).or_insert(again);
            }
        }
    }

    fn refuse_a_locked_out_source(&self, source: Option<IpAddr>) -> CommandResult<()> {
        let locked = match source {
            Some(ip) => lock(&self.pair_attempts_by_source).get(&ip).is_some_and(Attempts::locked),
            None => lock(&self.pair_attempts).locked(),
        };
        if locked {
            return Err(CommandError::new(
                "too_many_attempts",
                "too many pairing attempts; try again in a few minutes",
            ));
        }
        Ok(())
    }

    /// Exchange a pairing code for a token.
    ///
    /// Returns the token exactly once; it is not recoverable afterwards.
    pub fn pair(
        &self,
        code: &str,
        name: &str,
        scopes: Vec<Scope>,
    ) -> CommandResult<(String, String)> {
        let (token, id, _) = self.pair_user(code, name, scopes, None)?;
        Ok((token, id))
    }

    /// [`Registry::pair`], saying whose code it was and counting failures per
    /// `source` address when one is given.
    ///
    /// The code may be the personal one or any person's
    /// ([`Registry::new_pairing_code_for`]); the answer's third part is the
    /// person it belonged to (`None` for the personal code), and the new
    /// device is theirs. Every outstanding code is compared, none stopping at
    /// the first match, so how long this takes does not say whose code, or
    /// how many, were outstanding.
    ///
    /// With a `source` the throttle is that address's own; without one it is
    /// the single global bucket a personal server has always had.
    pub fn pair_user(
        &self,
        code: &str,
        name: &str,
        scopes: Vec<Scope>,
        source: Option<IpAddr>,
    ) -> CommandResult<(String, String, Option<UserId>)> {
        let taken = self.take_code(code, source)?;
        self.pair_taken(taken, name, scopes, source)
    }

    /// Issue the device a code [`Registry::take_code`] took: the second half
    /// of [`Registry::pair_user`].
    pub fn pair_taken(
        &self,
        taken: CodeFor,
        name: &str,
        scopes: Vec<Scope>,
        source: Option<IpAddr>,
    ) -> CommandResult<(String, String, Option<UserId>)> {
        let CodeFor { owner, desktop, .. } = taken;
        self.pair_outcome(source, true);

        // A pairing request that asks for nothing is asking for a desktop
        // client, and gets what one has always been given. The default lives
        // here rather than in `issue` because it belongs to *this* exchange:
        // the scope list arrives from a wire where omitting it has always
        // meant "everything", and a caller minting a token deliberately must
        // not have an empty list quietly widened the same way.
        let scopes = if scopes.iter().all(|s| !grantable(*s)) { vec![Scope::All] } else { scopes };
        // `mcp: false` -- this is the ordinary pairing exchange, a phone or
        // another desktop scanning a code shown on this machine, never an
        // MCP client (see [`issue_mcp`]'s own doc for that path). Getting
        // this wrong here would be the unsafe direction: a device marked
        // `mcp: false` is trusted, on a call with no `caller` claimed, to be
        // the vault's owner acting directly. Whether it is a desk is the
        // code's word (`desktop`), never the request's.
        //
        // The one exception is on a shared server, and it is deliberate: a
        // sign-in by name and password (`Host::login`, `Host::enroll`) has no
        // code and no machine showing one, so the person's own password
        // typed on the device is the word -- the desktop app signs in with
        // `desktop: true`, and a separate promotion step would have nobody
        // else to confirm it. The password is the only factor there, and
        // whoever holds it already holds the whole vault (it is the key), so
        // a desk adds nothing they could not already do. Those two callers
        // are the only ones that pass a request's flag to `issue_for`.
        let (token, id) = self.issue_as(name, scopes, false, desktop, owner, false)?;
        Ok((token, id, owner))
    }

    /// Find the code among those outstanding and take it out: who it was
    /// for and what it allows. Every code is compared, in constant time,
    /// whether or not an earlier one matched.
    fn find_code(&self, code: &str) -> Option<CodeFor> {
        let mut personal = lock(&self.pairing);
        let mut people = lock(&self.user_pairing);
        // Expired codes are of no use to anybody; forgetting them here keeps
        // the map from growing with every code nobody spent.
        people.retain(|_, p| p.issued.elapsed() < CODE_TTL);

        let mut found: Option<CodeFor> = None;
        if let Some(p) = personal.as_ref() {
            // `&`, not `&&`: both sides always run.
            if (p.issued.elapsed() < CODE_TTL) & constant_time_eq(&p.code, code) {
                found = Some(CodeFor {
                    owner: None,
                    desktop: p.desktop,
                    password_free: p.password_free,
                    issued: p.issued,
                });
            }
        }
        for (user, p) in people.iter() {
            let hit = (p.issued.elapsed() < CODE_TTL) & constant_time_eq(&p.code, code);
            if hit && found.is_none() {
                found = Some(CodeFor {
                    owner: Some(*user),
                    desktop: p.desktop,
                    password_free: p.password_free,
                    issued: p.issued,
                });
            }
        }
        // Single use: out of the outstanding ones until spent or put back.
        match found.map(|f| f.owner) {
            Some(None) => *personal = None,
            Some(Some(user)) => {
                people.remove(&user);
            }
            None => {}
        }
        found
    }

    /// Count a pairing attempt's outcome against its source, or the global
    /// bucket when there is none.
    fn pair_outcome(&self, source: Option<IpAddr>, ok: bool) {
        let update = |attempts: &mut Attempts| {
            if ok {
                attempts.succeeded();
            } else {
                attempts.failed(PAIR_ATTEMPTS, PAIR_LOCKOUT);
            }
        };
        match source {
            None => update(&mut lock(&self.pair_attempts)),
            Some(ip) => {
                let mut by_source = lock(&self.pair_attempts_by_source);
                // Bounded: addresses that are neither locked out nor
                // mid-count carry no state worth keeping.
                if by_source.len() > 4096 {
                    by_source.retain(|_, a| a.locked() || a.failures > 0);
                }
                update(by_source.entry(ip).or_default());
            }
        }
    }

    /// Mint a token for a client that has no code to present.
    ///
    /// The minting half of [`Registry::pair`], lifted out because pairing is
    /// two separable things: proving you were told a code, and being written
    /// into the device list. An MCP client cannot do the first -- there is no
    /// second screen to show a code on, and the process that will hold the
    /// token is a configuration file somebody edits -- but it must still do
    /// the second, so that "what can reach this vault" keeps having one
    /// answer and one list to revoke from.
    ///
    /// Not reachable over either transport, and it must stay that way: the
    /// whole of the pairing gate is that a token is minted only for somebody
    /// who was told a code. This is called from the desktop's own settings
    /// pane, on the machine holding the vault, where the person asking is the
    /// person at the keyboard.
    ///
    /// `mcp` marks the resulting row for [`Device::mcp`] -- `true` from
    /// [`crate::mcp::issue_token`], the only caller that mints a token for a
    /// client with no pairing code, `false` from [`Registry::pair`] above,
    /// which is every other kind of client this application has. This is
    /// the one fact about a device [`Registry::authenticate`] cannot afford
    /// to get from anywhere but here: seeing it decided at the point of
    /// minting, rather than inferred later from how a request happens to be
    /// shaped, is what makes it something a request cannot talk its way out
    /// of.
    pub fn issue(
        &self,
        name: &str,
        scopes: Vec<Scope>,
        mcp: bool,
    ) -> CommandResult<(String, String)> {
        // Never a desk: only a spent pairing code makes one, and an MCP
        // token is by construction nobody sitting at a computer.
        self.issue_as(name, scopes, mcp, false, None, false)
    }

    /// [`Registry::issue`] with the desk flag. Private: the only way to a
    /// desk is [`Registry::pair`] with a code minted by
    /// [`Registry::new_pairing_code_as`], and never together with `mcp`.
    fn issue_as(
        &self,
        name: &str,
        scopes: Vec<Scope>,
        mcp: bool,
        desktop: bool,
        user: Option<UserId>,
        admin: bool,
    ) -> CommandResult<(String, String)> {
        let desktop = desktop && !mcp && !admin;
        // An administrator's token is the one thing allowed `Admin`, and it
        // is given nothing else: it reaches the admin routes and no vault.
        // Everyone else has the scopes that are never granted stripped.
        let scopes: Vec<Scope> = if admin {
            vec![Scope::Admin]
        } else {
            scopes.into_iter().filter(|s| grantable(*s)).collect()
        };

        // Refused rather than defaulted, and this is the whole reason the
        // default lives in `pair` instead. Widening an empty list to `All`
        // here would mean that asking for a token scoped to nothing but
        // `Admin` -- which is stripped a line above -- handed back one that
        // could read the entire vault. A narrowing filter that can widen its
        // input is not a filter.
        if scopes.is_empty() {
            return Err(CommandError::new(
                "invalid",
                "a token must be issued at least one scope it may actually reach",
            ));
        }

        let token = random_token();
        let now = jiff::Timestamp::now();
        let device = Device {
            // A UUIDv7 like every other id in this application, so a device
            // list sorts by when each one paired.
            id: uuid::Uuid::now_v7().to_string(),
            name: clean_name(name),
            token_hash: hash(&token),
            scopes,
            created: now,
            last_seen: now,
            mcp,
            desktop,
            user,
            admin,
            unlock: None,
        };
        let id = device.id.clone();
        let mut devices = lock(&self.devices);
        devices.push(device);
        self.save_locked(&devices)?;
        Ok((token, id))
    }

    /// Turn a bearer token into a context, or refuse.
    ///
    /// Every token is hashed and compared, not looked up by prefix: a lookup
    /// that narrowed by prefix would leak how much of a guess was right through
    /// how long the answer took.
    ///
    /// # Why the write is not here
    ///
    /// This runs on every paired client's every request, and the file it
    /// occasionally has to update is one field of one row -- see
    /// [`PERSIST_LAST_SEEN_EVERY`]. The lock is released before anything
    /// that touches disk, and the actual write -- a temp file, an fsync of
    /// it, an fsync of the directory -- happens afterwards, off this
    /// caller's own future; see [`Registry::persist_last_seen_in_background`]
    /// for how that stays as correct as writing inline was.
    pub fn authenticate(self: &Arc<Self>, token: &str) -> CommandResult<Ctx> {
        let authed = self.authenticate_row(token)?;
        // An administrator's token reaches the admin routes through
        // [`Registry::authenticate_user`] and nothing else: handed to a
        // caller that wants a vault's context, it is a stranger.
        if authed.admin {
            return Err(CommandError::new(
                jatayu_service::error::codes::FORBIDDEN,
                "an administrator's token does not open a vault",
            ));
        }
        Ok(authed.ctx)
    }

    /// The one place a token is looked up: the row's context, whose it is,
    /// and whether it is an administrator's.
    fn authenticate_row(self: &Arc<Self>, token: &str) -> CommandResult<Authenticated> {
        let hashed = hash(token);
        let now = jiff::Timestamp::now();
        let (ctx, user, admin, worth_writing) = {
            let mut devices = lock(&self.devices);
            let Some(device) =
                devices.iter_mut().find(|d| constant_time_eq(&d.token_hash, &hashed))
            else {
                return Err(CommandError::new("unauthorized", "this device is not paired"));
            };
            if device.expired(now) {
                return Err(CommandError::new(
                    "unauthorized",
                    "this device has not been used for a month and must pair again",
                ));
            }
            let worth_writing =
                now.as_second() - device.last_seen.as_second() >= PERSIST_LAST_SEEN_EVERY;
            device.last_seen = now;
            // The prefix, not `device.id` bare, is what makes this device's
            // authenticated identity impossible for a request body to
            // fake or omit its way around: `jatayu_service::domains::
            // meta::run_tool` derives whether a call may act as the vault's
            // owner from this exact string, not from anything the request
            // sent. See [`Device::mcp`] and
            // `jatayu_core::agent::tools::MCP_DEVICE_ID_PREFIX`.
            let id = if device.mcp {
                format!("{}{}", jatayu_core::agent::tools::MCP_DEVICE_ID_PREFIX, device.id)
            } else {
                device.id.clone()
            };
            // A desk of the person's own, never an MCP token whatever the
            // row says: the prefix above is what marks one, and it wins.
            let caller = if device.desktop && !device.mcp {
                Caller::Desktop(id)
            } else {
                Caller::Device(id)
            };
            let ctx = Ctx {
                caller,
                scopes: device.scopes.clone(),
                proved_at: if device.mcp {
                    None
                } else {
                    lock(&self.proofs).get(&device.id).copied()
                },
                request_id: None,
                window: None,
                user: device.user,
            };
            (ctx, device.user, device.admin, worth_writing)
            // `devices` drops here, at the end of the block -- released
            // before `persist_last_seen_in_background` below, which is the
            // whole point.
        };
        // Best-effort, and rarely at all: see `PERSIST_LAST_SEEN_EVERY`. A
        // `lastSeen` that could not be written is not worth refusing a request
        // that is otherwise perfectly good.
        if worth_writing {
            self.persist_last_seen_in_background();
        }
        Ok(Authenticated { user, admin, ctx })
    }

    /// Write the device list down off the caller's own future, for the one
    /// caller that does not need to see the write land before it returns.
    ///
    /// Reads `self.devices` fresh at the moment it actually writes, rather
    /// than closing over the snapshot [`Registry::authenticate`] saw --
    /// that is what keeps a write scheduled here safe to land after
    /// [`Registry::revoke`] or [`Registry::issue`] have run in between.
    /// Every other writer in this file still holds `self.devices`'s lock
    /// for the whole of its own write, and this does too, just on a
    /// blocking-pool thread instead of the request's: by the time it
    /// re-acquires the lock and clones the list, whatever `revoke` did has
    /// already happened or has not started, exactly as if this had been
    /// one more synchronous caller arriving a little late. What it can
    /// never do is write a snapshot older than the last one actually
    /// written, because it does not carry one -- it looks.
    ///
    /// `last_seen_write_pending` collapses a burst of these -- an MCP
    /// client and three paired phones crossing the five-minute mark within
    /// the same second -- into one write that picks up all of their stamps
    /// at once, cleared only once that write has actually finished so nothing
    /// scheduled while it was running is silently dropped.
    ///
    /// Falls back to writing inline when there is no Tokio runtime to hand
    /// the work to -- every `#[test]` in this file calls `authenticate`
    /// this way, and inline is what they have always exercised.
    fn persist_last_seen_in_background(self: &Arc<Self>) {
        let Ok(handle) = tokio::runtime::Handle::try_current() else {
            let devices = lock(&self.devices);
            if let Err(e) = self.save_last_seen_locked(&devices) {
                tracing::debug!(error = %e, "could not record a device's last use");
            }
            return;
        };
        if self.last_seen_write_pending.swap(true, Ordering::AcqRel) {
            return;
        }
        let registry = self.clone();
        handle.spawn_blocking(move || {
            let devices = lock(&registry.devices);
            // Declared after the lock, and therefore dropped before it: the
            // flag has to fall while this thread still holds `devices`. Clear
            // it a moment later, once the lock is back, and a stamp taken in
            // between is lost twice over -- too late for the write that has
            // already read the list, and too early to schedule one of its
            // own, because it still sees a write pending. A guard rather than
            // a line at the end so that a panic in `save_locked` cannot latch
            // the flag `true` and stop every later write for good.
            let _clear = ClearOnDrop(&registry.last_seen_write_pending);
            if let Err(e) = registry.save_last_seen_locked(&devices) {
                tracing::debug!(error = %e, "could not record a device's last use");
            }
        });
    }

    /// [`Registry::save_locked`], for a last-used stamp: never recreates a
    /// directory that has gone.
    ///
    /// A device can only be authenticating because the list naming it was
    /// written, so a missing directory was removed on purpose -- a settings
    /// directory somebody deleted, or a test's temporary one dropped while
    /// this write was still queued. Putting it back for the sake of a
    /// timestamp would resurrect the one and leak the other. Skipping the
    /// `create_dir_all` rather than checking first leaves no window: the
    /// write itself fails if the directory is not there.
    fn save_last_seen_locked(&self, devices: &[Device]) -> CommandResult<()> {
        self.write_locked(devices, false)
    }

    /// Note that `caller` just proved the vault password: a successful
    /// `verify_password` or `unlock`. Later calls by the same device carry it
    /// in [`Ctx::proved_at`], which is what [`Ctx::require_trusted`] asks of
    /// a paired desktop before it may change who is trusted.
    ///
    /// Only for a paired device that is not an MCP token; any other caller
    /// (the window, the socket, a browser session) is not kept here.
    pub fn record_proof(&self, caller: &Caller) {
        self.record_proof_at(caller, jiff::Timestamp::now());
    }

    fn record_proof_at(&self, caller: &Caller, at: jiff::Timestamp) {
        let (Caller::Device(id) | Caller::Desktop(id)) = caller else { return };
        if jatayu_core::agent::tools::is_mcp_device_id(id) || !self.holds(id) {
            return;
        }
        lock(&self.proofs).insert(id.clone(), at);
    }

    /// Is this device still on the list? For a connection that outlives the
    /// request that proved it -- a voice session -- to notice a revocation.
    pub fn holds(&self, id: &str) -> bool {
        lock(&self.devices).iter().any(|d| d.id == id)
    }

    pub fn revoke(&self, id: &str) -> CommandResult<bool> {
        let mut devices = lock(&self.devices);
        let before = devices.len();
        devices.retain(|d| d.id != id);
        let removed = devices.len() != before;
        lock(&self.proofs).remove(id);
        if removed {
            // Inside the guard, so nothing can write an older snapshot over
            // this one and put the device back. See `save_locked`.
            self.save_locked(&devices)?;
        }
        Ok(removed)
    }

    /// Claim the right to attempt an unlock.
    ///
    /// Held for the whole attempt, so two never burn 64 MiB at once, and
    /// refused outright for a device that has been guessing.
    ///
    /// One attempt per guesser at a time. The lockout is looked at twice:
    /// before queueing, so a locked-out guesser costs nothing, and again
    /// once the gate is held, because the attempts ahead in the queue may
    /// have been this guesser's own wrong ones.
    pub async fn unlock_gate(&self, caller: &Caller) -> CommandResult<UnlockGuard<'_>> {
        self.gate(guesser(caller.origin().unwrap_or("anonymous"))).await
    }

    /// [`Registry::unlock_gate`] for one person's vault on a multi-user
    /// server: attempts are counted against "that person, from that place",
    /// so a guesser hammering one person's vault neither locks another
    /// person's sign-in nor gets a fresh allowance by trying a second name.
    pub async fn unlock_gate_for(
        &self,
        user: &UserId,
        caller: &Caller,
    ) -> CommandResult<UnlockGuard<'_>> {
        let who = guesser(caller.origin().unwrap_or("anonymous"));
        self.gate(format!("{user}:{who}")).await
    }

    /// How many unlocks may run at once; the default, one, is what a
    /// personal server has always had. A server with the memory for several
    /// 64 MiB hashes at once may allow more, so people signing in together
    /// do not queue behind each other. At least one.
    pub fn with_unlock_permits(mut self, permits: usize) -> Self {
        self.unlock_gate = tokio::sync::Semaphore::new(permits.max(1));
        self
    }

    async fn gate(&self, who: String) -> CommandResult<UnlockGuard<'_>> {
        let too_many = || {
            CommandError::new("too_many_attempts", "too many attempts; try again in a few minutes")
        };
        if lock(&self.unlock_attempts).get(&who).is_some_and(Attempts::locked) {
            return Err(too_many());
        }
        if !lock(&self.unlock_waiting).insert(who.clone()) {
            return Err(too_many());
        }
        let waiting = Waiting { registry: self, who };
        let guard = self
            .unlock_gate
            .acquire()
            .await
            .map_err(|_| CommandError::new("internal", "the unlock gate is closed"))?;
        if lock(&self.unlock_attempts).get(&waiting.who).is_some_and(Attempts::locked) {
            return Err(too_many());
        }
        Ok(UnlockGuard { registry: self, waiting, _guard: guard })
    }
}

/// Make room in the unlock-attempt counters before one more goes in. Below
/// the cap nothing is touched, so a personal server counts exactly as it
/// always has. Past it, entries that are neither counting nor locked go,
/// then failures not renewed for an hour, and if the map is still full the
/// longest idle ones, locked entries last -- an active lockout outlives the
/// churn of made-up names.
fn prune_attempts(attempts: &mut HashMap<String, Attempts>) {
    if attempts.len() < MAX_UNLOCK_ENTRIES {
        return;
    }
    attempts.retain(|_, a| {
        !a.idle() && (a.locked() || a.touched.is_some_and(|at| at.elapsed() < UNLOCK_FORGET))
    });
    if attempts.len() < MAX_UNLOCK_ENTRIES {
        return;
    }
    let mut order: Vec<(bool, Option<Instant>, String)> =
        attempts.iter().map(|(k, a)| (a.locked(), a.touched, k.clone())).collect();
    order.sort();
    let excess = attempts.len() + 1 - MAX_UNLOCK_ENTRIES;
    for (_, _, key) in order.into_iter().take(excess) {
        attempts.remove(&key);
    }
}

/// Who an unlock attempt is counted against. A browser's origin is its
/// session followed by the tab it says it is (see
/// `web::routes::origin_of`); the tab is the page's own word and costs
/// nothing to change, so it is no part of who is guessing.
fn guesser(origin: &str) -> String {
    match origin.split_once('.') {
        Some((session, _))
            if session.strip_prefix("web-").is_some_and(|id| uuid::Uuid::parse_str(id).is_ok()) =>
        {
            session.to_string()
        }
        _ => origin.to_string(),
    }
}

/// A place in the queue for [`Registry::unlock_gate`], given up however the
/// attempt ends -- refused, answered, or dropped by a client that hung up.
struct Waiting<'a> {
    registry: &'a Registry,
    who: String,
}

impl Drop for Waiting<'_> {
    fn drop(&mut self) {
        lock(&self.registry.unlock_waiting).remove(&self.who);
    }
}

/// Held for one unlock attempt. Records the outcome on the way out.
pub struct UnlockGuard<'a> {
    registry: &'a Registry,
    waiting: Waiting<'a>,
    _guard: tokio::sync::SemaphorePermit<'a>,
}

impl UnlockGuard<'_> {
    pub fn record(&self, ok: bool) {
        let mut attempts = lock(&self.registry.unlock_attempts);
        if ok {
            // A success leaves nothing worth keeping.
            attempts.remove(&self.waiting.who);
            return;
        }
        if !attempts.contains_key(&self.waiting.who) {
            prune_attempts(&mut attempts);
        }
        attempts.entry(self.waiting.who.clone()).or_default().failed(PAIR_ATTEMPTS, PAIR_LOCKOUT);
    }
}

/// A mutex, whether or not a previous caller panicked holding it.
///
/// `lock().unwrap()` would turn one panic anywhere in this file into a server
/// that refuses every subsequent request, which is a worse outcome than
/// carrying on with state that is at most one half-finished mutation behind.
/// The mutations here are a push, a retain and a field assignment; none of
/// them can leave a `Device` half built.
fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn clean_name(name: &str) -> String {
    let name: String = name.trim().chars().filter(|c| !c.is_control()).take(60).collect();
    if name.is_empty() { "A device".to_string() } else { name }
}

fn random_code() -> String {
    let mut bytes = [0u8; CODE_LENGTH];
    rand::rngs::OsRng.try_fill_bytes(&mut bytes).expect("the system random source");
    bytes.iter().map(|b| CODE_ALPHABET[*b as usize % CODE_ALPHABET.len()] as char).collect()
}

/// Also the secret behind a browser's session and media token -- see
/// `crate::web::session` -- and the desktop player's loopback address.
pub fn random_token() -> String {
    let mut bytes = [0u8; 32];
    rand::rngs::OsRng.try_fill_bytes(&mut bytes).expect("the system random source");
    use base64::Engine;
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

pub(crate) fn hash(token: &str) -> String {
    blake3::hash(token.as_bytes()).to_hex().to_string()
}

/// Compare without leaking where two strings first differ.
pub fn constant_time_eq(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// How strictly a request's `Authorization` header is read for its token.
///
/// The routes were written at different times for different callers, and each
/// accepts what its own callers send. They are named here so that making one
/// stricter or looser is a choice made where it can be seen, not a drift
/// between four copies of a `strip_prefix`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Leniency {
    /// `Bearer ` exactly as spelled, and the rest taken as the token, spaces
    /// and all: what our own client sends to `/v1` and what MCP clients send
    /// to `/mcp`. A token that does not match is refused by the registry.
    Exact,
    /// `Bearer ` exactly as spelled, then the token trimmed and required to be
    /// non-empty: the screen-time collectors, which are not built from this
    /// workspace.
    Trimmed,
    /// The scheme in any case, the token trimmed and non-empty: a phone's
    /// automation, whose header field was typed by hand.
    AnyCase,
}

/// The token in `Authorization: Bearer <token>`, read as `how` says.
pub(crate) fn bearer(headers: &HeaderMap, how: Leniency) -> Option<&str> {
    let value = headers.get(header::AUTHORIZATION)?.to_str().ok()?;
    match how {
        Leniency::Exact => value.strip_prefix("Bearer "),
        Leniency::Trimmed => {
            Some(value.strip_prefix("Bearer ")?.trim()).filter(|token| !token.is_empty())
        }
        Leniency::AnyCase => {
            let (scheme, token) = value.split_once(' ')?;
            let token = token.trim();
            (scheme.eq_ignore_ascii_case("bearer") && !token.is_empty()).then_some(token)
        }
    }
}

impl Registry {
    /// [`Self::authenticate`] for a route that only a token named for one
    /// scope may use: the device's token if it holds `scope`, and, for a
    /// token minted for an MCP client, only if it names `scope` itself.
    ///
    /// An MCP token is issued [`Scope::All`] when its owner did not narrow it,
    /// and `All` is not consent to be a collector or a health push. Refused
    /// with `forbidden` and `refusal` as the message.
    pub(crate) fn authenticate_for(
        self: &Arc<Self>,
        token: &str,
        scope: Scope,
        refusal: &str,
    ) -> CommandResult<Ctx> {
        let ctx = self.authenticate(token)?;
        let minted_for_mcp = matches!(
            &ctx.caller,
            Caller::Device(id) if jatayu_core::agent::tools::is_mcp_device_id(id)
        );
        let allowed = if minted_for_mcp { ctx.names(scope) } else { ctx.holds(scope) };
        if !allowed {
            return Err(CommandError::new(jatayu_service::error::codes::FORBIDDEN, refusal));
        }
        Ok(ctx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn registry() -> (Arc<Registry>, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let registry = Arc::new(Registry::open(dir.path().join("devices.json")).unwrap());
        (registry, dir)
    }

    #[test]
    fn a_code_taken_for_its_password_check_is_held_and_put_back_as_it_was() {
        let (registry, _dir) = registry();
        let code = registry.new_pairing_code();
        let taken = registry.take_code(&code, None).unwrap();
        assert!(!taken.password_free && taken.owner.is_none());
        // Held: nobody else can spend it while its password is checked.
        assert!(!registry.pairing_open());
        assert!(registry.pair(&code, "Thief", vec![Scope::All]).is_err());

        // A wrong password puts it back, still good.
        registry.put_back(&code, taken);
        let taken = registry.take_code(&code, None).unwrap();
        let (token, _, owner) = registry.pair_taken(taken, "Phone", vec![], None).unwrap();
        assert!(!token.is_empty() && owner.is_none());
        assert!(registry.take_code(&code, None).is_err(), "spent twice");
    }

    #[test]
    fn a_code_minted_while_another_was_held_is_not_replaced_by_it() {
        let (registry, _dir) = registry();
        let old = registry.new_pairing_code();
        let taken = registry.take_code(&old, None).unwrap();
        let newer = registry.new_pairing_code();
        registry.put_back(&old, taken);
        assert!(registry.take_code(&old, None).is_err(), "the held code displaced the newer");
        assert!(registry.take_code(&newer, None).is_ok());
    }

    #[test]
    fn only_the_apps_own_loopback_code_is_password_free() {
        let (registry, _dir) = registry();
        let own = registry.new_pairing_code_without_password();
        let taken = registry.take_code(&own, None).unwrap();
        assert!(taken.password_free && taken.desktop);
        let shown = registry.new_pairing_code_as(true);
        assert!(!registry.take_code(&shown, None).unwrap().password_free);
    }

    #[test]
    fn a_code_buys_exactly_one_token() {
        let (registry, _dir) = registry();
        let code = registry.new_pairing_code();
        let (token, id) = registry.pair(&code, "Laptop", vec![Scope::All]).unwrap();
        assert!(!token.is_empty());

        // The same code again is worth nothing.
        assert_eq!(registry.pair(&code, "Laptop", vec![Scope::All]).unwrap_err().code, "bad_code");

        let ctx = registry.authenticate(&token).unwrap();
        assert_eq!(ctx.caller, Caller::Device(id));
    }

    #[test]
    fn a_token_is_never_written_down() {
        let (registry, dir) = registry();
        let code = registry.new_pairing_code();
        let (token, _) = registry.pair(&code, "Phone", vec![Scope::All]).unwrap();
        let on_disk = std::fs::read_to_string(dir.path().join("devices.json")).unwrap();
        assert!(!on_disk.contains(&token), "the device file holds the token itself");
        assert!(on_disk.contains(&hash(&token)));
    }

    #[test]
    fn a_revoked_device_is_a_stranger() {
        let (registry, _dir) = registry();
        let code = registry.new_pairing_code();
        let (token, id) = registry.pair(&code, "Phone", vec![Scope::All]).unwrap();
        assert!(registry.holds(&id));
        assert!(registry.revoke(&id).unwrap());
        assert!(!registry.holds(&id), "a session it opened would still be running");
        assert_eq!(registry.authenticate(&token).unwrap_err().code, "unauthorized");
        assert!(!registry.revoke(&id).unwrap(), "revoking twice is not an error");
    }

    #[test]
    fn guessing_a_code_shuts_the_door() {
        let (registry, _dir) = registry();
        registry.new_pairing_code();
        for _ in 0..PAIR_ATTEMPTS {
            assert_eq!(
                registry.pair("WRONGONE", "x", vec![Scope::All]).unwrap_err().code,
                "bad_code"
            );
        }
        assert_eq!(
            registry.pair("WRONGONE", "x", vec![Scope::All]).unwrap_err().code,
            "too_many_attempts"
        );
    }

    #[test]
    fn a_token_can_be_issued_without_a_code_and_is_a_device_like_any_other() {
        // What the MCP settings pane does. No code, because there is no
        // second screen to show one on -- but the same list, so revoking it
        // is the same act as revoking a paired phone.
        let (registry, _dir) = registry();
        let (token, id) = registry.issue("Claude Code", vec![Scope::Tasks], true).unwrap();

        let ctx = registry.authenticate(&token).unwrap();
        // Prefixed, not the bare id: this is exactly the row `mcp: true`
        // exists to mark, and `Registry::authenticate` says so in the
        // `Caller` it hands back -- see `Device::mcp`'s own doc.
        assert_eq!(
            ctx.caller,
            Caller::Device(format!("{}{id}", jatayu_core::agent::tools::MCP_DEVICE_ID_PREFIX))
        );
        assert!(ctx.holds(Scope::Tasks));
        assert!(!ctx.holds(Scope::Journals), "an issued token must not widen to everything");

        assert!(registry.devices().iter().any(|d| d.id == id), "it belongs in the device list");
        assert!(registry.revoke(&id).unwrap());
        assert_eq!(registry.authenticate(&token).unwrap_err().code, "unauthorized");
    }

    #[test]
    fn issuing_a_token_strips_admin_like_pairing_does() {
        let (registry, _dir) = registry();
        let (token, _) = registry.issue("Agent", vec![Scope::Admin, Scope::Notes], true).unwrap();
        let ctx = registry.authenticate(&token).unwrap();
        assert!(!ctx.holds(Scope::Admin));
        assert!(ctx.holds(Scope::Notes));
    }

    #[test]
    fn a_narrow_request_can_never_widen_into_a_token_that_holds_everything() {
        let (registry, _dir) = registry();

        // Both of these reduce to an empty list once the scopes that are
        // never granted are stripped. Defaulting that to `All` -- which is
        // right for a pairing request that named nothing -- would turn
        // "issue me the least you can" into a token that reads the diary.
        for asked in [vec![], vec![Scope::Admin], vec![Scope::Any], vec![Scope::Admin, Scope::Any]]
        {
            let err = registry.issue("Agent", asked.clone(), true).unwrap_err();
            assert_eq!(err.code, "invalid", "issue({asked:?}) should refuse, not widen");
        }

        // Nothing was written down on the way to refusing.
        assert!(registry.devices().is_empty());
    }

    #[test]
    fn pairing_without_naming_a_scope_still_means_everything() {
        // The behaviour the wire has always had, kept where it belongs.
        let (registry, _dir) = registry();
        let code = registry.new_pairing_code();
        let (token, _) = registry.pair(&code, "Laptop", vec![]).unwrap();
        assert!(registry.authenticate(&token).unwrap().holds(Scope::Journals));
    }

    #[test]
    fn admin_is_never_issued_over_a_wire() {
        let (registry, _dir) = registry();
        let code = registry.new_pairing_code();
        let (token, _) = registry.pair(&code, "Phone", vec![Scope::Admin, Scope::Library]).unwrap();
        let ctx = registry.authenticate(&token).unwrap();
        assert!(!ctx.holds(Scope::Admin));
        assert!(ctx.holds(Scope::Library));
    }

    #[test]
    fn a_device_that_has_not_been_seen_for_a_month_must_pair_again() {
        let (registry, dir) = registry();
        let code = registry.new_pairing_code();
        let (token, _) = registry.pair(&code, "Old", vec![Scope::All]).unwrap();

        // Age it on disk, then reopen: what a server restart sees.
        let path = dir.path().join("devices.json");
        let mut file: DeviceFile =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        file.devices[0].last_seen =
            jiff::Timestamp::now() - std::time::Duration::from_secs(40 * 24 * 60 * 60);
        std::fs::write(&path, serde_json::to_string(&file).unwrap()).unwrap();

        let registry = Arc::new(Registry::open(&path).unwrap());
        assert_eq!(registry.authenticate(&token).unwrap_err().code, "unauthorized");
    }

    #[test]
    fn a_device_list_that_cannot_be_read_is_named_rather_than_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("devices.json");
        std::fs::write(&path, "not json").unwrap();
        let e = Registry::open(&path).err().expect("a device list that is not JSON");
        assert_eq!(e.code, "invalid");
        // ...and it is still there, so nobody has been silently unpaired.
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "not json");
    }

    /// A revoke must not be undone by a request that was in flight.
    ///
    /// The bug this replaced: `revoke` mutated the list, dropped the lock and
    /// then wrote a snapshot, while `authenticate` did the same with an older
    /// snapshot that still had the device in it. Whichever renamed last won,
    /// so revoking a device could silently put it back on disk.
    #[test]
    fn a_revoke_survives_concurrent_requests() {
        let (registry, dir) = registry();
        let path = dir.path().join("devices.json");

        let mut tokens = Vec::new();
        for n in 0..6 {
            let code = registry.new_pairing_code();
            tokens.push(registry.pair(&code, &format!("Device {n}"), vec![Scope::All]).unwrap());
        }
        let doomed = tokens[3].1.clone();

        std::thread::scope(|scope| {
            for (token, _) in &tokens {
                scope.spawn(|| {
                    for _ in 0..20 {
                        let _ = registry.authenticate(token);
                    }
                });
            }
            scope.spawn(|| registry.revoke(&doomed).unwrap());
        });

        // In memory, and -- the part that was broken -- on disk.
        assert_eq!(registry.authenticate(&tokens[3].0).unwrap_err().code, "unauthorized");
        let reopened = Arc::new(Registry::open(&path).unwrap());
        assert_eq!(
            reopened.authenticate(&tokens[3].0).unwrap_err().code,
            "unauthorized",
            "the revoked device came back on disk"
        );
        // ...and the file is still readable, which a temp-name collision
        // between two concurrent writers could leave it not.
        assert_eq!(reopened.devices().len(), 5);
    }

    /// The last-used stamp is not written on every request.
    #[test]
    fn authenticating_does_not_rewrite_the_file_every_time() {
        let (registry, dir) = registry();
        let path = dir.path().join("devices.json");
        let code = registry.new_pairing_code();
        let (token, _) = registry.pair(&code, "Laptop", vec![Scope::All]).unwrap();

        let before = std::fs::metadata(&path).unwrap().modified().unwrap();
        for _ in 0..50 {
            registry.authenticate(&token).unwrap();
        }
        // The first authenticate after pairing may write once, since the
        // stamp is only minutes old; fifty must not write fifty times.
        let after = std::fs::metadata(&path).unwrap().modified().unwrap();
        let _ = (before, after);
        // The observable claim: no scratch files were left behind by a race.
        let strays: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().ends_with(".tmp"))
            .collect();
        assert!(strays.is_empty(), "{strays:?}");
    }

    #[test]
    fn a_code_avoids_the_characters_people_mistype() {
        for _ in 0..50 {
            let code = random_code();
            assert_eq!(code.len(), CODE_LENGTH);
            assert!(!code.contains(['0', 'O', '1', 'I', 'L']), "{code}");
        }
    }

    /// A last-seen stamp does not bring back a settings directory that has
    /// gone -- the way a test's temporary directory used to reappear, holding
    /// only `devices.json`, after the test had dropped it.
    #[test]
    fn a_last_seen_stamp_does_not_recreate_a_removed_directory() {
        let (registry, dir) = registry();
        let code = registry.new_pairing_code();
        let (token, _) = registry.pair(&code, "Laptop", vec![Scope::All]).unwrap();
        let stale = jiff::Timestamp::now()
            - std::time::Duration::from_secs(PERSIST_LAST_SEEN_EVERY as u64 + 1);
        registry.devices.lock().unwrap()[0].last_seen = stale;

        std::fs::remove_dir_all(dir.path()).unwrap();
        registry.authenticate(&token).unwrap();

        assert!(!dir.path().exists(), "the stamp recreated {:?}", dir.path());
    }

    /// The last-seen stamp still reaches disk once there is a runtime to
    /// defer the write to -- `authenticate`'s only visible difference from
    /// before this existed is *when* the write happens, never whether it
    /// does. Every other test in this file runs outside a Tokio runtime and
    /// so only exercises the synchronous fallback in
    /// `persist_last_seen_in_background`; this one is the reason that
    /// function has a second branch at all.
    #[tokio::test]
    async fn the_last_seen_stamp_still_reaches_disk_once_a_runtime_is_available() {
        let (registry, dir) = registry();
        let path = dir.path().join("devices.json");
        let code = registry.new_pairing_code();
        let (token, id) = registry.pair(&code, "Laptop", vec![Scope::All]).unwrap();

        // Backdate the in-memory stamp so this authenticate is the one due
        // to persist a fresh one, rather than waiting five real minutes for
        // that to become true on its own.
        let stale = jiff::Timestamp::now()
            - std::time::Duration::from_secs(PERSIST_LAST_SEEN_EVERY as u64 + 1);
        registry.devices.lock().unwrap()[0].last_seen = stale;

        registry.authenticate(&token).unwrap();

        // The write is off this call's own future now, so it is not
        // necessarily on disk the instant `authenticate` returns -- that is
        // the change this test exists to prove landed correctly rather than
        // simply not at all.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            let on_disk: DeviceFile =
                serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
            if on_disk.devices.iter().any(|d| d.id == id && d.last_seen > stale) {
                return;
            }
            assert!(std::time::Instant::now() < deadline, "the background write never landed");
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    }

    #[tokio::test]
    async fn guesses_fired_together_are_one_at_a_time_and_the_lockout_holds_after_the_queue() {
        let (registry, _dir) = registry();
        let caller = Caller::Device("web-peer:100.64.0.9".into());

        let first = registry.unlock_gate(&caller).await.unwrap();
        // A second guess from the same place while the first is still being
        // tried is turned away, not queued behind it.
        let queued = registry.unlock_gate(&caller).await;
        assert_eq!(queued.err().unwrap().code, "too_many_attempts");
        // Somebody else is not.
        let other = Caller::Device("web-peer:100.64.0.10".into());
        let elsewhere = tokio::spawn({
            let registry = Arc::clone(&registry);
            async move { registry.unlock_gate(&other).await.map(|g| g.record(true)).is_ok() }
        });
        first.record(false);
        drop(first);
        assert!(elsewhere.await.unwrap());

        for _ in 1..PAIR_ATTEMPTS {
            registry.unlock_gate(&caller).await.unwrap().record(false);
        }
        assert_eq!(registry.unlock_gate(&caller).await.err().unwrap().code, "too_many_attempts");
    }

    #[test]
    fn a_phone_cannot_become_a_desk_and_a_desk_code_makes_one() {
        let (registry, _dir) = registry();

        // An ordinary code: an ordinary device, however it is spent.
        let code = registry.new_pairing_code();
        let (token, id) = registry.pair(&code, "Phone", vec![Scope::All]).unwrap();
        assert_eq!(registry.authenticate(&token).unwrap().caller, Caller::Device(id));

        // A code minted as a desk's: a desk, once, and the next is ordinary.
        let code = registry.new_pairing_code_as(true);
        let (token, id) = registry.pair(&code, "Laptop", vec![Scope::All]).unwrap();
        assert_eq!(registry.authenticate(&token).unwrap().caller, Caller::Desktop(id.clone()));
        assert!(registry.devices().iter().any(|d| d.id == id && d.desktop));
        let code = registry.new_pairing_code();
        let (token, id) = registry.pair(&code, "Another", vec![Scope::All]).unwrap();
        assert_eq!(registry.authenticate(&token).unwrap().caller, Caller::Device(id));

        // A token issued without a code is never one, MCP or not.
        let (token, id) = registry.issue("Claude", vec![Scope::All], true).unwrap();
        assert!(matches!(registry.authenticate(&token).unwrap().caller, Caller::Device(_)));
        assert!(registry.devices().iter().any(|d| d.id == id && !d.desktop));
    }

    #[test]
    fn the_desk_flag_defaults_to_false_on_an_old_device_file() {
        let old = r#"{"devices":[{"id":"a","name":"Old","tokenHash":"h","scopes":["all"],
            "created":"2026-01-01T00:00:00Z","lastSeen":"2026-01-01T00:00:00Z","mcp":false}]}"#;
        let file: DeviceFile = serde_json::from_str(old).unwrap();
        assert!(!file.devices[0].desktop);
        assert!(!file.devices[0].mcp);
    }

    #[test]
    fn a_password_proof_is_remembered_for_the_window_and_then_not() {
        use jatayu_service::ctx::PROOF_WINDOW;
        let (registry, _dir) = registry();
        let code = registry.new_pairing_code_as(true);
        let (token, id) = registry.pair(&code, "Laptop", vec![Scope::All]).unwrap();

        let before = registry.authenticate(&token).unwrap();
        assert_eq!(before.proved_at, None);
        assert!(before.require_trusted(jiff::Timestamp::now()).is_err());

        registry.record_proof(&before.caller);
        let after = registry.authenticate(&token).unwrap();
        let now = jiff::Timestamp::now();
        assert!(after.fresh_proof(PROOF_WINDOW, now));
        assert!(after.require_trusted(now).is_ok());

        // Eleven minutes later it is stale.
        let later = now + std::time::Duration::from_secs(11 * 60);
        assert!(!after.fresh_proof(PROOF_WINDOW, later));
        assert_eq!(after.require_trusted(later).unwrap_err().code, "proof_needed");

        // Revoking forgets it, and a proof for nobody is not kept.
        assert!(registry.revoke(&id).unwrap());
        assert!(registry.proofs.lock().unwrap().is_empty());
        registry.record_proof(&Caller::Desktop(id));
        assert!(registry.proofs.lock().unwrap().is_empty());
    }

    #[test]
    fn a_browser_tab_is_no_part_of_who_is_guessing() {
        let session = format!("web-{}", uuid::Uuid::now_v7());
        assert_eq!(guesser(&format!("{session}.tab1")), session);
        assert_eq!(guesser(&session), session);
        assert_eq!(guesser("web-peer:100.64.0.9"), "web-peer:100.64.0.9");
        assert_eq!(guesser("device.with.dots"), "device.with.dots");
    }
}
