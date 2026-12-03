package app.jatayu.phone

import android.content.Context
import androidx.health.connect.client.HealthConnectClient
import androidx.health.connect.client.permission.HealthPermission
import androidx.health.connect.client.records.ExerciseSessionRecord
import androidx.health.connect.client.records.HeartRateRecord
import androidx.health.connect.client.records.Record
import androidx.health.connect.client.records.SleepSessionRecord
import androidx.health.connect.client.records.StepsRecord
import androidx.health.connect.client.records.WeightRecord
import androidx.health.connect.client.records.metadata.Metadata
import androidx.health.connect.client.units.Mass
import kotlinx.coroutines.runBlocking
import java.time.Instant
import java.time.LocalDate
import java.time.LocalTime
import java.time.ZoneId
import java.time.ZonedDateTime

/**
 * Debug builds only: a day of plausible health records written into Health
 * Connect, so that reading it ([Health]) can be tried end to end on an
 * emulator, whose Health Connect starts empty and which has no watch.
 *
 * Yesterday, local time: steps every hour from 07:00 to 22:00, heart rate
 * every five minutes through the waking day, the night before as a sleep
 * session with stages, a weight in the morning and a 35-minute run in the
 * evening. Each record carries a client id made from the day and what it is,
 * so seeding the same day again replaces the records rather than adding
 * copies; the version is the time of seeding, so the replacement shows up
 * as a change for the next read.
 *
 * Main code reaches this only by name ([PhonePlugin.healthSeed]); it and
 * the write permissions it needs are in the debug source set alone, so a
 * release build has neither.
 */
object DebugSeed {
  /** What the seed needs Health Connect to allow. */
  @JvmStatic
  fun permissions(): Set<String> = setOf(
    HealthPermission.getWritePermission(StepsRecord::class),
    HealthPermission.getWritePermission(HeartRateRecord::class),
    HealthPermission.getWritePermission(SleepSessionRecord::class),
    HealthPermission.getWritePermission(WeightRecord::class),
    HealthPermission.getWritePermission(ExerciseSessionRecord::class),
  )

  /** Write the records; how many. Blocks until Health Connect has them: call it off the main thread. */
  @JvmStatic
  fun seed(context: Context): Int {
    val zone = ZoneId.systemDefault()
    val day = LocalDate.now(zone).minusDays(1)
    val version = System.currentTimeMillis()
    val records = records(day, zone, version)
    runBlocking {
      HealthConnectClient.getOrCreate(context.applicationContext).insertRecords(records)
    }
    return records.size
  }

  private fun records(day: LocalDate, zone: ZoneId, version: Long): List<Record> {
    fun at(date: LocalDate, hour: Int, minute: Int): ZonedDateTime = ZonedDateTime.of(date, LocalTime.of(hour, minute), zone)
    fun meta(what: String) = Metadata.manualEntry(clientRecordId = "jatayu-seed-$day-$what", clientRecordVersion = version)
    val out = ArrayList<Record>()

    // Steps, an hour at a time, busier at the commute and the evening run.
    val steps = listOf(420, 1150, 380, 260, 310, 890, 240, 220, 330, 410, 1240, 3900, 520, 180, 90)
    for ((i, count) in steps.withIndex()) {
      val start = at(day, 7 + i, 0)
      val end = start.plusHours(1)
      out.add(
        StepsRecord(
          startTime = start.toInstant(),
          startZoneOffset = start.offset,
          endTime = end.toInstant(),
          endZoneOffset = end.offset,
          count = count.toLong(),
          metadata = meta("steps-$i"),
        ),
      )
    }

    // Heart rate: one series an hour, a sample every five minutes; up during
    // the run (18:00 to 18:35).
    for (hour in 7..21) {
      val start = at(day, hour, 0)
      val end = start.plusHours(1)
      val samples = (0 until 12).map { k ->
        val time = start.plusMinutes(5L * k)
        val running = hour == 18 && k < 7
        val bpm = if (running) 138L + 4L * k else 62L + ((hour * 7 + k * 3) % 17)
        HeartRateRecord.Sample(time = time.toInstant(), beatsPerMinute = bpm)
      }
      out.add(
        HeartRateRecord(
          startTime = start.toInstant(),
          startZoneOffset = start.offset,
          endTime = end.toInstant(),
          endZoneOffset = end.offset,
          samples = samples,
          metadata = meta("heart-$hour"),
        ),
      )
    }

    // The night before: 23:10 to 06:50, in the usual cycles.
    val asleep = at(day.minusDays(1), 23, 10)
    val awake = at(day, 6, 50)
    val pattern = listOf(
      SleepSessionRecord.STAGE_TYPE_AWAKE to 12L,
      SleepSessionRecord.STAGE_TYPE_LIGHT to 40L,
      SleepSessionRecord.STAGE_TYPE_DEEP to 55L,
      SleepSessionRecord.STAGE_TYPE_LIGHT to 30L,
      SleepSessionRecord.STAGE_TYPE_REM to 25L,
      SleepSessionRecord.STAGE_TYPE_LIGHT to 45L,
      SleepSessionRecord.STAGE_TYPE_DEEP to 35L,
      SleepSessionRecord.STAGE_TYPE_LIGHT to 40L,
      SleepSessionRecord.STAGE_TYPE_REM to 35L,
      SleepSessionRecord.STAGE_TYPE_AWAKE to 5L,
      SleepSessionRecord.STAGE_TYPE_LIGHT to 50L,
      SleepSessionRecord.STAGE_TYPE_REM to 40L,
    )
    val stages = ArrayList<SleepSessionRecord.Stage>()
    var cursor: Instant = asleep.toInstant()
    for ((stage, minutes) in pattern) {
      val next = minOf(cursor.plusSeconds(minutes * 60), awake.toInstant())
      if (!next.isAfter(cursor)) break
      stages.add(SleepSessionRecord.Stage(startTime = cursor, endTime = next, stage = stage))
      cursor = next
    }
    if (cursor.isBefore(awake.toInstant())) {
      stages.add(
        SleepSessionRecord.Stage(startTime = cursor, endTime = awake.toInstant(), stage = SleepSessionRecord.STAGE_TYPE_LIGHT),
      )
    }
    out.add(
      SleepSessionRecord(
        startTime = asleep.toInstant(),
        startZoneOffset = asleep.offset,
        endTime = awake.toInstant(),
        endZoneOffset = awake.offset,
        title = "Night",
        stages = stages,
        metadata = meta("sleep"),
      ),
    )

    // A weight after getting up.
    val weighed = at(day, 7, 30)
    out.add(
      WeightRecord(
        time = weighed.toInstant(),
        zoneOffset = weighed.offset,
        weight = Mass.kilograms(72.4),
        metadata = meta("weight"),
      ),
    )

    // The evening run.
    val runStart = at(day, 18, 0)
    val runEnd = at(day, 18, 35)
    out.add(
      ExerciseSessionRecord(
        startTime = runStart.toInstant(),
        startZoneOffset = runStart.offset,
        endTime = runEnd.toInstant(),
        endZoneOffset = runEnd.offset,
        exerciseType = ExerciseSessionRecord.EXERCISE_TYPE_RUNNING,
        title = "Evening run",
        metadata = meta("run"),
      ),
    )
    return out
  }
}
