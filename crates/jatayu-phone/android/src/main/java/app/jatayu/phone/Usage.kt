package app.jatayu.phone

import android.app.AppOpsManager
import android.app.KeyguardManager
import android.app.usage.UsageEvents
import android.app.usage.UsageStatsManager
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import android.os.PowerManager
import android.os.Process
import android.provider.Settings
import android.telecom.TelecomManager
import java.util.Locale

/** One event from `UsageStatsManager.queryEvents`, as plain values. */
data class UsageEvent(
  /** Milliseconds since the epoch. */
  val time: Long,
  /** `UsageEvents.Event`'s type; the ones that matter are in [Usage]. */
  val type: Int,
  /** The package, or "" for events that belong to no app (screen, boot). */
  val app: String,
  /** The activity's class, or "". */
  val activity: String,
)

/** One unbroken stretch of one app in front, `start` to `end`, in ms. */
data class Run(val app: String, val start: Long, val end: Long)

/** A stretch of time, `start` inclusive to `end` exclusive, in ms. */
data class Span(val start: Long, val end: Long)

/**
 * What [Usage.read] rebuilt: the runs, and the runs still open when the
 * events ran out, by app, as when each began. Those are what the next read
 * has to reach back to: a run is only rebuilt from the event that started
 * it, and an app that uses one activity (most video apps and games) reports
 * nothing else until the run ends, however long it lasts.
 */
data class UsageRuns(val runs: List<Run>, val open: Map<String, Long>) {
  /** When the earliest open run of an app that `counts` began; null when none is open. */
  fun openFrom(counts: (String) -> Boolean = { true }): Long? =
    open.filterKeys(counts).values.minOrNull()
}

/**
 * Which apps were in front and when, rebuilt from the events Android keeps
 * -- the pure part, with no Android types in it, so that it can be tested on
 * the JVM.
 *
 * Android offers totals too (`queryUsageStats` and friends), but their day
 * buckets are not midnight-aligned and they merge overlapping buckets, so a
 * day's figure leaks yesterday's time or misses part of today. The events are
 * exact, and Android keeps about ten days of them; so the phone rebuilds the
 * runs itself, as Digital Wellbeing's own meter does.
 *
 * The rules (docs/plans/phone.md, "Usage", and the research behind it):
 *
 * - **Per activity.** An app is in front while at least one of its activities
 *   is resumed. Activities are tracked by class, because moving between two
 *   screens of one app reports `PAUSED(A)`, `RESUMED(B)`, then a late
 *   `STOPPED(A)`: counted by app alone, that late stop would end the run.
 * - **Foreground, not visible.** A run ends at `ACTIVITY_PAUSED` -- the time
 *   the person was using the app, which is what screen time means -- not at
 *   `ACTIVITY_STOPPED`, which also counts an app left visible behind a
 *   dialog or in picture-in-picture. Stops are therefore ignored. An
 *   activity destroyed while still resumed (`ACTIVITY_DESTROYED` with no
 *   pause before it, as when its app dies) ends there too; one destroyed
 *   after its pause, the usual way, changes nothing.
 * - **One app, one run.** The pause between two screens of the same app is a
 *   few milliseconds; so a pause holds its run open for up to
 *   [SAME_RUN_GAP_MS], and if the same app resumes in that time, before any
 *   other app comes forward, the run goes on. Otherwise it ended where it
 *   paused.
 * - **Screen off, lock, shutdown** (`SCREEN_NON_INTERACTIVE`,
 *   `KEYGUARD_SHOWN`, `DEVICE_SHUTDOWN`) end every run there and then, and
 *   forget what was resumed: the system pauses everything as the screen goes
 *   off, and resumes the app in front again as it comes back, which starts a
 *   new run.
 * - **Startup** (`DEVICE_STARTUP`) drops every run still open without
 *   counting it: the phone went off without saying when (a flat battery, a
 *   crash), and inventing an end would invent time.
 * - **Several at once.** In split screen two apps are resumed together; each
 *   has its own run, and they overlap.
 * - **Still open at the end.** A run still going when the events run out
 *   ends now -- but only if the screen is on and unlocked now. Otherwise its
 *   end was never reported, and it is dropped rather than guessed. Either
 *   way it is in [UsageRuns.open], so that whoever reads again starts early
 *   enough to see it begin ([readFrom]): read only from a fixed while back,
 *   a two-hour film would stop being seen an hour in.
 */
