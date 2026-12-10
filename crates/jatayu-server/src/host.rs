//! A server holding several people's vaults: one `Service` per person behind
//! one router.
//!
//! Each person is a [`UserRuntime`] -- their service, their event stream,
//! their web sessions and pairing code -- held by the [`Host`], which every
//! route asks for the runtime of whoever the request authenticated as
//! ([`Authed`]). A personal server is a host with exactly one runtime, built
//! by the constructors that always built a server, so nothing about it
//! changes.
//!
//! What a host needs from outside this crate -- the directory of people,
//! making a vault for somebody joining, opening and bringing up a person's
//! service -- is the [`UserBackend`] the command line provides.
//!
//! # Two modes, and why the mode lives here
//!
//! [`Host::personal`] is what every listener of a one-vault installation
//! builds for itself: its own tiny host, one runtime keyed by [`PERSONAL`],
//! sharing the one device list with the others. Several listeners each with
//! a host of their own is deliberate -- the sharing server, the web server
//! and the MCP endpoint have always had separate event channels, folded
//! together by whoever started them, and giving them one runtime would have
//! changed who holds which sink and when it is dropped. [`Host::multi`] is
//! the only place one host is shared by every listener.
//!
//! The mode is the host's own and not `jatayu_core::host::is_multi_user`,
//! which describes the process: a test (or a tool) may hold a personal host
//! and a shared one side by side. Everything that differs for several people
//! asks [`Host::is_multi`], so a personal host cannot reach any of it.
//!
//! # Signing in without leaking who exists
//!
//! [`Host::login`] answers the same `bad_password`, after the same delay, for
//! a name nobody has, a person who was switched off and a wrong password --
//! and it runs no Argon2 for the first two, so neither the answer nor the
//! time says which it was. Only a name the directory knows reaches the unlock
//! gate, keyed by the name and the address the request came from, so one
//! person's guessing never locks another out and a stranger cannot lock the
//! owner out from somewhere else.

use crate::auth::Registry;
use crate::sse::Broadcaster;
use crate::wire::{EnrollRequest, Enrolled, LoginRequest, Paired};
use jatayu_core::id::UserId;
use jatayu_service::ctx::{Caller, Ctx, Scope};
use jatayu_service::error::{CommandError, CommandResult, codes};
use jatayu_service::events::{Change, EventSink, MeetingOffer, Notification};
use jatayu_service::{PROTOCOL, Service};
use rand::TryRngCore;
use serde_json::json;
use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};
use tokio::sync::{Semaphore, broadcast, watch};

/// The one runtime's id on a personal server. Nobody is ever minted this id
/// (a [`UserId`] is a UUIDv7), so it cannot collide with a person on a shared
/// one -- and the web sessions, which are tagged by person, have something
/// to be tagged with on a server that has only one.
pub const PERSONAL: UserId = UserId(uuid::Uuid::nil());

/// How many requests one person may have in flight on a shared server, under
/// the listener's own cap, so that one person's runaway client cannot take
/// every slot the others need.
pub const USER_IN_FLIGHT: usize = 16;

/// The least a sign-in takes, whatever the answer is. About what one Argon2
/// run costs, so that answering a name nobody has -- which runs none --
/// takes as long as answering one somebody does.
const LOGIN_FLOOR: Duration = Duration::from_millis(1000);

/// Wrong administrator's tokens one address may send before it is turned away.
const ADMIN_FAILURES: u32 = 10;

/// How long an address that sent too many wrong administrator's tokens is
/// turned away for.
const ADMIN_HOLD: Duration = Duration::from_secs(5 * 60);

/// Added to [`LOGIN_FLOOR`], at random, so the time is not a constant a
/// stopwatch could be tuned to.
const LOGIN_JITTER_MS: u64 = 250;

/// Wrong invitation codes one address may send before it is turned away.
const ENROLL_FAILURES: u32 = 8;

/// How long an address that sent too many is turned away for.
const ENROLL_HOLD: Duration = Duration::from_secs(10 * 60);

/// The longest password a sign-in will derive a key from. Argon2 takes any
/// length, but a request body may be 64 KiB and nobody's password is.
const MAX_PASSWORD_BYTES: usize = 4096;

/// What the server's own answer to a sign-in that did not check out says,
/// whatever did not.
const NOT_RIGHT: &str = "that name and password do not match";

/// A pairing request that came without the vault's password, from a client
/// that may be too old to send one: see [`Host::confirm_pairing_password`].
pub const PASSWORD_REQUIRED: &str = "password_required";

/// See the module docs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostMode {
    /// One person's vault: every listener of an ordinary installation.
    Personal,
    /// Several people's, each under its own key.
    Multi,
}

/// One person on the server: their service and everything per-person the
/// router keeps for them.
pub struct UserRuntime {
    pub id: UserId,
    /// What they sign in as (`""` on a personal server).
    pub handle: String,
    pub service: Arc<Service>,
    /// Their `/v1/events` and `/web/events`: never a channel shared with
    /// anybody else.
    pub broadcaster: Arc<Broadcaster>,
    /// Fires once per unlock of this person's vault: what the MCP endpoint
    /// tells an open stream so it asks for its tools again.
    pub mcp_unlocked: broadcast::Sender<()>,
    /// Turned `true` when this person is switched off or removed. What a
    /// connection that outlives its request -- a voice session, an event
    /// stream -- watches, since nothing else would end it.
    pub stop: watch::Sender<bool>,
    allow_remote_unlock: AtomicBool,
    in_flight: Arc<Semaphore>,
    /// Sinks beyond the broadcaster and the MCP notice that hear what this
    /// person's service says: the web access's, added when it starts.
    extras: Arc<RwLock<Vec<Arc<dyn EventSink>>>>,
}

impl UserRuntime {
    /// This person's backup slot (see `Service::backup_slot`).
    pub fn backup_slot(&self) -> Arc<jatayu_service::backup::BackupSlot> {
        self.service.backup_slot()
    }

    /// A runtime for `id`, signing in as `handle`, over `service`, with an
    /// event stream of its own. For a shared server: network unlock is the
    /// only way in there, so it starts allowed.
    pub fn new(id: UserId, handle: String, service: Arc<Service>) -> Arc<Self> {
        Self::build(id, handle, service, Arc::new(Broadcaster::new()), USER_IN_FLIGHT, true)
    }

    fn build(
        id: UserId,
        handle: String,
        service: Arc<Service>,
        broadcaster: Arc<Broadcaster>,
        in_flight: usize,
        allow_remote_unlock: bool,
    ) -> Arc<Self> {
        Arc::new(Self {
            id,
            handle,
            service,
            broadcaster,
            // A small backlog: this only ever carries unlock notices, and a
            // stream that missed several only needs to know that at least
            // one happened.
            mcp_unlocked: broadcast::channel(8).0,
            stop: watch::channel(false).0,
            allow_remote_unlock: AtomicBool::new(allow_remote_unlock),
            in_flight: Arc::new(Semaphore::new(in_flight)),
            extras: Arc::default(),
        })
    }

    /// May a client unlock this person's vault over the wire? Always, on a
    /// shared server -- the router does not ask there.
    pub fn allow_remote_unlock(&self) -> bool {
        self.allow_remote_unlock.load(Ordering::Relaxed)
    }

