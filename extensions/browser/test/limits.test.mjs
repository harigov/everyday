// Tests for limits.js, what a website limit decides. Run with
// `node --test extensions/browser/test/`. Times are built from local date
// parts, so the tests mean the same in any time zone.

import { test } from "node:test";
import assert from "node:assert/strict";
import { createRequire } from "node:module";

const require = createRequire(import.meta.url);
const J = require("../limits.js");

// 2026-11-30 is a Monday; 12-02 a Wednesday; 12-05 a Saturday.
const at = (m, d, h = 0, mi = 0, s = 0) =>
  new Date(2026, m - 1, d, h, mi, s).getTime();
const MIN = 60 * 1000;

const limit = (extra) =>
  J.normalizeLimits([{ id: "l1", sites: ["youtube.com"], ...extra }])[0];

// Look at `host` every `every` seconds from `from` for `secs` seconds.
function watch(limits, state, host, from, secs, every = 30) {
  let s = state;
  for (let t = 0; t <= secs; t += every) {
    s = J.count(limits, s, host, from + t * 1000);
  }
  return s;
}

// ----- Reading limits ------------------------------------------------------

test("normalizeLimits drops what cannot be used and tidies the rest", () => {
  const got = J.normalizeLimits([
    null,
    "x",
    { id: "", sites: ["a.com"] },
    { id: "nosites", sites: [] },
    {
      id: "a",
      name: " Social ",
      sites: [" YouTube.com ", 3, "reddit.com."],
      dailyMinutes: 30,
      days: [5, 1, 1, 9],
      windowStart: "09:00",
      windowEnd: "17:00",
    },
    { id: "b", sites: ["b.com"], windowStart: "09:00" },
    { id: "c", sites: ["c.com"], windowStart: "9:00", windowEnd: "9:00" },
  ]);
  assert.equal(got.length, 3);
  assert.equal(got[0].name, "Social");
  assert.deepEqual(got[0].sites, ["youtube.com", "reddit.com"]);
  assert.deepEqual(got[0].days, [1, 5]);
  assert.equal(got[0].enabled, true);
  assert.equal(got[1].windowStart, null);
  assert.equal(got[2].windowEnd, null);
  assert.deepEqual(J.normalizeLimits(undefined), []);
});

// A limit may name apps beside its sites, for the phone's guard, or name
// nothing at all, when it is kept for what was chosen on an iPhone. The
// extension enforces sites only: such a limit is passed over, and a limit
// with both is read for its sites alone.
test("normalizeLimits passes over app-only limits and keeps only sites", () => {
  const got = J.normalizeLimits([
    { id: "phone", apps: ["com.instagram.android"], dailyMinutes: 30 },
    { id: "iphone", dailyMinutes: 0 },
    { id: "nothing", sites: [], apps: [], dailyMinutes: 10 },
    {
      id: "both",
      sites: ["instagram.com"],
      apps: ["com.instagram.android", "com.burbn.instagram"],
      dailyMinutes: 0,
    },
  ]);
  assert.equal(got.length, 1);
  assert.equal(got[0].id, "both");
  assert.deepEqual(got[0].sites, ["instagram.com"]);
  assert.equal("apps" in got[0], false);
  // ...and blocks the site, not anything named like an app.
  const noon = at(12, 2, 12);
  assert.equal(J.blockedNow(got, null, "instagram.com", noon), got[0]);
  assert.equal(J.blockedNow(got, null, "com.instagram.android", noon), null);
});

// ----- Covering ------------------------------------------------------------

test("a limit covers its sites and their subdomains, nothing else", () => {
  const l = limit({ sites: ["youtube.com", "news.ycombinator.com"] });
  assert.ok(J.covers(l, "youtube.com"));
  assert.ok(J.covers(l, "m.youtube.com"));
  assert.ok(J.covers(l, "WWW.YouTube.com"));
  assert.ok(J.covers(l, "news.ycombinator.com"));
  assert.ok(J.covers(l, "youtube.com."));
  assert.ok(!J.covers(l, "notyoutube.com"));
  assert.ok(!J.covers(l, "youtube.com.evil.example"));
  assert.ok(!J.covers(l, "ycombinator.com"));
  assert.ok(!J.covers(l, ""));
  assert.ok(!J.covers(l, null));
  assert.equal(J.coveringSite(l, "m.youtube.com"), "youtube.com");
});

test("hostOfUrl reads http and https only", () => {
  assert.equal(J.hostOfUrl("https://M.YouTube.com/watch?v=1"), "m.youtube.com");
  assert.equal(J.hostOfUrl("chrome://settings"), null);
  assert.equal(J.hostOfUrl("about:blank"), null);
  assert.equal(J.hostOfUrl("nonsense"), null);
  assert.equal(J.hostOfUrl(undefined), null);
});

