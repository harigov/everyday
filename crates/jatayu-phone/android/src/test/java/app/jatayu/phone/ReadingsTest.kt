package app.jatayu.phone

import androidx.health.connect.client.records.ExerciseSessionRecord
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * The rules of reading Health Connect that need no Health Connect
 * ([Readings]): what a record changed on the phone sends and takes back,
 * where a read cut short carries on, which distance a distance is, and what
 * is kept of it all between reads.
 */
class ReadingsTest {
  private fun steps(value: Double, start: String = "2026-12-01T14:00:00Z", end: String = "2026-12-01T15:00:00Z") =
    Reading("Steps", start, end, value, "count", "Google Fit", -300)

  private fun stage(stage: Double, start: String, end: String) = Reading("SleepStage", start, end, stage, "", "Fitbit", -300)

  private fun basal(value: Double) =
    Reading("BasalMetabolicRate", "2026-12-01T05:00:00Z", "2026-12-02T05:00:00Z", value, "kcal", "Withings", -300)

  // ----- A record read again -----------------------------------------------

  @Test
  fun aRecordSeenForTheFirstTimeIsSentAndKept() {
    val now = Sent(1_000, listOf(steps(800.0)))
    assertEquals(Outcome(listOf(steps(800.0)), emptyList(), now), Readings.decide(null, now))
    // Nothing to send, nothing to keep.
    assertEquals(Outcome(emptyList(), emptyList(), null), Readings.decide(null, Sent(1_000, emptyList())))
  }

  @Test
  fun aRecordReadAgainUnchangedSendsNothing() {
    val before = Sent(1_000, listOf(steps(800.0)))
    assertEquals(Outcome(emptyList(), emptyList(), null), Readings.decide(before, Sent(1_000, listOf(steps(800.0)))))
  }

  @Test
  fun anUpdatedCountTakesTheOldValueBack() {
    // The hour's steps grew from 800 to 1,500: sent as 1,500, with 800 taken
    // back, so the hour is not 2,300.
    val before = Sent(1_000, listOf(steps(800.0)))
    val now = Sent(1_000, listOf(steps(1_500.0)))
    assertEquals(Outcome(listOf(steps(1_500.0)), listOf(steps(800.0)), now), Readings.decide(before, now))
  }

  @Test
  fun aSessionRewrittenWithItsStagesTakesBackOnlyWhatItNoLongerHas() {
    val awake = stage(1.0, "2026-12-01T06:30:00Z", "2026-12-01T06:40:00Z")
    val before = Sent(5_000, listOf(stage(2.0, "2026-12-01T00:00:00Z", "2026-12-01T06:30:00Z"), awake))
    val deep = stage(5.0, "2026-12-01T00:00:00Z", "2026-12-01T02:00:00Z")
    val light = stage(4.0, "2026-12-01T02:00:00Z", "2026-12-01T06:30:00Z")
    val now = Sent(5_000, listOf(deep, light, awake))
    val got = Readings.decide(before, now)
    assertEquals(listOf(deep, light, awake), got.send)
    assertEquals(listOf(stage(2.0, "2026-12-01T00:00:00Z", "2026-12-01T06:30:00Z")), got.retract)
    assertEquals(now, got.keep)
  }

  @Test
  fun aRecordThatNoLongerHasAnyReadingTakesThemAllBack() {
    val before = Sent(1_000, listOf(steps(800.0)))
    val now = Sent(1_000, emptyList())
    assertEquals(Outcome(emptyList(), listOf(steps(800.0)), now), Readings.decide(before, now))
  }

  @Test
  fun aLaterBasalReadingReplacesTheDaysAndAnEarlierOneDoesNot() {
    val morning = Sent(9_000, listOf(basal(1_600.0)))
    val evening = Sent(21_000, listOf(basal(1_650.0)))
    assertEquals(Outcome(listOf(basal(1_650.0)), listOf(basal(1_600.0)), evening), Readings.decideLatest(morning, evening))
    // The morning's record arriving after the evening's was sent changes nothing.
    assertEquals(Outcome(emptyList(), emptyList(), null), Readings.decideLatest(evening, morning))
    // The same rate read again later only moves when it was read.
    val again = Sent(22_000, listOf(basal(1_650.0)))
    assertEquals(Outcome(emptyList(), emptyList(), again), Readings.decideLatest(evening, again))
  }

  // ----- Carrying on in a page -----------------------------------------------

  @Test
  fun aReadCarriesOnAfterTheLastRecordSentWhereverItIsNow() {
    val ids = listOf("a", "b", "c", "d", "e")
    assertEquals(3, Readings.resumeAt(ids, 3, "c"))
    // "a" was deleted since: the page shifted, and "d" must not be passed over.
    assertEquals(2, Readings.resumeAt(listOf("b", "c", "d", "e"), 3, "c"))
    // The last one sent is gone: from the start again.
    assertEquals(0, Readings.resumeAt(listOf("a", "b", "d", "e"), 3, "c"))
    // No ids to go by: the count, within the page.
    assertEquals(3, Readings.resumeAt(ids, 3, null))
    assertEquals(5, Readings.resumeAt(ids, 9, ""))
    assertEquals(0, Readings.resumeAt(ids, 0, null))
  }

  // ----- Distances -----------------------------------------------------------