    pub fn set_allow_remote_unlock(&self, allow: bool) {
        self.allow_remote_unlock.store(allow, Ordering::Relaxed);
    }

    /// This person's own cap on requests in flight, held before the
    /// listener's.
    pub(crate) fn in_flight(&self) -> Arc<Semaphore> {
        self.in_flight.clone()
    }

    /// Tell everything watching [`UserRuntime::stop`] that this person is
    /// gone.
    pub fn stop_now(&self) {
        self.stop.send_replace(true);
    }

    /// What to hand this person's `Service::set_events`: their event stream,
    /// the MCP unlock notice, and whatever else was added with
    /// [`UserRuntime::add_sink`]. Never a window -- a shared server has
    /// none -- and never another person's.
    pub fn event_sink(&self) -> Arc<dyn jatayu_service::events::EventSink> {
        Arc::new(RuntimeSink {
            broadcaster: self.broadcaster.clone(),
            mcp: self.mcp_unlocked.clone(),
            extras: self.extras.clone(),
        })
    }

    /// Hear what this person's service says as well: web access adds the
    /// sink that ends this person's browser sessions when their vault locks.
    /// Heard by sinks [`UserRuntime::event_sink`] already handed out.
    pub fn add_sink(&self, sink: Arc<dyn EventSink>) {
        self.extras.write().unwrap_or_else(|p| p.into_inner()).push(sink);
    }
}

/// [`UserRuntime::event_sink`]'s sink.
struct RuntimeSink {
    broadcaster: Arc<Broadcaster>,
    mcp: broadcast::Sender<()>,
    extras: Arc<RwLock<Vec<Arc<dyn EventSink>>>>,
}

impl RuntimeSink {
    fn each(&self, f: impl Fn(&dyn EventSink)) {
        f(self.broadcaster.as_ref());
        for sink in self.extras.read().unwrap_or_else(|p| p.into_inner()).iter() {
            f(sink.as_ref());
        }
    }
}

impl EventSink for RuntimeSink {
    fn notify(&self, notification: Notification) {
        self.each(|s| s.notify(notification.clone()));
    }

    fn changed(&self, change: Change) {
        self.each(|s| s.changed(change.clone()));
    }

    fn lock_state(&self, locked: bool) {
        self.each(|s| s.lock_state(locked));
        if !locked {
            // No listener is not an error: it is the ordinary state of a
            // server nobody has opened an MCP stream against yet.
            let _ = self.mcp.send(());
        }
    }

    fn meeting_offer(&self, offer: MeetingOffer) {
        self.each(|s| s.meeting_offer(offer.clone()));
    }

    fn meeting_brief(&self, brief: jatayu_core::meeting::brief::MeetingBrief) {
        self.each(|s| s.meeting_brief(brief.clone()));
    }

    fn ring(&self, ring: jatayu_service::events::Ring) {
        self.each(|s| s.ring(ring.clone()));
    }
}

/// A request that authenticated as somebody: who, the call's context, and
/// their runtime.
pub struct Authed {
    /// `None` on a personal server, where there is only one person and no
    /// device names them.
    pub user: Option<UserId>,
    pub ctx: Ctx,
    pub rt: Arc<UserRuntime>,
}

/// One person in the directory, as the host needs them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserEntry {
    pub id: UserId,
    pub handle: String,
    pub active: bool,
    pub is_admin: bool,
}

/// What a host needs from outside this crate. See the module docs.
pub trait UserBackend: Send + Sync + 'static {
    /// The person who signs in as `handle`.
    fn by_handle(&self, handle: &str) -> Option<UserEntry>;
    /// The person `id`.
    fn by_id(&self, id: &UserId) -> Option<UserEntry>;
    /// Everybody.
    fn list(&self) -> Vec<UserEntry>;
    /// Somebody joining with `code`: make their vault under `password` and
    /// answer who they are and their recovery code.
    fn enroll(
        &self,
        code: &str,
        password: &str,
        timezone: Option<&str>,
    ) -> futures::future::BoxFuture<'static, CommandResult<(UserId, String)>>;
    /// `user`'s runtime: opened and brought up the first time it is asked
    /// for, then kept.
    fn runtime(
        &self,
        user: &UserId,
    ) -> futures::future::BoxFuture<'static, CommandResult<Arc<UserRuntime>>>;
    /// The directory-backed half of the administrator's routes, when this
    /// backend offers it (`crate::admin`). `None`: the admin routes answer
    /// that this server has no directory to manage.
    fn admin(&self) -> Option<Arc<dyn crate::admin::UserAdmin>> {
        None
    }
    /// How the server reaches `id` while their vault is locked, or `None`
    /// when they have set nothing (or this backend keeps none). Held in the
    /// clear in the directory -- the one place there is anything address-like
    /// -- because the notice it serves is sent when nothing in a vault can be
    /// read. See `crate::wake`.
    fn contact(&self, _id: &UserId) -> Option<jatayu_vault::users::Contact> {
        None
    }
    /// Keep `contact` as how the server reaches `id`. A backend that keeps
    /// none says so, and the call that asked answers it.
    fn set_contact(
        &self,
        _id: &UserId,
        _contact: jatayu_vault::users::Contact,
    ) -> CommandResult<()> {
        Err(CommandError::new(codes::UNSUPPORTED, "not supported by this server"))
    }
}

/// Wrong tries counted per key, with a lockout once there are too many: the
/// small piece of arithmetic behind turning an address away from joining.
/// Takes the time as an argument so a test need not wait.
struct Throttle {
    max: u32,
    hold: Duration,
    tallies: Mutex<HashMap<String, Tally>>,
}

#[derive(Default)]
struct Tally {
    failures: u32,
    until: Option<Instant>,
}

impl Throttle {
    fn new(max: u32, hold: Duration) -> Self {
        Self { max, hold, tallies: Mutex::default() }
    }

    fn locked(&self, key: &str, now: Instant) -> bool {
        let tallies = self.tallies.lock().unwrap_or_else(|p| p.into_inner());
        tallies.get(key).and_then(|t| t.until).is_some_and(|until| until > now)
    }

    fn failed(&self, key: &str, now: Instant) {
        let mut tallies = self.tallies.lock().unwrap_or_else(|p| p.into_inner());
        // Bounded: a key that is not locked out carries a count worth
        // keeping only if it has one, and the map must not grow with every
        // address that ever sent one wrong code.
        if tallies.len() > 4096 {
            tallies.retain(|_, t| t.until.is_some_and(|until| until > now));
        }
        let tally = tallies.entry(key.to_string()).or_default();
        if tally.until.is_some_and(|until| until <= now) {
            *tally = Tally::default();
        }
        tally.failures += 1;
        if tally.failures >= self.max {
            tally.until = Some(now + self.hold);
            tally.failures = 0;
        }
    }

    fn succeeded(&self, key: &str) {
        self.tallies.lock().unwrap_or_else(|p| p.into_inner()).remove(key);
    }
}

/// When a sign-in that began at `started` may answer, given `jitter_ms` of
/// the random part. Never sooner than [`LOGIN_FLOOR`].
fn login_deadline(started: Instant, jitter_ms: u64) -> Instant {
    started + LOGIN_FLOOR + Duration::from_millis(jitter_ms.min(LOGIN_JITTER_MS))
}

