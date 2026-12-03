package app.jatayu.phone

import android.content.Context
import android.content.Intent
import android.content.SharedPreferences
import android.content.pm.ApplicationInfo
import android.net.Uri
import android.os.Build
import android.util.AtomicFile
import androidx.health.connect.client.HealthConnectClient
import androidx.health.connect.client.PermissionController
import androidx.health.connect.client.changes.UpsertionChange
import androidx.health.connect.client.permission.HealthPermission
import androidx.health.connect.client.records.ActiveCaloriesBurnedRecord
import androidx.health.connect.client.records.BasalMetabolicRateRecord
import androidx.health.connect.client.records.BloodGlucoseRecord
import androidx.health.connect.client.records.BloodPressureRecord
import androidx.health.connect.client.records.BodyFatRecord
import androidx.health.connect.client.records.BodyTemperatureRecord
import androidx.health.connect.client.records.DistanceRecord
import androidx.health.connect.client.records.ExerciseSessionRecord
import androidx.health.connect.client.records.FloorsClimbedRecord
import androidx.health.connect.client.records.HeartRateRecord
import androidx.health.connect.client.records.HeightRecord
import androidx.health.connect.client.records.HydrationRecord
import androidx.health.connect.client.records.LeanBodyMassRecord
import androidx.health.connect.client.records.NutritionRecord
import androidx.health.connect.client.records.OxygenSaturationRecord
import androidx.health.connect.client.records.Record
import androidx.health.connect.client.records.RespiratoryRateRecord
import androidx.health.connect.client.records.RestingHeartRateRecord
import androidx.health.connect.client.records.SleepSessionRecord
import androidx.health.connect.client.records.StepsRecord
import androidx.health.connect.client.records.Vo2MaxRecord
import androidx.health.connect.client.records.WeightRecord
import androidx.health.connect.client.records.metadata.DataOrigin
import androidx.health.connect.client.request.ChangesTokenRequest
import androidx.health.connect.client.request.ReadRecordsRequest
import androidx.health.connect.client.time.TimeRangeFilter
import org.json.JSONArray
import org.json.JSONException
import org.json.JSONObject
import java.io.File
import java.io.IOException
import java.time.Instant
import java.time.ZoneId
import java.time.ZoneOffset
import kotlin.reflect.KClass

/**
 * Reading Health Connect failed in a way worth saying. `unsupported` when
 * the phone cannot do it at all (no Health Connect), which the shell turns
 * into `Error::Unsupported`.
 */
class HealthError(message: String, val unsupported: Boolean = false) : Exception(message)

/**
 * Health Connect, read incrementally for the computer's Health app
 * (docs/plans/phone.md, "Health from the phone" and "Health").
 *
 * **What is read.** One Health Connect record type for each Android kind of
 * the contract ([TYPES]), each mapped to the kinds and units the computer's
 * `phone::parse` reads: records that hold several values are split (blood
 * pressure, nutrition), a heart-rate series is sent sample by sample, a
 * sleep session as its stages, an exercise session as a workout (its
 * Health Connect id as `externalId`). A distance is a ride's or a swim's
 * when the same app wrote a cycling or swimming session around it, and
 * left out when the session around it is another not on foot
 * ([Readings.distanceKind]). Only the types the person allowed are read;
 * the others are left alone until they are allowed. Not read: heart-rate
 * variability and total calories, which the computer skips on purpose, and
 * mindfulness sessions, which Health Connect offers only where its
 * mindfulness feature is present and which this reader does not yet ask
 * for.
 *
 * **How far.** Health Connect keeps a change token per record type, valid
 * for 30 days, which answers what was written or changed since it was
 * taken. The first time a type is read, a token is taken *first* and then
 * the last 30 days are read page by page (`readRecords`), so nothing
 * written while the backfill runs is missed; afterwards only the changes
 * are read. A token that expired (the phone was not read for a month) is
 * taken again and the 30 days read again; the vault keeps one of each
 * sample, so reading something twice does no harm. Deletions are not sent,
 * and records this app wrote are skipped, except in a debug build, whose
 * only records are the ones [DebugSeed] wrote to be read back.
 *
 * **Records changed on the phone.** An app may update a record it wrote --
 * the hour's step count that keeps growing, a sleep session rewritten once
 * its stages are known -- and Health Connect hands it back as a change with
 * the same id. The vault knows a reading only by its time and value, so the
 * new value would land beside the old one. The phone therefore keeps what
 * it sent for each record of the last [KEEP_SENT_DAYS] days, by id, in a
 * file of its own ([SENT_FILE]); a record read again with other readings is
 * sent whole and the readings it no longer has go in the batch's `retract`,
 * which the vault takes back before filing the rest ([Readings.decide]). A
 * basal metabolic rate, sent as the energy of the whole local day it was
 * read on, is kept under an id of its app and day, so that a later reading
 * that day replaces the earlier one. Not kept: heart-rate series, which an
 * app updates only by adding samples, and which would make the file many
 * megabytes; the samples sent before come again unchanged, and do no harm.
 *
 * **In batches.** One read gathers about [MAX_RECORDS] records and stops,
 * partway through a page if need be; `more` says there is more. Where it
 * got to travels in the cursor, which is kept (committed) only once the
 * computer has taken the batch: a read that is not committed is simply read
 * again. The cursor is this class's own JSON -- the tokens to carry on
 * from, the backfill still to do, where in a page to carry on, and what
 * this batch sent for each record that changed -- and opaque to Rust.
 *
 * Every call that touches Health Connect suspends; the plugin calls them
 * from its own coroutine scope, off the main thread.
 */