// ----- In force: days and windows -----------------------------------------

test("a limit with no days or window is in force every day, all day", () => {
  const l = limit({ dailyMinutes: 30 });
  assert.ok(J.inForce(l, at(12, 2, 3)));
  assert.ok(J.inForce(l, at(12, 5, 23, 59)));
});

test("days are ISO weekdays, 1 Monday to 7 Sunday", () => {
  const weekdays = limit({ dailyMinutes: 30, days: [1, 2, 3, 4, 5] });
  assert.ok(J.inForce(weekdays, at(11, 30, 12))); // Monday
  assert.ok(J.inForce(weekdays, at(12, 4, 12))); // Friday
  assert.ok(!J.inForce(weekdays, at(12, 5, 12))); // Saturday
  assert.ok(!J.inForce(weekdays, at(12, 6, 12))); // Sunday
  const sunday = limit({ dailyMinutes: 30, days: [7] });
  assert.ok(J.inForce(sunday, at(12, 6, 12)));
  assert.ok(!J.inForce(sunday, at(11, 30, 12)));
});

test("a window is from its start up to, not including, its end", () => {
  const l = limit({
    dailyMinutes: 0,
    windowStart: "09:00",
    windowEnd: "17:00",
  });
  assert.ok(!J.inForce(l, at(12, 2, 8, 59, 59)));
  assert.ok(J.inForce(l, at(12, 2, 9, 0)));
  assert.ok(J.inForce(l, at(12, 2, 16, 59, 59)));
  assert.ok(!J.inForce(l, at(12, 2, 17, 0)));
});

test("a window over midnight runs into the next morning", () => {
  const l = limit({
    dailyMinutes: 0,
    windowStart: "22:00",
    windowEnd: "06:00",
  });
  assert.ok(J.inForce(l, at(12, 2, 22, 0)));
  assert.ok(J.inForce(l, at(12, 2, 23, 59)));
  assert.ok(J.inForce(l, at(12, 3, 0, 0)));
  assert.ok(J.inForce(l, at(12, 3, 5, 59)));
  assert.ok(!J.inForce(l, at(12, 3, 6, 0)));
  assert.ok(!J.inForce(l, at(12, 3, 12, 0)));
  assert.ok(!J.inForce(l, at(12, 3, 21, 59)));
});

test("an overnight window belongs to the day it starts on", () => {
  const friday = limit({
    dailyMinutes: 0,
    days: [5],
    windowStart: "22:00",
    windowEnd: "06:00",
  });
  assert.ok(J.inForce(friday, at(12, 4, 23, 0))); // Friday night
  assert.ok(J.inForce(friday, at(12, 5, 2, 0))); // Saturday small hours
  assert.ok(!J.inForce(friday, at(12, 4, 2, 0))); // Friday small hours
  assert.ok(!J.inForce(friday, at(12, 5, 23, 0))); // Saturday night
  const monday = limit({
    dailyMinutes: 0,
    days: [1],
    windowStart: "22:00",
    windowEnd: "06:00",
  });
  assert.ok(J.inForce(monday, at(12, 1, 2, 0))); // Tuesday small hours
  const sunday = limit({
    dailyMinutes: 0,
    days: [7],
    windowStart: "22:00",
    windowEnd: "06:00",
  });
  assert.ok(J.inForce(sunday, at(11, 30, 2, 0))); // Monday small hours
});

test("a disabled limit is never in force and never blocks", () => {
  const l = limit({ dailyMinutes: 0, enabled: false });
  assert.ok(!J.inForce(l, at(12, 2, 12)));
  const st = J.status(l, J.emptyState(at(12, 2, 12)), at(12, 2, 12));
  assert.equal(st.reason, "off");
  assert.ok(st.open);
  assert.equal(
    J.blockedNow([l], J.emptyState(at(12, 2)), "youtube.com", at(12, 2, 12)),
    null,
  );
});

// ----- Status: blocked, outside, not today -------------------------------

test("Some(0) blocks outright while in force", () => {
  const l = limit({ dailyMinutes: 0 });
  const st = J.status(l, null, at(12, 2, 12));
  assert.equal(st.reason, "blocked");
  assert.equal(st.open, false);
  assert.equal(st.inForce, true);
  assert.equal(st.nextAt, null); // never opens
  assert.equal(J.blockedNow([l], null, "m.youtube.com", at(12, 2, 12)), l);
  assert.equal(J.blockedNow([l], null, "example.com", at(12, 2, 12)), null);
  assert.equal(J.blockedNow([l], null, null, at(12, 2, 12)), null);
});