/// A random number of milliseconds up to [`LOGIN_JITTER_MS`].
fn jitter_ms() -> u64 {
    let mut bytes = [0u8; 2];
    if rand::rngs::OsRng.try_fill_bytes(&mut bytes).is_err() {
        return 0;
    }
    u64::from(u16::from_le_bytes(bytes)) % (LOGIN_JITTER_MS + 1)
}

/// Wait until `deadline`, if it has not come.
async fn wait_until(deadline: Instant) {
    let left = deadline.saturating_duration_since(Instant::now());
    if !left.is_zero() {
        tokio::time::sleep(left).await;
    }
}

/// Failed password guesses at one person, from anywhere, so that guessing
/// from many addresses (or many /64s) does not get a fresh allowance at each:
/// past [`PERSON_FREE_FAILURES`] in an hour, each further attempt for that
/// person waits a little longer, up to [`PERSON_MAX_WAIT`]. A wait, never a
/// lockout, so a stranger's guessing slows the real person's sign-in by
/// seconds and cannot shut them out; and it is served before the shared
/// Argon2 gate is taken, so nobody else queues behind it.
struct PersonBackoff {
    tallies: Mutex<HashMap<UserId, PersonTally>>,
}

struct PersonTally {
    failures: u32,
    last: Instant,
}

/// Failures at one person, across all sources, before attempts start waiting.
const PERSON_FREE_FAILURES: u32 = 10;
/// How much longer each failure past the free ones makes the next attempt wait.
const PERSON_STEP: Duration = Duration::from_secs(1);
/// The longest an attempt waits on a person's account of failures.
const PERSON_MAX_WAIT: Duration = Duration::from_secs(30);
/// The most people tallied at once. Only people the directory knows get a
/// tally, so this is far above any server's head count and exists to bound
/// memory, not to be reached.
const PERSON_TALLY_CAP: usize = 4096;

/// How many shared tallies made-up names are spread over (see
/// [`Host::tallied_as`]): the most room strangers can take in the table.
const STRANGER_BUCKETS: u128 = 1024;
/// Failures not renewed for this long are forgotten.
const PERSON_FORGET: Duration = Duration::from_secs(60 * 60);

impl PersonBackoff {
    fn new() -> Self {
        Self { tallies: Mutex::default() }
    }

    /// How long an attempt at `user` should wait now.
    fn wait(&self, user: &UserId, now: Instant) -> Duration {
        let tallies = self.tallies.lock().unwrap_or_else(|p| p.into_inner());
        let Some(tally) = tallies.get(user) else {
            return Duration::ZERO;
        };
        if now.saturating_duration_since(tally.last) >= PERSON_FORGET {
            return Duration::ZERO;
        }
        let over = tally.failures.saturating_sub(PERSON_FREE_FAILURES);
        (PERSON_STEP * over).min(PERSON_MAX_WAIT)
    }

    fn failed(&self, user: &UserId, now: Instant) {
        let mut tallies = self.tallies.lock().unwrap_or_else(|p| p.into_inner());
        // Hard-bounded. Only a new person can grow the table, so that is the
        // only insert that makes room first: forget the stale, and if that is
        // not enough drop the least-guessed (then least recent) down to
        // three quarters of the cap, so the scan is paid once per few
        // hundred inserts and never on each.
        if tallies.len() >= PERSON_TALLY_CAP && !tallies.contains_key(user) {
            tallies.retain(|_, t| now.saturating_duration_since(t.last) < PERSON_FORGET);
            if tallies.len() >= PERSON_TALLY_CAP {
                let keep = PERSON_TALLY_CAP * 3 / 4;
                let mut order: Vec<(u32, Instant, UserId)> =
                    tallies.iter().map(|(k, t)| (t.failures, t.last, *k)).collect();
                let drop_count = order.len() - keep;
                order.select_nth_unstable_by_key(drop_count - 1, |(f, l, _)| (*f, *l));
                for (_, _, k) in order.into_iter().take(drop_count) {
                    tallies.remove(&k);
                }
            }
        }
        let tally = tallies.entry(*user).or_insert(PersonTally { failures: 0, last: now });
        if now.saturating_duration_since(tally.last) >= PERSON_FORGET {
            tally.failures = 0;
        }
        tally.failures = tally.failures.saturating_add(1);
        tally.last = now;
    }

    /// The right password: half of what was counted is forgiven. Not all,
    /// or whoever knows one password could wipe the account of everyone's
    /// guessing at it -- though they could only do that with it right.
    fn succeeded(&self, user: &UserId) {
        let mut tallies = self.tallies.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(tally) = tallies.get_mut(user) {
            tally.failures /= 2;
            if tally.failures == 0 {
                tallies.remove(user);
            }
        }
    }
}

/// How long real sign-ins have lately taken, so that answering a name
/// nobody has can take as long. A decaying maximum: each real sign-in sets
/// it to the larger of its own time and the last maximum scaled down a
/// little, so a slow disk or a cold open raises it at once and a run of
/// quick ones lets it fall back over a few dozen.
struct SignInCost {
    slowest: Mutex<Duration>,
}

/// How much of the last maximum is kept at each real sign-in.
const COST_DECAY: f64 = 0.97;
/// The pad is this much more than the slowest lately, to cover the variation.
const COST_MARGIN: f64 = 1.25;
/// No pad is longer than this, whatever was observed.
const COST_CAP: Duration = Duration::from_secs(20);

impl SignInCost {
    fn new() -> Self {
        Self { slowest: Mutex::new(Duration::ZERO) }
    }

    fn observe(&self, took: Duration) {
        let mut slowest = self.slowest.lock().unwrap_or_else(|p| p.into_inner());
        *slowest = took.max(slowest.mul_f64(COST_DECAY));
    }

    /// How long past the gate every counted answer takes, at least.
    fn pad(&self) -> Duration {
        let slowest = *self.slowest.lock().unwrap_or_else(|p| p.into_inner());
        slowest.mul_f64(COST_MARGIN).min(COST_CAP)
    }
}

/// Where a request came from, as a key: its address, or `unknown` for the
/// ones with none (a test, a socket).
///
/// An IPv6 client is a whole /64 -- a home connection is handed one, and can
/// send from any address inside it -- so it is keyed by that prefix; counting
/// each address on its own would give a guesser a fresh allowance per
/// address. An IPv4 one (and an IPv4-mapped IPv6 one) is its own address.
pub fn source_label(source: Option<IpAddr>) -> String {
    match source.map(|ip| ip.to_canonical()) {
        None => "unknown".to_string(),
        Some(IpAddr::V4(ip)) => ip.to_string(),
        Some(IpAddr::V6(ip)) => {
            let s = ip.segments();
            format!("{:x}:{:x}:{:x}:{:x}::/64", s[0], s[1], s[2], s[3])
        }
    }
}

/// Who a sign-in's password guesses are counted against, as the unlock
/// gate's caller: the person and the address, never the device -- there is
/// not one yet. Shared by `/v1/login` and `/web/login`, so a guesser gets one
/// allowance between them and not one each.
pub fn login_caller(user: &UserId, source: Option<IpAddr>) -> Caller {
    Caller::Device(format!("login:{user}:{}", source_label(source)))
}