  @Test
  fun aDistanceIsWhatTheSessionAroundItIs() {
    val ride = Exercise(ExerciseSessionRecord.EXERCISE_TYPE_BIKING, 1_000, 5_000)
    val spin = Exercise(ExerciseSessionRecord.EXERCISE_TYPE_BIKING_STATIONARY, 1_000, 5_000)
    val pool = Exercise(ExerciseSessionRecord.EXERCISE_TYPE_SWIMMING_POOL, 1_000, 5_000)
    val sea = Exercise(ExerciseSessionRecord.EXERCISE_TYPE_SWIMMING_OPEN_WATER, 1_000, 5_000)
    val run = Exercise(ExerciseSessionRecord.EXERCISE_TYPE_RUNNING, 1_000, 5_000)
    assertEquals(Readings.CYCLING, Readings.distanceKind(2_000, 3_000, listOf(ride)))
    assertEquals(Readings.CYCLING, Readings.distanceKind(2_000, 3_000, listOf(spin)))
    assertEquals(Readings.SWIMMING, Readings.distanceKind(2_000, 3_000, listOf(pool)))
    assertEquals(Readings.SWIMMING, Readings.distanceKind(2_000, 3_000, listOf(sea)))
    assertEquals(Readings.DISTANCE, Readings.distanceKind(2_000, 3_000, listOf(run)))
    assertEquals(Readings.DISTANCE, Readings.distanceKind(2_000, 3_000, emptyList()))
    // A session that does not overlap it says nothing.
    assertEquals(Readings.DISTANCE, Readings.distanceKind(5_000, 6_000, listOf(ride)))
    // A distance at one moment, inside a ride.
    assertEquals(Readings.CYCLING, Readings.distanceKind(2_000, 2_000, listOf(ride)))
  }

  @Test
  fun aDistanceInASessionNotOnFootIsLeftOut() {
    for (type in listOf(
      ExerciseSessionRecord.EXERCISE_TYPE_ROWING,
      ExerciseSessionRecord.EXERCISE_TYPE_ROWING_MACHINE,
      ExerciseSessionRecord.EXERCISE_TYPE_PADDLING,
      ExerciseSessionRecord.EXERCISE_TYPE_SKIING,
      ExerciseSessionRecord.EXERCISE_TYPE_SNOWBOARDING,
      ExerciseSessionRecord.EXERCISE_TYPE_SKATING,
      ExerciseSessionRecord.EXERCISE_TYPE_ICE_SKATING,
      ExerciseSessionRecord.EXERCISE_TYPE_SURFING,
      ExerciseSessionRecord.EXERCISE_TYPE_WHEELCHAIR,
    )) {
      assertNull(Readings.distanceKind(2_000, 3_000, listOf(Exercise(type, 1_000, 5_000))))
    }
  }

  @Test
  fun theSessionThatOverlapsADistanceMostDecides() {
    val walk = Exercise(ExerciseSessionRecord.EXERCISE_TYPE_WALKING, 0, 2_500)
    val ride = Exercise(ExerciseSessionRecord.EXERCISE_TYPE_BIKING, 2_500, 9_000)
    assertEquals(Readings.CYCLING, Readings.distanceKind(2_000, 6_000, listOf(walk, ride)))
    assertEquals(Readings.DISTANCE, Readings.distanceKind(0, 2_600, listOf(walk, ride)))
  }

  // ----- What is kept --------------------------------------------------------

  @Test
  fun whatWasSentComesBackFromItsJsonAsItWent() {
    val map = linkedMapOf(
      "id-1" to Sent(1_764_600_000_000, listOf(steps(812.0), steps(0.25, "2026-12-01T15:00:00Z", "2026-12-01T15:15:00Z"))),
      "bmr:com.withings.wiscale2:2026-12-01" to Sent(1_764_640_000_000, listOf(basal(1_650.5))),
      "id-2" to Sent(1_764_600_000_000, emptyList()),
    )
    val text = Sent.mapJson(map).toString()
    val back = Sent.parseMap(text)
    assertEquals(map, back)
    // What was sent decides the same way once read back.
    assertEquals(Outcome(emptyList(), emptyList(), null), Readings.decide(back["id-1"], map.getValue("id-1")))
  }

  @Test
  fun aReadingIsTheContractsPhoneRecord() {
    val o = steps(812.0).toJson()
    assertEquals(setOf("kind", "start", "end", "value", "unit", "source", "offsetMin"), o.keySet())
    assertEquals("Steps", o.getString("kind"))
    assertEquals(812.0, o.getDouble("value"), 0.0)
    assertEquals(-300, o.getInt("offsetMin"))
  }

  @Test
  fun whatCannotBeReadIsLeftOut() {
    assertTrue(Sent.parseMap("not json").isEmpty())
    assertTrue(Sent.parseMap(null as String?).isEmpty())
    // One reading whole, one without its times.
    val readings = JSONArray().put(steps(1.0).toJson()).put(JSONObject().put("kind", "Steps"))
    val partly = Sent.parseMap(
      JSONObject()
        .put("good", JSONObject().put("t", 5).put("r", readings))
        .put("no time", JSONObject().put("r", JSONArray()))
        .put("", JSONObject().put("t", 5).put("r", JSONArray()))
        .toString(),
    )
    assertEquals(mapOf("good" to Sent(5, listOf(steps(1.0)))), partly)
  }
}
