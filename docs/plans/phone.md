# The phone's own half: app usage, the focus guard, health data

The phone app (`docs/mobile.md`) is a remote client: the vault, Screen time
and Health live on the computer it paired with. This plan adds the three
things only the phone itself can see or do:

1. **App usage** -- which apps were in front and for how long -- sent to
   Screen time as heartbeats from a device named after the phone.
2. **The focus guard** -- Screen time's limits kept on the phone: an app out
   of time is covered by a screen that says why, as the browser extension
   does for websites.
3. **Health data** -- Health Connect on Android, HealthKit on iOS -- read
   incrementally and sent to the Health app as a source of its own.

## What the platforms allow (researched 2026-12-02)

**Android.** Usage comes from `UsageStatsManager.queryEvents` (the
`GET_USAGE_STATS` app-op, granted in Settings → Usage access); the OS keeps
about ten days of events, so the phone rebuilds foreground runs itself
(`ACTIVITY_RESUMED`/`PAUSED`/`STOPPED`, screen off, keyguard, shutdown) and
never uses the aggregate APIs, whose day buckets are not midnight-aligned.
There is no public equivalent of Digital Wellbeing's app timers, so the
guard is a `specialUse` foreground service polling the events while the
screen is on, starting a full-screen block activity over an app out of time.
A foreground service is not an exemption from Android 10's background
activity-start rule; `SYSTEM_ALERT_WINDOW` (Settings → Display over other
apps) is, so the guard needs it. On Android 15+ an APK installed from a file
must first be given "Allow restricted settings" (App info → ⋮) before usage
access and display-over-apps can be granted; an `adb install` is not
restricted. Google Fit's APIs end with 2026 and take no new projects; Health
Connect (`androidx.health.connect:connect-client` 1.1.0 -- 1.2 needs
compileSdk 37) replaces it, built into Android 14+ and a Play app on 9-13.
It reads 30 days back from the first grant (more with
`READ_HEALTH_DATA_HISTORY`), and offers per-type change tokens valid 30 days.

**iOS.** The guard is fully supported: FamilyControls (`.individual`
authorisation, iOS 16), ManagedSettings shields and DeviceActivity schedules
and thresholds, enforced by the system through a monitor extension even when
the app is not running. Apps are chosen with Apple's picker and come back as
opaque tokens that only that iPhone can use, so on an iPhone a limit covers
what was chosen *there*. Per-app usage can leave the device only through
iOS 26.4's `DeviceActivityData.activityData(filteredBy:using:)`, which needs
the `com.apple.developer.family-controls.app-and-website-usage` entitlement
and the person granting "with data access" -- for App Store and TestFlight
installs only in the EU, while development builds work everywhere "with an
Apple-provided provisioning profile". The report extension is sandboxed (no
network, no shared writes): never export from it. HealthKit reads with
anchored queries (one anchor per type, kept on the phone).

Libraries: nothing maintained enough to depend on exists for Tauri (two
immature health plugins, no usage or blocking plugins). We write one small
in-repo plugin, `crates/jatayu-phone`, and borrow patterns -- with their
notices where code is adapted -- from MIT/Apache projects: Google's
`android/health-samples` (Apache-2.0), `magrinj/expo-screen-time` (MIT),
`kingstinct/react-native-device-activity` (MIT), `awaseem/foqos` (MIT) and
`carp-dk/carp-health-flutter` (MIT). GPL blockers (TimeLimit, Curbox,
Mindful) are reference only.

## Shape

```text
 phone                                         computer
 ┌───────────────────────────────┐            ┌──────────────────────────┐
 │ ui/ (webview)                 │            │ jatayu-service           │
 │   phone_* shell commands ─┐   │            │   record_screen_time     │
 │ jatayu-app/src/phone      ◀┘  │  /v1/call  │   screen_time_collector  │
 │   sync loop, config ──────────┼──────────▶ │   connect_phone_health   │
 │      │ run_mobile_plugin      │            │   record_phone_health    │
 │ crates/jatayu-phone           │            └──────────────────────────┘
 │   android/ Kotlin  ios/ Swift │
 └───────────────────────────────┘
```