/// A stand-in for the person somebody names who is not there (or is
/// switched off), to count sign-in attempts against, so a made-up name gets
/// exactly the allowance and lockout a real one does. Derived from the name:
/// each made-up name is its own, as each real one is. Shared by both sign-in
/// routes, so the same made-up name is the same stand-in on either.
pub fn stand_in(handle: &str) -> UserId {
    let hash = blake3::hash(format!("jatayu.v1-login.no-such-user:{handle}").as_bytes());
    let mut bytes = [0u8; 16];
    bytes.copy_from_slice(&hash.as_bytes()[..16]);
    UserId(uuid::Uuid::from_bytes(bytes))
}

/// See the module docs.
pub struct Host {
    pub name: String,
    mode: HostMode,
    registry: Arc<Registry>,
    tenants: RwLock<HashMap<UserId, Arc<UserRuntime>>>,
    backend: Option<Arc<dyn UserBackend>>,
    joining: Throttle,
    /// Wrong passwords at each person, across every address.
    person_tries: PersonBackoff,
    /// How long real sign-ins have taken lately: what every counted answer
    /// is padded to.
    sign_in_cost: SignInCost,
    /// Wrong administrator's tokens, by address.
    admin_tries: Throttle,
    /// What the administrator's listing has already measured.
    admin_cache: crate::admin::stats::AdminCache,
    /// The sender of restart notices, when the server was set up with one.
    notifier: std::sync::OnceLock<Arc<crate::wake::Notifier>>,
}

impl Host {
    /// A host of one person: what every listener of a one-vault installation
    /// builds. Exactly one runtime, keyed by [`PERSONAL`].
    ///
    /// Its per-person cap on requests in flight is the listener's own, so it
    /// admits exactly what the listener alone always did; remote unlock is
    /// off until the caller says (`Server::new` does), as web access's is.
    pub fn personal(
        service: Arc<Service>,
        registry: Arc<Registry>,
        broadcaster: Arc<Broadcaster>,
        name: String,
    ) -> Arc<Host> {
        let rt = UserRuntime::build(
            PERSONAL,
            String::new(),
            service,
            broadcaster,
            crate::routes::GLOBAL_IN_FLIGHT,
            false,
        );
        let host = Host::bare(name, HostMode::Personal, registry, None);
        host.insert(rt);
        Arc::new(host)
    }

    /// A host of several people, who come and go through `backend`.
    pub fn multi(
        registry: Arc<Registry>,
        backend: Arc<dyn UserBackend>,
        name: String,
    ) -> Arc<Host> {
        Arc::new(Host::bare(name, HostMode::Multi, registry, Some(backend)))
    }

    fn bare(
        name: String,
        mode: HostMode,
        registry: Arc<Registry>,
        backend: Option<Arc<dyn UserBackend>>,
    ) -> Host {
        Host {
            name,
            mode,
            registry,
            tenants: RwLock::default(),
            backend,
            joining: Throttle::new(ENROLL_FAILURES, ENROLL_HOLD),
            person_tries: PersonBackoff::new(),
            sign_in_cost: SignInCost::new(),
            admin_tries: Throttle::new(ADMIN_FAILURES, ADMIN_HOLD),
            admin_cache: crate::admin::stats::AdminCache::default(),
            notifier: std::sync::OnceLock::new(),
        }
    }

    /// Sizes the administrator's listing has measured, kept so it does not
    /// walk a person's folders on every look.
    pub fn admin_cache(&self) -> &crate::admin::stats::AdminCache {
        &self.admin_cache
    }

    /// Is `source` turned away from the administrator's routes for sending
    /// too many wrong tokens?
    pub fn admin_turned_away(&self, source: Option<IpAddr>) -> bool {
        self.admin_tries.locked(&source_label(source), Instant::now())
    }

    /// `source` sent a token that is not an administrator's.
    pub fn admin_failed(&self, source: Option<IpAddr>) {
        self.admin_tries.failed(&source_label(source), Instant::now());
    }

    /// `source` sent an administrator's token: its count of wrong ones starts
    /// again.
    pub fn admin_ok(&self, source: Option<IpAddr>) {
        self.admin_tries.succeeded(&source_label(source));
    }

    /// Hand the host the sender of restart notices, once, when the server
    /// starts. A second is ignored.
    pub fn set_notifier(&self, notifier: Arc<crate::wake::Notifier>) {
        let _ = self.notifier.set(notifier);
    }

    /// The sender of restart notices, when the server has one.
    pub fn notifier(&self) -> Option<Arc<crate::wake::Notifier>> {
        self.notifier.get().cloned()
    }

    /// Does this host hold several people? Everything that differs for them
    /// asks this, never the process's mode.
    pub fn is_multi(&self) -> bool {
        self.mode == HostMode::Multi
    }

    pub fn registry(&self) -> Arc<Registry> {
        self.registry.clone()
    }

    pub fn backend(&self) -> Option<Arc<dyn UserBackend>> {
        self.backend.clone()
    }

    /// `user`'s runtime, if it is up.
    pub fn resolve(&self, user: &UserId) -> Option<Arc<UserRuntime>> {
        self.tenants.read().unwrap_or_else(|p| p.into_inner()).get(user).cloned()
    }

    /// The one runtime of a personal host. `None` on a shared one, where
    /// "the" runtime is a question with no answer.
    pub fn sole(&self) -> Option<Arc<UserRuntime>> {
        if self.is_multi() {
            return None;
        }
        self.tenants.read().unwrap_or_else(|p| p.into_inner()).values().next().cloned()
    }

    /// Keep `rt` as its person's runtime. One already held for them is
    /// stopped, unless it is this very one.
    ///
    /// A runtime that has already been stopped is not kept: it was retired
    /// or removed while whoever holds it was opening it, and putting it back
    /// would hand every request a dead service in place of a live one.
    pub fn insert(&self, rt: Arc<UserRuntime>) {
        if *rt.stop.borrow() {
            return;
        }
        let old = self.tenants.write().unwrap_or_else(|p| p.into_inner()).insert(rt.id, rt.clone());
        if let Some(old) = old
            && !Arc::ptr_eq(&old, &rt)
        {
            old.stop_now();
        }
    }

    /// Take `user` off: stop everything watching their runtime and revoke
    /// their devices, so nothing signed in as them reaches anything again.
    /// Answers the runtime that was held, for the caller to lock and wind
    /// down.
    pub fn remove(&self, user: &UserId) -> Option<Arc<UserRuntime>> {
        let rt = self.tenants.write().unwrap_or_else(|p| p.into_inner()).remove(user);
        if let Some(rt) = &rt {
            rt.stop_now();
        }
        if self.is_multi()
            && let Err(e) = self.registry.revoke_user(user)
        {
            tracing::warn!(error = %e.message, "could not revoke a removed person's devices");
        }
        rt
    }

    /// Take `user`'s runtime out of the host and stop what watches it, without
    /// revoking their devices: for a restore, which swaps the vault's folder
    /// under a person who stays who they are. Answers the runtime that was
    /// held, for the caller to lock.
    pub fn retire(&self, user: &UserId) -> Option<Arc<UserRuntime>> {
        let rt = self.tenants.write().unwrap_or_else(|p| p.into_inner()).remove(user);
        if let Some(rt) = &rt {
            rt.stop_now();
        }
        rt
    }

