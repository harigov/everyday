package app.jatayu.phone

import org.junit.Assert.assertEquals
import org.junit.Test

/**
 * The arithmetic of time away, which the app lock turns into "locked or
 * not": what is counted, when, and that it is told once.
 */
class AwayTest {
  @Test
  fun neverLeftIsZero() {
    assertEquals(0L, Away().take(5_000))
  }

  @Test
  fun leftAndBackIsTheTimeBetween() {
    val away = Away()
    away.left(1_000)
    away.back(4_000)
    assertEquals(3_000L, away.take(9_000))
  }

  @Test
  fun takenOnceThenForgotten() {
    val away = Away()
    away.left(1_000)
    away.back(4_000)
    away.take(5_000)
    assertEquals(0L, away.take(6_000))
  }

  @Test
  fun stillAwayCountsUpToNow() {
    val away = Away()
    away.left(1_000)
    assertEquals(2_000L, away.take(3_000))
  }

  @Test
  fun stillAwayThenBackAddsOnlyWhatWasNotTold() {
    val away = Away()
    away.left(1_000)
    assertEquals(2_000L, away.take(3_000))
    away.back(10_000)
    assertEquals(7_000L, away.take(11_000))
    assertEquals(0L, away.take(12_000))
  }

  @Test
  fun leavingTwiceKeepsTheFirstStart() {
    val away = Away()
    away.left(1_000)
    away.left(2_000)
    away.back(5_000)
    assertEquals(4_000L, away.take(6_000))
  }

  @Test
  fun backWithoutLeavingIsNothing() {
    val away = Away()
    away.back(5_000)
    assertEquals(0L, away.take(6_000))
  }

  @Test
  fun severalTripsAddUp() {
    val away = Away()
    away.left(0)
    away.back(1_000)
    away.left(5_000)
    away.back(7_000)
    assertEquals(3_000L, away.take(8_000))
  }

  @Test
  fun aClockThatWentBackCountsNothing() {
    val away = Away()
    away.left(5_000)
    away.back(4_000)
    assertEquals(0L, away.take(6_000))
  }
}
