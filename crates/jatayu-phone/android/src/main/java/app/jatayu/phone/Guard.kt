package app.jatayu.phone

import android.content.Context
import java.time.ZoneId

/** A limit that says the app in front may not be used now, and why. */
data class Verdict(val app: String, val limit: AppLimit, val status: LimitStatus, val usedSecs: Double)

/**
 * The focus guard's reckoning, shared by [GuardService] (which asks once a
 * second while the screen is on) and [BlockActivity] (which asks when it is
 * shown, and to start a session): which app is in front, how long each
 * limit's apps have been used today while it was in force, and what each
 * limit covering an app says now -- what `extensions/browser/limits.js`
 * would say for a website, worked out the same way ([Limits]).
 *
 * Not thread-safe: each user keeps its own, on one thread.
 */
class GuardEngine(context: Context) {
  private val context: Context = context.applicationContext
  private val store = GuardStore(this.context)
  private val reader = UsageReader(this.context)

  private var limits: List<AppLimit> = store.enforced()

  /** The app last seen in front, kept between looks that saw no change. */
  private var front: String? = null

  /** The look a day back has been taken since the screen came on ([frontApp]). */
  private var lookedFar = false

  /** Today's usage by limit id, as worked out at [usageAt] with [usageFront] in front. */
  private var usage: Map<String, Double> = emptyMap()
  private var usageAt = 0L
  private var usageDay = 0L
  private var usageFront: String? = null

  /**
   * When the earliest run of a covered app that was still open at the last
   * [measure] began, or null: the next measure reads from there if that is
   * before its usual start, so that an app in front since before 21:00 is
   * still seen at midnight and its time after midnight counts.
   */
  private var openFrom: Long? = null

  private var never: Set<String> = emptySet()
  private var neverAt = 0L

  /** Read the limits again: the store changed. */
  fun reload() {
    limits = store.enforced()
    usageAt = 0L
  }

  /** The limits being enforced. */
  fun enforced(): List<AppLimit> = limits

  /** The guard may look at all: usage access is on. */
  fun canSee(): Boolean = reader.hasAccess()

  /** The screen went off: what was in front is no longer. */
  fun screenOff() {
    front = null
    lookedFar = false
  }

  /**
   * The app in front at `now`: the one whose activity resumed last in the
   * past few seconds, or, with nothing new, the one seen before. The first
   * look after the screen comes on (or the service starts) reads the past
   * hour, to find an app that came forward before the guard was watching;
   * if that finds nothing while the screen is on, it reads the past day
   * once -- after Android restarted the service, the app in front may have
   * been there for longer than an hour.
   */
  fun frontApp(now: Long): String? {
    if (front == null) {
      front = Usage.inFront(reader.events(now - LOOK_BACK_MS, now + 1)).firstOrNull()
      if (front == null && !lookedFar && reader.screenOn()) {
        lookedFar = true
        front = Usage.inFront(reader.events(now - FAR_LOOK_BACK_MS, now + 1)).firstOrNull()
      }
      return front
    }
    val recent = reader.events(now - RECENT_MS, now + 1)
    val latest = recent.lastOrNull { it.type == Usage.ACTIVITY_RESUMED && it.app.isNotEmpty() }
    if (latest != null) front = latest.app
    return front
  }

  /** Apps never covered, whatever a limit says ([UsageReader.neverCovered]), re-read every minute. */
  private fun neverCovered(now: Long): Set<String> {
    if (now - neverAt > NEVER_TTL_MS || now < neverAt) {
      never = reader.neverCovered()
      neverAt = now
    }
    return never
  }

