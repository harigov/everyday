package app.jatayu.phone

import org.json.JSONArray
import org.json.JSONException
import org.json.JSONObject
import java.time.Instant
import java.time.LocalDate
import java.time.LocalTime
import java.time.ZoneId
import java.time.ZonedDateTime
import java.time.temporal.ChronoUnit
import java.util.Locale
import kotlin.math.floor

/**
 * One of Screen time's limits as the guard reads it: [Limits.normalize]'s
 * tidy form of `jatayu_core::screentime::SiteLimit`, for apps. `apps` are
 * lower case; minutes are whole and never negative; `days` are ISO weekdays
 * (1 Monday to 7 Sunday), sorted, empty for every day; the window is both
 * ends or neither.
 */
data class AppLimit(
  val id: String,
  val name: String,
  val apps: List<String>,
  val enabled: Boolean,
  val dailyMinutes: Int?,
  val sessionMinutes: Int?,
  val sessionsPerDay: Int?,
  val cooldownMinutes: Int?,
  val days: List<Int>,
  val windowStart: String?,
  val windowEnd: String?,
)

/** A session of a limit, started on purpose: ms since the epoch. */
data class Session(val start: Long, val end: Long)

/**
 * What a limit says right now ([Limits.status]): the same fields, under the
 * same names, as `extensions/browser/limits.js`'s `status`, with `apps` for
 * its `sites`.
 */
data class LimitStatus(
  val id: String,
  val name: String,
  val apps: List<String>,
  val enabled: Boolean,
  val inForce: Boolean,
  /** The apps may be used: the reason is one of open, off, not-today, outside-hours. */
  val open: Boolean,
  /** One of [Limits.REASONS]. */
  val reason: String,
  val usedSecs: Long,
  val dailySecs: Long?,
  val sessionsUsed: Int,
  val sessionsPerDay: Int?,
  val session: Session?,
  /** When it opens again, when that can be said. */
  val nextAt: Long?,
  val sessionMinutes: Int?,
  val cooldownMinutes: Int?,
  val days: List<Int>,
  val windowStart: String?,
  val windowEnd: String?,
  val lastSessionEnd: Long?,
  /** One line, as the browser's popup shows it. */
  val summary: String,
)

/** What the block screen says ([Limits.words]). */
data class LimitWords(
  val title: String,
  val detail: String,
  /** When it opens again, as a sentence, or "". */
  val opens: String,
  /** The session button's text, or "" when no session can start now. */
  val startLabel: String,
)

/** What [Limits.startSession] did. */
data class SessionStart(
  val ok: Boolean,
  /** Why not, when not ok: the limit's reason. */
  val reason: String,
  /** The limit's sessions afterwards, to be kept. */
  val sessions: List<Session>,
  val session: Session?,
  /** When the session ends: its length, or sooner when the day's minutes run out first. */
  val endsAt: Long?,
)

/**
 * Screen time's limits for apps: a port of the pure part of
 * `extensions/browser/limits.js`, which says what a limit means for
 * websites, to the apps the Android guard enforces. Both follow
 * `jatayu_core::screentime::SiteLimit`'s doc, and nothing else:
 *
 * - a limit covers an app when its `apps` name it (lower case);
 * - it is in force on its days (every day when none) and, with a window,
 *   between its two times, local (an end before the start runs over
 *   midnight, and the small hours belong to the day the window began on);
 *   outside that its apps are not limited and time spent there does not
 *   count;
 * - `dailyMinutes` of use a day across all its apps, 0 blocking outright;
 * - `sessionMinutes`: the apps open only in sessions that last that many
 *   minutes of the clock, at most `sessionsPerDay` a day, at least
 *   `cooldownMinutes` between the end of one and the start of the next;
 * - a day starts at local midnight;
 * - both kinds together: open only in a session and only until the day's
 *   minutes are used.
 *
 * Where the extension counts use itself, look by look, the phone rebuilds
 * it from Android's events ([Usage]): the guard hands [status] the seconds
 * the limit's apps were in front today while it was in force
 * ([inForceSpans]). Everything takes the time zone, which the guard passes
 * as `ZoneId.systemDefault()` at the moment it asks, so that a phone that
 * crosses a border keeps local days, and so that the tests are the same in
 * any zone. The words are the extension's, so a limit reads the same on
 * the blocked page in a browser and on the phone's block screen.
 */