class Health(context: Context) {
  private val context: Context = context.applicationContext
  private val prefs = this.context.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
  private val labels = AppLabels(this.context)
  /**
   * What was sent for each record, as committed: a file and not a
   * preference, since it runs to thousands of records, and preferences are
   * held in memory for as long as the process lives.
   */
  private val sentFile = AtomicFile(File(this.context.noBackupFilesDir, SENT_FILE))

  /** Health Connect's status on this phone: one of `HealthConnectClient.SDK_*`. */
  fun sdkStatus(): Int = HealthConnectClient.getSdkStatus(context, PROVIDER)

  fun available(): Boolean = sdkStatus() == HealthConnectClient.SDK_AVAILABLE

  /** Why Health Connect cannot be used, for the settings page; null when it can. */
  fun note(status: Int = sdkStatus()): String? = when (status) {
    HealthConnectClient.SDK_AVAILABLE -> null
    // Also what Android 9 to 13 answers when the app is not installed at all.
    HealthConnectClient.SDK_UNAVAILABLE_PROVIDER_UPDATE_REQUIRED -> "Health Connect needs to be installed or updated"
    else -> if (Build.VERSION.SDK_INT < 28) {
      "Health Connect needs Android 9 or later"
    } else {
      "Health Connect is not available on this phone"
    }
  }

  /** Health Connect's page in the Play Store, to install or update it. */
  fun storeIntent(): Intent =
    Intent(Intent.ACTION_VIEW, Uri.parse("market://details?id=$PROVIDER&url=healthconnect%3A%2F%2Fonboarding"))
      .setPackage("com.android.vending")
      .putExtra("overlay", true)
      .putExtra("callerId", context.packageName)

  /** The same page on the web, for a phone without the Play Store app. */
  fun storeWebIntent(): Intent =
    Intent(Intent.ACTION_VIEW, Uri.parse("https://play.google.com/store/apps/details?id=$PROVIDER"))

  /**
   * The intent that asks the person for the read permissions (and `extra`
   * ones). Launched through an activity-result launcher: from Android 14
   * Health Connect's contract hands back a permission request that only an
   * `ActivityResultRegistry` knows how to carry out.
   */
  fun requestIntent(extra: Set<String> = emptySet()): Intent =
    PermissionController.createRequestPermissionResultContract().createIntent(context, READ_PERMISSIONS + extra)

  private fun client(): HealthConnectClient = HealthConnectClient.getOrCreate(context)

  /** The permissions Health Connect has granted this app. */
  suspend fun granted(): Set<String> = client().permissionController.getGrantedPermissions()

  /**
   * Reading is allowed, as `NativeStatus.healthPermitted` means it: at least
   * one of the types read -- the same rule [read] goes by, which reads
   * whatever subset was allowed.
   */
  suspend fun permitted(): Boolean {
    if (!available()) return false
    return try {
      granted().any { it in READ_PERMISSIONS }
    } catch (e: Exception) {
      false
    }
  }

  // ----- Reading ---------------------------------------------------------------

