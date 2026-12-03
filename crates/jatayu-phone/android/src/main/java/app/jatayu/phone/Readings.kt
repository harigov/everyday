package app.jatayu.phone

import androidx.health.connect.client.records.ExerciseSessionRecord
import org.json.JSONArray
import org.json.JSONException
import org.json.JSONObject

/**
 * One value as the contract's `PhoneRecord` carries it: an Android kind, a
 * start and an end (ISO-8601, as Health Connect's `Instant`s print), the
 * value in the kind's unit, the app it came from by name, and the offset
 * from UTC where it was taken. Two readings are the same reading when every
 * field is.
 */
data class Reading(
  val kind: String,
  val start: String,
  val end: String,
  val value: Double,
  val unit: String,
  val source: String,
  val offsetMin: Int,
) {
  fun toJson(): JSONObject = JSONObject()
    .put("kind", kind)
    .put("start", start)
    .put("end", end)
    .put("value", value)
    .put("unit", unit)
    .put("source", source)
    .put("offsetMin", offsetMin)

  companion object {
    fun parse(o: JSONObject?): Reading? {
      if (o == null) return null
      val kind = o.opt("kind") as? String ?: return null
      val start = o.opt("start") as? String ?: return null
      val end = o.opt("end") as? String ?: return null
      val value = (o.opt("value") as? Number)?.toDouble() ?: return null
      return Reading(kind, start, end, value, o.optString("unit", ""), o.optString("source", ""), o.optInt("offsetMin", 0))
    }
  }
}

/**
 * What was sent for one Health Connect record: its readings, and `at`, the
 * record's time (its end, for one over a stretch of time) -- when it is
 * forgotten, and for a basal rate which of a day's readings is the latest.
 */
data class Sent(val at: Long, val readings: List<Reading>) {
  fun toJson(): JSONObject {
    val r = JSONArray()
    for (reading in readings) r.put(reading.toJson())
    return JSONObject().put("t", at).put("r", r)
  }

  companion object {
    fun parse(o: JSONObject?): Sent? {
      if (o == null) return null
      val at = o.optLong("t", -1)
      if (at < 0) return null
      val array = o.optJSONArray("r") ?: return null
      val readings = ArrayList<Reading>()
      for (i in 0 until array.length()) Reading.parse(array.optJSONObject(i))?.let { readings.add(it) }
      return Sent(at, readings)
    }

    /** A map of record id to [Sent], as JSON: `{id: {t, r}}`. */
    fun mapJson(map: Map<String, Sent>): JSONObject {
      val o = JSONObject()
      for ((id, sent) in map) o.put(id, sent.toJson())
      return o
    }

    fun parseMap(o: JSONObject?): MutableMap<String, Sent> {
      val out = LinkedHashMap<String, Sent>()
      if (o == null) return out
      val keys = o.keys()
      while (keys.hasNext()) {
        val id = keys.next()
        if (id.isEmpty()) continue
        parse(o.optJSONObject(id))?.let { out[id] = it }
      }
      return out
    }

    fun parseMap(text: String?): MutableMap<String, Sent> = try {
      parseMap(text?.let { JSONObject(it) })
    } catch (e: JSONException) {
      LinkedHashMap()
    }
  }
}

/**
 * What to do with one record's readings now: send `send`, take back
 * `retract` (readings sent for it earlier that it no longer has), and keep
 * `keep` as what was sent for it -- null when what was kept stands.
 */
data class Outcome(val send: List<Reading>, val retract: List<Reading>, val keep: Sent?)

/** A stretch of an exercise session: its Health Connect type, start and end in ms. */
data class Exercise(val type: Int, val start: Long, val end: Long)

/**
 * The rules of reading Health Connect that need no Health Connect: what a
 * record changed on the phone means for what was sent before, where a read
 * that stopped partway through a page carries on, and which distance a
 * distance record is. Kept apart from [Health] so that the JVM tests can
 * reach them.
 */
