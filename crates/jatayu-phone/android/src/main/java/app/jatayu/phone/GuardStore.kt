package app.jatayu.phone

import android.content.Context
import android.content.SharedPreferences
import org.json.JSONArray
import org.json.JSONException
import org.json.JSONObject
import java.time.ZoneId

/**
 * What the focus guard runs on, kept in the plugin's own SharedPreferences
 * (`jatayu.phone.guard`) so that the service and the boot receiver can read
 * it with no Rust and no webview running -- the guard goes on for days on
 * what the shell last handed over, and the shell refreshes it on every
 * sync:
 *
 * - `enabled`: the guard is on;
 * - `limits`: Screen time's limits exactly as handed over (JSON), read
 *   through [Limits.normalize] each time, so a newer vault's fields pass
 *   through untouched;
 * - `sessions`: the sessions started on this phone, by limit id, kept for
 *   today and yesterday (a cooldown can run past midnight);
 * - `covered`: by app, when the guard last said in a notification that the
 *   app was out of time, so that it says so at most once every few minutes.
 *
 * Everything here runs in the app's one process, so SharedPreferences' own
 * memory is the truth between the plugin, the service and the block screen;
 * writes go to disk in the background.
 */
class GuardStore(context: Context) {
  private val prefs: SharedPreferences =
    context.applicationContext.getSharedPreferences(NAME, Context.MODE_PRIVATE)

  /** The guard is on. */
  val enabled: Boolean
    get() = prefs.getBoolean(ENABLED, false)

  /** The limits as handed over, JSON. */
  fun limitsJson(): String = prefs.getString(LIMITS, null) ?: "[]"

  /** The limits the guard can enforce: [Limits.normalize] of what was handed over. */
  fun limits(): List<AppLimit> = Limits.normalize(limitsJson())

  /** The enabled limits that name an app: what the guard enforces. */
  fun enforced(): List<AppLimit> = limits().filter { it.enabled }

  /** Keep what `setGuard` handed over. */
  fun save(enabled: Boolean, limits: JSONArray) {
    prefs.edit().putBoolean(ENABLED, enabled).putString(LIMITS, limits.toString()).apply()
  }

  /** The sessions started for `limitId` that still matter at `now`. */
  fun sessions(limitId: String, now: Long, zone: ZoneId): List<Session> =
    Limits.keptSessions(allSessions()[limitId] ?: emptyList(), now, zone)

  /** Keep `sessions` as `limitId`'s, and drop what no longer matters for every limit. */
  fun setSessions(limitId: String, sessions: List<Session>, now: Long, zone: ZoneId) {
    val all = allSessions().toMutableMap()
    all[limitId] = sessions
    val out = JSONObject()
    for ((id, list) in all) {
      val kept = Limits.keptSessions(list, now, zone)
      if (kept.isEmpty()) continue
      val array = JSONArray()
      for (s in kept) array.put(JSONObject().put("start", s.start).put("end", s.end))
      out.put(id, array)
    }
    prefs.edit().putString(SESSIONS, out.toString()).apply()
  }

  private fun allSessions(): Map<String, List<Session>> {
    val raw = prefs.getString(SESSIONS, null) ?: return emptyMap()
    return try {
      val obj = JSONObject(raw)
      val out = HashMap<String, List<Session>>()
      val keys = obj.keys()
      while (keys.hasNext()) {
        val id = keys.next()
        val array = obj.optJSONArray(id) ?: continue
        val list = ArrayList<Session>()
        for (i in 0 until array.length()) {
          val s = array.optJSONObject(i) ?: continue
          val start = s.optLong("start", -1)
          val end = s.optLong("end", -1)
          if (start >= 0 && end > start) list.add(Session(start, end))
        }
        out[id] = list
      }
      out
    } catch (e: JSONException) {
      emptyMap()
    }
  }

  /** When the guard last said, in a notification, that `app` was out of time; 0 if never. */
  fun lastCovered(app: String): Long = covered().optLong(app, 0)

  /** The guard said so for `app` at `at`. Entries older than a day are dropped. */
  fun markCovered(app: String, at: Long) {
    val old = covered()
    val out = JSONObject()
    val keys = old.keys()
    while (keys.hasNext()) {
      val key = keys.next()
      val shown = old.optLong(key, 0)
      if (at - shown < DAY_MS) out.put(key, shown)
    }
    out.put(app, at)
    prefs.edit().putString(COVERED, out.toString()).apply()
  }

  private fun covered(): JSONObject = try {
    JSONObject(prefs.getString(COVERED, null) ?: "{}")
  } catch (e: JSONException) {
    JSONObject()
  }

  /** Be told when anything here changes (on the main thread). Hold `listener` strongly. */
  fun listen(listener: SharedPreferences.OnSharedPreferenceChangeListener) {
    prefs.registerOnSharedPreferenceChangeListener(listener)
  }

  fun unlisten(listener: SharedPreferences.OnSharedPreferenceChangeListener) {
    prefs.unregisterOnSharedPreferenceChangeListener(listener)
  }

  companion object {
    const val NAME = "jatayu.phone.guard"
    private const val ENABLED = "enabled"
    private const val LIMITS = "limits"
    private const val SESSIONS = "sessions"
    private const val COVERED = "covered"
    private const val DAY_MS = 24 * 60 * 60 * 1000L

    /** The keys whose change means the guard has new orders. */
    val ORDERS: Set<String> = setOf(ENABLED, LIMITS)
  }
}
