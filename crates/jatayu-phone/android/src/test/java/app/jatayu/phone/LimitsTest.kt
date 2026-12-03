package app.jatayu.phone

import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.time.ZoneId
import java.time.ZonedDateTime

/**
 * What a limit decides on the phone: the cases of
 * `extensions/browser/test/limits.test.mjs`, for apps. The extension counts
 * use look by look; the phone hands [Limits.status] the seconds used, so
 * the counting cases become cases of a given use. Times are built in one
 * named zone, so the tests mean the same wherever they run.
 */
class LimitsTest {
  private val zone: ZoneId = ZoneId.of("America/New_York")

  // 2026-11-30 is a Monday; 12-02 a Wednesday; 12-05 a Saturday.
  private fun at(m: Int, d: Int, h: Int = 0, mi: Int = 0, s: Int = 0): Long =
    ZonedDateTime.of(2026, m, d, h, mi, s, 0, zone).toInstant().toEpochMilli()

  private val min = 60_000L

  private fun days(vararg d: Int): JSONArray = JSONArray().apply { for (x in d) put(x) }

  private fun apps(vararg a: String): JSONArray = JSONArray().apply { for (x in a) put(x) }

  private fun limit(vararg extra: Pair<String, Any>): AppLimit {
    val o = JSONObject().put("id", "l1").put("apps", apps("com.instagram.android"))
    for ((k, v) in extra) o.put(k, v)
    return Limits.normalize(JSONArray().put(o)).single()
  }

  private fun status(l: AppLimit, now: Long, used: Double = 0.0, sessions: List<Session> = emptyList()) =
    Limits.status(l, used, sessions, now, zone)

  private fun words(l: AppLimit, st: LimitStatus, now: Long, name: String = "Instagram") =
    Limits.words(l, st, now, zone, name)

  // ----- Reading limits ------------------------------------------------------

  @Test
  fun normalizeDropsWhatCannotBeUsedAndTidiesTheRest() {
    val got = Limits.normalize(
      """
      [null, "x",
       {"id": "", "apps": ["a.b"]},
       {"id": "noapps", "apps": []},
       {"id": "sites", "sites": ["youtube.com"]},
       {"id": "a", "name": " Social ",
        "apps": [" Com.Instagram.Android ", 3, "app:com.reddit.frontpage", "com.instagram.android"],
        "dailyMinutes": 30, "days": [5, 1, 1, 9], "windowStart": "09:00", "windowEnd": "17:00"},
       {"id": "b", "apps": ["b.app"], "windowStart": "09:00"},
       {"id": "c", "apps": ["c.app"], "windowStart": "9:00", "windowEnd": "9:00", "enabled": false,
        "sessionMinutes": 0, "cooldownMinutes": "15", "dailyMinutes": -3, "days": [2.5, "3"]}]
      """.trimIndent(),
    )
    assertEquals(3, got.size)
    assertEquals("Social", got[0].name)
    assertEquals(listOf("com.instagram.android", "com.reddit.frontpage"), got[0].apps)
    assertEquals(listOf(1, 5), got[0].days)
    assertTrue(got[0].enabled)
    assertEquals(30, got[0].dailyMinutes)
    assertEquals("09:00", got[0].windowStart)
    assertNull(got[1].windowStart)
    assertNull(got[2].windowEnd)
    assertFalse(got[2].enabled)
    assertNull(got[2].sessionMinutes)
    assertEquals(15, got[2].cooldownMinutes)
    assertNull(got[2].dailyMinutes)
    assertEquals(listOf(3), got[2].days)
    assertTrue(Limits.normalize("not json").isEmpty())
    assertTrue(Limits.normalize(null as String?).isEmpty())
  }

  // ----- Covering ------------------------------------------------------------

  @Test
  fun aLimitCoversTheAppsItNamesAndNothingElse() {
    val l = limit("apps" to apps("com.instagram.android", "com.reddit.frontpage"))
    assertTrue(Limits.covers(l, "com.instagram.android"))
    assertTrue(Limits.covers(l, "COM.Instagram.Android"))
    assertTrue(Limits.covers(l, "com.reddit.frontpage"))
    assertFalse(Limits.covers(l, "com.instagram.android.lite"))
    assertFalse(Limits.covers(l, "instagram"))
    assertFalse(Limits.covers(l, ""))
    assertFalse(Limits.covers(l, null))
  }

  // ----- In force: days and windows -----------------------------------------

