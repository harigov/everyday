package app.jatayu.phone

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * Rebuilding which apps were in front from Android's usage events
 * ([Usage]): the cases the rules in its doc are there for.
 */
class UsageTest {
  private val a = "com.example.alpha"
  private val b = "com.example.beta"
  private val home = "com.example.launcher"
  private val minute = 60_000L
  private val hour = 60 * minute

  private fun resumed(t: Long, app: String, activity: String = "Main") = UsageEvent(t, Usage.ACTIVITY_RESUMED, app, activity)
  private fun paused(t: Long, app: String, activity: String = "Main") = UsageEvent(t, Usage.ACTIVITY_PAUSED, app, activity)
  private fun stopped(t: Long, app: String, activity: String = "Main") = UsageEvent(t, Usage.ACTIVITY_STOPPED, app, activity)
  private fun destroyed(t: Long, app: String, activity: String = "Main") = UsageEvent(t, Usage.ACTIVITY_DESTROYED, app, activity)
  private fun event(t: Long, type: Int) = UsageEvent(t, type, "", "")

  @Test
  fun movingBetweenScreensOfOneAppIsOneRun() {
    val events = listOf(
      resumed(1_000, a, "Feed"),
      paused(5_000, a, "Feed"),
      resumed(5_005, a, "Post"),
      // The feed's late stop must not end the run.
      stopped(5_300, a, "Feed"),
      paused(9_000, a, "Post"),
      resumed(9_001, home, "Home"),
    )
    assertEquals(
      listOf(Run(a, 1_000, 9_000), Run(home, 9_001, 20_000)),
      Usage.runs(events, now = 20_000, screenOnNow = true),
    )
  }

  @Test
  fun anActivityDestroyedWithoutAPauseEndsItsRunAndAfterOneChangesNothing() {
    // Its app died while in front: no pause, so the run would stay open.
    val died = listOf(resumed(0, a), destroyed(4_000, a), resumed(9_000, b))
    assertEquals(listOf(Run(a, 0, 4_000), Run(b, 9_000, 20_000)), Usage.runs(died, 20_000, true))
    assertNull(Usage.read(died, 20_000, true).openFrom { it == a })
    // The usual way, and a screen of the same app destroyed while another
    // of its screens is in front: nothing ends early.
    val usual = listOf(
      resumed(0, a, "Feed"),
      paused(3_000, a, "Feed"),
      resumed(3_005, a, "Post"),
      stopped(3_300, a, "Feed"),
      destroyed(3_400, a, "Feed"),
      paused(8_000, a, "Post"),
      resumed(8_001, home, "Home"),
      destroyed(9_000, a, "Post"),
    )
    assertEquals(listOf(Run(a, 0, 8_000), Run(home, 8_001, 20_000)), Usage.runs(usual, 20_000, true))
  }

  @Test
  fun aPauseNotTakenUpSoonEndsTheRunWhereItPaused() {
    val events = listOf(resumed(0, a), paused(1_000, a), resumed(4_000, a), paused(6_000, a))
    assertEquals(listOf(Run(a, 0, 1_000), Run(a, 4_000, 6_000)), Usage.runs(events, 10_000, true))
  }

  @Test
  fun anotherAppComingForwardEndsAPausedRunAtOnce() {
    val events = listOf(resumed(0, a), paused(1_000, a), resumed(1_010, b), paused(3_000, b))
    assertEquals(listOf(Run(a, 0, 1_000), Run(b, 1_010, 3_000)), Usage.runs(events, 10_000, true))
  }

  @Test
  fun theScreenGoingOffEndsEveryRun() {
    val events = listOf(
      resumed(0, a),
      event(5_000, Usage.SCREEN_NON_INTERACTIVE),
      paused(5_200, a),
      event(5_300, Usage.KEYGUARD_SHOWN),
      event(60_000, Usage.SCREEN_INTERACTIVE),
      event(62_000, Usage.KEYGUARD_HIDDEN),
      resumed(62_100, a),
      paused(70_000, a),
    )
    assertEquals(listOf(Run(a, 0, 5_000), Run(a, 62_100, 70_000)), Usage.runs(events, 80_000, true))
  }