    /// Everybody's runtime that is up.
    pub fn runtimes(&self) -> Vec<Arc<UserRuntime>> {
        self.tenants.read().unwrap_or_else(|p| p.into_inner()).values().cloned().collect()
    }

    /// `user`'s runtime, opening it through the backend if it is not up --
    /// which is how a device whose token outlived a restart gets to its
    /// (locked) vault. Only for somebody the directory says is active.
    pub async fn runtime_for(&self, user: &UserId) -> CommandResult<Arc<UserRuntime>> {
        let Some(backend) = &self.backend else {
            return self.resolve(user).ok_or_else(not_known);
        };
        if !backend.by_id(user).is_some_and(|entry| entry.active) {
            return Err(not_known());
        }
        if let Some(rt) = self.resolve(user) {
            return Ok(rt);
        }
        let rt = backend.runtime(user).await?;
        // Two first requests may both have opened it; the backend keeps one,
        // and the first in here is the one kept.
        //
        // And the person may have been retired or removed while it opened:
        // `rt` is then already stopped, and keeping it would put a dead
        // service where the restore (or the removal) meant there to be none.
        // A live runtime another request kept meanwhile is never replaced.
        let mut tenants = self.tenants.write().unwrap_or_else(|p| p.into_inner());
        if let Some(held) = tenants.get(user)
            && !*held.stop.borrow()
        {
            return Ok(held.clone());
        }
        if *rt.stop.borrow() {
            return Err(CommandError::new(
                codes::BUSY,
                "this vault is being restored or changed; try again in a moment",
            ));
        }
        tenants.insert(*user, rt.clone());
        Ok(rt)
    }

    /// How long an attempt at `user`'s password should wait first, for the
    /// guessing already done at them from anywhere. Served by the caller
    /// before it takes the unlock gate. `user` may be a stand-in.
    pub fn person_backoff(&self, user: &UserId) -> Duration {
        self.person_tries.wait(&self.tallied_as(user), Instant::now())
    }

    /// Whose tally a guess at `user` is kept on: their own, for somebody
    /// the directory knows; for a made-up name's stand-in, one of a fixed
    /// number of shared buckets. A made-up name then waits just as a real
    /// one does -- the delay is no tell which names exist -- while a
    /// stranger inventing names cannot grow the table past the buckets.
    fn tallied_as(&self, user: &UserId) -> UserId {
        if self.backend.as_ref().is_none_or(|b| b.by_id(user).is_some()) {
            return *user;
        }
        let slot = u128::from(u16::from_le_bytes([user.0.as_bytes()[0], user.0.as_bytes()[1]]))
            % STRANGER_BUCKETS;
        let hash = blake3::hash(format!("jatayu.v1-login.stranger-bucket:{slot}").as_bytes());
        let mut bytes = [0u8; 16];
        bytes.copy_from_slice(&hash.as_bytes()[..16]);
        UserId(uuid::Uuid::from_bytes(bytes))
    }

    /// Count the outcome of a password attempt at `user` -- on the unlock
    /// gate for this source, and on the person's own tally across sources.
    pub fn record_guess(&self, gate: &crate::auth::UnlockGuard<'_>, user: &UserId, ok: bool) {
        gate.record(ok);
        let tally = self.tallied_as(user);
        if ok {
            self.person_tries.succeeded(&tally);
        } else {
            self.person_tries.failed(&tally, Instant::now());
        }
    }

    /// What a counted sign-in answer is padded to, measured from when the
    /// unlock gate was taken: read once, before the work.
    pub fn sign_in_pad(&self) -> Duration {
        self.sign_in_cost.pad()
    }

    /// A real sign-in took `took` from the gate being taken.
    pub fn observe_sign_in(&self, took: Duration) {
        self.sign_in_cost.observe(took);
    }

    /// Wait until `pad` has passed since `section` began, if it has not.
    pub async fn pad_sign_in(&self, section: Instant, pad: Duration) {
        wait_until(section + pad).await;
    }

    /// A bearer token as a request from somebody, or refuse.
    ///
    /// On a personal host the token must be a device with no person named --
    /// every row before servers held several -- and it is the sole runtime's.
    /// On a shared one it must name a person the directory says is active;
    /// an administrator's token is refused (it opens the admin routes and
    /// nothing else) and so is a row that names nobody, which a shared
    /// server must not map onto whoever "nobody" would have been. The
    /// context carries the person, which `Service::call` checks against the
    /// service it reaches.
    pub async fn authenticate(&self, token: &str) -> CommandResult<Authed> {
        let found = self.registry.authenticate_user(token)?;
        if found.admin {
            return Err(CommandError::new(
                codes::FORBIDDEN,
                "an administrator's token opens the administrator's routes only",
            ));
        }
        let mut ctx = found.ctx;
        match (self.mode, found.user) {
            (HostMode::Personal, None) => {
                let rt = self.sole().ok_or_else(|| {
                    CommandError::new(codes::INTERNAL, "this server has nobody's vault")
                })?;
                Ok(Authed { user: None, ctx, rt })
            }
            (HostMode::Personal, Some(_)) => Err(CommandError::new(
                "unauthorized",
                "this device was paired to a server holding several people's vaults",
            )),
            (HostMode::Multi, None) => Err(CommandError::new(
                "unauthorized",
                "this device is not signed in as anybody; sign in again",
            )),
            (HostMode::Multi, Some(user)) => {
                let rt = self.runtime_for(&user).await?;
                ctx.user = Some(user);
                Ok(Authed { user: Some(user), ctx, rt })
            }
        }
    }

    /// [`Host::authenticate`] for the MCP endpoint, which accepts only the
    /// tokens issued for MCP clients -- a check its caller makes, as it
    /// always has, from the device's id.
    pub async fn authenticate_mcp(&self, token: &str) -> CommandResult<Authed> {
        self.authenticate(token).await
    }

    /// [`Host::authenticate`] for a route that only a token named for one
    /// scope may use: the device's token if it holds `scope`, and, for a
    /// token minted for an MCP client, only if it names `scope` itself.
    /// Refused with `forbidden` and `refusal` as the message.
    pub async fn authenticate_for(
        &self,
        token: &str,
        scope: Scope,
        refusal: &str,
    ) -> CommandResult<Authed> {
        let authed = self.authenticate(token).await?;
        let minted_for_mcp = matches!(
            &authed.ctx.caller,
            Caller::Device(id) if jatayu_core::agent::tools::is_mcp_device_id(id)
        );
        let allowed =
            if minted_for_mcp { authed.ctx.names(scope) } else { authed.ctx.holds(scope) };
        if !allowed {
            return Err(CommandError::new(codes::FORBIDDEN, refusal));
        }
        Ok(authed)
    }

    /// A mail provider sent somebody back to the server's own callback with
    /// `state` and `code`: ask each person's service whether it began that
    /// sign-in. Only one did.
    pub fn deliver_oauth(&self, state: &str, code: &str) -> bool {
        self.runtimes().iter().any(|rt| rt.service.deliver_oauth(state, code))
    }