  @Test
  fun aLimitWithNoDaysOrWindowIsInForceEveryDayAllDay() {
    val l = limit("dailyMinutes" to 30)
    assertTrue(Limits.inForce(l, at(12, 2, 3), zone))
    assertTrue(Limits.inForce(l, at(12, 5, 23, 59), zone))
  }

  @Test
  fun daysAreIsoWeekdays() {
    val weekdays = limit("dailyMinutes" to 30, "days" to days(1, 2, 3, 4, 5))
    assertTrue(Limits.inForce(weekdays, at(11, 30, 12), zone)) // Monday
    assertTrue(Limits.inForce(weekdays, at(12, 4, 12), zone)) // Friday
    assertFalse(Limits.inForce(weekdays, at(12, 5, 12), zone)) // Saturday
    assertFalse(Limits.inForce(weekdays, at(12, 6, 12), zone)) // Sunday
    val sunday = limit("dailyMinutes" to 30, "days" to days(7))
    assertTrue(Limits.inForce(sunday, at(12, 6, 12), zone))
    assertFalse(Limits.inForce(sunday, at(11, 30, 12), zone))
  }

  @Test
  fun aWindowIsFromItsStartUpToNotIncludingItsEnd() {
    val l = limit("dailyMinutes" to 0, "windowStart" to "09:00", "windowEnd" to "17:00")
    assertFalse(Limits.inForce(l, at(12, 2, 8, 59, 59), zone))
    assertTrue(Limits.inForce(l, at(12, 2, 9, 0), zone))
    assertTrue(Limits.inForce(l, at(12, 2, 16, 59, 59), zone))
    assertFalse(Limits.inForce(l, at(12, 2, 17, 0), zone))
  }

  @Test
  fun aWindowOverMidnightRunsIntoTheNextMorning() {
    val l = limit("dailyMinutes" to 0, "windowStart" to "22:00", "windowEnd" to "06:00")
    assertTrue(Limits.inForce(l, at(12, 2, 22, 0), zone))
    assertTrue(Limits.inForce(l, at(12, 2, 23, 59), zone))
    assertTrue(Limits.inForce(l, at(12, 3, 0, 0), zone))
    assertTrue(Limits.inForce(l, at(12, 3, 5, 59), zone))
    assertFalse(Limits.inForce(l, at(12, 3, 6, 0), zone))
    assertFalse(Limits.inForce(l, at(12, 3, 12, 0), zone))
    assertFalse(Limits.inForce(l, at(12, 3, 21, 59), zone))
  }

  @Test
  fun anOvernightWindowBelongsToTheDayItStartsOn() {
    val friday = limit("dailyMinutes" to 0, "days" to days(5), "windowStart" to "22:00", "windowEnd" to "06:00")
    assertTrue(Limits.inForce(friday, at(12, 4, 23, 0), zone)) // Friday night
    assertTrue(Limits.inForce(friday, at(12, 5, 2, 0), zone)) // Saturday small hours
    assertFalse(Limits.inForce(friday, at(12, 4, 2, 0), zone)) // Friday small hours
    assertFalse(Limits.inForce(friday, at(12, 5, 23, 0), zone)) // Saturday night
    assertEquals(Limits.NOT_TODAY, Limits.whyNotInForce(friday, at(12, 5, 12, 0), zone))
    assertEquals(Limits.OUTSIDE_HOURS, Limits.whyNotInForce(friday, at(12, 4, 12, 0), zone))
    val monday = limit("dailyMinutes" to 0, "days" to days(1), "windowStart" to "22:00", "windowEnd" to "06:00")
    assertTrue(Limits.inForce(monday, at(12, 1, 2, 0), zone)) // Tuesday small hours
    val sunday = limit("dailyMinutes" to 0, "days" to days(7), "windowStart" to "22:00", "windowEnd" to "06:00")
    assertTrue(Limits.inForce(sunday, at(11, 30, 2, 0), zone)) // Monday small hours
  }

  @Test
  fun aDisabledLimitIsNeverInForceAndNeverBlocks() {
    val l = limit("dailyMinutes" to 0, "enabled" to false)
    assertFalse(Limits.inForce(l, at(12, 2, 12), zone))
    val st = status(l, at(12, 2, 12))
    assertEquals(Limits.OFF, st.reason)
    assertTrue(st.open)
  }