object Limits {
  const val OPEN = "open"
  const val OFF = "off"
  const val NOT_TODAY = "not-today"
  const val OUTSIDE_HOURS = "outside-hours"
  const val USED_UP = "used-up"
  const val BLOCKED = "blocked"
  const val NEEDS_SESSION = "needs-session"
  const val COOLDOWN = "cooldown"
  const val NO_SESSIONS_LEFT = "no-sessions-left"

  val REASONS: List<String> = listOf(
    OPEN, OFF, NOT_TODAY, OUTSIDE_HOURS, USED_UP, BLOCKED, NEEDS_SESSION, COOLDOWN, NO_SESSIONS_LEFT,
  )

  private const val MINUTE_MS = 60_000L

  private val WEEKDAY_NAMES = listOf(
    "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday",
  )

  private val CLOCK = Regex("^(\\d{1,2}):(\\d{2})$")

  // ----- Reading limits ------------------------------------------------------

  /** JavaScript's `Number(value)`, for what JSON can hold. */
  private fun jsNumber(value: Any?): Double = when (value) {
    null, JSONObject.NULL -> Double.NaN
    is Number -> value.toDouble()
    is Boolean -> if (value) 1.0 else 0.0
    is String -> value.trim().let { if (it.isEmpty()) 0.0 else it.toDoubleOrNull() ?: Double.NaN }
    else -> Double.NaN
  }

  private fun minutesOrNull(value: Any?): Int? {
    if (value == null || value === JSONObject.NULL || value == "") return null
    val n = jsNumber(value)
    if (!n.isFinite() || n < 0) return null
    return minOf(floor(n), Int.MAX_VALUE.toDouble()).toInt()
  }

  /** "HH:MM" (or "H:MM") as minutes after midnight, or null. */
  fun parseClock(text: String?): Int? {
    val m = CLOCK.matchEntire(text ?: return null) ?: return null
    val h = m.groupValues[1].toInt()
    val min = m.groupValues[2].toInt()
    return if (h < 24 && min < 60) h * 60 + min else null
  }

  private fun cleanApp(raw: String): String? {
    val lower = raw.trim().lowercase(Locale.ROOT)
    val id = (if (lower.startsWith("app:")) lower.substring(4) else lower).trim()
    return id.ifEmpty { null }
  }

  /** [normalize] of the limits as JSON text; nothing when it is not a list. */
  fun normalize(json: String?): List<AppLimit> {
    if (json.isNullOrBlank()) return emptyList()
    return try {
      normalize(JSONArray(json))
    } catch (e: JSONException) {
      emptyList()
    }
  }

