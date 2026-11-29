//! What each person has used of the server's shared models, and the caps on
//! it.
//!
//! On a server holding several people's vaults the administrator pays for one
//! set of models and everybody draws on it. This is the meter. It lives
//! outside every vault, in plain files the server owns, because the
//! administrator sets the caps and reads the totals and must never need
//! anybody's key to do either. It holds counts and dates against a person's
//! id and nothing else: no prompt, no answer, no name of a thing asked about.
//!
//! * `server/usage/<YYYY-MM>.json` -- a month's use, by person, by day, by
//!   kind of model. Months and days are UTC, so "this month" means the same
//!   thing to everybody and a cap resets at one moment.
//! * `server/limits.json` -- the default monthly caps, and any one person's
//!   own, which replace the default as a whole.
//!
//! The totals in memory are what is enforced; the file is written at most
//! every few seconds by [`UsageLedger::start_flusher`] and once more when the
//! ledger is dropped, so a crash loses a few seconds of counting and nothing
//! else. A cap is checked before a request is sent, so the requests already
//! in flight when it is reached can each overshoot it by one.
//!
//! [`MeteredModels`] is the door a person's service is handed in place of the
//! bare server vault: it checks the cap before it gives any model out and
//! attaches a [`Meter`] to what it gives, so the layer that opens the socket
//! reports what the request cost.

use jatayu_core::error::{Error, Result};
use jatayu_core::fsutil;
use jatayu_core::id::UserId;
use jatayu_core::imagegen::ImageAccess;
use jatayu_core::llm::{DecisionAccess, ModelAccess, ModelSettings, ModelTier, SharedModels};
use jatayu_core::speech::{SpeechAccess, VoiceAccess};
use jatayu_core::usage::{
    Caps, Counts, Kind, KindUsage, Meter, Metric, QuotaReached, UsageSink, UsageSummary,
};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use tracing::{debug, warn};

use crate::layout::ServerLayout;

/// How many months of files are kept. A year, and one more so that a month
/// can be compared with the same month last year.
const KEEP_MONTHS: i32 = 13;
/// How often a refused request is worth a line in the log, per kind of model:
/// background loops retry and would otherwise write one every pass.
const QUIET: Duration = Duration::from_secs(600);

type Clock = Arc<dyn Fn() -> Timestamp + Send + Sync>;
/// One person's month: by day, then by kind.
type Days = BTreeMap<String, BTreeMap<Kind, Counts>>;

/// The caps in force: a default for everybody, and an override per person.
///
/// A person's override replaces the default as a whole -- a person given
/// only a voice cap has no chat cap, even where the default has one -- so
/// what somebody may use is always what one record says.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Limits {
    #[serde(default)]
    pub default: Caps,
    #[serde(default)]
    pub people: BTreeMap<UserId, Caps>,
}

/// `limits.json` as written: [`Limits`] and a version.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LimitsFile {
    #[serde(default)]
    version: u32,
    #[serde(default)]
    default: Caps,
    #[serde(default)]
    people: BTreeMap<UserId, Caps>,
}

/// A month's file as written.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct MonthFile {
    #[serde(default)]
    version: u32,
    #[serde(default)]
    month: String,
    #[serde(default)]
    people: BTreeMap<UserId, Days>,
}

const FILE_VERSION: u32 = 1;

/// One day's use, for the administrator's per-person view.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DayUsage {
    /// `YYYY-MM-DD`, UTC.
    pub day: String,
    pub kinds: Vec<KindCounts>,
}

/// One kind of model's counts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KindCounts {
    pub kind: Kind,
    pub counts: Counts,
}

/// One person's use of a month, against what they may use.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PersonUsage {
    pub who: UserId,
    /// `YYYY-MM`.
    pub month: String,
    /// When the caps start again: the first of the next month, 00:00 UTC.
    pub resets_at: String,
    /// The caps this person is held to.
    pub caps: Caps,
    /// Whether those are the person's own rather than the default.
    pub overridden: bool,
    /// One row per kind of model, in [`Kind::ALL`] order, with a last row
    /// for the heavy-reasoning cap (kind Large, metric Heavy) when there is
    /// anything to say about it.
    pub kinds: Vec<KindUsage>,
    /// Everything the person used, all kinds added together.
    pub total: Counts,
    /// Day by day, oldest first; filled by [`UsageLedger::person`], empty in
    /// [`UsageLedger::report`].
    pub days: Vec<DayUsage>,
}