  @Test
  fun inForceSpansAreTheLimitsDaysAndHours() {
    val window = limit("dailyMinutes" to 30, "windowStart" to "09:00", "windowEnd" to "17:00")
    assertEquals(
      listOf(Span(at(12, 2, 9), at(12, 2, 17))),
      Limits.inForceSpans(window, at(12, 2), at(12, 2, 20), zone),
    )
    assertEquals(
      listOf(Span(at(12, 2, 9), at(12, 2, 12))),
      Limits.inForceSpans(window, at(12, 2), at(12, 2, 12), zone),
    )
    val friday = limit("dailyMinutes" to 30, "days" to days(5), "windowStart" to "22:00", "windowEnd" to "06:00")
    assertEquals(
      listOf(Span(at(12, 4, 22), at(12, 5, 6))),
      Limits.inForceSpans(friday, at(12, 4), at(12, 5, 12), zone),
    )
    val always = limit("dailyMinutes" to 30)
    assertEquals(listOf(Span(at(12, 2), at(12, 2, 15))), Limits.inForceSpans(always, at(12, 2), at(12, 2, 15), zone))
    val off = limit("dailyMinutes" to 30, "enabled" to false)
    assertTrue(Limits.inForceSpans(off, at(12, 2), at(12, 2, 15), zone).isEmpty())
  }

  // ----- Status: blocked, outside, not today -------------------------------

  @Test
  fun zeroMinutesBlocksOutrightWhileInForce() {
    val st = status(limit("dailyMinutes" to 0), at(12, 2, 12))
    assertEquals(Limits.BLOCKED, st.reason)
    assertFalse(st.open)
    assertTrue(st.inForce)
    assertNull(st.nextAt) // never opens
  }

  @Test
  fun aLimitThatNeverOpensSaysItStaysBlockedUntilChanged() {
    // Word for word what extensions/browser/limits.js says, so that the
    // blocked page in a browser and the block screen on the phone agree.
    val l = limit("dailyMinutes" to 0)
    val now = at(12, 2, 12)
    val w = words(l, status(l, now), now)
    assertEquals("Instagram is blocked", w.title)
    assertEquals("It stays blocked until you change this limit in Screen time.", w.opens)
  }

  @Test
  fun blockedOnWeekdaysNineToFiveSaysWhyAndWhenItOpens() {
    val l = limit("dailyMinutes" to 0, "days" to days(1, 2, 3, 4, 5), "windowStart" to "09:00", "windowEnd" to "17:00")
    val now = at(12, 2, 10, 30)
    val st = status(l, now)
    assertEquals(Limits.BLOCKED, st.reason)
    assertEquals(at(12, 2, 17, 0), st.nextAt)
    assertEquals("Blocked weekdays 9:00–17:00", st.summary)
    val w = words(l, st, now)
    assertEquals("Instagram is blocked on weekdays 9:00–17:00", w.title)
    assertEquals("It opens again at 17:00.", w.opens)
    assertEquals("", w.startLabel)
    // Friday evening, outside the window: open, and says when it applies.
    val evening = status(l, at(12, 4, 18, 0))
    assertEquals(Limits.OUTSIDE_HOURS, evening.reason)
    assertTrue(evening.open)
    assertTrue(evening.summary.contains("9:00–17:00"))
    // Saturday.
    val sat = status(l, at(12, 5, 10, 0))
    assertEquals(Limits.NOT_TODAY, sat.reason)
    assertTrue(sat.open)
  }

  @Test
  fun blockedOnADayOpensAtTheNextMidnightThatIsNotThatDay() {
    val l = limit("dailyMinutes" to 0, "days" to days(3)) // Wednesdays
    assertEquals(at(12, 3, 0, 0), status(l, at(12, 2, 15, 0)).nextAt)
  }

  @Test
  fun blockedOverMidnightOpensInTheMorning() {
    val l = limit("dailyMinutes" to 0, "windowStart" to "22:00", "windowEnd" to "06:00")
    assertEquals(at(12, 3, 6, 0), status(l, at(12, 2, 23, 0)).nextAt)
    assertEquals(at(12, 3, 6, 0), status(l, at(12, 3, 1, 0)).nextAt)
  }

  // ----- The daily budget ---------------------------------------------------

  @Test
  fun theDailyBudgetRunsOutThenItIsUsedUpUntilMidnight() {
    val l = limit("dailyMinutes" to 2)
    val t = at(12, 2, 10, 0)
    var st = status(l, t, used = 90.0)
    assertEquals(Limits.OPEN, st.reason)
    assertEquals("1 of 2 min today", st.summary)
    st = status(l, t, used = 150.0)
    assertEquals(Limits.USED_UP, st.reason)
    assertFalse(st.open)
    assertEquals(at(12, 3, 0, 0), st.nextAt)
    assertEquals("Used up: 2 of 2 min today, opens tomorrow", st.summary)
    val w = words(l, st, t)
    assertEquals("You’ve used your 2 minutes on Instagram today", w.title)
    assertEquals("It opens again tomorrow.", w.opens)
  }