  /**
   * The limits the shell handed over, made safe to compute with. The vault
   * tidies limits on every save, but the guard runs for days on what it was
   * last given, so an entry it cannot use is dropped rather than allowed to
   * throw while an app is opening: one with no id, or naming no app (a limit
   * on websites alone is the browser's; one with nothing is an iPhone's).
   */
  fun normalize(list: JSONArray?): List<AppLimit> {
    if (list == null) return emptyList()
    val out = ArrayList<AppLimit>()
    for (i in 0 until list.length()) {
      val raw = list.opt(i) as? JSONObject ?: continue
      val id = raw.opt("id") as? String
      if (id.isNullOrEmpty()) continue
      val apps = (raw.opt("apps") as? JSONArray)?.let { array ->
        (0 until array.length()).mapNotNull { k -> (array.opt(k) as? String)?.let { cleanApp(it) } }.distinct()
      } ?: emptyList()
      if (apps.isEmpty()) continue
      val windowStart = raw.opt("windowStart") as? String
      val windowEnd = raw.opt("windowEnd") as? String
      val start = parseClock(windowStart)
      val end = parseClock(windowEnd)
      val windowed = start != null && end != null && start != end
      val days = (raw.opt("days") as? JSONArray)?.let { array ->
        (0 until array.length())
          .map { jsNumber(array.opt(it)) }
          .filter { it.isFinite() && it == floor(it) && it >= 1 && it <= 7 }
          .map { it.toInt() }
          .distinct()
          .sorted()
      } ?: emptyList()
      out.add(
        AppLimit(
          id = id,
          name = (raw.opt("name") as? String)?.trim() ?: "",
          apps = apps,
          enabled = raw.opt("enabled") != false,
          dailyMinutes = minutesOrNull(raw.opt("dailyMinutes")),
          sessionMinutes = minutesOrNull(raw.opt("sessionMinutes"))?.takeIf { it > 0 },
          sessionsPerDay = minutesOrNull(raw.opt("sessionsPerDay")),
          cooldownMinutes = minutesOrNull(raw.opt("cooldownMinutes")),
          days = days,
          windowStart = if (windowed) windowStart else null,
          windowEnd = if (windowed) windowEnd else null,
        ),
      )
    }
    return out
  }

  // ----- Covering ------------------------------------------------------------

  /** `limit` names `app` (a package, compared lower case). */
  fun covers(limit: AppLimit, app: String?): Boolean =
    !app.isNullOrEmpty() && app.lowercase(Locale.ROOT) in limit.apps

  // ----- Days and the clock --------------------------------------------------

  private fun local(ms: Long, zone: ZoneId): ZonedDateTime = Instant.ofEpochMilli(ms).atZone(zone)

  private fun localDate(ms: Long, zone: ZoneId): LocalDate = local(ms, zone).toLocalDate()

  private fun two(n: Int): String = n.toString().padStart(2, '0')

  /** The local day as "YYYY-MM-DD". */
  fun dayKey(ms: Long, zone: ZoneId): String = localDate(ms, zone).toString()

  /**
   * Local midnight at the start of the day `ms` is in, plus `days` days --
   * the calendar's days, so a daylight-saving day is 23 or 25 hours.
   */
  fun startOfDay(ms: Long, days: Long, zone: ZoneId): Long =
    localDate(ms, zone).plusDays(days).atStartOfDay(zone).toInstant().toEpochMilli()

  /** The instant the local clock first shows `minutes` after midnight on `date`. */
  private fun at(date: LocalDate, minutes: Int, zone: ZoneId): Long =
    ZonedDateTime.of(date, LocalTime.of(minutes / 60, minutes % 60), zone).toInstant().toEpochMilli()

  /** ISO weekday: 1 Monday to 7 Sunday. */
  fun isoWeekday(ms: Long, zone: ZoneId): Int = local(ms, zone).dayOfWeek.value

  private fun minuteOfDay(ms: Long, zone: ZoneId): Int = local(ms, zone).let { it.hour * 60 + it.minute }

  private fun dayApplies(limit: AppLimit, weekday: Int): Boolean =
    limit.days.isEmpty() || weekday in limit.days

  private fun previous(weekday: Int): Int = if (weekday == 1) 7 else weekday - 1

  /** Is the limit in force at `now`? A disabled one never is. */
  fun inForce(limit: AppLimit, now: Long, zone: ZoneId): Boolean {
    if (!limit.enabled) return false
    val start = parseClock(limit.windowStart)
    val end = parseClock(limit.windowEnd)
    val today = isoWeekday(now, zone)
    if (start == null || end == null || start == end) return dayApplies(limit, today)
    val mins = minuteOfDay(now, zone)
    if (start < end) return dayApplies(limit, today) && mins >= start && mins < end
    // Over midnight: the evening belongs to today, the small hours to the
    // day the window began on.
    if (mins >= start) return dayApplies(limit, today)
    if (mins < end) return dayApplies(limit, previous(today))
    return false
  }