  /**
   * The next batch since the last committed cursor: `{batch, cursor, more}`,
   * `batch` a `PhoneHealthBatch`. Throws [HealthError] when Health Connect
   * is missing or allows nothing; whatever Health Connect itself throws
   * (a permission taken away mid-read, its rate limit) passes through.
   */
  suspend fun read(): JSONObject {
    val status = sdkStatus()
    if (status != HealthConnectClient.SDK_AVAILABLE) {
      throw HealthError(note(status) ?: "Health Connect is not available", unsupported = true)
    }
    val client = client()
    val granted = client.permissionController.getGrantedPermissions()
    val allowed = TYPES.filter { HealthPermission.getReadPermission(it.record) in granted }
    if (allowed.isEmpty()) {
      throw HealthError("Health Connect has not allowed Jatayu to read anything; connect it again from Health → Sources")
    }
    val exercisesAllowed = HealthPermission.getReadPermission(ExerciseSessionRecord::class) in granted
    val state = State.load(prefs)
    val now = System.currentTimeMillis()
    val since = now - BACKFILL_DAYS * DAY_MS
    val skipOwn = (context.applicationInfo.flags and ApplicationInfo.FLAG_DEBUGGABLE) == 0
    val batch = Batch(context.packageName, skipOwn, this::sourceName, loadSent())

    // Add a page's records from `from` on until the read is full: the index
    // of the first left out, or the page's size when none was. Called only
    // with room in the read, so at least one is always added.
    suspend fun gather(records: List<Record>, from: Int): Int {
      if (from >= records.size) return records.size
      val rest = records.subList(from, records.size)
      val exercises = if (exercisesAllowed) exercisesAround(client, rest) else emptyMap()
      var i = from
      while (i < records.size) {
        batch.add(records[i], exercises)
        i++
        if (batch.size >= MAX_RECORDS) break
      }
      return i
    }

    // A type allowed now that has no token: take one before reading any of
    // it, then read its last 30 days.
    for (type in allowed) {
      if (type.name in state.tokens) continue
      state.tokens[type.name] = client.getChangesToken(ChangesTokenRequest(setOf(type.record)))
      state.partial.remove(type.name)
      state.backfill.removeAll { it.type == type.name }
      state.backfill.add(Backfill(type.name, since, now, null))
    }

    // The backfill first, page by page.
    while (state.backfill.isNotEmpty() && batch.size < MAX_RECORDS) {
      val entry = state.backfill[0]
      val type = allowed.firstOrNull { it.name == entry.type }
      if (type == null) {
        // No longer allowed: forget its token too, so that allowing it
        // again starts it over with a fresh token and backfill.
        state.backfill.removeAt(0)
        state.tokens.remove(entry.type)
        state.partial.remove(entry.type)
        continue
      }
      val page = backfillPage(client, type, entry)
      val from = if (page.token != entry.page) {
        0
      } else {
        Readings.resumeAt(page.records.map { recordId(it) }, entry.skip, entry.after)
      }
      val stop = gather(page.records, from)
      if (stop < page.records.size) {
        // Full partway through the page: the next read carries on in it.
        state.backfill[0] = entry.copy(
          page = page.token,
          skip = stop,
          after = recordId(page.records[stop - 1]).ifEmpty { null },
        )
        break
      }
      if (page.next.isNullOrEmpty()) {
        state.backfill.removeAt(0)
      } else {
        state.backfill[0] = entry.copy(page = page.next, skip = 0, after = null)
      }
    }

    // Then what changed since each token, once the backfill is done.
    var more = false
    if (state.backfill.isEmpty()) {
      types@ for (type in allowed) {
        if (batch.size >= MAX_RECORDS) {
          more = true
          break
        }
        var token = state.tokens[type.name] ?: continue
        while (true) {
          val response = try {
            client.getChanges(token)
          } catch (e: IllegalArgumentException) {
            // A token Health Connect no longer knows (its data was cleared):
            // the same as one that expired.
            null
          }
          if (response == null || response.changesTokenExpired) {
            state.tokens[type.name] = client.getChangesToken(ChangesTokenRequest(setOf(type.record)))
            state.partial.remove(type.name)
            state.backfill.add(Backfill(type.name, since, now, null))
            break
          }
          val records = response.changes.mapNotNull { (it as? UpsertionChange)?.record }
          val held = state.partial[type.name]
          val from = if (held == null) 0 else Readings.resumeAt(records.map { recordId(it) }, held.skip, held.after)
          val stop = gather(records, from)
          if (stop < records.size) {
            // Full partway through the changes: the token stays where it
            // is, and the next read carries on after the last one sent.
            state.partial[type.name] = Resume(stop, recordId(records[stop - 1]).ifEmpty { null })
            more = true
            break@types
          }
          state.partial.remove(type.name)
          token = response.nextChangesToken
          state.tokens[type.name] = token
          if (!response.hasMore) break
          if (batch.size >= MAX_RECORDS) {
            more = true
            break
          }
        }
      }
    }
    if (state.backfill.isNotEmpty()) more = true

    val gathered = batch.finish()
    state.sent.putAll(gathered.sent)
    return JSONObject()
      .put("batch", gathered.batch)
      .put("cursor", state.toJson())
      .put("more", more)
  }

  /**
   * One page of a backfill. A page token kept from an earlier read that
   * Health Connect no longer takes starts that type's backfill over (the
   * page answered then has no token).
   */
  private suspend fun backfillPage(client: HealthConnectClient, type: HcType<*>, entry: Backfill): Page {
    val filter = TimeRangeFilter.between(Instant.ofEpochMilli(entry.from), Instant.ofEpochMilli(entry.to))
    return try {
      type.page(client, filter, entry.page)
    } catch (e: IllegalArgumentException) {
      if (entry.page == null) throw e
      type.page(client, filter, null)
    }
  }

  /**
   * The exercise sessions around the distances among `records`, by the app
   * that wrote them: what [Readings.distanceKind] tells a ride's distance
   * from a walk's by. Asked of Health Connect, not looked for in the batch,
   * since sessions and distances come under separate tokens and pages. A day
   * either side, for a session that starts before a distance and ends after
   * it, whichever way Health Connect matches a stretch of time.
   */
  private suspend fun exercisesAround(client: HealthConnectClient, records: List<Record>): Map<String, List<Exercise>> {
    val distances = records.filterIsInstance<DistanceRecord>()
    if (distances.isEmpty()) return emptyMap()
    val origins: Set<DataOrigin> = distances.map { it.metadata.dataOrigin }.toSet()
    val filter = TimeRangeFilter.between(
      distances.minOf { it.startTime }.minusMillis(DAY_MS),
      distances.maxOf { it.endTime }.plusMillis(DAY_MS),
    )
    val out = HashMap<String, MutableList<Exercise>>()
    var token: String? = null
    do {
      val response = client.readRecords(
        ReadRecordsRequest(ExerciseSessionRecord::class, filter, dataOriginFilter = origins, pageSize = PAGE, pageToken = token),
      )
      for (session in response.records) {
        out.getOrPut(session.metadata.dataOrigin.packageName) { ArrayList() }
          .add(Exercise(session.exerciseType, session.startTime.toEpochMilli(), session.endTime.toEpochMilli()))
      }
      token = response.pageToken
    } while (!token.isNullOrEmpty())
    return out
  }

  /**
   * The computer has taken the batch `cursor` came with: carry on from it.
   * What the batch sent for each record goes into the file first, so that
   * a commit cut short leaves the batch to be read again, never the
   * cursor moved on past records whose readings were not kept.
   */
  fun commit(cursor: String) {
    val state = State.parse(cursor) ?: throw HealthError("That is not a health cursor this phone made")
    if (state.sent.isNotEmpty()) {
      val sent = loadSent()
      sent.putAll(state.sent)
      val forget = System.currentTimeMillis() - KEEP_SENT_DAYS * DAY_MS
      sent.values.removeAll { it.at < forget }
      saveSent(sent)
    }
    state.save(prefs)
  }