struct State {
    /// `YYYY-MM`, the month these totals are for.
    month: String,
    days: BTreeMap<UserId, Days>,
    /// This month by person and kind, kept as requests are recorded so that
    /// the check before a request is a lookup.
    totals: BTreeMap<UserId, BTreeMap<Kind, Counts>>,
    limits: Limits,
    dirty: bool,
}

/// See the module docs.
pub struct UsageLedger {
    dir: PathBuf,
    limits_path: PathBuf,
    clock: Clock,
    st: Mutex<State>,
}

impl std::fmt::Debug for UsageLedger {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("UsageLedger").field("dir", &self.dir).finish()
    }
}

// -- months and days, as text ------------------------------------------------

fn month_of(at: Timestamp) -> String {
    at.strftime("%Y-%m").to_string()
}

fn day_of(at: Timestamp) -> String {
    at.strftime("%Y-%m-%d").to_string()
}

/// `YYYY-MM` as a count of months, for adding and comparing.
fn month_index(month: &str) -> Option<i32> {
    let (y, m) = month.split_once('-')?;
    if y.len() != 4 || m.len() != 2 {
        return None;
    }
    let (y, m): (i32, i32) = (y.parse().ok()?, m.parse().ok()?);
    (1..=12).contains(&m).then_some(y * 12 + m - 1)
}

fn month_text(index: i32) -> String {
    format!("{:04}-{:02}", index.div_euclid(12), index.rem_euclid(12) + 1)
}

/// The moment the caps of `month` start again.
fn resets_at(month: &str) -> String {
    match month_index(month) {
        Some(i) => format!("{}-01T00:00:00Z", month_text(i + 1)),
        None => String::new(),
    }
}

// -- what is counted against a cap -------------------------------------------

/// Which count a kind's own cap is in.
fn primary_metric(kind: Kind) -> Metric {
    match kind {
        Kind::Large | Kind::Medium | Kind::Small => Metric::Units,
        Kind::Decision => Metric::Requests,
        Kind::Speech => Metric::Seconds,
        Kind::Voice => Metric::Chars,
        Kind::Image => Metric::Images,
    }
}

/// How much of `metric` the person has used, from their month's totals.
fn used_in(metric: Metric, kind: Kind, totals: &BTreeMap<Kind, Counts>) -> u64 {
    let of = |k: Kind| totals.get(&k).copied().unwrap_or_default();
    match metric {
        Metric::Units => of(kind).chat_units(),
        Metric::Requests => of(kind).requests,
        Metric::Seconds => of(kind).audio_ms / 1000,
        Metric::Chars => of(kind).chars,
        Metric::Images => of(kind).images,
        Metric::Heavy => Kind::ALL.iter().filter(|k| k.is_chat()).map(|k| of(*k).heavy_units).sum(),
    }
}

fn caps_in(limits: &Limits, who: &UserId) -> (Caps, bool) {
    match limits.people.get(who) {
        Some(own) => (own.clone(), true),
        None => (limits.default.clone(), false),
    }
}

/// The rows a person is shown: every kind with what is used and what is
/// allowed, and the heavy-reasoning row when it has anything to say.
fn kind_rows(caps: &Caps, totals: &BTreeMap<Kind, Counts>) -> Vec<KindUsage> {
    let mut rows: Vec<KindUsage> = Kind::ALL
        .iter()
        .map(|&kind| {
            let metric = primary_metric(kind);
            KindUsage {
                kind,
                counts: totals.get(&kind).copied().unwrap_or_default(),
                used: used_in(metric, kind, totals),
                cap: caps
                    .limit(kind, false)
                    .into_iter()
                    .find(|(m, _)| *m == metric)
                    .map(|(_, cap)| cap),
                metric,
            }
        })
        .collect();
    let heavy = used_in(Metric::Heavy, Kind::Large, totals);
    if heavy > 0 || caps.heavy_units.is_some() {
        rows.push(KindUsage {
            kind: Kind::Large,
            counts: Counts { heavy_units: heavy, ..Counts::default() },
            used: heavy,
            cap: caps.heavy_units,
            metric: Metric::Heavy,
        });
    }
    rows
}