  /** Why it is not in force: off, not-today or outside-hours; null when it is. */
  fun whyNotInForce(limit: AppLimit, now: Long, zone: ZoneId): String? {
    if (!limit.enabled) return OFF
    if (inForce(limit, now, zone)) return null
    val today = isoWeekday(now, zone)
    if (!dayApplies(limit, today)) {
      // An overnight window's small hours are the previous day's.
      val start = parseClock(limit.windowStart)
      val end = parseClock(limit.windowEnd)
      val overnight = start != null && end != null && start > end
      if (!(overnight && minuteOfDay(now, zone) < end!! && dayApplies(limit, previous(today)))) {
        return NOT_TODAY
      }
    }
    return OUTSIDE_HOURS
  }

  /**
   * The first moment after `now` the limit is not in force, or null when it
   * never stops being (no days, no window, enabled). Only the times
   * something can change are tried: midnights and the window's two ends.
   */
  fun nextOutOfForce(limit: AppLimit, now: Long, zone: ZoneId): Long? {
    if (!limit.enabled) return now
    val ends = listOfNotNull(parseClock(limit.windowStart), parseClock(limit.windowEnd))
    val today = localDate(now, zone)
    val candidates = ArrayList<Long>()
    for (i in 0L..8L) {
      val day = today.plusDays(i)
      candidates.add(day.atStartOfDay(zone).toInstant().toEpochMilli())
      for (m in ends) candidates.add(at(day, m, zone))
    }
    candidates.sort()
    return candidates.firstOrNull { it > now && !inForce(limit, it, zone) }
  }

  /**
   * The stretches of `from` to `to` in which the limit is in force, joined
   * where they touch. Today's usage of a limit is its apps' time within
   * these, from midnight to now: time outside its days or hours does not
   * count.
   */
  fun inForceSpans(limit: AppLimit, from: Long, to: Long, zone: ZoneId): List<Span> {
    if (to <= from || !limit.enabled) return emptyList()
    // Whether it is in force changes only at midnights and the window's
    // ends, so between two of those it is one way or the other throughout.
    val ends = listOfNotNull(parseClock(limit.windowStart), parseClock(limit.windowEnd))
    val cuts = sortedSetOf(from, to)
    var day = localDate(from, zone).minusDays(1)
    val last = localDate(to, zone).plusDays(1)
    while (!day.isAfter(last)) {
      cuts.add(day.atStartOfDay(zone).toInstant().toEpochMilli())
      for (m in ends) cuts.add(at(day, m, zone))
      day = day.plusDays(1)
    }
    val inside = cuts.filter { it in from..to }
    val spans = ArrayList<Span>()
    for (i in 0 until inside.size - 1) {
      if (inForce(limit, inside[i], zone)) spans.add(Span(inside[i], inside[i + 1]))
    }
    return Usage.union(spans)
  }

  // ----- Sessions ------------------------------------------------------------

  /**
   * The sessions worth keeping at `now`: today's, and yesterday's too,
   * because a cooldown can run past midnight. Sessions are counted by the
   * day they started on.
   */
  fun keptSessions(sessions: List<Session>, now: Long, zone: ZoneId): List<Session> {
    val yesterday = startOfDay(now, -1, zone)
    return sessions.filter { it.end > it.start && it.end > yesterday }.sortedBy { it.start }
  }

  private fun activeSession(sessions: List<Session>, now: Long): Session? =
    sessions.firstOrNull { it.start <= now && now < it.end }

  private fun sessionsToday(sessions: List<Session>, now: Long, zone: ZoneId): Int {
    val from = startOfDay(now, 0, zone)
    return sessions.count { it.start >= from && it.start <= now }
  }

  private fun lastSessionEnd(sessions: List<Session>, now: Long): Long? =
    sessions.filter { it.start <= now }.maxOfOrNull { it.end }

  // ----- What a limit says right now -----------------------------------------