- **Only Rust talks to the computer**, over the connection the app already
  holds (`AppState::session().as_session().call(Ctx::window("phone-sync"),
  ...)`). Native code only reads and applies. No second HTTP client, no copy
  of the token or the pinned certificate outside Rust.
- **Sync runs while the app's process lives**: on start, when the app comes
  back to the front (the interface calls `phone_sync` on `visibilitychange`),
  and every 10 minutes. On Android the guard's foreground service keeps the
  process from being frozen while the app is in the background (sent there
  with Home), so with the guard on, syncing goes on there. Swiping Jatayu
  out of Recents ends the process -- Tauri exits when its activity is
  destroyed -- and Android then restarts the guard's service by itself
  (checked on the emulator: the restarted guard still blocked an app), but
  nothing syncs until the app is opened again; after a restart, the same.
  From Android 12, Android may refuse a service it restarts in the
  background its place in the foreground unless the app holds an exemption,
  such as being left out of battery optimisation; refused, the service
  stops rather than crash, until the app is opened or the phone restarts.
  A closed app sends nothing -- and loses nothing: Android keeps ten days of
  usage events, Health Connect's tokens last 30 days, HealthKit's anchors
  and iOS's activity data stay on the phone.
- **The guard runs without Rust.** Android's service and boot receiver read
  the limits the shell last handed over (kept in the plugin's own
  SharedPreferences) and count usage from the events themselves; iOS's
  monitor extension reads them from the App Group. The shell refreshes them
  on every sync.

## The computer's side (jatayu-core, jatayu-service)

### Limits that name apps

`SiteLimit` gains `apps: Vec<String>` (`#[serde(default, skip_serializing_if
= "Vec::is_empty")]`) and `sites` becomes `#[serde(default)]`. A save of the
screen-time settings in which a limit has no `apps` key keeps the apps the
stored limit with the same id had -- a client from before `apps` knows
nothing of them, and would otherwise strip every limit of its apps -- while
`"apps": []` clears them; the interface always sends `apps`. What collectors
and reads see is unchanged (no `apps` when there are none). An app is the id
the phone reports it under: an Android package (`com.instagram.android`) or
an iOS bundle id. `limits::clean_app(raw) -> Option<String>`: trimmed, an
`app:` prefix dropped, lower-cased, 1-200 characters of `[a-z0-9._-]`.
`limits::MAX_APPS = 50`. A limit may now have no sites and no apps: on an
iPhone it covers what was chosen there, which the computer never sees. The
browser extension already ignores a limit with no sites, and enforces only
`sites`; the Android guard enforces only `apps`; the iPhone enforces its own
choices. Each counts its own device's use, as each browser already does.

`defaults.rs` learns the common phone apps (names and categories): WhatsApp,
Instagram, Facebook, TikTok, YouTube, Reddit, X, Discord, Slack, Spotify,
Netflix, Gmail, Outlook, Telegram, Signal, Duolingo, Chrome, Firefox, Safari,
Mail, Messages... both their Android packages and their iOS bundle ids.
Phone browsers are browsers.

### Health from the phone

`Connector` gains `AppleHealth` and `HealthConnect`. The stale checks
(`vault/health/data.rs` `stale_sources`, `service/health/reminders.rs`
`quiet_notices`) treat them as they treat Health Auto Export.

`jatayu_core::health::connect::phone`:

```rust
pub struct PhoneHealthBatch {        // camelCase JSON
    pub platform: PhonePlatform,     // "ios" | "android"
    pub records: Vec<PhoneRecord>,   // #[serde(default)]
    pub workouts: Vec<PhoneWorkout>, // #[serde(default)]
    pub retract: Vec<PhoneRecord>,   // #[serde(default)] -- readings sent
                                     // earlier that the phone takes back
}
pub struct PhoneRecord {
    pub kind: String,     // see the two tables below
    pub start: Timestamp, // RFC 3339
    pub end: Timestamp,   // = start for an instant
    pub value: f64,
    pub unit: String,     // #[serde(default)] -- empty: the metric's own unit
    pub source: String,   // #[serde(default)] -- app or device that wrote it
    pub offset_min: i16,  // #[serde(default)] -- UTC offset at `start`
    pub meta: Option<i64>,// #[serde(default)] -- see the tables
}
pub struct PhoneWorkout {
    pub activity: String, // iOS: HKWorkoutActivityType raw value ("37");
                          // Android: an `Activity` snake_case name ("running")
    pub name: String,     // #[serde(default)]
    pub start: Timestamp, pub end: Timestamp,
    pub offset_min: i16,  // #[serde(default)]
    pub active_energy_kcal: Option<f64>, pub total_energy_kcal: Option<f64>,
    pub distance_m: Option<f64>, pub avg_hr: Option<f64>, pub max_hr: Option<f64>,
    pub indoor: Option<bool>,
    pub source: String,      // #[serde(default)]
    pub external_id: String, // #[serde(default)] -- HKWorkout uuid / HC metadata id
}
pub fn parse(batch: &PhoneHealthBatch) -> HealthBatch;
```

Every field but `kind`, `start`, `end`, `value` (records) and `activity`,
`start`, `end` (workouts) is `#[serde(default)]`. `parse` never fails: an
unknown kind or activity is counted in `HealthBatch::skipped` under its
name, a value it cannot use in `rejected`.

**Records updated on the phone.** The vault knows a reading only by its
metric, start, length and value, so a record an app changed on the phone (a
steps bucket that keeps filling, a sleep session rewritten once its stages
are worked out, a weight corrected) would arrive as a second reading beside
the first and be counted twice. So a batch can take back what it sent
before: `retract` holds readings, in the shape of `records`, that the phone
sent earlier and takes back because the record they came from changed.
Before filing the batch the vault removes from this source alone the
samples that match each one exactly -- the same metric once mapped, the
same start and length, the same value within the usual tolerance --
leaving no tombstone, so the same value sent again later is taken again.
Android keeps, for the records of the last 31 days, what it sent for each
Health Connect record id (`metadata.id`); when a change produces readings
other than those sent for that id, the old ones go in `retract` and the new
ones in `records`. The map is a file of the phone's own; a read carries only
its changes to it in the cursor, so it moves on only when `healthCommit`
does, after the computer took the batch. Heart-rate series are not tracked:
an update to one only adds samples, and keeping every sample of every series
would make the map many megabytes. The "source" the vault matches on is the
app or device name a reading was filed under (samples carry no connection
id), worked out as at filing. iOS never fills
`retract`: a HealthKit sample cannot change, only be deleted.

**iOS kinds** are HealthKit type identifiers. `value` is in `unit`, which is
HealthKit's own unit string (`count`, `count/min`, `m`, `kcal`, `%`, `ms`,
`kg`, `degC`, `mmHg`, `mg/dL`, `mL`, `g`, `mg`, `min`, `mL/(kg·min)`) --
`units::to_canonical` reads all of them. Quantity types map through
`Metric::from_apple`. Category types carry the category's raw value:

| kind | value | becomes |
|---|---|---|
| `HKCategoryTypeIdentifierSleepAnalysis` | 0 inBed, 1 asleepUnspecified, 2 awake, 3 asleepCore, 4 asleepDeep, 5 asleepREM | `sleep_stage`: InBed, Asleep, Awake, Core, Deep, Rem |
| `HKCategoryTypeIdentifierAppleStandHour` | 0 stood, 1 idle | `stand_hour` 1 for stood; idle dropped |
| `HKCategoryTypeIdentifierMindfulSession` | anything | `mindful_minutes` = the duration in minutes |
| `HKQuantityTypeIdentifierInsulinDelivery` | IU; `meta` 1 basal, 2 bolus | `insulin_basal` / `insulin_bolus` |