object Usage {
  const val ACTIVITY_RESUMED = 1
  const val ACTIVITY_PAUSED = 2
  const val SCREEN_INTERACTIVE = 15
  const val SCREEN_NON_INTERACTIVE = 16
  const val KEYGUARD_SHOWN = 17
  const val KEYGUARD_HIDDEN = 18
  const val ACTIVITY_STOPPED = 23
  const val ACTIVITY_DESTROYED = 24
  const val DEVICE_SHUTDOWN = 26
  const val DEVICE_STARTUP = 27

  /** The event types worth reading; everything else is ignored. */
  val TYPES: Set<Int> = setOf(
    ACTIVITY_RESUMED, ACTIVITY_PAUSED, ACTIVITY_DESTROYED,
    SCREEN_INTERACTIVE, SCREEN_NON_INTERACTIVE, KEYGUARD_SHOWN, KEYGUARD_HIDDEN,
    DEVICE_SHUTDOWN, DEVICE_STARTUP,
  )

  /**
   * How long a paused app's run waits for one of its own activities to
   * resume and carry on. Long enough for any screen change inside an app,
   * short enough that a phone turned off and on again (on Android 8, where
   * there are no screen events to end the run) is two runs, not one.
   */
  const val SAME_RUN_GAP_MS = 2_000L

  /** About how long Android keeps the events: no read reaches further back than this. */
  const val EVENTS_KEPT_MS = 10 * 24 * 60 * 60 * 1000L

  /**
   * Where a read of the events starts: from `base`, or from `carried` -- when
   * the earliest run still open at the last read began -- if that is earlier,
   * but never before the events Android keeps.
   */
  fun readFrom(base: Long, carried: Long?, now: Long): Long =
    maxOf(minOf(base, carried ?: Long.MAX_VALUE), now - EVENTS_KEPT_MS, 0L)

  /** What [replay] leaves behind: the finished runs, and what is still open. */
  private class Replay {
    val runs = ArrayList<Run>()
    /** Apps whose run is open: when it started. */
    val start = LinkedHashMap<String, Long>()
    /** Apps whose last activity paused: when. Their runs are in [start]. */
    val paused = LinkedHashMap<String, Long>()
    /** Resumed activities, by app. */
    val resumed = HashMap<String, MutableSet<String>>()
    var interactive = true
    var locked = false

    fun finish(app: String, end: Long) {
      val from = start.remove(app) ?: return
      paused.remove(app)
      resumed.remove(app)
      if (end > from) runs.add(Run(app, from, end))
    }

    /** Runs that paused and were not taken up again end where they paused. */
    fun settle(keep: (String, Long) -> Boolean) {
      for ((app, at) in paused.entries.toList()) {
        if (!keep(app, at)) finish(app, at)
      }
    }

    fun endAll(at: Long) {
      settle { _, _ -> false }
      for (app in start.keys.toList()) finish(app, at)
      resumed.clear()
    }
  }

  private fun replay(events: List<UsageEvent>): Replay {
    val r = Replay()
    for (e in events.sortedBy { it.time }) {
      r.settle { _, at -> e.time - at <= SAME_RUN_GAP_MS }
      when (e.type) {
        ACTIVITY_RESUMED -> {
          if (e.app.isEmpty()) continue
          // Another app coming forward ends any run that was only waiting
          // to see whether its own app came back.
          r.settle { app, _ -> app == e.app }
          r.resumed.getOrPut(e.app) { HashSet() }.add(e.activity)
          if (r.paused.remove(e.app) == null && e.app !in r.start) r.start[e.app] = e.time
          // An activity resumes only where somebody can see it.
          r.interactive = true
          r.locked = false
        }
        ACTIVITY_PAUSED, ACTIVITY_DESTROYED -> {
          val set = r.resumed[e.app] ?: continue
          set.remove(e.activity)
          if (set.isEmpty()) {
            r.resumed.remove(e.app)
            if (e.app in r.start) r.paused[e.app] = e.time
          }
        }
        SCREEN_NON_INTERACTIVE -> {
          r.endAll(e.time)
          r.interactive = false
        }
        KEYGUARD_SHOWN -> {
          r.endAll(e.time)
          r.locked = true
        }
        DEVICE_SHUTDOWN -> {
          r.endAll(e.time)
          r.interactive = false
        }
        SCREEN_INTERACTIVE -> r.interactive = true
        KEYGUARD_HIDDEN -> r.locked = false
        DEVICE_STARTUP -> {
          r.start.clear()
          r.paused.clear()
          r.resumed.clear()
          r.interactive = true
          r.locked = false
        }
      }
    }
    return r
  }