// The phone's block screen says this in the same words (LimitsTest.kt has
// the same check), so a limit reads the same in a browser and on the phone.
test("blocked every day, all day: says it stays blocked until the limit is changed", () => {
  const l = limit({ dailyMinutes: 0 });
  const now = at(12, 2, 12);
  const w = J.words(l, J.status(l, null, now), now, "youtube.com");
  assert.equal(w.title, "youtube.com is blocked");
  assert.equal(
    w.opens,
    "It stays blocked until you change this limit in Screen time.",
  );
  assert.equal(w.startLabel, "");
});

test("blocked on weekdays 9 to 5: says why and when it opens", () => {
  const l = limit({
    id: "hn",
    sites: ["news.ycombinator.com"],
    dailyMinutes: 0,
    days: [1, 2, 3, 4, 5],
    windowStart: "09:00",
    windowEnd: "17:00",
  });
  const now = at(12, 2, 10, 30);
  const st = J.status(l, null, now);
  assert.equal(st.reason, "blocked");
  assert.equal(st.nextAt, at(12, 2, 17, 0));
  assert.equal(st.summary, "Blocked weekdays 9:00–17:00");
  const w = J.words(l, st, now, "news.ycombinator.com");
  assert.equal(
    w.title,
    "news.ycombinator.com is blocked on weekdays 9:00–17:00",
  );
  assert.equal(w.opens, "It opens again at 17:00.");
  assert.equal(w.startLabel, "");
  // Friday evening, outside the window: open, and says when it applies.
  const evening = J.status(l, null, at(12, 4, 18, 0));
  assert.equal(evening.reason, "outside-hours");
  assert.ok(evening.open);
  assert.match(evening.summary, /9:00–17:00/);
  // Saturday.
  const sat = J.status(l, null, at(12, 5, 10, 0));
  assert.equal(sat.reason, "not-today");
  assert.ok(sat.open);
  assert.equal(
    J.blockedNow([l], null, "news.ycombinator.com", at(12, 5, 10)),
    null,
  );
});

test("blocked on a day: opens at the next midnight that is not that day", () => {
  const l = limit({ dailyMinutes: 0, days: [3] }); // Wednesdays
  const st = J.status(l, null, at(12, 2, 15, 0));
  assert.equal(st.nextAt, at(12, 3, 0, 0));
});

test("blocked over midnight opens in the morning", () => {
  const l = limit({
    dailyMinutes: 0,
    windowStart: "22:00",
    windowEnd: "06:00",
  });
  assert.equal(J.status(l, null, at(12, 2, 23, 0)).nextAt, at(12, 3, 6, 0));
  assert.equal(J.status(l, null, at(12, 3, 1, 0)).nextAt, at(12, 3, 6, 0));
});

// ----- Counting the daily budget ------------------------------------------

test("looks at a covered host add up; other hosts do not count", () => {
  const l = limit({ dailyMinutes: 30 });
  const start = at(12, 2, 10, 0);
  let s = J.emptyState(start);
  s = watch([l], s, "youtube.com", start, 300); // five minutes
  assert.equal(J.status(l, s, start + 300 * 1000).usedSecs, 300);
  // Elsewhere: nothing added, and the chain is broken.
  s = J.count([l], s, "example.com", start + 330 * 1000);
  s = J.count([l], s, "example.com", start + 360 * 1000);
  assert.equal(J.status(l, s, start + 360 * 1000).usedSecs, 300);
  s = J.count([l], s, "notyoutube.com", start + 390 * 1000);
  assert.equal(J.status(l, s, start + 390 * 1000).usedSecs, 300);
});

test("moving between two sites of one limit keeps counting", () => {
  const l = limit({ sites: ["youtube.com", "reddit.com"], dailyMinutes: 30 });
  const t = at(12, 2, 10, 0);
  let s = J.count([l], null, "youtube.com", t);
  s = J.count([l], s, "www.reddit.com", t + 20000);
  s = J.count([l], s, "reddit.com", t + 40000);
  assert.equal(J.status(l, s, t + 40000).usedSecs, 40);
});

test("a look at a site of another limit does not count for this one", () => {
  const a = limit({ id: "a", sites: ["a.com"], dailyMinutes: 30 });
  const b = limit({ id: "b", sites: ["b.com"], dailyMinutes: 30 });
  const t = at(12, 2, 10, 0);
  let s = J.count([a, b], null, "a.com", t);
  s = J.count([a, b], s, "b.com", t + 20000);
  s = J.count([a, b], s, "b.com", t + 40000);
  assert.equal(J.status(a, s, t + 40000).usedSecs, 0);
  assert.equal(J.status(b, s, t + 40000).usedSecs, 20);
});