**Android kinds** are named here, one per value; the phone splits records
that hold several (blood pressure, nutrition) and sends each sample of a
series record (heart rate) as an instant. Units are as listed.

| kind | unit | becomes |
|---|---|---|
| `Steps` | count | steps |
| `Distance` | m | walking_running_distance |
| `DistanceCycling` | m | cycling_distance |
| `DistanceSwimming` | m | swimming_distance |
| `ActiveCaloriesBurned` | kcal | active_energy |
| `BasalMetabolicRate` | kcal/day, sent as a sample covering the reading's local day | basal_energy |
| `FloorsClimbed` | count | flights_climbed |
| `HeartRate` | count/min (instant per sample) | heart_rate |
| `RestingHeartRate` | count/min | resting_heart_rate |
| `Vo2Max` | mL/kg/min | vo2_max |
| `RespiratoryRate` | count/min | respiratory_rate |
| `OxygenSaturation` | % (0-100) | oxygen_saturation |
| `Weight` | kg | weight |
| `Height` | m | height |
| `BodyFat` | % (0-100) | body_fat |
| `LeanBodyMass` | kg | lean_body_mass |
| `BodyTemperature` | degC | body_temperature |
| `BloodPressureSystolic`, `BloodPressureDiastolic` | mmHg | blood_pressure_* |
| `BloodGlucose` | mg/dL | blood_glucose |
| `Hydration` | mL | water |
| `NutritionEnergy` | kcal | dietary_energy |
| `NutritionProtein`, `NutritionCarbs`, `NutritionFat`, `NutritionFiber`, `NutritionSugar` | g | dietary_* |
| `NutritionSodium`, `NutritionCaffeine` | mg | dietary_sodium, dietary_caffeine |
| `SleepStage` | Health Connect stage: 0 unknown, 1 awake, 2 sleeping, 3 out of bed, 4 light, 5 deep, 6 REM, 7 awake in bed | sleep_stage: Asleep, Awake, Asleep, Awake, Core, Deep, Rem, Awake |
| `MindfulnessSession` | min | mindful_minutes |
| `HeartRateVariabilityRmssd` | ms | skipped: RMSSD is not the SDNN `heart_rate_variability` measures |
| `TotalCaloriesBurned` | kcal | skipped: basal + active are read on their own |

A sleep session with no stages is sent as one `SleepStage` record of value 2.
Android does not read `MindfulnessSession` (its feature flag cannot be
checked in 1.1.0), `HeartRateVariabilityRmssd` or `TotalCaloriesBurned`.

Health Connect has no distance type for a ride or a swim: apps write them as
a `DistanceRecord` over the session. So the phone looks for an
`ExerciseSessionRecord` from the same app that overlaps the distance: biking
or stationary biking makes it `DistanceCycling`, pool or open-water
swimming `DistanceSwimming`; another session not on foot (rowing,
paddling, skiing, snowboarding, skating, ice skating, surfing, wheelchair)
leaves the distance out; anything else, or no session, is `Distance`.

`BasalMetabolicRate` is a rate at a moment; the phone sends each reading as
a sample covering its local day, in kcal, keeping the latest per source per
day. Across syncs too: the day's reading is kept under the id
`bmr:<origin package>:<local day>` in the map of what was sent, so a later
reading for the same day takes the earlier one back (`retract`) rather than
adding a second day's worth. Steps the phone counted itself (origin
`android` or `com.android.healthconnect.phone.*`) are filed under the
phone's model name, so the vault's source ranking puts a watch ahead of
them.

**iOS workout activities** (HKWorkoutActivityType raw values) map to
`Activity`: 52 walking, 37 running, 13 cycling, 46 swimming, 24 hiking,
35 rowing, 16 elliptical, 44 and 68 stair climbing, 50 strength training,
20 functional training, 59 core training, 63 HIIT, 57 yoga, 66 pilates,
14/77/78 dance, 28 martial arts, 48 tennis, 41 soccer, 6 basketball,
21 golf, 80 cooldown, 29 mindfulness; anything else `Other` with `name`
(or "Workout").

