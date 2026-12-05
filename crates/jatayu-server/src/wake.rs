//! Telling somebody their diary is locked after the server restarted.
//!
//! A restart leaves every vault on a shared server locked, and the person's
//! own device opens it again when it next connects. A phone with its app
//! closed does not connect, so nobody hears of it. This sends one short,
//! fixed notice to a contact the person chose -- a topic on an ntfy server,
//! and optionally an email address -- to say so.
//!
//! # What is sent, and why nothing else
//!
//! A fixed sentence and the server's name, and that is all. The vault is
//! locked when the notice is sent, so there is nothing in it that could be
//! read, and the notice is stricter than the lock-screen rule the rest of
//! Jatayu keeps -- no handle, no name, no count, no time. The topic already
//! says whose it is. A test pins the text.
//!
//! # Who decides what, and where it is kept
//!
//! The person's contact lives in the directory, in the clear, because the
//! vault it would otherwise live in is the thing that is locked. The
//! administrator's settings -- the ntfy address and token, an email relay --
//! live in a file of their own (`server/notify.json`, owner-only), not the
//! system vault, which can itself be locked after the same restart. Neither
//! is ever written to a person's vault, a log line or a handshake. What has
//! been sent is kept in `server/wake.json` so a crash loop does not send the
//! same sentence every minute.
//!
//! This is a boot notice and not a lock alarm: somebody who unlocks, or who
//! locks again later by hand or by idle, is not told anything more this boot.
//!
//! # Setting it
//!
//! A person sets, reads, rotates and tests their own contact with four calls
//! answered here ([`intercept`]) and never reaching a service, as the
//! device-unlock calls are. No password is asked: a stolen device token could
//! point the notice somewhere else, but the notice carries no content and the
//! person sees the new contact the next time they look.

use crate::host::Host;
use crate::wire::{ContactView, SetContact};
use futures::future::BoxFuture;
use jatayu_core::id::UserId;
use jatayu_service::ctx::{Caller, Ctx, Scope};
use jatayu_service::error::{CommandError, CommandResult, codes};
use jatayu_vault::layout::ServerLayout;
use jatayu_vault::users::Contact;
use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::watch;

/// The name of the machine credential that, when present, is read instead of
/// the settings file: how the administrator seals the ntfy token and a relay's
/// password with `systemd-creds`.
pub const CREDENTIAL_NAME: &str = "jatayu-notify.json";

/// The longest the server's name in a notice may be.
const MAX_SERVER_NAME: usize = 40;

/// How often the boot watcher looks.
const TICK: Duration = Duration::from_secs(30);

/// A test notice, at most one per person per this long.
const TEST_EVERY: Duration = Duration::from_secs(60);

/// How long a failed notice waits before each retry; after the last it is
/// given up on.
const RETRY_AFTER: [Duration; 3] =
    [Duration::from_secs(5), Duration::from_secs(30), Duration::from_secs(300)];

/// What the notice says. Fixed: see the module doc.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WakeKind {
    /// The server just restarted and this person's vault is locked.
    Restarted,
    /// Still locked some hours later.
    StillLocked,
    /// The person (or the administrator) asked to see one arrive.
    Test,
}

impl WakeKind {
    pub fn title(self) -> &'static str {
        match self {
            Self::Restarted | Self::StillLocked => "Jatayu restarted",
            Self::Test => "Jatayu test",
        }
    }

    /// The sentence, with nothing in it but the server's name.
    pub fn text(self, server: &str) -> String {
        match self {
            Self::Restarted => format!("{server} restarted. Please unlock your diary."),
            Self::StillLocked => format!("{server} is still locked. Please unlock your diary."),
            Self::Test => format!("This is a test from {server}."),
        }
    }

    fn priority(self) -> &'static str {
        match self {
            Self::StillLocked => "4",
            _ => "3",
        }
    }

    fn word(self) -> &'static str {
        match self {
            Self::Restarted => "restarted",
            Self::StillLocked => "stillLocked",
            Self::Test => "test",
        }
    }
}

/// Which way a notice went out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Channel {
    Ntfy,
    Email,
}

/// How one channel did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChannelOutcome {
    pub channel: Channel,
    pub sent: bool,
    /// What went wrong in a few words; never an address, a topic or a key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl ChannelOutcome {
    fn sent(channel: Channel) -> Self {
        Self { channel, sent: true, error: None }
    }

    fn failed(channel: Channel, error: impl Into<String>) -> Self {
        Self { channel, sent: false, error: Some(error.into()) }
    }
}

// ---- the administrator's settings --------------------------------------------

/// A quiet stretch of the server's day, in which reminders are not sent.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Quiet {
    /// `HH:MM`.
    pub from: String,
    /// `HH:MM`.
    pub to: String,
}

/// Where the ntfy server is.
#[derive(Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NtfyConfig {
    pub base_url: String,
    #[serde(default)]
    pub token: Option<String>,
}

/// How to reach a mail relay. The server holds the settings; sending is done
/// by an [`EmailChannel`] the command line provides.
#[derive(Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EmailConfig {
    pub host: String,
    #[serde(default = "default_smtp_port")]
    pub port: u16,
    /// `starttls` or `tls`.
    #[serde(default = "default_tls")]
    pub tls: String,
    #[serde(default)]
    pub user: String,
    #[serde(default)]
    pub password: String,
    /// The sender, as `Name <address>`.
    pub from: String,
}

fn default_smtp_port() -> u16 {
    587
}

fn default_tls() -> String {
    "starttls".to_string()
}