  /** Forget where reading had got to: the next read takes new tokens and backfills. */
  fun reset() {
    prefs.edit().clear().commit()
    sentFile.delete()
  }

  /** What was sent for each record, as committed; empty when the file is missing or cannot be read. */
  private fun loadSent(): MutableMap<String, Sent> = try {
    Sent.parseMap(String(sentFile.readFully(), Charsets.UTF_8))
  } catch (e: IOException) {
    LinkedHashMap()
  }

  private fun saveSent(sent: Map<String, Sent>) {
    val out = sentFile.startWrite()
    try {
      out.write(Sent.mapJson(sent).toString().toByteArray(Charsets.UTF_8))
      sentFile.finishWrite(out)
    } catch (e: IOException) {
      sentFile.failWrite(out)
      throw e
    }
  }

  /**
   * Who wrote a record, as the vault shows it: the app's name. Steps the
   * phone counted itself come from Android (`android`, or since mid-2026 a
   * made-up package per phone, `com.android.healthconnect.phone.…`), which
   * has no name a person would know; they are filed under the phone's model.
   */
  private fun sourceName(app: String): String = when {
    app.isEmpty() -> ""
    app == "android" || app.startsWith("com.android.healthconnect.phone") ->
      Build.MODEL?.trim()?.ifEmpty { null } ?: "This phone"
    else -> labels.label(app)
  }

  // ----- The cursor ------------------------------------------------------------

  /**
   * Part of a backfill still to read: one type, `from` to `to`, from page
   * `page`; `skip` records of that page already sent, the last of them
   * `after`, when a read was full partway through it.
   */
  private data class Backfill(
    val type: String,
    val from: Long,
    val to: Long,
    val page: String?,
    val skip: Int = 0,
    val after: String? = null,
  )

  /** Where a read was full partway through a page of changes: `skip` sent, the last of them `after`. */
  private data class Resume(val skip: Int, val after: String?)

  /**
   * Where reading has got to: a token per type, the backfill still to do,
   * by type where a page of changes was left partway, and -- in a cursor
   * only -- what its batch sent for each record that changed, kept in the
   * file when it is committed.
   */
  private class State(
    val tokens: MutableMap<String, String>,
    val backfill: MutableList<Backfill>,
    val partial: MutableMap<String, Resume>,
    val sent: MutableMap<String, Sent>,
  ) {
    fun toJson(): String = JSONObject()
      .put("v", 1)
      .put("tokens", tokensJson())
      .put("backfill", backfillJson())
      .put("partial", partialJson())
      .put("sent", Sent.mapJson(sent))
      .toString()

    private fun tokensJson(): JSONObject {
      val t = JSONObject()
      for ((type, token) in tokens) t.put(type, token)
      return t
    }

    private fun backfillJson(): JSONArray {
      val array = JSONArray()
      for (b in backfill) {
        val o = JSONObject().put("type", b.type).put("from", b.from).put("to", b.to)
        if (b.page != null) o.put("page", b.page)
        if (b.skip > 0) o.put("skip", b.skip)
        if (b.after != null) o.put("after", b.after)
        array.put(o)
      }
      return array
    }

    private fun partialJson(): JSONObject {
      val o = JSONObject()
      for ((type, at) in partial) {
        val r = JSONObject().put("skip", at.skip)
        if (at.after != null) r.put("after", at.after)
        o.put(type, r)
      }
      return o
    }

    fun save(prefs: SharedPreferences) {
      prefs.edit()
        .putString(COMMITTED, tokensJson().toString())
        .putString(BACKFILL, backfillJson().toString())
        .putString(PARTIAL, partialJson().toString())
        .putBoolean(BACKFILL_DONE, backfill.isEmpty())
        .commit()
    }

    companion object {
      fun load(prefs: SharedPreferences): State = State(
        tokens(prefs.getString(COMMITTED, null)?.let { obj(it) }),
        backfill(prefs.getString(BACKFILL, null)?.let { array(it) }),
        partial(prefs.getString(PARTIAL, null)?.let { obj(it) }),
        LinkedHashMap(),
      )

      fun parse(text: String): State? {
        val o = obj(text) ?: return null
        if (o.optInt("v", 0) != 1) return null
        return State(
          tokens(o.optJSONObject("tokens")),
          backfill(o.optJSONArray("backfill")),
          partial(o.optJSONObject("partial")),
          Sent.parseMap(o.optJSONObject("sent")),
        )
      }

      private fun obj(text: String): JSONObject? = try {
        JSONObject(text)
      } catch (e: JSONException) {
        null
      }

      private fun array(text: String): JSONArray? = try {
        JSONArray(text)
      } catch (e: JSONException) {
        null
      }

      private fun tokens(o: JSONObject?): MutableMap<String, String> {
        val out = LinkedHashMap<String, String>()
        if (o == null) return out
        val keys = o.keys()
        while (keys.hasNext()) {
          val key = keys.next()
          val token = o.opt(key) as? String ?: continue
          if (token.isNotEmpty()) out[key] = token
        }
        return out
      }

      private fun backfill(a: JSONArray?): MutableList<Backfill> {
        val out = ArrayList<Backfill>()
        if (a == null) return out
        for (i in 0 until a.length()) {
          val o = a.optJSONObject(i) ?: continue
          val type = o.opt("type") as? String ?: continue
          val from = o.optLong("from", -1)
          val to = o.optLong("to", -1)
          if (from < 0 || to <= from) continue
          out.add(
            Backfill(
              type, from, to,
              (o.opt("page") as? String)?.ifEmpty { null },
              o.optInt("skip", 0).coerceAtLeast(0),
              (o.opt("after") as? String)?.ifEmpty { null },
            ),
          )
        }
        return out
      }

      private fun partial(o: JSONObject?): MutableMap<String, Resume> {
        val out = LinkedHashMap<String, Resume>()
        if (o == null) return out
        val keys = o.keys()
        while (keys.hasNext()) {
          val type = keys.next()
          val r = o.optJSONObject(type) ?: continue
          out[type] = Resume(r.optInt("skip", 0).coerceAtLeast(0), (r.opt("after") as? String)?.ifEmpty { null })
        }
        return out
      }
    }
  }