  @Test
  fun aUsedUpWindowLimitOpensWhenTheWindowEnds() {
    val l = limit("dailyMinutes" to 1, "windowStart" to "09:00", "windowEnd" to "17:00")
    val st = status(l, at(12, 2, 14, 1, 30), used = 90.0)
    assertEquals(Limits.USED_UP, st.reason)
    assertEquals(at(12, 2, 17, 0), st.nextAt)
  }

  @Test
  fun aDaylightSavingDayIsTwentyFiveHoursLong() {
    // Clocks went back on 2026-11-01 in New York.
    val noon = at(11, 1, 12)
    assertEquals(25 * 60 * min, Limits.startOfDay(noon, 1, zone) - Limits.startOfDay(noon, 0, zone))
    val l = limit("dailyMinutes" to 1)
    assertEquals(at(11, 2, 0, 0), status(l, noon, used = 60.0).nextAt)
  }

  // ----- Sessions -----------------------------------------------------------

  @Test
  fun dayRolloverKeepsTheLastSessionForCooldownButNotTheCount() {
    val l = limit("sessionMinutes" to 10, "sessionsPerDay" to 1, "cooldownMinutes" to 30)
    val t = at(12, 2, 23, 50)
    val started = Limits.startSession(l, 0.0, emptyList(), t, zone)
    assertTrue(started.ok)
    val later = at(12, 3, 0, 15) // session over, cooldown until 00:30
    val st = status(l, later, sessions = started.sessions)
    assertEquals(0, st.sessionsUsed)
    assertEquals(Limits.COOLDOWN, st.reason)
    assertEquals(at(12, 3, 0, 30), st.nextAt)
    assertEquals(Limits.NEEDS_SESSION, status(l, at(12, 3, 0, 31), sessions = started.sessions).reason)
  }

  @Test
  fun aSessionLimitIsClosedUntilASessionIsStarted() {
    val l = limit("sessionMinutes" to 15, "sessionsPerDay" to 3)
    val now = at(12, 2, 10, 0)
    val st = status(l, now)
    assertEquals(Limits.NEEDS_SESSION, st.reason)
    assertFalse(st.open)
    assertNull(st.nextAt)
    assertEquals("Closed: start a 15-minute session (3 of 3 left today)", st.summary)
    val w = words(l, st, now)
    assertEquals("Instagram opens in sessions", w.title)
    assertEquals("You can use it for 15 minutes at a time.", w.detail)
    assertEquals("Start a 15-minute session (3 of 3 left today)", w.startLabel)
  }

  @Test
  fun startingASessionOpensTheAppForItsLengthThenItCloses() {
    val l = limit("sessionMinutes" to 15, "sessionsPerDay" to 3)
    val now = at(12, 2, 10, 0)
    val r = Limits.startSession(l, 0.0, emptyList(), now, zone)
    assertTrue(r.ok)
    assertEquals(now + 15 * min, r.endsAt)
    assertEquals(Session(now, now + 15 * min), r.session)
    val during = status(l, now + 14 * min, sessions = r.sessions)
    assertEquals(Limits.OPEN, during.reason)
    assertEquals(r.session, during.session)
    assertEquals(1, during.sessionsUsed)
    assertEquals("session until 10:15, 2 of 3 left today", during.summary)
    val after = status(l, now + 15 * min, sessions = r.sessions)
    assertEquals(Limits.NEEDS_SESSION, after.reason)
    assertEquals("Your session has ended", words(l, after, now + 15 * min).title)
  }

  @Test
  fun askingForASessionDuringOneAnswersItAndChangesNothing() {
    val l = limit("sessionMinutes" to 15)
    val now = at(12, 2, 10, 0)
    val a = Limits.startSession(l, 0.0, emptyList(), now, zone)
    val b = Limits.startSession(l, 0.0, a.sessions, now + 5 * min, zone)
    assertTrue(b.ok)
    assertEquals(now + 15 * min, b.endsAt)
    assertEquals(1, b.sessions.size)
  }