test("two limits covering one host both count", () => {
  const a = limit({ id: "a", sites: ["youtube.com"], dailyMinutes: 30 });
  const b = limit({ id: "b", sites: ["youtube.com"], dailyMinutes: 60 });
  const t = at(12, 2, 10, 0);
  const s = watch([a, b], null, "youtube.com", t, 120);
  assert.equal(J.status(a, s, t).usedSecs, 120);
  assert.equal(J.status(b, s, t).usedSecs, 120);
});

test("a gap of more than 45 seconds is not counted", () => {
  const l = limit({ dailyMinutes: 30 });
  const t = at(12, 2, 10, 0);
  let s = J.count([l], null, "youtube.com", t);
  s = J.count([l], s, "youtube.com", t + 46 * 1000); // too long
  assert.equal(J.status(l, s, t + 46000).usedSecs, 0);
  s = J.count([l], s, "youtube.com", t + 46000 + 45 * 1000); // exactly 45
  assert.equal(J.status(l, s, t + 91000).usedSecs, 45);
});

test("idle (no host) is not counted and breaks the chain", () => {
  const l = limit({ dailyMinutes: 30 });
  const t = at(12, 2, 10, 0);
  let s = J.count([l], null, "youtube.com", t);
  s = J.count([l], s, "youtube.com", t + 30000);
  s = J.count([l], s, null, t + 60000);
  assert.equal(s.last, null);
  s = J.count([l], s, "youtube.com", t + 90000); // back, but no previous look
  assert.equal(J.status(l, s, t + 90000).usedSecs, 30);
  s = J.count([l], s, "youtube.com", t + 120000);
  assert.equal(J.status(l, s, t + 120000).usedSecs, 60);
});

test("a clock that goes backwards counts nothing", () => {
  const l = limit({ dailyMinutes: 30 });
  const t = at(12, 2, 10, 0);
  let s = J.count([l], null, "youtube.com", t);
  s = J.count([l], s, "youtube.com", t - 10000);
  assert.equal(J.status(l, s, t).usedSecs, 0);
});

test("time outside the limit's days or hours does not count", () => {
  const l = limit({
    dailyMinutes: 30,
    windowStart: "09:00",
    windowEnd: "17:00",
  });
  const early = at(12, 2, 8, 0);
  let s = watch([l], null, "youtube.com", early, 300);
  assert.equal(J.status(l, s, early).usedSecs, 0);
  const inside = at(12, 2, 9, 0);
  s = watch([l], s, "youtube.com", inside, 300);
  assert.equal(J.status(l, s, inside).usedSecs, 300);
  const weekend = limit({ dailyMinutes: 30, days: [1, 2, 3, 4, 5] });
  const sat = at(12, 5, 12, 0);
  const s2 = watch([weekend], null, "youtube.com", sat, 300);
  assert.equal(J.status(weekend, s2, sat).usedSecs, 0);
});

test("a disabled limit counts nothing", () => {
  const l = limit({ dailyMinutes: 30, enabled: false });
  const t = at(12, 2, 10, 0);
  const s = watch([l], null, "youtube.com", t, 300);
  assert.equal(J.status(l, s, t).usedSecs, 0);
});

test("the daily budget runs out: open, then used up until midnight", () => {
  const l = limit({ dailyMinutes: 2 });
  const t = at(12, 2, 10, 0);
  let s = watch([l], null, "youtube.com", t, 90);
  let st = J.status(l, s, t + 90000);
  assert.equal(st.reason, "open");
  assert.equal(st.summary, "1 of 2 min today");
  assert.equal(J.blockedNow([l], s, "youtube.com", t + 90000), null);
  s = watch([l], s, "youtube.com", t + 90000, 60);
  st = J.status(l, s, t + 150000);
  assert.equal(st.reason, "used-up");
  assert.equal(st.open, false);
  assert.equal(st.nextAt, at(12, 3, 0, 0));
  assert.equal(st.summary, "Used up: 2 of 2 min today, opens tomorrow");
  assert.equal(J.blockedNow([l], s, "m.youtube.com", t + 150000), l);
  const w = J.words(l, st, t + 150000, "youtube.com");
  assert.equal(w.title, "You’ve used your 2 minutes on youtube.com today");
  assert.equal(w.opens, "It opens again tomorrow.");
});