  private fun usedUp(limit: AppLimit, usedSecs: Double): Boolean {
    val daily = limit.dailyMinutes ?: return false
    return daily > 0 && usedSecs >= daily * 60 - 0.001
  }

  private fun earliest(a: Long?, b: Long?): Long? = when {
    a == null -> b
    b == null -> a
    else -> minOf(a, b)
  }

  /**
   * What `limit` says at `now`, given `usedSecs` of its apps' use today while
   * it was in force and `sessions`, the sessions started for it (any days;
   * the ones that matter are picked out here).
   */
  fun status(limit: AppLimit, usedSecs: Double, sessions: List<Session>, now: Long, zone: ZoneId): LimitStatus {
    val kept = keptSessions(sessions, now, zone)
    val used = maxOf(0.0, if (usedSecs.isNaN()) 0.0 else usedSecs)
    val session = activeSession(kept, now)
    val sessionsUsed = sessionsToday(kept, now, zone)
    val lastEnd = lastSessionEnd(kept, now)
    val forced = inForce(limit, now, zone)

    var reason = OPEN
    var nextAt: Long? = null
    if (!limit.enabled) {
      reason = OFF
    } else if (!forced) {
      reason = whyNotInForce(limit, now, zone) ?: OUTSIDE_HOURS
    } else if (limit.dailyMinutes == 0) {
      reason = BLOCKED
      nextAt = nextOutOfForce(limit, now, zone)
    } else if (usedUp(limit, used)) {
      reason = USED_UP
      nextAt = earliest(nextOutOfForce(limit, now, zone), startOfDay(now, 1, zone))
    } else if (limit.sessionMinutes != null && session == null) {
      val left = limit.sessionsPerDay?.let { it - sessionsUsed } ?: Int.MAX_VALUE
      val coolEnd = limit.cooldownMinutes?.takeIf { it > 0 }?.let { c ->
        lastEnd?.let { it + c * MINUTE_MS }
      }
      if (left <= 0) {
        reason = NO_SESSIONS_LEFT
        nextAt = earliest(nextOutOfForce(limit, now, zone), startOfDay(now, 1, zone))
      } else if (coolEnd != null && coolEnd > now) {
        reason = COOLDOWN
        nextAt = earliest(coolEnd, nextOutOfForce(limit, now, zone))
      } else {
        reason = NEEDS_SESSION
      }
    }

    val draft = LimitStatus(
      id = limit.id,
      name = limit.name,
      apps = limit.apps,
      enabled = limit.enabled,
      inForce = forced,
      open = reason == OPEN || reason == OFF || reason == NOT_TODAY || reason == OUTSIDE_HOURS,
      reason = reason,
      usedSecs = floor(used).toLong(),
      dailySecs = limit.dailyMinutes?.let { it * 60L },
      sessionsUsed = sessionsUsed,
      sessionsPerDay = limit.sessionsPerDay,
      session = session,
      nextAt = nextAt,
      sessionMinutes = limit.sessionMinutes,
      cooldownMinutes = limit.cooldownMinutes,
      days = limit.days,
      windowStart = limit.windowStart,
      windowEnd = limit.windowEnd,
      lastSessionEnd = lastEnd,
      summary = "",
    )
    return draft.copy(summary = summarize(draft, now, zone))
  }

  /**
   * Start a session of `limit`. Allowed only when the limit asks for one
   * (reason needs-session): refused with no sessions left, in a cooldown,
   * with the day's minutes used up, or when no session is needed (not in
   * force, no sessions at all). Asking again during a session answers that
   * session and changes nothing.
   */
  fun startSession(limit: AppLimit, usedSecs: Double, sessions: List<Session>, now: Long, zone: ZoneId): SessionStart {
    val kept = keptSessions(sessions, now, zone)
    val st = status(limit, usedSecs, kept, now, zone)
    st.session?.let { running ->
      return SessionStart(true, st.reason, kept, running, endsAt(limit, usedSecs, running, now))
    }
    if (st.reason != NEEDS_SESSION) return SessionStart(false, st.reason, kept, null, null)
    val minutes = limit.sessionMinutes ?: return SessionStart(false, st.reason, kept, null, null)
    val session = Session(now, now + minutes * MINUTE_MS)
    return SessionStart(true, OPEN, kept + session, session, endsAt(limit, usedSecs, session, now))
  }