object Readings {
  /**
   * A record read now, given what was sent for it before (`before`, null
   * when nothing was). Readings unchanged are not sent again; a record that
   * changed is sent whole, and the readings it no longer has are taken back
   * -- an app that updates a record (a step count for the hour that keeps
   * growing, a sleep session rewritten once its stages are known) would
   * otherwise leave the old value beside the new one, and a day counted
   * twice.
   */
  fun decide(before: Sent?, now: Sent): Outcome {
    if (before == null) {
      return Outcome(now.readings, emptyList(), if (now.readings.isEmpty()) null else now)
    }
    if (before.readings.toSet() == now.readings.toSet()) {
      return Outcome(emptyList(), emptyList(), if (before.at == now.at) null else now)
    }
    val gone = before.readings.filter { it !in now.readings }
    return Outcome(now.readings, gone, now)
  }

  /**
   * As [decide], for a record that stands for a whole day and whose latest
   * reading is the day's (a basal metabolic rate): one read earlier than the
   * one already sent for the day changes nothing.
   */
  fun decideLatest(before: Sent?, now: Sent): Outcome =
    if (before != null && before.at > now.at) Outcome(emptyList(), emptyList(), null) else decide(before, now)

  /**
   * Where to carry on in a page read again, its records' ids given: after
   * the record last sent, `after`, wherever it is now (records deleted since
   * shift the rest). When it is no longer there, from the start -- sending a
   * record twice does no harm, leaving one out would. Without an id to go
   * by, the count of records already sent, `skip`.
   */
  fun resumeAt(ids: List<String>, skip: Int, after: String?): Int {
    if (after.isNullOrEmpty()) return skip.coerceIn(0, ids.size)
    val i = ids.indexOf(after)
    return if (i < 0) 0 else i + 1
  }

  const val DISTANCE = "Distance"
  const val CYCLING = "DistanceCycling"
  const val SWIMMING = "DistanceSwimming"

  /**
   * The kind of a distance from `start` to `end`, given the exercise
   * sessions the same app wrote around it. Health Connect has one distance
   * type for everything; the computer keeps a ride's and a swim's apart from
   * walking and running, as an iPhone does. The session that overlaps the
   * distance most decides: a ride is [CYCLING], a swim [SWIMMING], any other
   * session not on foot (rowing, paddling, skiing, skating, surfing, a
   * wheelchair) null -- the distance is left out rather than counted as
   * walked -- and anything else, or no session, [DISTANCE].
   */
  fun distanceKind(start: Long, end: Long, exercises: List<Exercise>): String? {
    var best: Exercise? = null
    var bestOverlap = -1L
    for (e in exercises) {
      val overlaps = if (end > start) e.start < end && e.end > start else e.start <= start && start < e.end
      if (!overlaps) continue
      val overlap = minOf(end, e.end) - maxOf(start, e.start)
      if (overlap > bestOverlap) {
        best = e
        bestOverlap = overlap
      }
    }
    return when (best?.type) {
      null -> DISTANCE
      ExerciseSessionRecord.EXERCISE_TYPE_BIKING,
      ExerciseSessionRecord.EXERCISE_TYPE_BIKING_STATIONARY -> CYCLING
      ExerciseSessionRecord.EXERCISE_TYPE_SWIMMING_POOL,
      ExerciseSessionRecord.EXERCISE_TYPE_SWIMMING_OPEN_WATER -> SWIMMING
      ExerciseSessionRecord.EXERCISE_TYPE_ROWING,
      ExerciseSessionRecord.EXERCISE_TYPE_ROWING_MACHINE,
      ExerciseSessionRecord.EXERCISE_TYPE_PADDLING,
      ExerciseSessionRecord.EXERCISE_TYPE_SKIING,
      ExerciseSessionRecord.EXERCISE_TYPE_SNOWBOARDING,
      ExerciseSessionRecord.EXERCISE_TYPE_SKATING,
      ExerciseSessionRecord.EXERCISE_TYPE_ICE_SKATING,
      ExerciseSessionRecord.EXERCISE_TYPE_SURFING,
      ExerciseSessionRecord.EXERCISE_TYPE_WHEELCHAIR -> null
      else -> DISTANCE
    }
  }
}