  companion object {
    /** Health Connect's own package: its app on Android 9 to 13. */
    const val PROVIDER = "com.google.android.apps.healthdata"
    private const val PREFS = "jatayu.phone.health"
    private const val COMMITTED = "committed"
    private const val BACKFILL = "backfill"
    private const val BACKFILL_DONE = "backfillDone"
    private const val PARTIAL = "partial"
    /** In the app's no-backup files: what was sent for each record, `{id: {t, r}}`. */
    private const val SENT_FILE = "jatayu.phone.health.sent.json"
    private const val BACKFILL_DAYS = 30L
    /**
     * How long what was sent for a record is kept: a day past the backfill,
     * so that a record the backfill read is still known when it changes.
     */
    private const val KEEP_SENT_DAYS = 31L
    private const val DAY_MS = 24 * 60 * 60 * 1000L
    /**
     * About this many records a read: once it has them it stops, partway
     * through a page if need be, and the cursor says where to carry on. The
     * samples of one heart-rate series are never split, so one long series
     * can take a read over it.
     */
    private const val MAX_RECORDS = 5_000
    private const val PAGE = 1_000
    /**
     * Heart rate comes in series of many samples each (a watch may write
     * hundreds to a record), so in small pages: a page cut short is read
     * again from its start by the next read.
     */
    private const val HEART_RATE_PAGE = 20

    /** The record types read, each under the name its token is kept by. */
    private val TYPES: List<HcType<*>> = listOf(
      HcType("Steps", StepsRecord::class, PAGE),
      HcType("Distance", DistanceRecord::class, PAGE),
      HcType("ActiveCaloriesBurned", ActiveCaloriesBurnedRecord::class, PAGE),
      HcType("BasalMetabolicRate", BasalMetabolicRateRecord::class, PAGE),
      HcType("FloorsClimbed", FloorsClimbedRecord::class, PAGE),
      HcType("HeartRate", HeartRateRecord::class, HEART_RATE_PAGE),
      HcType("RestingHeartRate", RestingHeartRateRecord::class, PAGE),
      HcType("Vo2Max", Vo2MaxRecord::class, PAGE),
      HcType("RespiratoryRate", RespiratoryRateRecord::class, PAGE),
      HcType("OxygenSaturation", OxygenSaturationRecord::class, PAGE),
      HcType("Weight", WeightRecord::class, PAGE),
      HcType("Height", HeightRecord::class, PAGE),
      HcType("BodyFat", BodyFatRecord::class, PAGE),
      HcType("LeanBodyMass", LeanBodyMassRecord::class, PAGE),
      HcType("BodyTemperature", BodyTemperatureRecord::class, PAGE),
      HcType("BloodPressure", BloodPressureRecord::class, PAGE),
      HcType("BloodGlucose", BloodGlucoseRecord::class, PAGE),
      HcType("Hydration", HydrationRecord::class, PAGE),
      HcType("Nutrition", NutritionRecord::class, PAGE),
      HcType("SleepSession", SleepSessionRecord::class, PAGE),
      HcType("ExerciseSession", ExerciseSessionRecord::class, PAGE),
    )

    /** The read permission for each type read: what is asked for. */
    val READ_PERMISSIONS: Set<String> = TYPES.map { HealthPermission.getReadPermission(it.record) }.toSet()
  }
}

/**
 * A record's id in Health Connect, which it keeps through every update. A
 * record that comes without one (an emulator has shown an exercise session
 * with none) goes by the id its app gave it, which lasts as well; with
 * neither, "", and nothing is kept for it.
 */
private fun recordId(record: Record): String {
  val id = record.metadata.id
  if (id.isNotBlank()) return id
  val own = record.metadata.clientRecordId
  return if (own.isNullOrBlank()) "" else "client:${record.metadata.dataOrigin.packageName}:$own"
}

/** What a basal metabolic rate is held under, before its app and local day: `bmr:<package>:<yyyy-mm-dd>`. */
private const val BASAL_ID = "bmr:"

/** One page of a type's records: the token it was read with, and the token of the next page (none at the end). */
private class Page(val records: List<Record>, val token: String?, val next: String?)

/** A Health Connect record type, read a page at a time. */
private class HcType<T : Record>(val name: String, val record: KClass<T>, private val pageSize: Int) {
  suspend fun page(client: HealthConnectClient, filter: TimeRangeFilter, token: String?): Page {
    val response = client.readRecords(
      ReadRecordsRequest(record, filter, ascendingOrder = true, pageSize = pageSize, pageToken = token),
    )
    return Page(response.records, token, response.pageToken)
  }
}