  /**
   * Seconds the apps of `limit` were in front today while it was in force,
   * as of `now`. Worked out from the events at most every
   * [USAGE_TTL_MS] (and whenever the app in front changes); in between, the
   * time since is added for a limit whose app is still in front.
   */
  fun usedSecs(limit: AppLimit, now: Long, zone: ZoneId, inFront: String?): Double {
    val day = Limits.startOfDay(now, 0, zone)
    val stale = usageAt == 0L || now < usageAt || now - usageAt > USAGE_TTL_MS ||
      day != usageDay || inFront != usageFront
    if (stale) {
      usage = measure(limits, day, now, zone)
      usageAt = now
      usageDay = day
      usageFront = inFront
    }
    val base = usage[limit.id] ?: measure(listOf(limit), day, now, zone)[limit.id] ?: 0.0
    val since = if (Limits.covers(limit, inFront) && Limits.inForce(limit, now, zone)) {
      (now - usageAt) / 1000.0
    } else {
      0.0
    }
    return base + since
  }

  /** Today's usage of each of `of`, from midnight to `now`, while each was in force. */
  private fun measure(of: List<AppLimit>, day: Long, now: Long, zone: ZoneId): Map<String, Double> {
    if (of.isEmpty()) return emptyMap()
    // From a while before midnight, so that an app already in front at
    // midnight is seen to have come forward -- or from where a run open at
    // the last measure began, if that is earlier; time before midnight is
    // outside today's spans and not counted.
    val from = Usage.readFrom(day - BEFORE_MIDNIGHT_MS, openFrom, now)
    val read = reader.read(from, now, screenOnNow = reader.screenOn())
    val watched = limits + of
    openFrom = read.openFrom { app -> watched.any { Limits.covers(it, app) } }
    return of.associate { limit ->
      limit.id to Usage.secondsCovering(read.runs, limit.apps.toSet(), Limits.inForceSpans(limit, day, now, zone))
    }
  }

  /**
   * The first enforced limit that covers `app` and says it may not be used
   * at `now`, or null when it may (or it is never covered).
   */
  fun verdict(app: String, now: Long, zone: ZoneId): Verdict? {
    if (app in neverCovered(now)) return null
    for (limit in limits) {
      if (!Limits.covers(limit, app)) continue
      val used = usedSecs(limit, now, zone, app)
      val status = Limits.status(limit, used, store.sessions(limit.id, now, zone), now, zone)
      if (!status.open) return Verdict(app, limit, status, used)
    }
    return null
  }

  /** What limit `limitId` says about `app` at `now`, from a fresh look at today's usage. */
  fun look(app: String, limitId: String, now: Long, zone: ZoneId): Verdict? {
    val limit = store.enforced().firstOrNull { it.id == limitId } ?: return null
    val day = Limits.startOfDay(now, 0, zone)
    val used = measure(listOf(limit), day, now, zone)[limit.id] ?: 0.0
    val status = Limits.status(limit, used, store.sessions(limit.id, now, zone), now, zone)
    return Verdict(app, limit, status, used)
  }

  /**
   * Start a session of limit `limitId` at `now`, if it asks for one, and keep
   * it. What [Limits.startSession] answered, or null when there is no such
   * limit any more.
   */
  fun startSession(limitId: String, now: Long, zone: ZoneId): SessionStart? {
    val limit = store.enforced().firstOrNull { it.id == limitId } ?: return null
    val day = Limits.startOfDay(now, 0, zone)
    val used = measure(listOf(limit), day, now, zone)[limit.id] ?: 0.0
    val result = Limits.startSession(limit, used, store.sessions(limit.id, now, zone), now, zone)
    if (result.ok) store.setSessions(limit.id, result.sessions, now, zone)
    usageAt = 0L
    return result
  }

  /** The name the launcher shows for `app`. */
  fun label(app: String): String = reader.label(app)

  companion object {
    /** How far back the first look reads to find the app in front. */
    private const val LOOK_BACK_MS = 60 * 60 * 1000L
    /** How far back it reads once more when that found nothing in front with the screen on. */
    private const val FAR_LOOK_BACK_MS = 24 * 60 * 60 * 1000L
    /** How far back every later look reads. */
    private const val RECENT_MS = 10 * 1000L
    /** How stale today's usage may get before it is worked out again. */
    private const val USAGE_TTL_MS = 15 * 1000L
    /** How long before midnight today's usage starts reading events. */
    private const val BEFORE_MIDNIGHT_MS = 3 * 60 * 60 * 1000L
    private const val NEVER_TTL_MS = 60 * 1000L
  }
}