  @Test
  fun theLockScreenEndsEveryRun() {
    val events = listOf(resumed(0, a), event(7_000, Usage.KEYGUARD_SHOWN), paused(7_100, a))
    assertEquals(listOf(Run(a, 0, 7_000)), Usage.runs(events, 9_000, true))
  }

  @Test
  fun appsSideBySideHaveOverlappingRuns() {
    val events = listOf(resumed(0, a), resumed(1_000, b), paused(5_000, a), paused(8_000, b))
    assertEquals(listOf(Run(a, 0, 5_000), Run(b, 1_000, 8_000)), Usage.runs(events, 10_000, true))
  }

  @Test
  fun startupDropsRunsThatNeverEnded() {
    val events = listOf(
      resumed(0, a),
      // The battery ran out: no pause, no shutdown.
      event(100_000, Usage.DEVICE_STARTUP),
      resumed(130_000, b),
      paused(140_000, b),
    )
    assertEquals(listOf(Run(b, 130_000, 140_000)), Usage.runs(events, 150_000, true))
  }

  @Test
  fun shutdownEndsEveryRun() {
    val events = listOf(resumed(0, a), event(50_000, Usage.DEVICE_SHUTDOWN))
    assertEquals(listOf(Run(a, 0, 50_000)), Usage.runs(events, 60_000, true))
  }

  @Test
  fun aRunStillOpenEndsNowOnlyWithTheScreenOn() {
    val events = listOf(resumed(0, a))
    assertEquals(listOf(Run(a, 0, 30_000)), Usage.runs(events, 30_000, screenOnNow = true))
    assertTrue(Usage.runs(events, 30_000, screenOnNow = false).isEmpty())
    // Already ended by the screen going off: not stretched to now.
    val off = listOf(resumed(0, a), event(10_000, Usage.SCREEN_NON_INTERACTIVE))
    assertEquals(listOf(Run(a, 0, 10_000)), Usage.runs(off, 30_000, screenOnNow = true))
  }

  @Test
  fun aRunStillOpenIsKeptWithWhenItBeganScreenOnOrNot() {
    val events = listOf(resumed(1_000, a), resumed(2_000, b), paused(5_000, b))
    val on = Usage.read(events, now = 30_000, screenOnNow = true)
    assertEquals(listOf(Run(a, 1_000, 30_000), Run(b, 2_000, 5_000)), on.runs)
    assertEquals(mapOf(a to 1_000L), on.open)
    assertEquals(1_000L, on.openFrom())
    // Its end not reported yet: dropped, but still open for the next read.
    val off = Usage.read(events, now = 30_000, screenOnNow = false)
    assertEquals(listOf(Run(b, 2_000, 5_000)), off.runs)
    assertEquals(1_000L, off.openFrom())
    // Only the apps that count.
    assertNull(on.openFrom { it != a })
  }

  @Test
  fun aRunEndedIsNotOpen() {
    val ended = listOf(resumed(0, a), event(10_000, Usage.SCREEN_NON_INTERACTIVE), paused(10_100, a))
    assertNull(Usage.read(ended, 30_000, true).openFrom())
    assertNull(Usage.read(listOf(resumed(0, a), paused(4_000, a)), 30_000, true).openFrom())
  }

  @Test
  fun aReadReachesBackToAnOpenRunButNotPastWhatAndroidKeeps() {
    val now = 20 * 24 * hour
    assertEquals(now - 2 * hour, Usage.readFrom(now - 2 * hour, null, now))
    assertEquals(now - 5 * hour, Usage.readFrom(now - 2 * hour, now - 5 * hour, now))
    assertEquals(now - 2 * hour, Usage.readFrom(now - 2 * hour, now - hour, now))
    assertEquals(now - Usage.EVENTS_KEPT_MS, Usage.readFrom(now - 2 * hour, 0L, now))
    assertEquals(0L, Usage.readFrom(-hour, null, hour))
  }