test("a used-up window limit opens when the window ends", () => {
  const l = limit({
    dailyMinutes: 1,
    windowStart: "09:00",
    windowEnd: "17:00",
  });
  const t = at(12, 2, 14, 0);
  const s = watch([l], null, "youtube.com", t, 90);
  const st = J.status(l, s, t + 90000);
  assert.equal(st.reason, "used-up");
  assert.equal(st.nextAt, at(12, 2, 17, 0));
});

test("a new day starts with nothing used", () => {
  const l = limit({ dailyMinutes: 1 });
  const t = at(12, 2, 23, 58);
  let s = watch([l], null, "youtube.com", t, 90);
  assert.equal(J.status(l, s, t + 90000).reason, "used-up");
  const next = at(12, 3, 0, 0, 5);
  const st = J.status(l, s, next);
  assert.equal(st.usedSecs, 0);
  assert.equal(st.reason, "open");
  // The first look of the new day does not count the time from last night.
  s = J.count([l], s, "youtube.com", next);
  assert.equal(s.day, J.dayKey(next));
  assert.equal(s.last.at, next);
  assert.equal(J.status(l, s, next).usedSecs, 0);
});

test("day rollover keeps the last session for cooldown but not the count", () => {
  const l = limit({
    sessionMinutes: 10,
    sessionsPerDay: 1,
    cooldownMinutes: 30,
  });
  const t = at(12, 2, 23, 50);
  const started = J.startSession(l, J.emptyState(t), t);
  assert.ok(started.ok);
  const later = at(12, 3, 0, 15); // session over, cooldown until 00:30
  const st = J.status(l, started.state, later);
  assert.equal(st.sessionsUsed, 0);
  assert.equal(st.reason, "cooldown");
  assert.equal(st.nextAt, at(12, 3, 0, 30));
  assert.equal(
    J.status(l, started.state, at(12, 3, 0, 31)).reason,
    "needs-session",
  );
});

test("normalizeState survives junk", () => {
  const now = at(12, 2, 10);
  for (const junk of [null, undefined, 5, "x", [], { used: 3, sessions: [] }]) {
    const s = J.normalizeState(junk, now);
    assert.deepEqual(s, J.emptyState(now));
  }
  const s = J.normalizeState(
    {
      day: J.dayKey(now),
      used: { a: 5, b: -1, c: "x" },
      sessions: { a: [{ start: now, end: now + 1000 }, { start: "x" }] },
      last: { host: "a.com", at: now },
    },
    now,
  );
  assert.deepEqual(s.used, { a: 5 });
  assert.equal(s.sessions.a.length, 1);
  assert.deepEqual(s.last, { host: "a.com", at: now });
});

// ----- Sessions -----------------------------------------------------------

test("a session limit is closed until a session is started", () => {
  const l = limit({ sessionMinutes: 15, sessionsPerDay: 3 });
  const now = at(12, 2, 10, 0);
  const st = J.status(l, null, now);
  assert.equal(st.reason, "needs-session");
  assert.equal(st.open, false);
  assert.equal(st.nextAt, null);
  assert.equal(
    st.summary,
    "Closed: start a 15-minute session (3 of 3 left today)",
  );
  assert.equal(J.blockedNow([l], null, "youtube.com", now), l);
  const w = J.words(l, st, now, "youtube.com");
  assert.equal(w.title, "youtube.com opens in sessions");
  assert.equal(w.startLabel, "Start a 15-minute session (3 of 3 left today)");
});

test("starting a session opens the site for its length, then it closes", () => {
  const l = limit({ sessionMinutes: 15, sessionsPerDay: 3 });
  const now = at(12, 2, 10, 0);
  const r = J.startSession(l, null, now);
  assert.ok(r.ok);
  assert.equal(r.endsAt, now + 15 * MIN);
  assert.deepEqual(r.session, { start: now, end: now + 15 * MIN });
  const during = J.status(l, r.state, now + 14 * MIN);
  assert.equal(during.reason, "open");
  assert.deepEqual(during.session, r.session);
  assert.equal(during.sessionsUsed, 1);
  assert.equal(during.summary, "session until 10:15, 2 of 3 left today");
  assert.equal(J.blockedNow([l], r.state, "youtube.com", now + 14 * MIN), null);
  const after = J.status(l, r.state, now + 15 * MIN);
  assert.equal(after.reason, "needs-session");
  assert.equal(
    J.words(l, after, now + 15 * MIN, "youtube.com").title,
    "Your session has ended",
  );
  assert.equal(J.blockedNow([l], r.state, "youtube.com", now + 15 * MIN), l);
});