### Commands

| command | scope | what |
|---|---|---|
| `connect_phone_health {connector, name}` | Health | The phone binds a source to itself: only a `Caller::Device` that is not an MCP token; finds the source with this connector whose `token_id` is the caller's id -- resuming it if it was paused, as turning Health off on the phone leaves it -- or creates one and binds it. Answers the `HealthSource`. A phone can bind only itself, so the reason `set_health_source_token` is operator-only does not apply. |
| `record_phone_health {sourceId, batch}` | HealthIngest | `bound()` as `record_health_push`, the source must be `AppleHealth` or `HealthConnect`, then `phone::parse`, `retract` removed, and `ingest_health(source, batch, None)`. At most 50,000 entries a call (`TOO_LARGE` beyond). A paused source answers `invalid`, "This phone's Health source is paused on the computer". Answers `HealthIngestReport`; an empty batch is taken too, and tells the computer the phone is still sending. In `IDLE`: health arriving from a watch overnight is not somebody at the vault. |

`screen_time_collector` joins `IDLE` too: it is a collector's poll. And
`record_screen_time` from a paired device (`IDLE_FROM_DEVICES`) does not
defer the key's timeout either: a phone's heartbeats arrive from its sync,
about use of the phone, perhaps hours old. This computer's own collector,
sending while somebody uses it, still does.

A workout edited where it was recorded comes back with other times (or
another kind) under the same external id: the vault finds the source's
workout of that id, from two days either side, and updates it under its new
key rather than filing a second one -- unless a person deleted it here.

The computer's "No health data from your phone" notice is said once a day
for Health Auto Export, but once per quiet spell for the phone app: a phone
paired again, or with Jatayu taken off it, leaves a source that will never
hear from it again, and Today keeps listing it until it sends, or is paused
or deleted.

## The phone's side

### The plugin (`crates/jatayu-phone`)

`tauri-plugin-jatayu-phone` (`links`), plugin name `jatayu-phone`, Kotlin
package `app.jatayu.phone` (class `PhonePlugin`), Swift `init_plugin_jatayu_phone`
(class `PhonePlugin`). No JavaScript calls it; the shell calls it from Rust
(`jatayu_phone::PhoneExt`). The native commands, all answering JSON in the
shapes of `src/lib.rs`:

| command | args | answers |
|---|---|---|
| `status` | -- | `NativeStatus` |
| `request` | `{kind: Permission}` | `NativeStatus`, once the person is back |
| `usageSince` | `{sinceMs, fromMs}` (`fromMs` a number or null) | `{runs: [{app, name, startMs, endMs}], nowMs, openFromMs}` |
| `setGuard` | `{enabled, limits: SiteLimit[]}` | `NativeStatus` |
| `pickApps` | `{limitId, name}` | `NativeStatus` (iOS; Android rejects `unsupported`) |
| `healthRead` | -- | `{batch: PhoneHealthBatch, cursor, more}` |
| `healthCommit` | `{cursor}` | `{}` |
| `healthReset` | -- | `{}` |

A rejection whose code is `unsupported` becomes `Error::Unsupported`.

`NativeStatus.healthPermitted` is, on Android, any of the read permissions
granted (`healthRead` reads whichever are); on iOS, Health asked at least
once on this phone -- a flag kept after `requestAuthorization` succeeds and
cleared by `healthReset` -- or nothing left to ask
(`getRequestStatusForAuthorization` answering `.unnecessary`). Sentences
about Health alone go in `healthNote` (Health Connect missing or needing an
update; on an iPhone asked before whose status is `.shouldRequest`, "Apple
Health has new kinds of data Jatayu can read: choose what it may read",
which does not stop a sync); `note` is for the rest, usage and the guard.