fn add_up(totals: &BTreeMap<Kind, Counts>) -> Counts {
    let mut all = Counts::default();
    for c in totals.values() {
        all.add(c);
    }
    all
}

/// One person's days added up by kind.
fn totals_for(per_day: &Days) -> BTreeMap<Kind, Counts> {
    let mut mine: BTreeMap<Kind, Counts> = BTreeMap::new();
    for kinds in per_day.values() {
        for (kind, counts) in kinds {
            mine.entry(*kind).or_default().add(counts);
        }
    }
    mine
}

fn totals_of(days: &BTreeMap<UserId, Days>) -> BTreeMap<UserId, BTreeMap<Kind, Counts>> {
    days.iter().map(|(who, per_day)| (*who, totals_for(per_day))).collect()
}

// -- files ---------------------------------------------------------------------

fn month_path(dir: &Path, month: &str) -> PathBuf {
    dir.join(format!("{month}.json"))
}

/// A month's use from disk. Nothing there is an empty month; a file that
/// will not parse is set aside as `<month>.json.bad` and counted as empty, so
/// a damaged file never keeps the server from starting.
fn read_month(dir: &Path, month: &str) -> BTreeMap<UserId, Days> {
    let path = month_path(dir, month);
    let bytes = match std::fs::read(&path) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return BTreeMap::new(),
        Err(e) => {
            warn!("could not read {}: {e}; counting that month as empty", path.display());
            return BTreeMap::new();
        }
    };
    match serde_json::from_slice::<MonthFile>(&bytes) {
        Ok(file) => file.people,
        Err(e) => {
            warn!(
                "{} is damaged ({e}); keeping it as .bad and starting that month empty",
                path.display()
            );
            let mut bad = path.clone().into_os_string();
            bad.push(".bad");
            let _ = std::fs::rename(&path, PathBuf::from(bad));
            BTreeMap::new()
        }
    }
}

fn write_private(path: &Path, bytes: &[u8]) -> Result<()> {
    fsutil::write_atomic_private(path, bytes, &fsutil::unique_tag())
}

/// The months that have a file, as `(index, path)`.
fn month_files(dir: &Path) -> Vec<(i32, PathBuf)> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    entries
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().into_string().ok()?;
            let index = month_index(name.strip_suffix(".json")?)?;
            Some((index, e.path()))
        })
        .collect()
}