  private fun endsAt(limit: AppLimit, usedSecs: Double, session: Session, now: Long): Long {
    val daily = limit.dailyMinutes
    if (daily != null && daily > 0) {
      val left = daily * 60 - usedSecs
      return minOf(session.end, now + (maxOf(0.0, left) * 1000).toLong())
    }
    return session.end
  }

  // ----- Words ---------------------------------------------------------------

  private fun plural(n: Int, one: String, many: String = one + "s"): String =
    "$n " + if (n == 1) one else many

  /** 30 -> "30 minutes", 60 -> "1 hour", 90 -> "1 hour 30 minutes". */
  fun minutesText(minutes: Double): String {
    val m = Math.round(minutes).toInt()
    if (m < 60) return plural(m, "minute")
    val h = m / 60
    val rest = m % 60
    return plural(h, "hour") + if (rest != 0) " " + plural(rest, "minute") else ""
  }

  private fun clockText(ms: Long, zone: ZoneId): String = local(ms, zone).let { "${it.hour}:${two(it.minute)}" }

  /** "at 14:35", "tomorrow", "tomorrow at 9:00", "on Monday at 9:00". */
  fun whenText(ms: Long, now: Long, zone: ZoneId): String {
    val diff = ChronoUnit.DAYS.between(localDate(now, zone), localDate(ms, zone))
    val midnight = minuteOfDay(ms, zone) == 0
    if (diff <= 0) return "at " + clockText(ms, zone)
    if (diff == 1L) return if (midnight) "tomorrow" else "tomorrow at " + clockText(ms, zone)
    val name = WEEKDAY_NAMES[isoWeekday(ms, zone) - 1]
    return if (midnight) "on $name" else "on $name at " + clockText(ms, zone)
  }

  /** "every day", "weekdays", "weekends", "Monday, Wednesday and Friday". */
  fun daysText(days: List<Int>): String {
    val d = days.sorted()
    if (d.isEmpty() || d.size == 7) return "every day"
    val key = d.joinToString("")
    if (key == "12345") return "weekdays"
    if (key == "67") return "weekends"
    val names = d.map { WEEKDAY_NAMES[it - 1] }
    if (names.size == 1) return names[0]
    return names.dropLast(1).joinToString(", ") + " and " + names.last()
  }

  /** "9:00–17:00" for a window, "" without one. */
  private fun windowText(windowStart: String?, windowEnd: String?): String {
    val s = parseClock(windowStart) ?: return ""
    val e = parseClock(windowEnd) ?: return ""
    val f = { m: Int -> "${m / 60}:${two(m % 60)}" }
    return f(s) + "–" + f(e)
  }

  /**
   * When a limit applies, in words: "weekdays 9:00–17:00", "every day",
   * "every day 22:00–6:00". Empty when always, to be left out.
   */
  private fun whenItApplies(st: LimitStatus): String {
    val days = st.days.isNotEmpty() && st.days.size < 7
    val win = windowText(st.windowStart, st.windowEnd)
    if (!days && win.isEmpty()) return ""
    return (if (days) daysText(st.days) else "every day") + if (win.isNotEmpty()) " $win" else ""
  }

  private fun sessionsLeftText(st: LimitStatus): String {
    val per = st.sessionsPerDay ?: return ""
    val left = maxOf(0, per - st.sessionsUsed)
    return "$left of $per left today"
  }