  /**
   * A film watched from 20:00 to 22:00 in an app with one activity, read
   * every ten minutes since the last read, an hour back: the 20:00 resume
   * drops out of the hour at 21:05, and without the open run's start
   * carried from read to read, everything after that would be lost.
   */
  @Test
  fun aLongRunInOneActivityComesBackWholeWithItsStartCarried() {
    val t20 = 20 * hour
    val all = listOf(resumed(t20, a), paused(t20 + 2 * hour, a), resumed(t20 + 2 * hour + 500, home))
    // What Android answers for events from `from` to `to`.
    fun read(since: Long, carried: Long?, now: Long): UsageRuns {
      val from = Usage.readFrom(since - hour, carried, now)
      return Usage.read(all.filter { it.time in from until now }, now, screenOnNow = true)
    }
    var since = t20 + 5 * minute
    var carried: Long? = null
    var last = UsageRuns(emptyList(), emptyMap())
    while (since < t20 + 2 * hour) {
      val now = since + 10 * minute
      last = read(since, carried, now)
      carried = last.openFrom { it != home }
      // While it lasts, the run comes back whole, from 20:00 to now.
      if (now < t20 + 2 * hour) assertEquals(listOf(Run(a, t20, now)), last.runs)
      since = now
    }
    // The read at 22:05 has it end where it paused, and nothing is open.
    assertEquals(Run(a, t20, t20 + 2 * hour), last.runs.first { it.app == a })
    assertNull(carried)
    // Without the carry, a read at 21:15 sees nothing of it.
    assertTrue(read(t20 + hour + 5 * minute, null, t20 + hour + 15 * minute).runs.isEmpty())
  }

  @Test
  fun eventsOutOfOrderAreReadInOrder() {
    val events = listOf(paused(5_000, a), resumed(0, a), resumed(5_001, b))
    assertEquals(listOf(Run(a, 0, 5_000), Run(b, 5_001, 9_000)), Usage.runs(events, 9_000, true))
  }

  @Test
  fun inFrontIsWhatCameForwardLast() {
    assertEquals(listOf(b, a), Usage.inFront(listOf(resumed(0, a), resumed(1_000, b))))
    assertEquals(listOf(a), Usage.inFront(listOf(resumed(0, a), resumed(1_000, b), paused(2_000, b))))
    assertTrue(Usage.inFront(listOf(resumed(0, a), event(1_000, Usage.SCREEN_NON_INTERACTIVE))).isEmpty())
  }

  @Test
  fun spansJoinAndMeet() {
    assertEquals(
      listOf(Span(0, 15), Span(20, 25)),
      Usage.union(listOf(Span(5, 15), Span(20, 25), Span(0, 10), Span(15, 15))),
    )
    assertEquals(
      listOf(Span(5, 10), Span(20, 22)),
      Usage.intersect(listOf(Span(0, 10), Span(20, 30)), listOf(Span(5, 22))),
    )
  }

  @Test
  fun aLimitsTimeCountsItsAppsOnceWithinTheSpansGiven() {
    val runs = listOf(
      Run("Com.Example.Alpha", 0, 10_000),
      Run(b, 5_000, 15_000),
      Run("com.example.other", 0, 20_000),
    )
    // Alpha and beta overlap from 5 to 10 s: counted once.
    assertEquals(12.0, Usage.secondsCovering(runs, setOf(a, b), listOf(Span(0, 12_000))), 1e-9)
    assertEquals(4.0, Usage.secondsCovering(runs, setOf(b), listOf(Span(11_000, 30_000))), 1e-9)
    assertEquals(0.0, Usage.secondsCovering(runs, setOf(a), emptyList()), 1e-9)
    val perApp = Usage.secondsPerApp(runs, listOf(Span(0, 10_000)))
    assertEquals(10.0, perApp.getValue("Com.Example.Alpha"), 1e-9)
    assertEquals(5.0, perApp.getValue(b), 1e-9)
    assertEquals(10.0, perApp.getValue("com.example.other"), 1e-9)
  }
}