// Written by hand so a stray `{:?}` never prints a token or a password.
impl std::fmt::Debug for NtfyConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NtfyConfig")
            .field("token", &self.token.as_ref().map(|_| "<token>"))
            .finish_non_exhaustive()
    }
}

impl std::fmt::Debug for EmailConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EmailConfig")
            .field("host", &self.host)
            .field("password", &"<password>")
            .finish_non_exhaustive()
    }
}

fn default_grace() -> u64 {
    120
}

fn default_remind_hours() -> u32 {
    6
}

fn default_max_reminders() -> u32 {
    3
}

fn default_min_gap() -> u32 {
    30
}

/// `server/notify.json`, as the administrator wrote it. A missing file means
/// the feature is off.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WakeConfig {
    #[serde(default)]
    pub version: u32,
    /// What the notice calls the server. Defaults to the machine's name.
    #[serde(default)]
    pub server_name: Option<String>,
    /// Where the server is reached, offered as the notice's link.
    #[serde(default)]
    pub public_url: Option<String>,
    /// How long to wait after the server starts for devices to unlock their
    /// people's vaults by themselves before telling anybody.
    #[serde(default = "default_grace")]
    pub grace_seconds: u64,
    /// Hours between reminders to somebody still locked; 0 sends none.
    #[serde(default = "default_remind_hours")]
    pub remind_hours: u32,
    /// The most reminders one person gets per boot.
    #[serde(default = "default_max_reminders")]
    pub max_reminders: u32,
    /// Minutes that must pass between two first notices to one person, across
    /// restarts: what stops a crash loop sending one every minute.
    #[serde(default = "default_min_gap")]
    pub min_gap_minutes: u32,
    #[serde(default)]
    pub quiet: Option<Quiet>,
    #[serde(default)]
    pub ntfy: Option<NtfyConfig>,
    #[serde(default)]
    pub email: Option<EmailConfig>,
}

/// `HH:MM` as minutes into the day.
fn minutes_of(text: &str) -> Option<u32> {
    let (h, m) = text.trim().split_once(':')?;
    let (h, m) = (h.parse::<u32>().ok()?, m.parse::<u32>().ok()?);
    (h < 24 && m < 60).then_some(h * 60 + m)
}

/// Is `now` (minutes into the day) inside the quiet stretch, which may run
/// over midnight? An empty stretch -- the same time twice -- is never quiet.
fn in_quiet(quiet: &Quiet, now: u32) -> bool {
    let (Some(from), Some(to)) = (minutes_of(&quiet.from), minutes_of(&quiet.to)) else {
        return false;
    };
    match from.cmp(&to) {
        std::cmp::Ordering::Equal => false,
        std::cmp::Ordering::Less => now >= from && now < to,
        std::cmp::Ordering::Greater => now >= from || now < to,
    }
}

/// A name for a notice: printable ASCII only, trimmed, at most 40 characters.
fn clean_server_name(raw: &str) -> String {
    let kept: String =
        raw.chars().filter(|c| c.is_ascii_graphic() || *c == ' ').take(MAX_SERVER_NAME).collect();
    kept.trim().to_string()
}

/// This machine's own name, for a server nobody named.
fn machine_name() -> String {
    std::fs::read_to_string("/etc/hostname")
        .ok()
        .or_else(|| std::env::var("HOSTNAME").ok())
        .map(|n| clean_server_name(&n))
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| "Jatayu".to_string())
}

impl WakeConfig {
    /// Read the file text, or say what is wrong with it. Never echoes a
    /// value: a token must not end up in an error.
    pub fn parse(text: &str) -> Result<Self, String> {
        let cfg: WakeConfig = serde_json::from_str(text)
            .map_err(|e| format!("the notice settings are not understood: line {}", e.line()))?;
        if let Some(ntfy) = &cfg.ntfy {
            let url = ntfy.base_url.trim();
            if !(url.starts_with("http://") || url.starts_with("https://")) {
                return Err("the ntfy address must start with http:// or https://".into());
            }
        }
        if let Some(quiet) = &cfg.quiet
            && (minutes_of(&quiet.from).is_none() || minutes_of(&quiet.to).is_none())
        {
            return Err("quiet hours are written HH:MM".into());
        }
        if let Some(url) = &cfg.public_url
            && !url.chars().all(|c| c.is_ascii_graphic())
        {
            return Err("the public address must be plain characters".into());
        }
        Ok(cfg)
    }

    /// The settings for this server: the machine credential if there is one,
    /// otherwise `server/notify.json`. `Ok(None)` when neither is there --
    /// the feature is off. A file anybody but its owner can read is refused,
    /// because it holds a token.
    pub fn load(layout: &ServerLayout) -> CommandResult<Option<Self>> {
        let credential = std::env::var_os("CREDENTIALS_DIRECTORY")
            .filter(|d| !d.is_empty())
            .map(|d| PathBuf::from(d).join(CREDENTIAL_NAME));
        Self::load_from(credential.as_deref(), &layout.notify_file())
    }

    /// [`WakeConfig::load`] from named places.
    pub fn load_from(credential: Option<&Path>, file: &Path) -> CommandResult<Option<Self>> {
        if let Some(path) = credential.filter(|p| p.exists()) {
            // A credential is handed over by the service manager, which keeps
            // it private; its mode is not ours to judge.
            return Self::read(path, false).map(Some);
        }
        if !file.exists() {
            return Ok(None);
        }
        Self::read(file, true).map(Some)
    }