**Usage** (`usageSince`): runs of apps in front since `sinceMs`, rebuilt
from the events read from `max(now - 10 days, min(sinceMs - 1 h, fromMs))`
(a missing `fromMs` is no bound), so that a run already open at `sinceMs`
comes back whole; a run still open ends now, and `openFromMs` is the
earliest start of such a run, or null. The shell hands that back as the
next read's `fromMs`: an app in front for two hours, read every ten
minutes, is still seen to have started, where an hour's look back alone
would lose all but its first hour. Never the launcher(s), System UI, the
keyboard, the permission controller or the installer. `name` is the label
the launcher shows.

iOS knows how long each app was used in an hour, not when, so it reads the
hourly segments of `DeviceActivityData` that are over (none whose end is
after now), from `sinceMs` rounded down to the hour and no more than 28
days back. Each hour's apps are laid end to end in bundle-id order, the
first from the top of the hour and each next from where the one before
ended, the last cut at the hour's end, so one device never seems to use two
apps at once -- Screen time would keep one of them -- and an hour's total is
the sum of its apps. `nowMs` is the start of the current hour, where the
shell's cursor then stops, so every finished hour is sent once, always the
same. iOS ignores `fromMs` and answers `openFromMs` null.

**Guard, Android**: `setGuard` keeps the config in SharedPreferences and
starts or stops `GuardService` (`specialUse`, ongoing low-importance
notification "Focus guard is on"); `BootReceiver` restarts it. While the
screen is on the service looks once a second at which app is in front and,
for the limits covering it, works out what `extensions/browser/limits.js`
`status` would say, from today's usage of the limit's apps rebuilt from the
events, and the session state kept beside the config. Out of time, it starts
`BlockActivity` over the app: what is limited, why ("30 minutes a day, used
up"; "Not between 22:00 and 07:00"), when it opens again, a "Start a
15-minute session" button when sessions allow one, and "Close", which goes
home. Without display-over-apps it posts a notification instead.

The service also: falls back to a notification when Android silently
refuses the block screen; reads the past hour on the first look after the
screen comes on, to find an app already in front, and the past day once if
that finds nothing with the screen on (after Android restarted the service,
the app in front may have been there longer); counts a covered app's run
that was open at its last look from where the run began, so an app in front
since before 21:00 still has its time after midnight counted; keeps one
app's screens as one run (a pause followed within two seconds by the same
app resuming); runs only when usage access is granted -- it watches the
app-op and stops when access goes -- so its notice never shows while it is
blind; stops, rather than crash, when Android will not let it into the
foreground; and is restarted by the plugin when the app comes to the front
after a force-stop. It never covers Settings, the dialer and call screens,
the emergency screens, the launchers, the keyboard, System UI, the
permission controllers and installers, or Jatayu itself, whatever a limit
says (`UsageReader.neverCovered`).