    /// Before a pairing code is spent: is `password` the password of the
    /// vault the code would add -- `owner`'s on a shared server, the one
    /// vault on a personal one?
    ///
    /// A code alone used to be enough, and with the vault already open the
    /// device went straight in: somebody who saw the link over a shoulder, or
    /// found it in a chat history within its five minutes, had the vault. Now
    /// adding a vault takes what opening it takes. The caller has already
    /// found the code ([`Registry::check_code`]), so this is never a way to
    /// try passwords without one.
    ///
    /// Guesses go through the unlock gate and its lockout, counted per
    /// address (and per person on a shared server), exactly as an unlock's
    /// are. The password is only checked, never used to open anything:
    /// pairing adds a device and leaves the vault as it was, open or locked.
    /// That holds under `--no-remote-unlock` too, which keeps the *opening*
    /// on the machine holding the vault; somebody holding a code minted there
    /// is not guessing, and opening is still refused them.
    ///
    /// A vault with no password asks for none, and nor does a personal
    /// server with no vault open yet.
    pub async fn confirm_pairing_password(
        &self,
        owner: Option<UserId>,
        password: Option<&str>,
        source: Option<IpAddr>,
    ) -> CommandResult<()> {
        let rt = match &owner {
            Some(user) => self.runtime_for(user).await?,
            None => self.sole().ok_or_else(|| {
                CommandError::new(codes::UNSUPPORTED, "this server has no vault to pair with")
            })?,
        };
        // No vault yet, or one with no password: nothing to ask for.
        if owner.is_none() && rt.service.get().is_none_or(|v| !v.is_encrypted()) {
            return Ok(());
        }
        let Some(password) = password.filter(|p| !p.is_empty()) else {
            return Err(CommandError::new(
                PASSWORD_REQUIRED,
                "enter the vault's password to add it. If there is nowhere to type it, update \
                 Jatayu on this device first.",
            ));
        };
        if password.len() > MAX_PASSWORD_BYTES {
            return Err(CommandError::new(codes::BAD_PASSWORD, "that is not the vault's password"));
        }
        let counted_as = owner.map_or_else(|| "pairing".to_string(), |u| u.to_string());
        let caller = Caller::Device(format!("pair:{counted_as}:{}", source_label(source)));
        let gate = self.registry.unlock_gate(&caller).await?;
        let ctx = Ctx {
            caller,
            scopes: vec![Scope::All],
            proved_at: None,
            request_id: None,
            window: None,
            user: owner,
        };
        let outcome =
            rt.service.call(ctx, "verify_password", json!({ "password": password })).await;
        match &outcome {
            Ok(_) => gate.record(true),
            Err(e) if e.code == codes::BAD_PASSWORD => gate.record(false),
            // Not a guess: the vault could not be asked, for a reason that is
            // not the password's.
            Err(_) => {}
        }
        drop(gate);
        match outcome {
            Ok(_) => Ok(()),
            Err(e) if e.code == codes::BAD_PASSWORD => {
                Err(CommandError::new(codes::BAD_PASSWORD, "that is not the vault's password"))
            }
            Err(e) => Err(e),
        }
    }

    /// `/v1/login`: sign in by name and password, and get this device a
    /// token. See the module docs for what is kept from the answer.
    pub async fn login(
        &self,
        request: LoginRequest,
        source: Option<IpAddr>,
    ) -> CommandResult<Paired> {
        let started = Instant::now();
        let outcome = self.sign_in(request, source).await;
        wait_until(login_deadline(started, jitter_ms())).await;
        outcome
    }

    async fn sign_in(
        &self,
        request: LoginRequest,
        source: Option<IpAddr>,
    ) -> CommandResult<Paired> {
        let Some(backend) = &self.backend else {
            return Err(CommandError::new(
                codes::UNSUPPORTED,
                "this server holds one vault; pair with a code",
            ));
        };
        let not_right = || CommandError::new(codes::BAD_PASSWORD, NOT_RIGHT);
        // A wrong guess reads as `not_right()`, and counts against the unlock
        // gate whether or not anybody has that name: a made-up (or switched
        // off) name is counted as a stand-in person of its own, so a guesser
        // cannot tell real handles from invented ones by when the lockout
        // comes. What only a real person's vault can answer -- it is being
        // restored, the server is stopping, it would not open -- is said as
        // it is and not counted: telling somebody their right password is
        // wrong, and locking them out for retrying, costs more than the
        // moment of a restore gives away.
        let handle = request.user.trim().to_lowercase();
        let entry = backend.by_handle(&handle).filter(|entry| entry.active);
        let counted_as = entry.as_ref().map_or_else(|| stand_in(&handle), |e| e.id);
        let caller = login_caller(&counted_as, source);
        // Past a number of wrong guesses at this person from anywhere, each
        // attempt waits a little first -- before the gate, so the wait holds
        // nothing anybody else needs. A made-up name's guesses are kept in a
        // shared stranger bucket, so it waits just as a real one would.
        let backoff = self.person_backoff(&counted_as);
        if !backoff.is_zero() {
            tokio::time::sleep(backoff).await;
        }
        let gate = self.registry.unlock_gate(&caller).await?;
        // From here on every counted answer takes the same time: what real
        // sign-ins have lately taken, counted from the gate being taken.
        let section = Instant::now();
        let pad = self.sign_in_pad();
        // A name nobody has, a person switched off and a password too long
        // to be anyone's end here, before any key is derived.
        let Some(entry) = entry.filter(|_| request.password.len() <= MAX_PASSWORD_BYTES) else {
            self.record_guess(&gate, &counted_as, false);
            drop(gate);
            self.pad_sign_in(section, pad).await;
            return Err(not_right());
        };
        let outcome = self.sign_in_known(request, &entry, caller, gate, section).await;
        if matches!(&outcome, Err(e) if e.code == codes::BAD_PASSWORD) {
            self.pad_sign_in(section, pad).await;
        }
        outcome
    }

    /// [`Host::sign_in`] for a name the directory knows: open their runtime,
    /// check the password through the vault, and issue the device's token.
    /// Takes the gate so it is let go the moment the password is judged.
    async fn sign_in_known(
        &self,
        request: LoginRequest,
        entry: &UserEntry,
        caller: Caller,
        gate: crate::auth::UnlockGuard<'_>,
        section: Instant,
    ) -> CommandResult<Paired> {
        let rt = self.runtime_for(&entry.id).await?;
        // A vault that is open is asked to confirm the password; one that is
        // not is opened by it -- network unlock is the only way in on a
        // shared server, so there is no policy to apply here.
        let sealed = rt.service.get().is_none_or(|v| !v.is_unlocked());
        let ctx = Ctx {
            caller,
            scopes: vec![Scope::All],
            proved_at: None,
            request_id: None,
            window: None,
            user: Some(entry.id),
        };
        let command = if sealed { "unlock" } else { "verify_password" };
        let outcome = rt.service.call(ctx, command, json!({ "password": request.password })).await;
        match &outcome {
            Ok(_) => {
                self.record_guess(&gate, &entry.id, true);
                self.observe_sign_in(section.elapsed());
            }
            Err(e) if e.code == codes::BAD_PASSWORD => {
                self.record_guess(&gate, &entry.id, false);
                self.observe_sign_in(section.elapsed());
            }
            // Not a guess: the vault could not be opened for a reason that
            // is not the password's.
            Err(_) => {}
        }
        drop(gate);
        if let Err(e) = outcome {
            return Err(if e.code == codes::BAD_PASSWORD {
                CommandError::new(codes::BAD_PASSWORD, NOT_RIGHT)
            } else {
                e
            });
        }

        // `desktop` is the request's word here, and that is the one place it
        // is: see the note in `Registry::pair_user`. The password just typed
        // is the proof; there is nobody else to confirm a promotion.
        let (token, device_id) = self.registry.issue_for(
            &entry.id,
            &request.device_name,
            vec![Scope::All],
            request.desktop,
        )?;
        self.prove(&device_id, request.desktop);
        // This device's last row on this server is dead now that it has a
        // new token; leaving it would pile up a row (and any device-unlock
        // wrap on it) per sign-in. Only the signer's own ordinary device
        // goes, whatever id the client named, and a failure to is not the
        // sign-in's.
        if let Some(old) = request.replaces.as_deref().filter(|old| *old != device_id)
            && let Err(e) = self.registry.revoke_replaced(&entry.id, old)
        {
            tracing::warn!(error = %e.message, "could not revoke the device a sign-in replaced");
        }
        Ok(Paired { token, device_id, protocol: PROTOCOL, user: Some(entry.handle.clone()) })
    }