    fn read(path: &Path, check_mode: bool) -> CommandResult<Self> {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if check_mode {
                let mode = std::fs::metadata(path)
                    .map_err(|e| CommandError::new(codes::IO, format!("{}: {e}", path.display())))?
                    .permissions()
                    .mode();
                if mode & 0o077 != 0 {
                    return Err(CommandError::new(
                        codes::FORBIDDEN,
                        format!(
                            "{} can be read by others and holds a token; run `chmod 600` on it",
                            path.display()
                        ),
                    ));
                }
            }
        }
        #[cfg(not(unix))]
        let _ = check_mode;
        let text = std::fs::read_to_string(path)
            .map_err(|e| CommandError::new(codes::IO, format!("{}: {e}", path.display())))?;
        Self::parse(&text).map_err(|m| CommandError::new(codes::INVALID, m))
    }

    /// What the notice calls the server.
    pub fn name(&self) -> String {
        self.server_name
            .as_deref()
            .map(clean_server_name)
            .filter(|n| !n.is_empty())
            .unwrap_or_else(machine_name)
    }
}

// ---- what has been sent ---------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LedgerEntry {
    last_sent: Timestamp,
    kind: String,
    #[serde(default)]
    reminders: u32,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct LedgerFile {
    #[serde(default)]
    version: u32,
    #[serde(default)]
    people: BTreeMap<String, LedgerEntry>,
}

impl LedgerFile {
    /// A ledger that does not read is empty: the worst case is one more
    /// sentence, and it is written afresh.
    fn load(path: &Path) -> Self {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default()
    }

    fn save(&self, path: &Path) {
        let Ok(text) = serde_json::to_vec_pretty(self) else { return };
        if let Err(e) = jatayu_core::fsutil::write_atomic_private(path, &text, "wake") {
            tracing::warn!(error = %e, "the notice ledger could not be written");
        }
    }
}

// ---- email ----------------------------------------------------------------------

/// Sends one plain message by the relay in [`EmailConfig`]. Provided by the
/// command line, which has the mail library; without one, a person's email
/// address is reported as not set up.
pub trait EmailChannel: Send + Sync + 'static {
    /// Send `body` to `to`, with `subject`, from the configured sender.
    fn send(&self, to: &str, subject: &str, body: &str) -> BoxFuture<'static, Result<(), String>>;
}

// ---- the notifier ---------------------------------------------------------------

/// Where a person's boot notice has got to this boot.
#[derive(Debug, Clone, Default)]
struct Tracked {
    /// The first notice has gone out, or was skipped because one went out
    /// within the gap.
    notified: bool,
    reminders: u32,
    last_sent: Option<Timestamp>,
    /// A notice that failed and will be tried again.
    pending: Option<Pending>,
}

#[derive(Debug, Clone)]
struct Pending {
    kind: WakeKind,
    attempts: usize,
    next: Instant,
}

/// What to send somebody still locked at this look, if anything. Pure, so the
/// whole schedule is a table in a test: the first notice, unless one went out
/// within the gap; then a reminder each interval, up to the cap, never in
/// quiet hours.
fn next_notice(
    tracked: &Tracked,
    now: Timestamp,
    minutes_into_day: u32,
    cfg: &WakeConfig,
    remind_hours: Option<u32>,
    ledger_last: Option<Timestamp>,
) -> Option<WakeKind> {
    if !tracked.notified {
        let within_gap = ledger_last.is_some_and(|last| {
            now.as_second().saturating_sub(last.as_second()) < i64::from(cfg.min_gap_minutes) * 60
        });
        return if within_gap { None } else { Some(WakeKind::Restarted) };
    }
    let every = i64::from(remind_hours.unwrap_or(cfg.remind_hours)) * 3600;
    if every == 0 || tracked.reminders >= cfg.max_reminders {
        return None;
    }
    if cfg.quiet.as_ref().is_some_and(|q| in_quiet(q, minutes_into_day)) {
        return None;
    }
    let last = tracked.last_sent?;
    (now.as_second().saturating_sub(last.as_second()) >= every).then_some(WakeKind::StillLocked)
}

/// Sends the notices. See the module doc.
pub struct Notifier {
    cfg: Arc<WakeConfig>,
    backend: Arc<dyn crate::host::UserBackend>,
    ledger_path: PathBuf,
    ledger: Mutex<LedgerFile>,
    email: Mutex<Option<Arc<dyn EmailChannel>>>,
    tests: Mutex<HashMap<UserId, Instant>>,
}

impl Notifier {
    pub fn new(
        cfg: WakeConfig,
        backend: Arc<dyn crate::host::UserBackend>,
        ledger: PathBuf,
    ) -> Arc<Self> {
        Arc::new(Self {
            cfg: Arc::new(cfg),
            backend,
            ledger: Mutex::new(LedgerFile::load(&ledger)),
            ledger_path: ledger,
            email: Mutex::new(None),
            tests: Mutex::new(HashMap::new()),
        })
    }

    pub fn config(&self) -> &WakeConfig {
        &self.cfg
    }

    /// Give the notifier a way to send mail.
    pub fn set_email(&self, channel: Arc<dyn EmailChannel>) {
        *self.email.lock().unwrap_or_else(|p| p.into_inner()) = Some(channel);
    }

    fn email_channel(&self) -> Option<Arc<dyn EmailChannel>> {
        self.email.lock().unwrap_or_else(|p| p.into_inner()).clone()
    }

    /// Whether email can go out at all: the administrator set a relay and the
    /// command line gave a way to use it.
    pub fn email_available(&self) -> bool {
        self.cfg.email.is_some() && self.email_channel().is_some()
    }