fn lock(m: &Mutex<State>) -> MutexGuard<'_, State> {
    // A panic while holding it left only memory half-changed, and that is
    // rebuilt from the file at the next start.
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl UsageLedger {
    /// Open the ledger of the server laid out as `layout`: this month's file
    /// and the caps, with nothing there meaning nothing used and no caps.
    /// Month files older than [`KEEP_MONTHS`] are removed.
    pub fn open(layout: &ServerLayout) -> Result<Arc<Self>> {
        Self::open_with(layout.usage_dir(), layout.limits_file(), Arc::new(Timestamp::now))
    }

    /// [`UsageLedger::open`] with the directory, the caps file and the clock
    /// given, so a month can be rolled over without waiting for it.
    ///
    /// A caps file that will not parse is an error rather than "no caps":
    /// the administrator wrote it, a broken one is a mistake to fix, and
    /// starting uncapped would quietly spend their money.
    pub fn open_with(
        dir: PathBuf,
        limits_path: PathBuf,
        clock: Arc<dyn Fn() -> Timestamp + Send + Sync>,
    ) -> Result<Arc<Self>> {
        fsutil::create_private_dir(&dir)?;
        let limits = match std::fs::read(&limits_path) {
            Ok(bytes) => {
                let file: LimitsFile = serde_json::from_slice(&bytes).map_err(|e| {
                    Error::Invalid(format!(
                        "the limits file {} is damaged: {e}",
                        limits_path.display()
                    ))
                })?;
                Limits { default: file.default, people: file.people }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Limits::default(),
            Err(e) => return Err(Error::io(&limits_path, e)),
        };
        let month = month_of(clock());
        let days = read_month(&dir, &month);
        let totals = totals_of(&days);
        let ledger = Self {
            dir,
            limits_path,
            clock,
            st: Mutex::new(State { month, days, totals, limits, dirty: false }),
        };
        ledger.prune();
        Ok(Arc::new(ledger))
    }

    fn now(&self) -> Timestamp {
        (self.clock)()
    }

    /// Delete the files of months past [`KEEP_MONTHS`].
    fn prune(&self) {
        let Some(now) = month_index(&month_of(self.now())) else { return };
        for (index, path) in month_files(&self.dir) {
            if index <= now - KEEP_MONTHS
                && let Err(e) = std::fs::remove_file(&path)
            {
                debug!("could not remove an old usage file {}: {e}", path.display());
            }
        }
    }

    /// Run `f` on the state with the month brought up to date: the clock may
    /// have passed midnight on the last of the month since the last call.
    fn with_state<T>(&self, f: impl FnOnce(&mut State) -> T) -> T {
        let mut st = lock(&self.st);
        let month = month_of(self.now());
        if st.month != month {
            if let Err(e) = Self::write_month(&self.dir, &mut st) {
                warn!("could not save last month's usage: {e}");
            }
            st.days = read_month(&self.dir, &month);
            st.totals = totals_of(&st.days);
            st.month = month;
            st.dirty = false;
            self.prune();
        }
        f(&mut st)
    }

    fn write_month(dir: &Path, st: &mut State) -> Result<()> {
        if !st.dirty {
            return Ok(());
        }
        let file =
            MonthFile { version: FILE_VERSION, month: st.month.clone(), people: st.days.clone() };
        write_private(&month_path(dir, &st.month), &serde_json::to_vec_pretty(&file)?)?;
        st.dirty = false;
        Ok(())
    }

    /// Write this month's counts if anything changed since the last write.
    pub fn flush(&self) -> Result<()> {
        let mut st = lock(&self.st);
        Self::write_month(&self.dir, &mut st)
    }

    /// Write the counts every `every` from a thread of its own, until the
    /// returned guard is dropped. The thread keeps no ledger alive: it goes
    /// when the last one does, and writes once more as it goes.
    pub fn start_flusher(self: &Arc<Self>, every: Duration) -> Flusher {
        let weak = Arc::downgrade(self);
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let _ = std::thread::Builder::new().name("usage-flush".into()).spawn(move || {
            let step = Duration::from_millis(200);
            let mut waited = Duration::ZERO;
            loop {
                std::thread::sleep(step);
                waited += step;
                let stopping = flag.load(Ordering::Relaxed);
                if !stopping && waited < every {
                    continue;
                }
                waited = Duration::ZERO;
                let Some(ledger) = weak.upgrade() else { break };
                if let Err(e) = ledger.flush() {
                    warn!("could not save usage: {e}");
                }
                if stopping {
                    break;
                }
            }
        });
        Flusher { stop }
    }

    // -- caps ----------------------------------------------------------------

    /// Everything in force: the default and every override.
    pub fn limits(&self) -> Limits {
        lock(&self.st).limits.clone()
    }

    /// The caps `who` is held to: their own if they have any, else the
    /// default.
    pub fn caps_for(&self, who: &UserId) -> Caps {
        caps_in(&lock(&self.st).limits, who).0
    }

    /// Whether `who` has caps of their own.
    pub fn is_overridden(&self, who: &UserId) -> bool {
        lock(&self.st).limits.people.contains_key(who)
    }

    /// Change the default caps. Written at once and in force at once.
    pub fn set_default(&self, caps: Caps) -> Result<()> {
        self.edit_limits(|limits| limits.default = caps)
    }

    /// Give `who` caps of their own, replacing the default for them, or with
    /// `None` take theirs away so the default applies again.
    pub fn set_person(&self, who: &UserId, caps: Option<Caps>) -> Result<()> {
        self.edit_limits(|limits| match caps {
            Some(c) => {
                limits.people.insert(*who, c);
            }
            None => {
                limits.people.remove(who);
            }
        })
    }

    /// Change the caps on a copy, write it, and only then use it, so a write
    /// that fails leaves the caps as they were.
    fn edit_limits(&self, f: impl FnOnce(&mut Limits)) -> Result<()> {
        let mut st = lock(&self.st);
        let mut next = st.limits.clone();
        f(&mut next);
        let file = LimitsFile {
            version: FILE_VERSION,
            default: next.default.clone(),
            people: next.people.clone(),
        };
        write_private(&self.limits_path, &serde_json::to_vec_pretty(&file)?)?;
        st.limits = next;
        Ok(())
    }

    // -- reports ---------------------------------------------------------------

    /// What `month` (`YYYY-MM`, this month if `None`) looked like: its
    /// people's days, and the caps they are held to now.
    fn snapshot(&self, month: Option<&str>) -> Result<(String, BTreeMap<UserId, Days>, Limits)> {
        if let Some(m) = month
            && month_index(m).is_none()
        {
            return Err(Error::Invalid("a month is written like 2026-11".into()));
        }
        let (current, days, limits) =
            self.with_state(|st| (st.month.clone(), st.days.clone(), st.limits.clone()));
        match month {
            Some(m) if m != current => Ok((m.to_string(), read_month(&self.dir, m), limits)),
            _ => Ok((current, days, limits)),
        }
    }

    fn person_in(
        who: &UserId,
        month: &str,
        days: &BTreeMap<UserId, Days>,
        limits: &Limits,
        with_days: bool,
    ) -> PersonUsage {
        let mine = days.get(who);
        let totals = mine.map(totals_for).unwrap_or_default();
        let (caps, overridden) = caps_in(limits, who);
        let days = match (with_days, mine) {
            (true, Some(per_day)) => per_day
                .iter()
                .map(|(day, kinds)| DayUsage {
                    day: day.clone(),
                    kinds: kinds
                        .iter()
                        .map(|(kind, counts)| KindCounts { kind: *kind, counts: *counts })
                        .collect(),
                })
                .collect(),
            _ => Vec::new(),
        };
        PersonUsage {
            who: *who,
            month: month.to_string(),
            resets_at: resets_at(month),
            kinds: kind_rows(&caps, &totals),
            total: add_up(&totals),
            caps,
            overridden,
            days,
        }
    }

    /// Everybody who used anything in `month`, or who has caps of their own,
    /// by id. The directory is the one that knows their names.
    pub fn report(&self, month: Option<&str>) -> Result<Vec<PersonUsage>> {
        let (month, days, limits) = self.snapshot(month)?;
        let mut ids: Vec<UserId> = days.keys().copied().collect();
        for who in limits.people.keys() {
            if !days.contains_key(who) {
                ids.push(*who);
            }
        }
        Ok(ids.iter().map(|who| Self::person_in(who, &month, &days, &limits, false)).collect())
    }

    /// One person's `month`, with the days.
    pub fn person(&self, who: &UserId, month: Option<&str>) -> Result<PersonUsage> {
        let (month, days, limits) = self.snapshot(month)?;
        Ok(Self::person_in(who, &month, &days, &limits, true))
    }

    /// Forget `who` entirely: their use in every month on disk and their own
    /// caps, for when they are removed from the server.
    pub fn forget(&self, who: &UserId) -> Result<()> {
        self.set_person(who, None)?;
        let mut st = lock(&self.st);
        st.days.remove(who);
        st.totals.remove(who);
        // This month is rewritten from memory; the others from disk.
        st.dirty = true;
        Self::write_month(&self.dir, &mut st)?;
        let current = st.month.clone();
        drop(st);
        for (index, path) in month_files(&self.dir) {
            if month_text(index) == current {
                continue;
            }
            let Ok(bytes) = std::fs::read(&path) else { continue };
            let Ok(mut file) = serde_json::from_slice::<MonthFile>(&bytes) else { continue };
            if file.people.remove(who).is_some() {
                write_private(&path, &serde_json::to_vec_pretty(&file)?)?;
            }
        }
        Ok(())
    }
}

impl Drop for UsageLedger {
    fn drop(&mut self) {
        let st = self.st.get_mut().unwrap_or_else(|e| e.into_inner());
        if let Err(e) = Self::write_month(&self.dir, st) {
            debug!("could not save usage on the way out: {e}");
        }
    }
}

impl UsageSink for UsageLedger {
    fn admit(
        &self,
        who: &UserId,
        kind: Kind,
        heavy: bool,
    ) -> std::result::Result<(), QuotaReached> {
        self.with_state(|st| {
            let (caps, _) = caps_in(&st.limits, who);
            let empty = BTreeMap::new();
            let totals = st.totals.get(who).unwrap_or(&empty);
            for (metric, cap) in caps.limit(kind, heavy && kind.is_chat()) {
                let used = used_in(metric, kind, totals);
                if used >= cap {
                    return Err(QuotaReached {
                        kind,
                        metric,
                        used,
                        cap,
                        resets_at: resets_at(&st.month),
                    });
                }
            }
            Ok(())
        })
    }

    fn record(&self, who: &UserId, kind: Kind, counts: &Counts) {
        let day = day_of(self.now());
        self.with_state(|st| {
            st.days
                .entry(*who)
                .or_default()
                .entry(day)
                .or_default()
                .entry(kind)
                .or_default()
                .add(counts);
            st.totals.entry(*who).or_default().entry(kind).or_default().add(counts);
            st.dirty = true;
        });
    }

    fn summary(&self, who: &UserId) -> UsageSummary {
        self.with_state(|st| {
            let (caps, _) = caps_in(&st.limits, who);
            let totals = st.totals.get(who).cloned().unwrap_or_default();
            // Heavy work is counted in every chat tier's own counts; its
            // limit runs across all of them together.
            let heavy_used = totals.values().map(|c| c.heavy_units).sum();
            UsageSummary {
                shared: true,
                month: st.month.clone(),
                resets_at: resets_at(&st.month),
                kinds: kind_rows(&caps, &totals),
                heavy_used,
                heavy_cap: caps.heavy_units,
            }
        })
    }
}

/// Keeps the thread [`UsageLedger::start_flusher`] started going; dropping
/// it asks the thread to write once more and stop.
pub struct Flusher {
    stop: Arc<AtomicBool>,
}

impl Drop for Flusher {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

// -- the door --------------------------------------------------------------------

/// The server's models, as one person is allowed to use them.
///
/// Wraps the server's own door ([`SharedModels`]) for one person: asking for
/// a model checks that person's cap first and refuses when it is used up,
/// and what is handed back carries a [`Meter`] for that person and kind, so
/// the layer that sends the request records what it cost. A model on this
/// machine costs nothing and is neither checked nor metered.
pub struct MeteredModels {
    inner: Arc<dyn SharedModels>,
    sink: Arc<dyn UsageSink>,
    who: UserId,
    quiet: Mutex<HashMap<Kind, Instant>>,
}

impl MeteredModels {
    pub fn new(inner: Arc<dyn SharedModels>, sink: Arc<dyn UsageSink>, who: UserId) -> Self {
        Self { inner, sink, who, quiet: Mutex::new(HashMap::new()) }
    }

    /// Refuse if `kind` is used up; `Ok` for a model on this machine.
    fn gate(&self, kind: Kind, local: bool) -> Result<()> {
        if local {
            return Ok(());
        }
        self.sink.admit(&self.who, kind, false).map_err(|refused| {
            let mut quiet = self.quiet.lock().unwrap_or_else(|e| e.into_inner());
            let due = quiet.get(&kind).is_none_or(|at| at.elapsed() >= QUIET);
            if due {
                quiet.insert(kind, Instant::now());
                debug!("a person's cap on the shared {} is used up", kind.label());
            }
            Error::QuotaReached(refused.to_string())
        })
    }

    fn meter(&self, kind: Kind) -> Option<Meter> {
        Some(Meter::new(self.sink.clone(), self.who, kind))
    }
}

impl SharedModels for MeteredModels {
    fn model_access(&self, tier: ModelTier) -> Result<ModelAccess> {
        let mut access = self.inner.model_access(tier)?;
        let kind = Kind::from(access.tier);
        let local = access.config.connection.is_local();
        self.gate(kind, local)?;
        if !local {
            access.meter = self.meter(kind);
        }
        Ok(access)
    }

    fn decision_access(&self) -> Result<DecisionAccess> {
        let mut access = self.inner.decision_access()?;
        let local = access.config.is_local();
        self.gate(Kind::Decision, local)?;
        if !local {
            access.meter = self.meter(Kind::Decision);
        }
        Ok(access)
    }

    fn speech_access(&self) -> Result<SpeechAccess> {
        let mut access = self.inner.speech_access()?;
        let local = !access.config.is_remote();
        self.gate(Kind::Speech, local)?;
        if !local {
            access.meter = self.meter(Kind::Speech);
        }
        Ok(access)
    }

    fn voice_access(&self) -> Result<VoiceAccess> {
        let mut access = self.inner.voice_access()?;
        let local = !access.config.synthesiser.is_remote();
        self.gate(Kind::Voice, local)?;
        if !local {
            access.meter = self.meter(Kind::Voice);
        }
        Ok(access)
    }

    fn image_access(&self) -> Result<ImageAccess> {
        let mut access = self.inner.image_access()?;
        let local = access.config.endpoint().is_none();
        self.gate(Kind::Image, local)?;
        if !local {
            access.meter = self.meter(Kind::Image);
        }
        Ok(access)
    }

    fn model_settings(&self) -> Result<ModelSettings> {
        self.inner.model_settings()
    }

    fn usage(&self) -> Result<Option<UsageSummary>> {
        Ok(Some(self.sink.summary(&self.who)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn months_roll_over_the_year_and_text_round_trips() {
        assert_eq!(resets_at("2026-11"), "2026-12-01T00:00:00Z");
        assert_eq!(resets_at("2026-12"), "2027-01-01T00:00:00Z");
        assert_eq!(resets_at("nonsense"), "");
        assert_eq!(month_text(month_index("2026-01").unwrap()), "2026-01");
        assert_eq!(month_index("2026-13"), None);
        assert_eq!(month_index("26-11"), None);
        assert_eq!(month_index("2026-1"), None);
        assert_eq!(month_index("2027-01").unwrap() - month_index("2026-12").unwrap(), 1);
    }

    #[test]
    fn a_month_and_a_day_are_read_in_utc() {
        let at: Timestamp = "2026-11-30T23:59:59Z".parse().unwrap();
        assert_eq!(month_of(at), "2026-11");
        assert_eq!(day_of(at), "2026-11-30");
    }

    #[test]
    fn what_a_kind_is_held_to_is_counted_in_its_own_unit() {
        let mut totals: BTreeMap<Kind, Counts> = BTreeMap::new();
        totals.insert(Kind::Speech, Counts { audio_ms: 61_999, requests: 3, ..Counts::default() });
        totals.insert(
            Kind::Large,
            Counts { input_tokens: 10, output_tokens: 5, heavy_units: 7, ..Counts::default() },
        );
        totals.insert(Kind::Medium, Counts { heavy_units: 3, ..Counts::default() });
        assert_eq!(used_in(Metric::Seconds, Kind::Speech, &totals), 61);
        assert_eq!(used_in(Metric::Units, Kind::Large, &totals), 15);
        assert_eq!(used_in(Metric::Heavy, Kind::Large, &totals), 10);
        assert_eq!(used_in(Metric::Requests, Kind::Decision, &totals), 0);
    }
}