test("asking for a session during one answers it and changes nothing", () => {
  const l = limit({ sessionMinutes: 15 });
  const now = at(12, 2, 10, 0);
  const a = J.startSession(l, null, now);
  const b = J.startSession(l, a.state, now + 5 * MIN);
  assert.ok(b.ok);
  assert.equal(b.endsAt, now + 15 * MIN);
  assert.equal(b.state.sessions.l1.length, 1);
});

test("sessions a day: the cap refuses the next, and the next day resets it", () => {
  const l = limit({ sessionMinutes: 10, sessionsPerDay: 2 });
  let now = at(12, 2, 9, 0);
  let s = J.emptyState(now);
  for (let i = 0; i < 2; i++) {
    const r = J.startSession(l, s, now);
    assert.ok(r.ok, "session " + i);
    s = r.state;
    now += 20 * MIN;
  }
  const st = J.status(l, s, now);
  assert.equal(st.reason, "no-sessions-left");
  assert.equal(st.nextAt, at(12, 3, 0, 0));
  assert.equal(st.summary, "No sessions left today, opens tomorrow");
  assert.equal(
    J.words(l, st, now, "youtube.com").title,
    "You’ve used your 2 sessions on youtube.com today",
  );
  const refused = J.startSession(l, s, now);
  assert.equal(refused.ok, false);
  assert.equal(refused.reason, "no-sessions-left");
  assert.equal(refused.state.sessions.l1.length, 2);
  assert.equal(J.status(l, s, at(12, 3, 9, 0)).reason, "needs-session");
});

test("one session a day without a cap on the others", () => {
  const l = limit({ sessionMinutes: 10 });
  let now = at(12, 2, 9, 0);
  let s = J.emptyState(now);
  for (let i = 0; i < 6; i++) {
    const r = J.startSession(l, s, now);
    assert.ok(r.ok);
    s = r.state;
    now += 11 * MIN;
  }
  assert.equal(J.status(l, s, now).sessionsPerDay, null);
  assert.equal(J.status(l, s, now).reason, "needs-session");
});

test("a cooldown holds the next session off until it has passed", () => {
  const l = limit({
    sessionMinutes: 10,
    sessionsPerDay: 3,
    cooldownMinutes: 30,
  });
  const t = at(12, 2, 9, 0);
  const r = J.startSession(l, null, t);
  const endAt = t + 10 * MIN;
  const during = J.status(l, r.state, endAt + 5 * MIN);
  assert.equal(during.reason, "cooldown");
  assert.equal(during.open, false);
  assert.equal(during.nextAt, endAt + 30 * MIN);
  assert.equal(during.summary, "Next session at 9:40");
  assert.equal(
    J.words(l, during, endAt + 5 * MIN, "youtube.com").startLabel,
    "",
  );
  const refused = J.startSession(l, r.state, endAt + 5 * MIN);
  assert.equal(refused.ok, false);
  assert.equal(refused.reason, "cooldown");
  // Cooldown over.
  const ready = J.status(l, r.state, endAt + 30 * MIN);
  assert.equal(ready.reason, "needs-session");
  assert.ok(J.startSession(l, r.state, endAt + 30 * MIN).ok);
});

test("a session near the daily minutes ends when the minutes run out", () => {
  const l = limit({ dailyMinutes: 10, sessionMinutes: 15 });
  const t = at(12, 2, 9, 0);
  // Nine minutes used already.
  let s = watch([l], null, "youtube.com", t - 20 * MIN, 9 * 60);
  const now = t;
  const r = J.startSession(l, s, now);
  assert.ok(r.ok);
  assert.equal(r.session.end, now + 15 * MIN); // the clock's session
  assert.equal(r.endsAt, now + 60 * 1000); // but the minutes end it sooner
  s = r.state;
  assert.equal(J.status(l, s, now + 10 * 1000).reason, "open");
  // Another minute of use: used up, even inside the session.
  s = watch([l], s, "youtube.com", now, 60);
  const st = J.status(l, s, now + 60 * 1000);
  assert.equal(st.reason, "used-up");
  assert.ok(st.session); // still inside it
  assert.equal(J.blockedNow([l], s, "youtube.com", now + 60 * 1000), l);
});

test("both kinds: refused a session when the day's minutes are used up", () => {
  const l = limit({ dailyMinutes: 1, sessionMinutes: 10 });
  const t = at(12, 2, 9, 0);
  const s = watch([l], null, "youtube.com", t, 90);
  const r = J.startSession(l, s, t + 90 * 1000);
  assert.equal(r.ok, false);
  assert.equal(r.reason, "used-up");
});