  @Test
  fun theCapRefusesTheNextSessionAndTheNextDayResetsIt() {
    val l = limit("sessionMinutes" to 10, "sessionsPerDay" to 2)
    var now = at(12, 2, 9, 0)
    var sessions = emptyList<Session>()
    repeat(2) { i ->
      val r = Limits.startSession(l, 0.0, sessions, now, zone)
      assertTrue("session $i", r.ok)
      sessions = r.sessions
      now += 20 * min
    }
    val st = status(l, now, sessions = sessions)
    assertEquals(Limits.NO_SESSIONS_LEFT, st.reason)
    assertEquals(at(12, 3, 0, 0), st.nextAt)
    assertEquals("No sessions left today, opens tomorrow", st.summary)
    assertEquals("You’ve used your 2 sessions on Instagram today", words(l, st, now).title)
    val refused = Limits.startSession(l, 0.0, sessions, now, zone)
    assertFalse(refused.ok)
    assertEquals(Limits.NO_SESSIONS_LEFT, refused.reason)
    assertEquals(2, refused.sessions.size)
    assertEquals(Limits.NEEDS_SESSION, status(l, at(12, 3, 9, 0), sessions = sessions).reason)
  }

  @Test
  fun withoutACapSessionsGoOn() {
    val l = limit("sessionMinutes" to 10)
    var now = at(12, 2, 9, 0)
    var sessions = emptyList<Session>()
    repeat(6) {
      val r = Limits.startSession(l, 0.0, sessions, now, zone)
      assertTrue(r.ok)
      sessions = r.sessions
      now += 11 * min
    }
    val st = status(l, now, sessions = sessions)
    assertNull(st.sessionsPerDay)
    assertEquals(Limits.NEEDS_SESSION, st.reason)
  }

  @Test
  fun aCooldownHoldsTheNextSessionOffUntilItHasPassed() {
    val l = limit("sessionMinutes" to 10, "sessionsPerDay" to 3, "cooldownMinutes" to 30)
    val t = at(12, 2, 9, 0)
    val r = Limits.startSession(l, 0.0, emptyList(), t, zone)
    val endAt = t + 10 * min
    val during = status(l, endAt + 5 * min, sessions = r.sessions)
    assertEquals(Limits.COOLDOWN, during.reason)
    assertFalse(during.open)
    assertEquals(endAt + 30 * min, during.nextAt)
    assertEquals("Next session at 9:40", during.summary)
    assertEquals("", words(l, during, endAt + 5 * min).startLabel)
    val refused = Limits.startSession(l, 0.0, r.sessions, endAt + 5 * min, zone)
    assertFalse(refused.ok)
    assertEquals(Limits.COOLDOWN, refused.reason)
    // Cooldown over.
    assertEquals(Limits.NEEDS_SESSION, status(l, endAt + 30 * min, sessions = r.sessions).reason)
    assertTrue(Limits.startSession(l, 0.0, r.sessions, endAt + 30 * min, zone).ok)
  }

  @Test
  fun aSessionNearTheDailyMinutesEndsWhenTheMinutesRunOut() {
    val l = limit("dailyMinutes" to 10, "sessionMinutes" to 15)
    val now = at(12, 2, 9, 0)
    // Nine minutes used already.
    val r = Limits.startSession(l, 540.0, emptyList(), now, zone)
    assertTrue(r.ok)
    assertEquals(now + 15 * min, r.session?.end) // the clock's session
    assertEquals(now + 60_000, r.endsAt) // but the minutes end it sooner
    assertEquals(Limits.OPEN, status(l, now + 10_000, used = 550.0, sessions = r.sessions).reason)
    // Another minute of use: used up, even inside the session.
    val st = status(l, now + 60_000, used = 600.0, sessions = r.sessions)
    assertEquals(Limits.USED_UP, st.reason)
    assertNotNull(st.session)
  }

  @Test
  fun bothKindsRefuseASessionWhenTheDaysMinutesAreUsedUp() {
    val l = limit("dailyMinutes" to 1, "sessionMinutes" to 10)
    val r = Limits.startSession(l, 90.0, emptyList(), at(12, 2, 9, 1, 30), zone)
    assertFalse(r.ok)
    assertEquals(Limits.USED_UP, r.reason)
  }