/** A batch gathered: the `PhoneHealthBatch`, and what it sent for each record that changed. */
private class Gathered(val batch: JSONObject, val sent: Map<String, Sent>)

/**
 * A `PhoneHealthBatch` being gathered: records in the contract's Android
 * kinds and units, and workouts. A value that is not a finite number is
 * left out (JSON cannot hold it, and the computer could not use it).
 *
 * Each record with an id is held by it until [finish], which weighs what
 * it has now against `sent`, what was sent for it before ([Readings]);
 * read twice in one batch (in the backfill, then among the changes), the
 * later reading of it stands.
 */
private class Batch(
  private val own: String,
  private val skipOwn: Boolean,
  private val sourceName: (String) -> String,
  private val sent: Map<String, Sent>,
) {
  /** Readings sent as they are: heart-rate samples, and records without an id. */
  private val loose = ArrayList<Reading>()
  /** Records by id (a basal rate by its app and day): their readings now. */
  private val held = LinkedHashMap<String, Sent>()
  private var heldReadings = 0
  private val workouts = JSONArray()

  val size: Int
    get() = loose.size + heldReadings + workouts.length()

  fun finish(): Gathered {
    val records = JSONArray()
    val retract = JSONArray()
    val keep = LinkedHashMap<String, Sent>()
    for (reading in loose) records.put(reading.toJson())
    for ((id, now) in held) {
      val before = sent[id]
      val outcome = if (id.startsWith(BASAL_ID)) Readings.decideLatest(before, now) else Readings.decide(before, now)
      for (reading in outcome.send) records.put(reading.toJson())
      for (reading in outcome.retract) retract.put(reading.toJson())
      outcome.keep?.let { keep[id] = it }
    }
    val batch = JSONObject()
      .put("platform", "android")
      .put("records", records)
      .put("retract", retract)
      .put("workouts", workouts)
    return Gathered(batch, keep)
  }

  /**
   * Add `record`. `exercises` are the sessions around it by the app that
   * wrote them, which decide what a distance is.
   */
  fun add(record: Record, exercises: Map<String, List<Exercise>>) {
    val origin = record.metadata.dataOrigin.packageName
    if (skipOwn && origin == own) return
    val source = sourceName(origin)
    val out = ArrayList<Reading>()

    // An amount over a record's stretch of time, given the record's own
    // start, end and offset (the library's common interface for interval
    // records, `IntervalRecord`, is internal to it); the record's time is
    // its end.
    fun span(start: Instant, end: Instant, offset: ZoneOffset?, kind: String, value: Double, unit: String): Instant {
      reading(kind, start, end, offset, value, unit, source)?.let { out.add(it) }
      return end
    }

    // A reading at one moment, which is the record's time.
    fun point(kind: String, at: Instant, offset: ZoneOffset?, value: Double, unit: String): Instant {
      reading(kind, at, at, offset, value, unit, source)?.let { out.add(it) }
      return at
    }

    val at: Instant = when (record) {
      is StepsRecord -> span(record.startTime, record.endTime, record.startZoneOffset, "Steps", record.count.toDouble(), "count")
      is DistanceRecord -> {
        val kind = Readings.distanceKind(
          record.startTime.toEpochMilli(), record.endTime.toEpochMilli(), exercises[origin].orEmpty(),
        )
        if (kind == null) {
          record.endTime
        } else {
          span(record.startTime, record.endTime, record.startZoneOffset, kind, record.distance.inMeters, "m")
        }
      }
      is ActiveCaloriesBurnedRecord ->
        span(record.startTime, record.endTime, record.startZoneOffset, "ActiveCaloriesBurned", record.energy.inKilocalories, "kcal")
      is BasalMetabolicRateRecord -> {
        basal(record, origin, source)
        return
      }
      is FloorsClimbedRecord -> span(record.startTime, record.endTime, record.startZoneOffset, "FloorsClimbed", record.floors, "count")
      is HeartRateRecord -> {
        for (sample in record.samples) {
          reading("HeartRate", sample.time, sample.time, record.startZoneOffset, sample.beatsPerMinute.toDouble(), "count/min", source)
            ?.let { loose.add(it) }
        }
        return
      }
      is RestingHeartRateRecord -> point("RestingHeartRate", record.time, record.zoneOffset, record.beatsPerMinute.toDouble(), "count/min")
      is Vo2MaxRecord -> point("Vo2Max", record.time, record.zoneOffset, record.vo2MillilitersPerMinuteKilogram, "mL/kg/min")
      is RespiratoryRateRecord -> point("RespiratoryRate", record.time, record.zoneOffset, record.rate, "count/min")
      is OxygenSaturationRecord -> point("OxygenSaturation", record.time, record.zoneOffset, record.percentage.value, "%")
      is WeightRecord -> point("Weight", record.time, record.zoneOffset, record.weight.inKilograms, "kg")
      is HeightRecord -> point("Height", record.time, record.zoneOffset, record.height.inMeters, "m")
      is BodyFatRecord -> point("BodyFat", record.time, record.zoneOffset, record.percentage.value, "%")
      is LeanBodyMassRecord -> point("LeanBodyMass", record.time, record.zoneOffset, record.mass.inKilograms, "kg")
      is BodyTemperatureRecord -> point("BodyTemperature", record.time, record.zoneOffset, record.temperature.inCelsius, "degC")
      is BloodPressureRecord -> {
        point("BloodPressureSystolic", record.time, record.zoneOffset, record.systolic.inMillimetersOfMercury, "mmHg")
        point("BloodPressureDiastolic", record.time, record.zoneOffset, record.diastolic.inMillimetersOfMercury, "mmHg")
      }
      is BloodGlucoseRecord ->
        point("BloodGlucose", record.time, record.zoneOffset, record.level.inMilligramsPerDeciliter, "mg/dL")
      is HydrationRecord -> span(record.startTime, record.endTime, record.startZoneOffset, "Hydration", record.volume.inMilliliters, "mL")
      is NutritionRecord -> {
        fun one(kind: String, value: Double?, unit: String) {
          if (value != null) span(record.startTime, record.endTime, record.startZoneOffset, kind, value, unit)
        }
        one("NutritionEnergy", record.energy?.inKilocalories, "kcal")
        one("NutritionProtein", record.protein?.inGrams, "g")
        one("NutritionCarbs", record.totalCarbohydrate?.inGrams, "g")
        one("NutritionFat", record.totalFat?.inGrams, "g")
        one("NutritionFiber", record.dietaryFiber?.inGrams, "g")
        one("NutritionSugar", record.sugar?.inGrams, "g")
        one("NutritionSodium", record.sodium?.inMilligrams, "mg")
        one("NutritionCaffeine", record.caffeine?.inMilligrams, "mg")
        record.endTime
      }
      is SleepSessionRecord -> {
        // Its stages, each a `SleepStage` reading carrying Health Connect's
        // own stage number; a session with no stages is one stretch of
        // plain sleep (2).
        if (record.stages.isEmpty()) {
          span(record.startTime, record.endTime, record.startZoneOffset, "SleepStage", 2.0, "")
        }
        for (stage in record.stages) {
          span(stage.startTime, stage.endTime, record.startZoneOffset, "SleepStage", stage.stage.toDouble(), "")
        }
        record.endTime
      }
      is ExerciseSessionRecord -> {
        workout(record, source)
        return
      }
      else -> return
    }

    val id = recordId(record)
    if (id.isEmpty()) {
      loose.addAll(out)
    } else {
      hold(id, Sent(at.toEpochMilli(), out), latest = false)
    }
  }

  /** Hold `now` as record `id`'s readings; with `latest`, only if it was read no earlier than what is held. */
  private fun hold(id: String, now: Sent, latest: Boolean) {
    val before = held[id]
    if (before != null) {
      if (latest && before.at > now.at) return
      heldReadings -= before.readings.size
    }
    held[id] = now
    heldReadings += now.readings.size
  }

  private fun offsetMin(at: Instant, offset: ZoneOffset?): Int =
    (offset ?: ZoneId.systemDefault().rules.getOffset(at)).totalSeconds / 60

  private fun reading(
    kind: String,
    start: Instant,
    end: Instant,
    offset: ZoneOffset?,
    value: Double,
    unit: String,
    source: String,
  ): Reading? {
    if (!value.isFinite() || end.isBefore(start)) return null
    return Reading(kind, start.toString(), end.toString(), value, unit, source, offsetMin(start, offset))
  }

  /**
   * A basal metabolic rate is a rate (kcal a day) read at one moment, where
   * the computer wants energy over a stretch of time. The reading is taken
   * to stand for the local day it was read on: that day's basal energy is
   * the rate. An app that writes it several times a day would otherwise
   * count the day several times over, so it is held under one id for the
   * app and the day, and the latest reading of the day is the one sent --
   * this batch's latest, and, against what was sent before, the latest of
   * all ([Readings.decideLatest]).
   */
  private fun basal(record: BasalMetabolicRateRecord, origin: String, source: String) {
    val offset = record.zoneOffset ?: ZoneId.systemDefault().rules.getOffset(record.time)
    val day = record.time.atOffset(offset).toLocalDate()
    val dayStart = day.atStartOfDay().toInstant(offset)
    val energy = reading(
      "BasalMetabolicRate", dayStart, dayStart.plusSeconds(24 * 60 * 60), offset,
      record.basalMetabolicRate.inKilocaloriesPerDay, "kcal", source,
    ) ?: return
    hold("$BASAL_ID$origin:$day", Sent(record.time.toEpochMilli(), listOf(energy)), latest = true)
  }

  private fun workout(record: ExerciseSessionRecord, source: String) {
    if (record.endTime.isBefore(record.startTime)) return
    val title = record.title?.trim()?.ifEmpty { null }
    val activity = activity(record.exerciseType)
    val name = when {
      title != null -> title
      activity != null -> ""
      else -> otherName(record.exerciseType) ?: "Workout"
    }
    val workout = JSONObject()
      .put("activity", activity ?: "other")
      .put("name", name)
      .put("start", record.startTime.toString())
      .put("end", record.endTime.toString())
      .put("offsetMin", offsetMin(record.startTime, record.startZoneOffset))
      .put("source", source)
      .put("externalId", recordId(record))
    indoor(record.exerciseType)?.let { workout.put("indoor", it) }
    workouts.put(workout)
  }

  /** Health Connect's exercise type as the vault's `Activity` (snake_case), or null for `other`. */
  private fun activity(type: Int): String? = when (type) {
    ExerciseSessionRecord.EXERCISE_TYPE_WALKING -> "walking"
    ExerciseSessionRecord.EXERCISE_TYPE_RUNNING,
    ExerciseSessionRecord.EXERCISE_TYPE_RUNNING_TREADMILL -> "running"
    ExerciseSessionRecord.EXERCISE_TYPE_BIKING,
    ExerciseSessionRecord.EXERCISE_TYPE_BIKING_STATIONARY -> "cycling"
    ExerciseSessionRecord.EXERCISE_TYPE_SWIMMING_OPEN_WATER,
    ExerciseSessionRecord.EXERCISE_TYPE_SWIMMING_POOL -> "swimming"
    ExerciseSessionRecord.EXERCISE_TYPE_HIKING -> "hiking"
    ExerciseSessionRecord.EXERCISE_TYPE_ROWING,
    ExerciseSessionRecord.EXERCISE_TYPE_ROWING_MACHINE -> "rowing"
    ExerciseSessionRecord.EXERCISE_TYPE_ELLIPTICAL -> "elliptical"
    ExerciseSessionRecord.EXERCISE_TYPE_STAIR_CLIMBING,
    ExerciseSessionRecord.EXERCISE_TYPE_STAIR_CLIMBING_MACHINE -> "stair_climbing"
    ExerciseSessionRecord.EXERCISE_TYPE_STRENGTH_TRAINING,
    ExerciseSessionRecord.EXERCISE_TYPE_WEIGHTLIFTING -> "strength_training"
    ExerciseSessionRecord.EXERCISE_TYPE_CALISTHENICS,
    ExerciseSessionRecord.EXERCISE_TYPE_BOOT_CAMP -> "functional_training"
    ExerciseSessionRecord.EXERCISE_TYPE_HIGH_INTENSITY_INTERVAL_TRAINING -> "hiit"
    ExerciseSessionRecord.EXERCISE_TYPE_YOGA -> "yoga"
    ExerciseSessionRecord.EXERCISE_TYPE_PILATES -> "pilates"
    ExerciseSessionRecord.EXERCISE_TYPE_DANCING -> "dance"
    ExerciseSessionRecord.EXERCISE_TYPE_MARTIAL_ARTS -> "martial_arts"
    ExerciseSessionRecord.EXERCISE_TYPE_TENNIS -> "tennis"
    ExerciseSessionRecord.EXERCISE_TYPE_SOCCER -> "soccer"
    ExerciseSessionRecord.EXERCISE_TYPE_BASKETBALL -> "basketball"
    ExerciseSessionRecord.EXERCISE_TYPE_GOLF -> "golf"
    ExerciseSessionRecord.EXERCISE_TYPE_STRETCHING -> "cooldown"
    ExerciseSessionRecord.EXERCISE_TYPE_GUIDED_BREATHING -> "mindfulness"
    else -> null
  }

  /** A name for an exercise the vault has no activity for, when the session has no title. */
  private fun otherName(type: Int): String? = when (type) {
    ExerciseSessionRecord.EXERCISE_TYPE_BADMINTON -> "Badminton"
    ExerciseSessionRecord.EXERCISE_TYPE_BASEBALL -> "Baseball"
    ExerciseSessionRecord.EXERCISE_TYPE_BOXING -> "Boxing"
    ExerciseSessionRecord.EXERCISE_TYPE_CRICKET -> "Cricket"
    ExerciseSessionRecord.EXERCISE_TYPE_EXERCISE_CLASS -> "Exercise class"
    ExerciseSessionRecord.EXERCISE_TYPE_GYMNASTICS -> "Gymnastics"
    ExerciseSessionRecord.EXERCISE_TYPE_ICE_SKATING -> "Ice skating"
    ExerciseSessionRecord.EXERCISE_TYPE_PADDLING -> "Paddling"
    ExerciseSessionRecord.EXERCISE_TYPE_ROCK_CLIMBING -> "Climbing"
    ExerciseSessionRecord.EXERCISE_TYPE_RUGBY -> "Rugby"
    ExerciseSessionRecord.EXERCISE_TYPE_SKATING -> "Skating"
    ExerciseSessionRecord.EXERCISE_TYPE_SKIING -> "Skiing"
    ExerciseSessionRecord.EXERCISE_TYPE_SNOWBOARDING -> "Snowboarding"
    ExerciseSessionRecord.EXERCISE_TYPE_SQUASH -> "Squash"
    ExerciseSessionRecord.EXERCISE_TYPE_SURFING -> "Surfing"
    ExerciseSessionRecord.EXERCISE_TYPE_TABLE_TENNIS -> "Table tennis"
    ExerciseSessionRecord.EXERCISE_TYPE_VOLLEYBALL -> "Volleyball"
    ExerciseSessionRecord.EXERCISE_TYPE_WHEELCHAIR -> "Wheelchair"
    else -> null
  }

  /** Whether the exercise type says indoors or out, when it does. */
  private fun indoor(type: Int): Boolean? = when (type) {
    ExerciseSessionRecord.EXERCISE_TYPE_RUNNING_TREADMILL,
    ExerciseSessionRecord.EXERCISE_TYPE_BIKING_STATIONARY,
    ExerciseSessionRecord.EXERCISE_TYPE_SWIMMING_POOL,
    ExerciseSessionRecord.EXERCISE_TYPE_ROWING_MACHINE,
    ExerciseSessionRecord.EXERCISE_TYPE_STAIR_CLIMBING_MACHINE -> true
    ExerciseSessionRecord.EXERCISE_TYPE_SWIMMING_OPEN_WATER,
    ExerciseSessionRecord.EXERCISE_TYPE_HIKING -> false
    else -> null
  }
}