    /// One notice to one person over every channel they have set and the
    /// administrator has switched on. A person with nothing set gets no
    /// outcomes at all. A test is sent at most once a minute per person.
    pub async fn wake(&self, user: &UserId, kind: WakeKind) -> Vec<ChannelOutcome> {
        let contact = self.backend.contact(user).unwrap_or_default();
        if contact.is_empty() {
            return Vec::new();
        }
        if kind == WakeKind::Test && !self.test_allowed(user) {
            let channel = if contact.ntfy_topic.is_some() { Channel::Ntfy } else { Channel::Email };
            return vec![ChannelOutcome::failed(channel, "a test was sent a moment ago")];
        }
        let server = self.cfg.name();
        let mut outcomes = Vec::new();
        if let Some(topic) = &contact.ntfy_topic {
            outcomes.push(match &self.cfg.ntfy {
                Some(ntfy) => {
                    match send_ntfy(ntfy, topic, kind, &server, self.cfg.public_url.as_deref())
                        .await
                    {
                        Ok(()) => ChannelOutcome::sent(Channel::Ntfy),
                        Err(e) => ChannelOutcome::failed(Channel::Ntfy, e),
                    }
                }
                None => ChannelOutcome::failed(Channel::Ntfy, "ntfy is not set up on this server"),
            });
        }
        if let Some(address) = &contact.email {
            outcomes.push(match (&self.cfg.email, self.email_channel()) {
                (Some(_), Some(channel)) => {
                    let mut body = kind.text(&server);
                    if let Some(url) = &self.cfg.public_url {
                        body.push_str("\n\n");
                        body.push_str(url);
                    }
                    match channel.send(address, kind.title(), &body).await {
                        Ok(()) => ChannelOutcome::sent(Channel::Email),
                        Err(e) => ChannelOutcome::failed(Channel::Email, e),
                    }
                }
                _ => ChannelOutcome::failed(Channel::Email, "email is not set up on this server"),
            });
        }
        outcomes
    }

    /// Whether a test may go to `user` now, counting it if so.
    fn test_allowed(&self, user: &UserId) -> bool {
        let mut tests = self.tests.lock().unwrap_or_else(|p| p.into_inner());
        let now = Instant::now();
        if tests.get(user).is_some_and(|last| now.duration_since(*last) < TEST_EVERY) {
            return false;
        }
        tests.insert(*user, now);
        true
    }

    fn ledger_last(&self, user: &UserId) -> Option<Timestamp> {
        self.ledger
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .people
            .get(&user.to_string())
            .map(|e| e.last_sent)
    }

    fn record(&self, user: &UserId, kind: WakeKind, reminders: u32) {
        let mut ledger = self.ledger.lock().unwrap_or_else(|p| p.into_inner());
        ledger.version = 1;
        ledger.people.insert(
            user.to_string(),
            LedgerEntry { last_sent: Timestamp::now(), kind: kind.word().to_string(), reminders },
        );
        ledger.save(&self.ledger_path);
    }

    /// Watch the boot: after the grace, tell each person who is still locked
    /// and has a contact; remind them while they stay so, within the limits;
    /// stop at the first unlock. Ends when `stop` goes true.
    pub async fn watch_boot(self: Arc<Self>, host: Arc<Host>, mut stop: watch::Receiver<bool>) {
        let grace = Duration::from_secs(self.cfg.grace_seconds);
        tokio::select! {
            () = tokio::time::sleep(grace) => {}
            () = stopped(&mut stop) => return,
        }
        let mut sorted = false;
        let mut locked_at_boot: HashSet<UserId> = HashSet::new();
        let mut tracked: HashMap<UserId, Tracked> = HashMap::new();
        loop {
            self.look(&host, &mut sorted, &mut locked_at_boot, &mut tracked).await;
            tokio::select! {
                () = tokio::time::sleep(TICK) => {}
                () = stopped(&mut stop) => return,
            }
        }
    }

    /// One look at everybody.
    async fn look(
        &self,
        host: &Arc<Host>,
        sorted: &mut bool,
        locked_at_boot: &mut HashSet<UserId>,
        tracked: &mut HashMap<UserId, Tracked>,
    ) {
        let people = self.backend.list();
        let is_locked = |id: &UserId| {
            host.resolve(id).is_none_or(|rt| rt.service.get().is_none_or(|v| !v.is_unlocked()))
        };
        if !*sorted {
            *sorted = true;
            let mut without_contact = 0usize;
            for person in people.iter().filter(|p| p.active) {
                if !is_locked(&person.id) {
                    continue;
                }
                if self.backend.contact(&person.id).is_none_or(|c| c.is_empty()) {
                    without_contact += 1;
                    continue;
                }
                locked_at_boot.insert(person.id);
            }
            if without_contact > 0 {
                tracing::info!(
                    "{without_contact} people are locked after the restart and have no contact"
                );
            }
        }
        let candidates: Vec<_> =
            people.iter().filter(|p| p.active && locked_at_boot.contains(&p.id)).collect();
        for person in candidates {
            if !is_locked(&person.id) {
                // Never again this boot, however they lock later.
                locked_at_boot.remove(&person.id);
                tracked.remove(&person.id);
                continue;
            }
            let state = tracked.entry(person.id).or_default();
            let due = match &state.pending {
                Some(p) if Instant::now() >= p.next => Some(p.kind),
                Some(_) => None,
                None => {
                    let contact_hours =
                        self.backend.contact(&person.id).and_then(|c| c.remind_hours);
                    next_notice(
                        state,
                        Timestamp::now(),
                        local_minutes(),
                        &self.cfg,
                        contact_hours,
                        self.ledger_last(&person.id),
                    )
                }
            };
            // The first notice skipped for the gap still counts as made, so
            // reminders follow from the time the earlier one went out.
            if due.is_none() && !state.notified && state.pending.is_none() {
                state.notified = true;
                state.last_sent = self.ledger_last(&person.id);
                continue;
            }
            let Some(kind) = due else { continue };
            let outcomes = self.wake(&person.id, kind).await;
            let any_sent = outcomes.iter().any(|o| o.sent);
            if any_sent || outcomes.is_empty() {
                state.pending = None;
                state.notified = true;
                if any_sent {
                    state.last_sent = Some(Timestamp::now());
                    if kind == WakeKind::StillLocked {
                        state.reminders += 1;
                    }
                    self.record(&person.id, kind, state.reminders);
                }
                continue;
            }
            for outcome in &outcomes {
                tracing::warn!(
                    "wake: {:?} failed for {}: {}",
                    outcome.channel,
                    person.handle,
                    outcome.error.as_deref().unwrap_or("not sent")
                );
            }
            let attempts = state.pending.as_ref().map_or(0, |p| p.attempts);
            if attempts < RETRY_AFTER.len() {
                state.pending = Some(Pending {
                    kind,
                    attempts: attempts + 1,
                    next: Instant::now() + RETRY_AFTER[attempts],
                });
            } else {
                // Given up: counted as made, so reminders resume on their
                // own interval rather than this one looping.
                state.pending = None;
                state.notified = true;
                state.last_sent = Some(Timestamp::now());
            }
        }
    }
}