  /**
   * The runs in `events`, oldest first. `now` is when the events were read;
   * `screenOnNow` whether the screen is on and unlocked at that moment, which
   * decides whether a run still open ends now or is dropped (see [Usage]).
   */
  fun runs(events: List<UsageEvent>, now: Long, screenOnNow: Boolean): List<Run> =
    read(events, now, screenOnNow).runs

  /** [runs], and the runs that were still open when the events ran out ([UsageRuns.open]). */
  fun read(events: List<UsageEvent>, now: Long, screenOnNow: Boolean): UsageRuns {
    val r = replay(events)
    r.settle { _, _ -> false }
    val open = LinkedHashMap(r.start)
    if (screenOnNow && r.interactive && !r.locked) {
      for (app in r.start.keys.toList()) r.finish(app, maxOf(now, r.start.getValue(app)))
    }
    return UsageRuns(r.runs.sortedWith(compareBy({ it.start }, { it.end }, { it.app })), open)
  }

  /**
   * The apps in front when the events end, the one that came forward last
   * first. Empty when nothing is: the screen went off, or the person is on a
   * screen that reports no activity.
   */
  fun inFront(events: List<UsageEvent>): List<String> {
    val r = replay(events)
    if (!r.interactive || r.locked) return emptyList()
    return r.start.entries
      .filter { it.key !in r.paused }
      .sortedByDescending { it.value }
      .map { it.key }
  }

  /** `spans` as a sorted list that does not overlap: touching ones joined. */
  fun union(spans: List<Span>): List<Span> {
    val out = ArrayList<Span>()
    for (s in spans.filter { it.end > it.start }.sortedBy { it.start }) {
      val last = out.lastOrNull()
      if (last != null && s.start <= last.end) {
        if (s.end > last.end) out[out.size - 1] = Span(last.start, s.end)
      } else {
        out.add(s)
      }
    }
    return out
  }

  /** The time that is in both `a` and `b`. */
  fun intersect(a: List<Span>, b: List<Span>): List<Span> {
    val x = union(a)
    val y = union(b)
    val out = ArrayList<Span>()
    var i = 0
    var j = 0
    while (i < x.size && j < y.size) {
      val start = maxOf(x[i].start, y[j].start)
      val end = minOf(x[i].end, y[j].end)
      if (end > start) out.add(Span(start, end))
      if (x[i].end < y[j].end) i++ else j++
    }
    return out
  }

  private fun seconds(spans: List<Span>): Double = spans.sumOf { it.end - it.start } / 1000.0

  private fun key(app: String): String = app.lowercase(Locale.ROOT)

  /**
   * Seconds each app was in front within `within`, by app (as the runs name
   * it). What a day's usage of each app is, given the day as `within`.
   */
  fun secondsPerApp(runs: List<Run>, within: List<Span>): Map<String, Double> =
    runs.groupBy { it.app }.mapValues { (_, list) ->
      seconds(intersect(list.map { Span(it.start, it.end) }, within))
    }

  /**
   * Seconds any of `apps` (lower case, as a limit names them) was in front
   * within `within` -- the time a limit has used. Two of its apps side by
   * side in split screen are counted once: it is the limit's time, not the
   * apps'.
   */
  fun secondsCovering(runs: List<Run>, apps: Set<String>, within: List<Span>): Double {
    val mine = runs.filter { key(it.app) in apps }.map { Span(it.start, it.end) }
    return seconds(intersect(mine, within))
  }
}

/**
 * Reads [Usage]'s events from Android, and says which apps are not
 * somebody's use of the phone.
 */
class UsageReader(context: Context) {
  private val context: Context = context.applicationContext
  private val labels = AppLabels(this.context)

  /** Settings → Usage access is on for this app. */
  fun hasAccess(): Boolean {
    val ops = context.getSystemService(Context.APP_OPS_SERVICE) as AppOpsManager
    val mode = if (Build.VERSION.SDK_INT >= 29) {
      ops.unsafeCheckOpNoThrow(AppOpsManager.OPSTR_GET_USAGE_STATS, Process.myUid(), context.packageName)
    } else {
      @Suppress("DEPRECATION")
      ops.checkOpNoThrow(AppOpsManager.OPSTR_GET_USAGE_STATS, Process.myUid(), context.packageName)
    }
    return if (mode == AppOpsManager.MODE_DEFAULT) {
      context.checkCallingOrSelfPermission(android.Manifest.permission.PACKAGE_USAGE_STATS) ==
        PackageManager.PERMISSION_GRANTED
    } else {
      mode == AppOpsManager.MODE_ALLOWED
    }
  }