    /// `/v1/enroll`: join with an invitation code, choosing a password, and
    /// get this device its first token and the recovery code to show once.
    pub async fn enroll(
        &self,
        request: EnrollRequest,
        source: Option<IpAddr>,
    ) -> CommandResult<Enrolled> {
        let started = Instant::now();
        let outcome = self.join(request, source).await;
        if outcome.is_err() {
            // A wrong code takes as long as a sign-in's wrong password, so
            // guessing codes is no faster than guessing passwords.
            wait_until(login_deadline(started, jitter_ms())).await;
        }
        outcome
    }

    async fn join(
        &self,
        request: EnrollRequest,
        source: Option<IpAddr>,
    ) -> CommandResult<Enrolled> {
        let Some(backend) = &self.backend else {
            return Err(CommandError::new(
                codes::UNSUPPORTED,
                "this server holds one vault; pair with a code",
            ));
        };
        let key = source_label(source);
        if self.joining.locked(&key, Instant::now()) {
            return Err(CommandError::new(
                "too_many_attempts",
                "too many invitation attempts; try again in a few minutes",
            ));
        }
        // `desktop` below is the request's word, as at `sign_in_known`: the
        // invited person has just chosen the password this device holds.
        // Not a code anybody was given, and not worth asking the directory.
        if request.code.is_empty()
            || request.code.len() > 256
            || request.password.len() > MAX_PASSWORD_BYTES
        {
            self.joining.failed(&key, Instant::now());
            return Err(CommandError::new("bad_code", "that invitation is not valid"));
        }
        let joined =
            backend.enroll(&request.code, &request.password, request.timezone.as_deref()).await;
        let (user, recovery_code) = match joined {
            Ok(joined) => joined,
            Err(e) => {
                // A retry while the first try with the same invitation is
                // still making the vault is not a guess, and must not count
                // toward locking the person's own address out. Neither is a
                // password that is too short, or any other trouble that is
                // not about the invitation: only a wrong or spent one is.
                if e.code == "bad_code" || e.code == codes::FORBIDDEN {
                    self.joining.failed(&key, Instant::now());
                }
                return Err(e);
            }
        };
        self.joining.succeeded(&key);

        let handle = backend.by_id(&user).map(|entry| entry.handle).unwrap_or_default();
        let (token, device_id) = self.registry.issue_for(
            &user,
            &request.device_name,
            vec![Scope::All],
            request.desktop,
        )?;
        self.prove(&device_id, request.desktop);
        // Brought up now, so the first request finds their service ready
        // rather than opening it while the person waits.
        if let Err(e) = self.runtime_for(&user).await {
            tracing::warn!(error = %e.message, "a new person's service did not come up");
        }
        Ok(Enrolled {
            paired: Paired { token, device_id, protocol: PROTOCOL, user: Some(handle) },
            recovery_code,
        })
    }

    /// The password was just typed on this device: that is the proof a
    /// later change of who is trusted asks for.
    fn prove(&self, device_id: &str, desktop: bool) {
        let caller = if desktop {
            Caller::Desktop(device_id.to_string())
        } else {
            Caller::Device(device_id.to_string())
        };
        self.registry.record_proof(&caller);
    }
}