/// Resolves when `stop` is true (or its sender is gone).
async fn stopped(stop: &mut watch::Receiver<bool>) {
    let _ = stop.wait_for(|stopped| *stopped).await;
}

/// Minutes into the server's own day.
fn local_minutes() -> u32 {
    let now = jiff::Zoned::now();
    u32::try_from(now.hour()).unwrap_or(0) * 60 + u32::try_from(now.minute()).unwrap_or(0)
}

/// POST the notice to the person's topic on the administrator's ntfy server.
/// The shared client, not the public-only one: an ntfy server on a tailnet is
/// the ordinary case. An error says only how it failed -- the address and
/// topic are never in it.
async fn send_ntfy(
    ntfy: &NtfyConfig,
    topic: &str,
    kind: WakeKind,
    server: &str,
    public_url: Option<&str>,
) -> Result<(), String> {
    let client = jatayu_service::http::host_client().map_err(|e| e.message)?;
    let url = format!("{}/{}", ntfy.base_url.trim().trim_end_matches('/'), topic);
    let mut request = client
        .post(url)
        .header("Title", kind.title())
        .header("Tags", "lock")
        .header("Priority", kind.priority())
        .header("Content-Type", "text/plain")
        .body(kind.text(server));
    if let Some(url) = public_url {
        request = request.header("Click", url);
    }
    if let Some(token) = ntfy.token.as_deref().filter(|t| !t.is_empty()) {
        request = request.bearer_auth(token);
    }
    match request.send().await {
        Ok(response) if response.status().is_success() => Ok(()),
        Ok(response) => Err(format!("ntfy answered {}", response.status().as_u16())),
        Err(e) => {
            Err(format!("ntfy could not be reached ({})", jatayu_service::http::transport_code(&e)))
        }
    }
}

// ---- how a person sets it -------------------------------------------------------

/// What a person is shown of their own contact and of what the server can do.
fn view_of(host: &Host, contact: &Contact) -> ContactView {
    let notifier = host.notifier();
    ContactView {
        ntfy_topic: contact.ntfy_topic.clone(),
        ntfy_server: notifier
            .as_ref()
            .and_then(|n| n.cfg.ntfy.as_ref())
            .map(|n| n.base_url.trim().trim_end_matches('/').to_string()),
        email: contact.email.clone(),
        remind_hours: contact.remind_hours,
        ntfy_available: notifier.as_ref().is_some_and(|n| n.cfg.ntfy.is_some()),
        email_available: notifier.as_ref().is_some_and(|n| n.email_available()),
        server_name: notifier.as_ref().map_or_else(|| host.name.clone(), |n| n.cfg.name()),
    }
}

/// Apply what a person asked to their contact. Pure, so the rules are a test.
fn apply(mut contact: Contact, set: &SetContact) -> Contact {
    match set.ntfy {
        Some(true) if contact.ntfy_topic.is_none() => {
            contact.ntfy_topic = Some(Contact::new_topic())
        }
        Some(false) => contact.ntfy_topic = None,
        _ => {}
    }
    if let Some(email) = &set.email {
        let email = email.trim();
        contact.email = if email.is_empty() { None } else { Some(email.to_string()) };
    }
    if let Some(hours) = set.remind_hours {
        contact.remind_hours = Some(hours);
    }
    contact
}

/// The four calls a person makes about their own contact, answered by the
/// host and never reaching a service. `None`: not one of ours, or not a shared
/// server -- the caller carries on exactly as it always did.
pub async fn intercept(
    host: &Host,
    user: Option<UserId>,
    ctx: &Ctx,
    name: &str,
    args: &Value,
) -> Option<CommandResult<Value>> {
    if !host.is_multi()
        || !matches!(
            name,
            "get_wake_contact" | "set_wake_contact" | "rotate_wake_topic" | "test_wake_contact"
        )
    {
        return None;
    }
    Some(answer(host, user, ctx, name, args).await)
}