**Guard, iOS**: `pickApps` shows Apple's `FamilyActivityPicker` for one
limit and keeps the selection in the App Group (`group.app.jatayu.Jatayu`).
`setGuard` writes the limits there and plans one DeviceActivity activity per
limit with a selection (at most 20, the system's cap): its window (or the
whole day, 00:00 to 23:59:59) repeating daily, with a threshold event at
`dailyMinutes`. The monitor extension (`JatayuMonitor`) shields the selection
on the event, or at the interval's start when `dailyMinutes` is 0, if today is
one of the limit's days, and clears it when a window ends; a whole-day limit
keeps its shield across midnight, and the next interval's start settles the
new day (lifting yesterday's used-up budget, keeping an outright block). Sessions are not
enforced on an iPhone. An activity whose limit, window, days and selection
are unchanged is left alone; from iOS 17.4 the budget event counts use from
the start of the interval (`includesPastActivity`), before that only from
when monitoring started. `JatayuShield` draws the shield ("Time's up" and the
limit's name); `JatayuShieldAction` closes the app.

Whether Health may be read is told differently on each side. Android says
which types were granted, and `healthPermitted` is any of them. HealthKit
never says what may be read, only whether asking again would show anything:
`healthPermitted` is that this phone asked at least once (a flag kept after
the request, cleared by `healthReset` and learnt again from the system), and
when Apple Health has kinds of data the app has not asked for yet,
`healthNote` says to choose what it may read -- without stopping the sync of
what was allowed.

**Health**: Android reads with a change token per record type (taken before
the first read), backfilling 30 days on the first read with paged
`readRecords`; iOS with one `HKAnchoredObjectQuery` anchor per type, the
first read limited to 30 days. A read stops once it holds about 5,000
records (`more` when there is more), but a page of Health Connect's records
is never cut, and one heart-rate record is a series whose every sample is a
record here, so a read can hold many more; the shell sends a read in calls
of at most 20,000 entries. The cursor (tokens or anchors, serialised, and
on Android what was sent for each record) is committed only after the
computer took every call; a read that is not committed is read again.

### The shell (`crates/jatayu-app/src/phone`)

`PhoneConfig`, `phone.json` in the app's config directory:

```json
{ "usage": false, "guard": false, "health": false,
  "device": "",              // Screen time's device name; empty: device_name()
  "usageCursorMs": 0,        // where the next usage read starts
  "usageOpenFromMs": null,   // the last read's openFromMs, the next's fromMs
  "usageClipMs": 0,          // after a rename: runs start no earlier
  "healthSource": null,      // the bound source's id on the computer
  "healthHeardAt": null,     // when the computer last took a health batch
  "healthPaused": false,     // the computer refused the last batch: source paused there
  "server": "",              // which paired computer the above belongs to
  "last": { "usage": {"at": null, "error": ""}, "guard": {...}, "health": {...} } }
```

Pairing with a different computer resets the cursors, the clip, the health
source, `healthHeardAt` and `healthPaused`, and turns app usage and Health
off, saying why: the person agreed to send them to the vault they were
turned on for, and a new pairing -- another computer, or another person's
vault on a shared server -- is somewhere else until they say so. The guard
stays on: it sends nothing, and takes the new vault's limits. A new Health source is kept only once
`healthReset` worked for it: kept first and the reset failing, the next sync
would send on from where the old source's reading had got to, and the new
one would never get what came before.

The sync (`phone::sync`), run at most one at a time:

1. Usage on: `usage_since(cursor or now - 7 days, usageOpenFromMs)`, runs
   started no earlier than `usageClipMs`, split into pieces of at most 6
   hours and dropped under a second, sent with `record_screen_time {device,
   collector: "android" | "ios", beats}` in batches of at most 2,000. Only
   when every batch was taken does the cursor move to `nowMs`, and
   `usageOpenFromMs` to `openFromMs` with it, and the clip end. Renaming the
   phone sets the clip to the cursor: every read overlaps the one before,
   and the overlap sent again under the new name would be counted under
   both, since Screen time never compares one device's time with another's.
2. Guard on: `screen_time_collector` for the limits, handed over with
   `set_guard`; off: `set_guard {enabled: false}`. A computer from before
   limits answers with no `limits` at all, and then the guard is left with
   what it has -- an empty list would make an iPhone forget every app chosen
   for a limit -- and the step says to update Jatayu there. The switch is read again,
   and the native side told, under a lock that turning the guard off holds
   too, so a sync that read it on cannot start the guard again after it was
   turned off.
3. Health on: while `healthPaused` (the computer refused the last batch
   because the source is paused there) the timer's syncs read nothing, and
   the step says "Paused on the computer: resume it in Health → Sources to
   send again" -- reading a batch only to have it refused would cost a read
   and an upload every ten minutes. A sync somebody asked for (Sync now,
   coming back to the app, turning Health on) clears it and tries again,
   which is how a source resumed on the computer is noticed. The computer
   is not asked first on every sync: any read but the ingest counts as
   somebody at the vault there, and would keep it from ever locking. Then,
   until `more` is false (at most 20 rounds): `health_read`,
   `record_phone_health` in calls of at most 20,000 entries (readings taken
   back first), and `health_commit` once every call was taken. Each round
   first checks that Health is still on and the source still this one, so
   Stop sending stops an upload under way. A sync whose reads were all
   empty sends one empty batch, at most every 6 hours (`healthHeardAt`), so
   the computer's "No health data from your phone" is not said of a phone
   that syncs with nothing new. When the computer answers that the source is gone (`not_found`) or bound to another device
   (`forbidden`), somebody deleted it there on purpose: the phone turns
   Health off and says so, rather than quietly binding a new source.
   Turning it on again binds a new one and reads from the start.

Errors are kept per feature in `last` for the settings page, never raised.
Calls go out as `Ctx::window("phone-sync")`, so the phone's own Screen time
and Health pages reload after a sync. A sync asked for while one runs waits
for one that *began* after it was asked, so turning a feature on and then
syncing never joins a sync that read the old settings. `set_guard` is called
on every sync, so both native sides treat an unchanged config as nothing to
do -- on iOS that matters: monitoring an activity again restarts its count.

Shell commands (mobile only; `PHONE_COMMANDS` in `build.rs`, granted in
`capabilities/default.json`, listed in `PHONE_SHELL_COMMANDS` in `api.ts`):

| command | args | answers |
|---|---|---|
| `phone_status` | -- | `PhoneStatus` |
| `phone_enable` | `{feature: 'usage'\|'guard'\|'health', on}` | `PhoneStatus`; turning health on calls `connect_phone_health` (which resumes a paused source) and clears the last error; turning it off by hand clears it too, and pauses the source on the computer with `save_health_source {source: {..., paused: true}}` -- best effort, never failing the command |
| `phone_permission` | `{kind: Permission}` | `PhoneStatus` |
| `phone_sync` | -- | `PhoneStatus`, after a sync |
| `phone_pick_apps` | `{limitId, name}` | `PhoneStatus` |
| `phone_set_device` | `{device}` | `PhoneStatus`; empty or blank is the phone's own name again (stored as `""`) |

```ts
interface PhoneFeature { enabled: boolean; available: boolean; permitted: boolean;
  lastAt?: string; lastError?: string }
interface PhoneStatus {
  platform: 'android' | 'ios'
  device: string                 // the name this phone's usage is filed under
  usage: PhoneFeature
  guard: PhoneFeature & { missing: PhonePermission[]; running: boolean; limits: number;
                          picked: Record<string, string> }
  health: PhoneFeature & { sourceId?: string
                           note?: string }  // what the phone says of Health
  note?: string                  // the rest: usage, the guard, the native side
}
type PhonePermission = 'usageAccess' | 'overlay' | 'notifications' | 'battery'
                     | 'familyControls' | 'health'
```

### The interface

- **Screen time → settings** on a phone: "This phone" -- record its app
  usage (and under which name), the focus guard with what it still needs
  (each a button to the system's page), sync now, and the last sync. Replaces
  "This device doesn't record screen time" on a phone.
- **Limits editor**: an "Apps" field beside "Websites" -- chosen from the
  apps Screen time has seen, or typed. On an iPhone each limit has "Choose
  on this iPhone…" with what was chosen.
- **Health → Sources** on a phone: "Connect Apple Health" / "Connect Health
  Connect", which asks for access, binds the source and syncs; the source's
  card shows the last sync and "Sync now".
- The app calls `phone_sync` when it comes back to the front.

## Deliberately not here

- **Uploading from a closed app.** It would need a second HTTP client with
  the token and pinned certificate outside Rust, in Kotlin and Swift. The
  stores above cover a week or more without it.
- **Websites on a phone.** Android cannot see a browser's address without an
  accessibility service reading the screen; the browser extension counts
  them on the computer.
- **Sessions on an iPhone**, and iOS usage without the data-access grant
  (the only other way, a ladder of threshold events, gives estimates for
  chosen apps only).
- **Deleting what the phone deleted.** The vault keeps no per-sample ids;
  as with Health Auto Export, a reading deleted on the phone stays until
  deleted here. (A record *changed* on Android is taken back and sent
  again, see `retract`; a deletion is not.)
- **Heart-rate variability from Android**: RMSSD, not the SDNN the metric
  is.