  /** The screen is on and unlocked: somebody can be using an app. */
  fun screenOn(): Boolean {
    val power = context.getSystemService(Context.POWER_SERVICE) as PowerManager
    val keyguard = context.getSystemService(Context.KEYGUARD_SERVICE) as KeyguardManager
    return power.isInteractive && !keyguard.isKeyguardLocked
  }

  /**
   * The events from `from` up to `to`, the ones [Usage] reads. Empty without
   * usage access, and while the phone has not been unlocked since it
   * started (Android answers nothing then).
   */
  fun events(from: Long, to: Long): List<UsageEvent> {
    if (to <= from) return emptyList()
    val manager = context.getSystemService(Context.USAGE_STATS_SERVICE) as UsageStatsManager
    val events = manager.queryEvents(from, to) ?: return emptyList()
    val out = ArrayList<UsageEvent>()
    val e = UsageEvents.Event()
    while (events.hasNextEvent()) {
      if (!events.getNextEvent(e)) break
      if (e.eventType !in Usage.TYPES) continue
      out.add(UsageEvent(e.timeStamp, e.eventType, e.packageName ?: "", e.className ?: ""))
    }
    return out
  }

  /** The runs between `from` and `to`, and those still open at `to` ([Usage.read]). */
  fun read(from: Long, to: Long, screenOnNow: Boolean = screenOn()): UsageRuns =
    Usage.read(events(from, to), to, screenOnNow)

  /** The name the launcher shows for `app`, or the package when unknown. */
  fun label(app: String): String = labels.label(app)

  /**
   * Apps whose time is not somebody using an app, left out of what is sent
   * to Screen time: this app itself (its time is the computer's to count),
   * every launcher, System UI, the keyboard, the permission controller and
   * the installer.
   */
  fun notCounted(): Set<String> {
    val out = HashSet<String>()
    out.add(context.packageName)
    out.addAll(launchers())
    keyboard()?.let { out.add(it) }
    out.addAll(SYSTEM)
    return out
  }

  /**
   * Apps the guard never covers, whatever a limit says: everything in
   * [notCounted], and Settings (covering it could lock the person out of
   * turning the guard off), the phone's dialer and call screens (a call must
   * always get through), the emergency screens and Android's own dialogs.
   */
  fun neverCovered(): Set<String> {
    val out = HashSet(notCounted())
    out.addAll(NEVER_COVERED)
    defaultDialer()?.let { out.add(it) }
    return out
  }

  private fun launchers(): List<String> {
    val pm = context.packageManager
    val home = Intent(Intent.ACTION_MAIN).addCategory(Intent.CATEGORY_HOME)
    val found = if (Build.VERSION.SDK_INT >= 33) {
      pm.queryIntentActivities(
        home,
        PackageManager.ResolveInfoFlags.of(PackageManager.MATCH_DEFAULT_ONLY.toLong()),
      )
    } else {
      @Suppress("DEPRECATION")
      pm.queryIntentActivities(home, PackageManager.MATCH_DEFAULT_ONLY)
    }
    return found.mapNotNull { it.activityInfo?.packageName }
  }

  private fun keyboard(): String? {
    val id = Settings.Secure.getString(context.contentResolver, Settings.Secure.DEFAULT_INPUT_METHOD)
      ?: return null
    return ComponentName.unflattenFromString(id)?.packageName
  }

  private fun defaultDialer(): String? = try {
    (context.getSystemService(Context.TELECOM_SERVICE) as? TelecomManager)?.defaultDialerPackage
  } catch (e: SecurityException) {
    null
  }

  companion object {
    /** System UI, the permission controllers and the package installers. */
    private val SYSTEM = setOf(
      "com.android.systemui",
      "com.android.permissioncontroller",
      "com.google.android.permissioncontroller",
      "com.android.packageinstaller",
      "com.google.android.packageinstaller",
    )

    private val NEVER_COVERED = setOf(
      "android",
      "com.android.settings",
      "com.android.phone",
      "com.android.server.telecom",
      "com.android.dialer",
      "com.google.android.dialer",
      "com.android.incallui",
      "com.android.emergency",
      "com.google.android.apps.safetyhub",
      "com.samsung.android.dialer",
      "com.samsung.android.incallui",
    )
  }
}