async fn answer(
    host: &Host,
    user: Option<UserId>,
    ctx: &Ctx,
    name: &str,
    args: &Value,
) -> CommandResult<Value> {
    // Only a device the person signed in on: not a token minted for an MCP
    // client, not a browser session (its caller id is the session's, which
    // no device row backs), not an administrator (who never gets this far).
    let device_of_a_person = matches!(
        &ctx.caller,
        Caller::Device(id) | Caller::Desktop(id)
            if !jatayu_core::agent::tools::is_mcp_device_id(id)
                && !crate::web::session::is_session_id(id)
    );
    let Some(user) = user.filter(|_| device_of_a_person) else {
        return Err(CommandError::new(
            codes::FORBIDDEN,
            "only a device you signed in on may set how the server reaches you",
        ));
    };
    ctx.require(Scope::All)?;
    let backend = host
        .backend()
        .ok_or_else(|| CommandError::new(codes::UNSUPPORTED, "not supported by this server"))?;
    let current = backend.contact(&user).unwrap_or_default();
    let to_value = |view: ContactView| {
        serde_json::to_value(view).map_err(|e| CommandError::new(codes::INTERNAL, e.to_string()))
    };
    match name {
        "get_wake_contact" => to_value(view_of(host, &current)),
        "set_wake_contact" => {
            let set: SetContact = serde_json::from_value(args.clone())
                .map_err(|e| CommandError::new(codes::INVALID, format!("{name}: {e}")))?;
            let next = apply(current, &set);
            next.validate().map_err(|e| CommandError::new(codes::INVALID, e.to_string()))?;
            backend.set_contact(&user, next.clone())?;
            to_value(view_of(host, &next))
        }
        "rotate_wake_topic" => {
            let mut next = current;
            next.ntfy_topic = Some(Contact::new_topic());
            backend.set_contact(&user, next.clone())?;
            to_value(view_of(host, &next))
        }
        _ => {
            let notifier = host.notifier().ok_or_else(|| {
                CommandError::new(codes::UNSUPPORTED, "this server does not send notices")
            })?;
            let outcomes = notifier.wake(&user, WakeKind::Test).await;
            Ok(json!({ "outcomes": outcomes }))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg() -> WakeConfig {
        WakeConfig::parse(r#"{"version":1}"#).unwrap()
    }

    fn at(s: &str) -> Timestamp {
        s.parse().unwrap()
    }

    #[test]
    fn the_wake_text_is_fixed() {
        assert_eq!(WakeKind::Restarted.title(), "Jatayu restarted");
        assert_eq!(WakeKind::StillLocked.title(), "Jatayu restarted");
        assert_eq!(WakeKind::Test.title(), "Jatayu test");
        assert_eq!(WakeKind::Restarted.text("Home"), "Home restarted. Please unlock your diary.");
        assert_eq!(
            WakeKind::StillLocked.text("Home"),
            "Home is still locked. Please unlock your diary."
        );
        assert_eq!(WakeKind::Test.text("Home"), "This is a test from Home.");
        // Nothing but the server's name goes into a sentence.
        for kind in [WakeKind::Restarted, WakeKind::StillLocked, WakeKind::Test] {
            assert_eq!(kind.text("X").replace('X', ""), kind.text("Y").replace('Y', ""));
        }
    }

    #[test]
    fn a_server_name_is_plain_and_short() {
        assert_eq!(clean_server_name("  Home  "), "Home");
        assert_eq!(clean_server_name("Hóme\nbox"), "Hmebox");
        assert_eq!(clean_server_name(&"x".repeat(100)).len(), MAX_SERVER_NAME);
        let named = WakeConfig::parse(r#"{"serverName":"Family box"}"#).unwrap();
        assert_eq!(named.name(), "Family box");
    }

    #[test]
    fn the_settings_have_defaults_and_refuse_nonsense_without_echoing_it() {
        let c = cfg();
        assert_eq!(
            (c.grace_seconds, c.remind_hours, c.max_reminders, c.min_gap_minutes),
            (120, 6, 3, 30)
        );
        assert!(c.ntfy.is_none() && c.email.is_none() && c.quiet.is_none());
        let full = WakeConfig::parse(
            r#"{"ntfy":{"baseUrl":"https://ntfy.example","token":"tk_secret"},
                "quiet":{"from":"22:00","to":"07:00"},"graceSeconds":5}"#,
        )
        .unwrap();
        assert_eq!(full.grace_seconds, 5);
        assert!(!format!("{full:?}").contains("tk_secret"), "a token was printed");
        let bad = WakeConfig::parse(r#"{"ntfy":{"baseUrl":"ftp://x","token":"tk_secret"}}"#);
        assert!(!bad.unwrap_err().contains("tk_secret"));
        assert!(WakeConfig::parse(r#"{"quiet":{"from":"25:00","to":"07:00"}}"#).is_err());
        assert!(WakeConfig::parse("{not json").is_err());
        let email =
            WakeConfig::parse(r#"{"email":{"host":"smtp.x","from":"a@b","password":"hunter2"}}"#)
                .unwrap();
        assert_eq!(email.email.as_ref().unwrap().port, 587);
        assert!(!format!("{email:?}").contains("hunter2"));
    }

    #[test]
    fn no_file_means_off_and_a_file_others_can_read_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("notify.json");
        assert!(WakeConfig::load_from(None, &file).unwrap().is_none());
        std::fs::write(&file, r#"{"version":1}"#).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).unwrap();
            assert_eq!(WakeConfig::load_from(None, &file).unwrap_err().code, codes::FORBIDDEN);
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).unwrap();
        }
        assert!(WakeConfig::load_from(None, &file).unwrap().is_some());
        // A credential takes precedence over the file, whatever the file says.
        let credential = dir.path().join("cred.json");
        std::fs::write(&credential, r#"{"graceSeconds":9}"#).unwrap();
        let got = WakeConfig::load_from(Some(&credential), &file).unwrap().unwrap();
        assert_eq!(got.grace_seconds, 9);
    }

    #[test]
    fn quiet_hours_may_run_over_midnight_and_an_empty_stretch_is_never_quiet() {
        let night = Quiet { from: "22:00".into(), to: "07:00".into() };
        assert!(in_quiet(&night, 23 * 60));
        assert!(in_quiet(&night, 3 * 60));
        assert!(!in_quiet(&night, 7 * 60));
        assert!(!in_quiet(&night, 12 * 60));
        let day = Quiet { from: "09:00".into(), to: "17:00".into() };
        assert!(in_quiet(&day, 9 * 60) && !in_quiet(&day, 17 * 60));
        let none = Quiet { from: "08:00".into(), to: "08:00".into() };
        assert!(!in_quiet(&none, 8 * 60));
    }

    #[test]
    fn the_first_notice_goes_unless_one_went_out_within_the_gap() {
        let c = cfg();
        let now = at("2026-11-01T10:00:00Z");
        let fresh = Tracked::default();
        assert_eq!(next_notice(&fresh, now, 600, &c, None, None), Some(WakeKind::Restarted));
        let ten_minutes_ago = at("2026-11-01T09:50:00Z");
        assert_eq!(next_notice(&fresh, now, 600, &c, None, Some(ten_minutes_ago)), None);
        let long_ago = at("2026-11-01T08:00:00Z");
        assert_eq!(
            next_notice(&fresh, now, 600, &c, None, Some(long_ago)),
            Some(WakeKind::Restarted)
        );
    }

    #[test]
    fn reminders_follow_the_interval_stop_at_the_cap_and_keep_quiet_at_night() {
        let mut c = cfg();
        c.quiet = Some(Quiet { from: "22:00".into(), to: "07:00".into() });
        let sent = at("2026-11-01T10:00:00Z");
        let mut t = Tracked { notified: true, reminders: 0, last_sent: Some(sent), pending: None };
        let soon = at("2026-11-01T12:00:00Z");
        assert_eq!(next_notice(&t, soon, 720, &c, None, None), None, "before the interval");
        let later = at("2026-11-01T16:00:00Z");
        assert_eq!(next_notice(&t, later, 960, &c, None, None), Some(WakeKind::StillLocked));
        // At night it waits, and goes when the quiet ends.
        assert_eq!(next_notice(&t, later, 23 * 60, &c, None, None), None);
        // The person's own interval wins; 0 is none at all.
        assert_eq!(next_notice(&t, soon, 720, &c, Some(1), None), Some(WakeKind::StillLocked));
        assert_eq!(next_notice(&t, later, 960, &c, Some(0), None), None);
        // The cap.
        t.reminders = c.max_reminders;
        assert_eq!(next_notice(&t, later, 960, &c, None, None), None);
    }

    #[test]
    fn a_person_sets_their_contact_by_asking_for_it() {
        let blank = Contact::default();
        let on =
            apply(blank.clone(), &SetContact { ntfy: Some(true), email: None, remind_hours: None });
        let topic = on.ntfy_topic.clone().expect("a topic was made");
        // Asking again does not change the topic.
        let again =
            apply(on.clone(), &SetContact { ntfy: Some(true), email: None, remind_hours: None });
        assert_eq!(again.ntfy_topic.as_deref(), Some(topic.as_str()));
        let off = apply(on, &SetContact { ntfy: Some(false), email: None, remind_hours: None });
        assert!(off.ntfy_topic.is_none());
        let mail = apply(
            blank,
            &SetContact { ntfy: None, email: Some("  a@b.example ".into()), remind_hours: Some(0) },
        );
        assert_eq!(mail.email.as_deref(), Some("a@b.example"));
        assert_eq!(mail.remind_hours, Some(0));
        let cleared =
            apply(mail, &SetContact { ntfy: None, email: Some(String::new()), remind_hours: None });
        assert!(cleared.email.is_none());
    }

    #[test]
    fn what_was_sent_is_remembered_and_a_broken_file_reads_as_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("wake.json");
        assert!(LedgerFile::load(&path).people.is_empty());
        std::fs::write(&path, "garbage").unwrap();
        assert!(LedgerFile::load(&path).people.is_empty());
        let mut ledger = LedgerFile::default();
        ledger.people.insert(
            "u".into(),
            LedgerEntry {
                last_sent: at("2026-11-01T10:00:00Z"),
                kind: "restarted".into(),
                reminders: 1,
            },
        );
        ledger.save(&path);
        let back = LedgerFile::load(&path);
        assert_eq!(back.people["u"].reminders, 1);
    }

    // ---- through a stub ntfy server and a fake directory ---------------------------

    use crate::host::{UserBackend, UserEntry, UserRuntime};
    use std::collections::HashMap as Map;

    struct Directory {
        people: Vec<UserEntry>,
        contacts: Mutex<Map<UserId, Contact>>,
    }

    impl UserBackend for Directory {
        fn by_handle(&self, handle: &str) -> Option<UserEntry> {
            self.people.iter().find(|p| p.handle == handle).cloned()
        }
        fn by_id(&self, id: &UserId) -> Option<UserEntry> {
            self.people.iter().find(|p| p.id == *id).cloned()
        }
        fn list(&self) -> Vec<UserEntry> {
            self.people.clone()
        }
        fn enroll(
            &self,
            _code: &str,
            _password: &str,
            _timezone: Option<&str>,
        ) -> BoxFuture<'static, CommandResult<(UserId, String)>> {
            Box::pin(async { Err(CommandError::new("bad_code", "no")) })
        }
        fn runtime(&self, _user: &UserId) -> BoxFuture<'static, CommandResult<Arc<UserRuntime>>> {
            Box::pin(async { Err(CommandError::new("not_found", "no")) })
        }
        fn contact(&self, id: &UserId) -> Option<Contact> {
            self.contacts.lock().unwrap().get(id).cloned()
        }
        fn set_contact(&self, id: &UserId, contact: Contact) -> CommandResult<()> {
            self.contacts.lock().unwrap().insert(*id, contact);
            Ok(())
        }
    }

    type Seen = Arc<Mutex<Vec<(String, Vec<(String, String)>, String)>>>;

    /// An ntfy server on this machine that records what it is sent.
    async fn stub(status: u16) -> (String, Seen) {
        use axum::http::{HeaderMap, StatusCode};
        let seen: Seen = Arc::default();
        let record = seen.clone();
        let app = axum::Router::new().route(
            "/{topic}",
            axum::routing::post(
                move |axum::extract::Path(topic): axum::extract::Path<String>,
                      headers: HeaderMap,
                      body: String| {
                    let record = record.clone();
                    async move {
                        let headers = headers
                            .iter()
                            .map(|(k, v)| (k.to_string(), v.to_str().unwrap_or("").to_string()))
                            .collect();
                        record.lock().unwrap().push((topic, headers, body));
                        StatusCode::from_u16(status).unwrap()
                    }
                },
            ),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        (base, seen)
    }

    fn notifier(base: &str, token: Option<&str>) -> (Arc<Notifier>, UserId, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let id = UserId::new();
        let contact = Contact {
            ntfy_topic: Some("jatayu-test-topic-0123456789".into()),
            ..Default::default()
        };
        let directory = Directory {
            people: vec![UserEntry { id, handle: "alma".into(), active: true, is_admin: false }],
            contacts: Mutex::new([(id, contact)].into_iter().collect()),
        };
        let mut config = cfg();
        config.server_name = Some("Home".into());
        config.ntfy = Some(NtfyConfig { base_url: base.into(), token: token.map(str::to_string) });
        let n = Notifier::new(config, Arc::new(directory), dir.path().join("wake.json"));
        (n, id, dir)
    }

    #[tokio::test]
    async fn ntfy_gets_a_post_to_the_topic_with_the_fixed_text_and_the_bearer() {
        let (base, seen) = stub(200).await;
        let (n, id, _dir) = notifier(&base, Some("tk_abc"));
        let outcomes = n.wake(&id, WakeKind::Restarted).await;
        assert_eq!(outcomes, vec![ChannelOutcome::sent(Channel::Ntfy)]);
        let seen = seen.lock().unwrap();
        let (topic, headers, body) = &seen[0];
        assert_eq!(topic, "jatayu-test-topic-0123456789");
        assert_eq!(body, "Home restarted. Please unlock your diary.");
        let header = |name: &str| {
            headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
        };
        assert_eq!(header("title"), Some("Jatayu restarted"));
        assert_eq!(header("authorization"), Some("Bearer tk_abc"));
        assert_eq!(header("priority"), Some("3"));
    }

    #[tokio::test]
    async fn a_failed_post_is_reported_without_the_address_or_the_topic() {
        let (base, _seen) = stub(500).await;
        let (n, id, _dir) = notifier(&base, None);
        let outcomes = n.wake(&id, WakeKind::Restarted).await;
        assert!(!outcomes[0].sent);
        let error = outcomes[0].error.clone().unwrap();
        assert!(error.contains("500"), "{error}");
        assert!(!error.contains("127.0.0.1") && !error.contains("jatayu-test-topic"), "{error}");
        // Nothing listening at all.
        let (n, id, _dir) = notifier("http://127.0.0.1:1", None);
        let error = n.wake(&id, WakeKind::Restarted).await[0].error.clone().unwrap();
        assert!(!error.contains("127.0.0.1") && !error.contains("jatayu-test-topic"), "{error}");
    }

    #[tokio::test]
    async fn a_test_is_sent_once_a_minute_and_a_person_with_no_contact_gets_nothing() {
        let (base, seen) = stub(200).await;
        let (n, id, _dir) = notifier(&base, None);
        assert!(n.wake(&id, WakeKind::Test).await[0].sent);
        let second = n.wake(&id, WakeKind::Test).await;
        assert!(!second[0].sent);
        assert_eq!(seen.lock().unwrap().len(), 1);
        assert!(n.wake(&UserId::new(), WakeKind::Restarted).await.is_empty());
    }

    #[tokio::test]
    async fn email_without_a_relay_or_a_sender_is_reported_as_not_set_up() {
        let (base, _seen) = stub(200).await;
        let (n, id, _dir) = notifier(&base, None);
        n.backend
            .set_contact(&id, Contact { email: Some("a@b.example".into()), ..Contact::default() })
            .unwrap();
        let outcomes = n.wake(&id, WakeKind::Restarted).await;
        assert_eq!(outcomes.len(), 1);
        assert_eq!(outcomes[0].channel, Channel::Email);
        assert!(!outcomes[0].sent);
        assert!(!n.email_available());
    }
}