test("a session is refused where none is needed", () => {
  const off = limit({ sessionMinutes: 10, enabled: false });
  assert.equal(J.startSession(off, null, at(12, 2, 9)).reason, "off");
  const weekend = limit({ sessionMinutes: 10, days: [6, 7] });
  assert.equal(J.startSession(weekend, null, at(12, 2, 9)).reason, "not-today");
  const blocked = limit({ dailyMinutes: 0, sessionMinutes: 10 });
  assert.equal(J.startSession(blocked, null, at(12, 2, 9)).reason, "blocked");
});

test("a session limit with a window is open outside it without a session", () => {
  const l = limit({
    sessionMinutes: 10,
    windowStart: "09:00",
    windowEnd: "17:00",
  });
  assert.equal(J.status(l, null, at(12, 2, 8, 0)).reason, "outside-hours");
  assert.equal(J.status(l, null, at(12, 2, 9, 0)).reason, "needs-session");
  assert.equal(J.status(l, null, at(12, 2, 17, 0)).reason, "outside-hours");
});

// ----- Several limits, shapes ---------------------------------------------

test("blockedNow answers the first limit that says not now", () => {
  const open = limit({ id: "a", sites: ["youtube.com"], dailyMinutes: 60 });
  const closed = limit({ id: "b", sites: ["youtube.com"], dailyMinutes: 0 });
  const other = limit({ id: "c", sites: ["youtube.com"], dailyMinutes: 0 });
  const now = at(12, 2, 10);
  assert.equal(
    J.blockedNow([open, closed, other], null, "youtube.com", now),
    closed,
  );
  assert.equal(J.blockedNow([open], null, "youtube.com", now), null);
});

test("status has the planned shape and its reason is a known one", () => {
  const l = limit({
    name: "Videos",
    dailyMinutes: 30,
    sessionMinutes: 10,
    sessionsPerDay: 3,
    days: [1, 2],
  });
  const st = J.status(l, null, at(12, 2, 10));
  for (const key of [
    "id",
    "name",
    "sites",
    "enabled",
    "inForce",
    "open",
    "reason",
    "usedSecs",
    "dailySecs",
    "sessionsUsed",
    "sessionsPerDay",
    "session",
    "nextAt",
    "summary",
  ]) {
    assert.ok(key in st, key);
  }
  assert.ok(J.REASONS.includes(st.reason));
  assert.equal(st.dailySecs, 1800);
  assert.equal(st.session, null);
  assert.equal(typeof st.summary, "string");
});

test("the words read well", () => {
  assert.equal(J.minutesText(30), "30 minutes");
  assert.equal(J.minutesText(1), "1 minute");
  assert.equal(J.minutesText(60), "1 hour");
  assert.equal(J.minutesText(90), "1 hour 30 minutes");
  assert.equal(J.daysText([1, 2, 3, 4, 5]), "weekdays");
  assert.equal(J.daysText([6, 7]), "weekends");
  assert.equal(J.daysText([]), "every day");
  assert.equal(J.daysText([1, 3, 5]), "Monday, Wednesday and Friday");
  const now = at(12, 2, 10);
  assert.equal(J.whenText(at(12, 2, 14, 5), now), "at 14:05");
  assert.equal(J.whenText(at(12, 3, 0, 0), now), "tomorrow");
  assert.equal(J.whenText(at(12, 3, 9, 0), now), "tomorrow at 9:00");
  assert.equal(J.whenText(at(12, 7, 0, 0), now), "on Monday");
  assert.equal(J.whenText(at(12, 7, 9, 30), now), "on Monday at 9:30");
});

test("a group of sites is named by the limit, else the site visited", () => {
  const named = limit({
    name: "Social",
    sites: ["a.com", "b.com"],
    dailyMinutes: 0,
  });
  assert.match(
    J.words(named, J.status(named, null, at(12, 2, 10)), at(12, 2, 10), "a.com")
      .title,
    /^Social is blocked/,
  );
  const unnamed = limit({ sites: ["a.com", "b.com"], dailyMinutes: 0 });
  assert.match(
    J.words(
      unnamed,
      J.status(unnamed, null, at(12, 2, 10)),
      at(12, 2, 10),
      "m.b.com",
    ).title,
    /^b\.com is blocked/,
  );
});

// ----- enforce.js, against a made-up browser -----------------------------------