  /** The one line the browser's popup shows for a limit. */
  private fun summarize(st: LimitStatus, now: Long, zone: ZoneId): String {
    val used = st.usedSecs / 60
    val daily = st.dailySecs?.let { it / 60 }
    return when (st.reason) {
      OFF -> "Off"
      NOT_TODAY -> "Not limited today"
      OUTSIDE_HOURS -> {
        val win = windowText(st.windowStart, st.windowEnd)
        "Not limited right now" + if (win.isNotEmpty()) " (applies $win)" else ""
      }
      BLOCKED -> {
        val applies = whenItApplies(st)
        "Blocked" + if (applies.isNotEmpty()) " $applies" else ""
      }
      USED_UP -> {
        val d = daily ?: 0L
        "Used up: ${minOf(used, d)} of $d min today" +
          (st.nextAt?.let { ", opens " + whenText(it, now, zone) } ?: "")
      }
      NEEDS_SESSION -> {
        val left = sessionsLeftText(st)
        "Closed: start a ${st.sessionMinutes}-minute session" + if (left.isNotEmpty()) " ($left)" else ""
      }
      COOLDOWN -> "Next session " + (st.nextAt?.let { whenText(it, now, zone) } ?: "later")
      NO_SESSIONS_LEFT ->
        "No sessions left today" + (st.nextAt?.let { ", opens " + whenText(it, now, zone) } ?: "")
      else -> {
        val parts = ArrayList<String>()
        if (daily != null) parts.add("$used of $daily min today")
        st.session?.let { parts.add("session until " + clockText(it.end, zone)) }
        val left = sessionsLeftText(st)
        if (left.isNotEmpty()) parts.add(left)
        if (parts.isEmpty()) "Open" else parts.joinToString(", ")
      }
    }
  }

  /**
   * What the apps are called in a sentence: the app itself when the limit
   * names only it; the limit's name when it covers several; the app that was
   * opened when the limit has no name.
   */
  private fun appLabel(limit: AppLimit, appName: String): String = when {
    limit.apps.size == 1 -> appName
    limit.name.isNotEmpty() -> limit.name
    else -> appName
  }

  /**
   * What the block screen says, as the browser's blocked page says it. `st`
   * is [status]'s answer for `limit`; `appName` the name of the app that was
   * opened.
   */
  fun words(limit: AppLimit, st: LimitStatus, now: Long, zone: ZoneId, appName: String): LimitWords {
    val label = appLabel(limit, appName)
    val title: String
    var detail = ""
    when (st.reason) {
      USED_UP -> title = "You’ve used your " + minutesText((st.dailySecs ?: 0L) / 60.0) + " on " + label + " today"
      BLOCKED -> {
        val applies = whenItApplies(st)
        title = "$label is blocked" + if (applies.isNotEmpty()) " on $applies" else ""
      }
      NEEDS_SESSION -> {
        val length = minutesText((st.sessionMinutes ?: 0).toDouble())
        if (st.sessionsUsed > 0 || st.lastSessionEnd != null) {
          title = "Your session has ended"
          detail = "$label opens in sessions of $length."
        } else {
          title = "$label opens in sessions"
          detail = "You can use it for $length at a time."
        }
      }
      COOLDOWN -> {
        title = "Your session has ended"
        detail = "Take a break before the next one."
      }
      NO_SESSIONS_LEFT ->
        title = "You’ve used your " + plural(st.sessionsPerDay ?: 0, "session") + " on " + label + " today"
      OFF, NOT_TODAY, OUTSIDE_HOURS, OPEN -> {
        title = "$label is open"
        detail = "This limit does not stop it right now."
      }
      else -> title = "$label is not open right now"
    }
    val opens = when {
      st.nextAt != null && !st.open -> "It opens again " + whenText(st.nextAt, now, zone) + "."
      !st.open && st.reason == BLOCKED -> "It stays blocked until you change this limit in Screen time."
      else -> ""
    }
    return LimitWords(title, detail, opens, startLabel(st))
  }

  /** The session button's text, or "" when a session cannot be started. */
  fun startLabel(st: LimitStatus): String {
    if (st.reason != NEEDS_SESSION) return ""
    val left = sessionsLeftText(st)
    return "Start a ${st.sessionMinutes}-minute session" + if (left.isNotEmpty()) " ($left)" else ""
  }
}