/// Unknown and switched-off people are told what a wrong token is told.
fn not_known() -> CommandError {
    CommandError::new("unauthorized", "this device is not paired")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sign_in_never_answers_before_the_floor() {
        let started = Instant::now();
        assert!(login_deadline(started, 0) >= started + LOGIN_FLOOR);
        assert_eq!(
            login_deadline(started, 100),
            started + LOGIN_FLOOR + Duration::from_millis(100)
        );
    }

    #[test]
    fn the_jitter_is_bounded_whatever_it_is_given() {
        let started = Instant::now();
        assert_eq!(
            login_deadline(started, u64::MAX),
            started + LOGIN_FLOOR + Duration::from_millis(LOGIN_JITTER_MS)
        );
        for _ in 0..50 {
            assert!(jitter_ms() <= LOGIN_JITTER_MS);
        }
    }

    #[test]
    fn a_throttle_turns_an_address_away_after_its_limit_and_forgives_after_the_hold() {
        let throttle = Throttle::new(3, Duration::from_secs(60));
        let now = Instant::now();
        throttle.failed("a", now);
        throttle.failed("a", now);
        assert!(!throttle.locked("a", now));
        throttle.failed("a", now);
        assert!(throttle.locked("a", now));
        // Another address is its own count.
        assert!(!throttle.locked("b", now));
        // The hold ends, and the count starts again from nothing.
        let later = now + Duration::from_secs(61);
        assert!(!throttle.locked("a", later));
        throttle.failed("a", later);
        assert!(!throttle.locked("a", later));
    }

    #[test]
    fn a_success_clears_the_count() {
        let throttle = Throttle::new(2, Duration::from_secs(60));
        let now = Instant::now();
        throttle.failed("a", now);
        throttle.succeeded("a");
        throttle.failed("a", now);
        assert!(!throttle.locked("a", now));
    }

    #[test]
    fn a_sign_in_is_counted_against_the_person_and_the_address() {
        let user = UserId::new();
        let here: IpAddr = "10.0.0.1".parse().unwrap();
        let there: IpAddr = "10.0.0.2".parse().unwrap();
        assert_eq!(login_caller(&user, Some(here)), login_caller(&user, Some(here)));
        assert_ne!(login_caller(&user, Some(here)), login_caller(&user, Some(there)));
        assert_ne!(login_caller(&user, Some(here)), login_caller(&UserId::new(), Some(here)));
        assert_ne!(login_caller(&user, None), login_caller(&user, Some(here)));
    }

    /// A backend that keeps no contacts says so, and a person asking to set
    /// one is told: the defaulted methods are what the personal host and any
    /// backend from before notices answer with.
    #[test]
    fn a_backend_that_keeps_no_contacts_says_so() {
        struct Bare;
        impl UserBackend for Bare {
            fn by_handle(&self, _: &str) -> Option<UserEntry> {
                None
            }
            fn by_id(&self, _: &UserId) -> Option<UserEntry> {
                None
            }
            fn list(&self) -> Vec<UserEntry> {
                Vec::new()
            }
            fn enroll(
                &self,
                _: &str,
                _: &str,
                _: Option<&str>,
            ) -> futures::future::BoxFuture<'static, CommandResult<(UserId, String)>> {
                Box::pin(async { Err(not_known()) })
            }
            fn runtime(
                &self,
                _: &UserId,
            ) -> futures::future::BoxFuture<'static, CommandResult<Arc<UserRuntime>>> {
                Box::pin(async { Err(not_known()) })
            }
        }
        let id = UserId::new();
        assert!(Bare.contact(&id).is_none());
        let refused = Bare.set_contact(&id, jatayu_vault::users::Contact::default()).unwrap_err();
        assert_eq!(refused.code, codes::UNSUPPORTED);
        assert!(Bare.admin().is_none());
    }

    #[test]
    fn a_wrong_administrators_token_is_counted_per_address_and_forgiven_on_a_right_one() {
        let dir = tempfile::tempdir().unwrap();
        let registry = Arc::new(Registry::open(dir.path().join("devices.json")).unwrap());
        let host = Host::bare("x".into(), HostMode::Multi, registry, None);
        let here: IpAddr = "10.0.0.1".parse().unwrap();
        let there: IpAddr = "10.0.0.2".parse().unwrap();
        for _ in 0..ADMIN_FAILURES - 1 {
            host.admin_failed(Some(here));
        }
        assert!(!host.admin_turned_away(Some(here)));
        host.admin_ok(Some(here));
        for _ in 0..ADMIN_FAILURES {
            host.admin_failed(Some(here));
        }
        assert!(host.admin_turned_away(Some(here)));
        assert!(!host.admin_turned_away(Some(there)), "another address was turned away");
    }

    #[test]
    fn retiring_a_runtime_takes_it_out_without_revoking_anybodys_devices() {
        let dir = tempfile::tempdir().unwrap();
        let registry = Arc::new(Registry::open(dir.path().join("devices.json")).unwrap());
        let host = Host::bare("x".into(), HostMode::Multi, registry.clone(), None);
        let user = UserId::new();
        let (token, _) = registry
            .issue_for(&user, "Phone", vec![jatayu_service::ctx::Scope::All], false)
            .unwrap();
        host.insert(UserRuntime::new(user, "alma".into(), Arc::new(Service::new())));
        assert!(host.resolve(&user).is_some());
        let rt = host.retire(&user).expect("it was held");
        assert!(*rt.stop.borrow(), "what watched it was not told");
        assert!(host.resolve(&user).is_none());
        assert!(
            registry.authenticate_user(&token).is_ok(),
            "a retired person's device was revoked"
        );
        assert!(host.retire(&user).is_none());
    }

    #[test]
    fn an_ipv6_client_is_counted_by_its_slash_64_and_an_ipv4_one_by_address() {
        let a: IpAddr = "2001:db8:1:2:aaaa::1".parse().unwrap();
        let b: IpAddr = "2001:db8:1:2:bbbb::9".parse().unwrap();
        let c: IpAddr = "2001:db8:1:3::1".parse().unwrap();
        assert_eq!(source_label(Some(a)), source_label(Some(b)));
        assert_ne!(source_label(Some(a)), source_label(Some(c)));
        let v4: IpAddr = "100.64.0.9".parse().unwrap();
        assert_eq!(source_label(Some(v4)), "100.64.0.9");
        // The same machine, mapped into IPv6, is the same source.
        let mapped: IpAddr = "::ffff:100.64.0.9".parse().unwrap();
        assert_eq!(source_label(Some(mapped)), "100.64.0.9");
        assert_eq!(source_label(None), "unknown");
    }

    #[test]
    fn guessing_at_a_person_from_anywhere_slows_each_further_attempt_but_never_shuts_them_out() {
        let backoff = PersonBackoff::new();
        let user = UserId::new();
        let now = Instant::now();
        for _ in 0..PERSON_FREE_FAILURES {
            assert_eq!(backoff.wait(&user, now), Duration::ZERO);
            backoff.failed(&user, now);
        }
        assert_eq!(backoff.wait(&user, now), Duration::ZERO, "the free ones are free");
        backoff.failed(&user, now);
        let one = backoff.wait(&user, now);
        backoff.failed(&user, now);
        assert!(backoff.wait(&user, now) > one, "each one waits longer");
        for _ in 0..200 {
            backoff.failed(&user, now);
        }
        assert_eq!(backoff.wait(&user, now), PERSON_MAX_WAIT, "capped, not locked");
        // Somebody else is not slowed, and an hour's quiet forgives.
        assert_eq!(backoff.wait(&UserId::new(), now), Duration::ZERO);
        assert_eq!(backoff.wait(&user, now + PERSON_FORGET), Duration::ZERO);
        // A right password forgives half.
        backoff.succeeded(&user);
        assert!(backoff.wait(&user, now) > Duration::ZERO);
    }

    #[test]
    fn the_tally_table_never_grows_past_its_cap_and_keeps_the_heavy_guessed() {
        let backoff = PersonBackoff::new();
        let now = Instant::now();
        let target = UserId::new();
        for _ in 0..50 {
            backoff.failed(&target, now);
        }
        for _ in 0..(PERSON_TALLY_CAP * 3) {
            backoff.failed(&UserId::new(), now);
            assert!(backoff.tallies.lock().unwrap().len() <= PERSON_TALLY_CAP);
        }
        assert!(backoff.wait(&target, now) > Duration::ZERO, "the heavily guessed stays");
    }

    #[test]
    fn the_sign_in_pad_follows_the_slowest_real_sign_in_and_falls_back() {
        let cost = SignInCost::new();
        assert_eq!(cost.pad(), Duration::ZERO);
        cost.observe(Duration::from_secs(4));
        assert!(cost.pad() >= Duration::from_secs(4), "covers the slowest seen");
        let high = cost.pad();
        for _ in 0..200 {
            cost.observe(Duration::from_millis(100));
        }
        assert!(cost.pad() < high, "a run of quick ones lets it fall");
        cost.observe(Duration::from_secs(3600));
        assert_eq!(cost.pad(), COST_CAP, "never longer than the cap");
    }

    #[test]
    fn a_stopped_runtime_is_never_kept_nor_replaces_a_live_one() {
        let dir = tempfile::tempdir().unwrap();
        let registry = Arc::new(Registry::open(dir.path().join("devices.json")).unwrap());
        let host = Host::bare("x".into(), HostMode::Multi, registry, None);
        let user = UserId::new();
        let live = UserRuntime::new(user, "alma".into(), Arc::new(Service::new()));
        host.insert(live.clone());
        let stale = UserRuntime::new(user, "alma".into(), Arc::new(Service::new()));
        stale.stop_now();
        host.insert(stale);
        let held = host.resolve(&user).expect("the live one is still held");
        assert!(Arc::ptr_eq(&held, &live));
        assert!(!*live.stop.borrow(), "the live one was not stopped");
        // Nor is a stopped one kept when nothing is held.
        host.retire(&user);
        let stale = UserRuntime::new(user, "alma".into(), Arc::new(Service::new()));
        stale.stop_now();
        host.insert(stale);
        assert!(host.resolve(&user).is_none());
    }

    #[test]
    fn the_personal_id_is_nobodys() {
        // A UUIDv7 carries a version; the nil id never does.
        assert_eq!(PERSONAL.as_uuid().get_version_num(), 0);
        assert_ne!(UserId::new(), PERSONAL);
    }
}