function fakeBrowser(limitsList, tabs) {
  const store = {};
  const updates = [];
  const listeners = {};
  const on = (name) => ({
    addListener: (fn) => (listeners[name] = fn),
  });
  const ext = {
    storage: {
      local: {
        get: async (key) => (key in store ? { [key]: store[key] } : {}),
        set: async (obj) => Object.assign(store, obj),
      },
    },
    runtime: { getURL: (p) => "chrome-extension://abc/" + p },
    tabs: {
      query: async () => tabs,
      update: async (id, props) => {
        updates.push([id, props.url]);
        const tab = tabs.find((t) => t.id === id);
        if (tab) tab.url = props.url;
      },
      onUpdated: on("updated"),
    },
    webNavigation: { onBeforeNavigate: on("before") },
  };
  globalThis.JatayuLimits = J;
  globalThis.JatayuBackground = {
    ext,
    getConfig: async () => ({ endpoint: "x", token: "t", limits: limitsList }),
  };
  delete require.cache[require.resolve("../enforce.js")];
  require("../enforce.js");
  return { E: globalThis.JatayuEnforce, store, updates, listeners };
}

test("enforce: counts looks, then sends a tab on a used-up site to the blocked page", async () => {
  const tabs = [
    { id: 1, url: "https://m.youtube.com/watch?v=1" },
    { id: 2, url: "https://example.com/" },
    { id: 3, url: "chrome-extension://abc/blocked.html?limit=l1&to=x" },
  ];
  const { E, store, updates } = fakeBrowser(
    [{ id: "l1", sites: ["youtube.com"], dailyMinutes: 1 }],
    tabs,
  );
  const t = Date.now();
  await E.observe(t, "m.youtube.com", "counting");
  assert.equal(updates.length, 0);
  await E.observe(t + 30000, "m.youtube.com", "counting");
  await E.observe(t + 60000, "m.youtube.com", "counting");
  assert.equal(store.limitsState.used.l1, 60);
  assert.deepEqual(updates, [
    [
      1,
      "chrome-extension://abc/blocked.html?limit=l1&to=" +
        encodeURIComponent("https://m.youtube.com/watch?v=1"),
    ],
  ]);
  // Idle: nothing counted, chain broken.
  await E.observe(t + 90000, null, "idle");
  assert.equal(store.limitsState.last, null);
});

test("enforce: a navigation to a blocked host is turned away, others and extension pages are not", async () => {
  const { E, updates, listeners } = fakeBrowser(
    [{ id: "b", sites: ["news.ycombinator.com"], dailyMinutes: 0 }],
    [],
  );
  E.listen();
  const nav = listeners.before;
  nav({ frameId: 1, tabId: 4, url: "https://news.ycombinator.com/" });
  nav({ frameId: 0, tabId: 5, url: "https://example.com/" });
  nav({
    frameId: 0,
    tabId: 6,
    url: "chrome-extension://abc/blocked.html?limit=b",
  });
  nav({ frameId: 0, tabId: 7, url: "https://news.ycombinator.com/item?id=1" });
  await new Promise((r) => setTimeout(r, 20));
  assert.deepEqual(
    updates.map((u) => u[0]),
    [7],
  );
});

test("enforce: startSession records the session, answers endsAt and sends the tab on", async () => {
  const tabs = [{ id: 9, url: "chrome-extension://abc/blocked.html" }];
  const { E, store, updates } = fakeBrowser(
    [
      {
        id: "s",
        sites: ["youtube.com"],
        sessionMinutes: 15,
        sessionsPerDay: 1,
      },
    ],
    tabs,
  );
  const before = Date.now();
  const r = await E.handlers.startSession(
    { limitId: "s", to: "https://www.youtube.com/" },
    { tab: { id: 9 } },
  );
  assert.ok(r.ok);
  assert.ok(r.endsAt >= before + 15 * MIN);
  assert.equal(store.limitsState.sessions.s.length, 1);
  assert.deepEqual(updates, [[9, "https://www.youtube.com/"]]);
  // A second, over the cap, is refused; a `to` it does not cover is not followed.
  const again = await E.handlers.startSession(
    { limitId: "s", to: "https://evil.example/" },
    { tab: { id: 9 } },
  );
  assert.ok(again.ok); // the running session, asked for again
  assert.equal(updates.length, 1);
  const none = await E.handlers.startSession(
    { limitId: "zzz" },
    { tab: { id: 9 } },
  );
  assert.equal(none.ok, false);
  // limitsStatus and limitFor.
  const all = await E.handlers.limitsStatus();
  assert.equal(all.ok, true);
  assert.equal(all.limits[0].reason, "open");
  const one = await E.handlers.limitFor({ url: "https://m.youtube.com/x" });
  assert.equal(one.status.id, "s");
  const nope = await E.handlers.limitFor({ url: "https://example.com/" });
  assert.equal(nope.status, null);
});