  @Test
  fun aSessionIsRefusedWhereNoneIsNeeded() {
    val t = at(12, 2, 9)
    val off = limit("sessionMinutes" to 10, "enabled" to false)
    assertEquals(Limits.OFF, Limits.startSession(off, 0.0, emptyList(), t, zone).reason)
    val weekend = limit("sessionMinutes" to 10, "days" to days(6, 7))
    assertEquals(Limits.NOT_TODAY, Limits.startSession(weekend, 0.0, emptyList(), t, zone).reason)
    val blocked = limit("dailyMinutes" to 0, "sessionMinutes" to 10)
    assertEquals(Limits.BLOCKED, Limits.startSession(blocked, 0.0, emptyList(), t, zone).reason)
  }

  @Test
  fun aSessionLimitWithAWindowIsOpenOutsideItWithoutASession() {
    val l = limit("sessionMinutes" to 10, "windowStart" to "09:00", "windowEnd" to "17:00")
    assertEquals(Limits.OUTSIDE_HOURS, status(l, at(12, 2, 8, 0)).reason)
    assertEquals(Limits.NEEDS_SESSION, status(l, at(12, 2, 9, 0)).reason)
    assertEquals(Limits.OUTSIDE_HOURS, status(l, at(12, 2, 17, 0)).reason)
  }

  // ----- Shapes and words ---------------------------------------------------

  @Test
  fun statusHasThePlannedShapeAndAKnownReason() {
    val l = limit(
      "name" to "Videos",
      "dailyMinutes" to 30,
      "sessionMinutes" to 10,
      "sessionsPerDay" to 3,
      "days" to days(1, 2),
    )
    val st = status(l, at(12, 2, 10))
    assertTrue(st.reason in Limits.REASONS)
    assertEquals(1800L, st.dailySecs)
    assertNull(st.session)
    assertEquals("Videos", st.name)
    assertEquals(listOf("com.instagram.android"), st.apps)
  }

  @Test
  fun theWordsReadWell() {
    assertEquals("30 minutes", Limits.minutesText(30.0))
    assertEquals("1 minute", Limits.minutesText(1.0))
    assertEquals("1 hour", Limits.minutesText(60.0))
    assertEquals("1 hour 30 minutes", Limits.minutesText(90.0))
    assertEquals("weekdays", Limits.daysText(listOf(1, 2, 3, 4, 5)))
    assertEquals("weekends", Limits.daysText(listOf(6, 7)))
    assertEquals("every day", Limits.daysText(emptyList()))
    assertEquals("Monday, Wednesday and Friday", Limits.daysText(listOf(1, 3, 5)))
    val now = at(12, 2, 10)
    assertEquals("at 14:05", Limits.whenText(at(12, 2, 14, 5), now, zone))
    assertEquals("tomorrow", Limits.whenText(at(12, 3, 0, 0), now, zone))
    assertEquals("tomorrow at 9:00", Limits.whenText(at(12, 3, 9, 0), now, zone))
    assertEquals("on Monday", Limits.whenText(at(12, 7, 0, 0), now, zone))
    assertEquals("on Monday at 9:30", Limits.whenText(at(12, 7, 9, 30), now, zone))
  }

  @Test
  fun aGroupOfAppsIsNamedByTheLimitElseTheAppOpened() {
    val t = at(12, 2, 10)
    val named = limit(
      "name" to "Social",
      "apps" to apps("com.instagram.android", "com.reddit.frontpage"),
      "dailyMinutes" to 0,
    )
    assertTrue(words(named, status(named, t), t, "Reddit").title.startsWith("Social is blocked"))
    val unnamed = limit("apps" to apps("com.instagram.android", "com.reddit.frontpage"), "dailyMinutes" to 0)
    assertTrue(words(unnamed, status(unnamed, t), t, "Reddit").title.startsWith("Reddit is blocked"))
    // One app: the app's own name, whatever the limit is called.
    val one = limit("name" to "Evenings", "dailyMinutes" to 0)
    assertTrue(words(one, status(one, t), t).title.startsWith("Instagram is blocked"))
  }

  @Test
  fun sessionsOlderThanYesterdayAreNotKept() {
    val now = at(12, 3, 9)
    val kept = Limits.keptSessions(
      listOf(
        Session(at(12, 1, 9), at(12, 1, 9, 10)),
        Session(at(12, 2, 23, 50), at(12, 3, 0, 0)),
        Session(at(12, 3, 8), at(12, 3, 8, 10)),
        Session(at(12, 3, 8, 30), at(12, 3, 8, 20)),
      ),
      now,
      zone,
    )
    assertEquals(listOf(Session(at(12, 2, 23, 50), at(12, 3, 0, 0)), Session(at(12, 3, 8), at(12, 3, 8, 10))), kept)
  }
}
