// Jatayu in the browser: website limits, the pure part.
//
// Nothing here touches `chrome.*`, storage or the network. Loaded like
// lib.js: by Chrome's service worker through `importScripts`, by Firefox's
// event page from `background.scripts`, by the blocked page and the popup
// through a <script> tag (all find it on `globalThis.JatayuLimits`), and by
// the tests under `test/` through node's `require`.
//
// What a limit means is `jatayu_core::screentime::SiteLimit`'s doc, and
// docs/plans/browser-extension.md, "Limits". This file implements exactly
// that:
//
//   - a limit covers a host that is one of its sites or ends in "." + one;
//   - it is in force on its days (every day when none) and, with a window,
//     between its two times, local (an end before the start runs over
//     midnight); outside that the sites are not limited and time spent there
//     does not count;
//   - `dailyMinutes` of use a day across all its sites, 0 blocking outright;
//   - `sessionMinutes`: the sites open only in sessions that last that many
//     minutes of the clock, at most `sessionsPerDay` a day, at least
//     `cooldownMinutes` between the end of one and the start of the next;
//   - a day starts at local midnight;
//   - both kinds together: open only in a session and only until the day's
//     minutes are used.
//
// # The state
//
// A plain JSON object, kept by enforce.js in `chrome.storage.local`:
//
//   {
//     day:      "2026-12-02",                 the local day it is for
//     used:     {limitId: seconds},           counted today, while in force
//     sessions: {limitId: [{start, end}]},    ms since the epoch
//     last:     {host, at} | null,            the previous counted look
//   }
//
// Every function returns a new state and leaves the one it was given alone.
// An overnight window belongs to the day it starts on: with days = Friday
// and 22:00 to 06:00, Saturday at 02:00 is still in force.

(function (root, factory) {
  const lib = factory();
  root.JatayuLimits = lib;
  if (typeof module === "object" && module && module.exports) {
    module.exports = lib;
  }
})(typeof globalThis !== "undefined" ? globalThis : this, function () {
  "use strict";

  // The longest the time between two looks may be and still be one stretch
  // of use. The same as the vault's PULSE_SECS: the background looks every
  // thirty seconds, so a longer gap means the browser was asleep or the
  // person was away, and that time is not counted.
  const MAX_GAP_MS = 45 * 1000;

  const DAY_MS = 24 * 60 * 60 * 1000;

  const REASONS = [
    "open",
    "off",
    "not-today",
    "outside-hours",
    "used-up",
    "blocked",
    "needs-session",
    "cooldown",
    "no-sessions-left",
  ];

  const WEEKDAY_NAMES = [
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
    "Sunday",
  ];

  // ----- Reading limits ----------------------------------------------------

  function minutesOrNull(value) {
    const n = Number(value);
    return value !== null &&
      value !== undefined &&
      value !== "" &&
      Number.isFinite(n) &&
      n >= 0
      ? Math.floor(n)
      : null;
  }

  // "HH:MM" (or "H:MM") as minutes after midnight, or null.
  function parseClock(text) {
    const m = /^(\d{1,2}):(\d{2})$/.exec(typeof text === "string" ? text : "");
    if (!m) return null;
    const h = Number(m[1]);
    const min = Number(m[2]);
    return h < 24 && min < 60 ? h * 60 + min : null;
  }

  // What the app handed over, made safe to compute with: the app tidies
  // limits on every save, but a hello answers whatever an app (old, new, or
  // not Jatayu at all) says, so a malformed entry is dropped rather than
  // allowed to throw in the middle of a tab being opened.
  function normalizeLimits(list) {
    if (!Array.isArray(list)) return [];
    const out = [];
    for (const raw of list) {
      if (!raw || typeof raw !== "object") continue;
      if (typeof raw.id !== "string" || !raw.id) continue;
      const sites = (Array.isArray(raw.sites) ? raw.sites : [])
        .filter((s) => typeof s === "string")
        .map((s) =>
          s
            .trim()
            .toLowerCase()
            .replace(/^\.+|\.+$/g, ""),
        )
        .filter(Boolean);
      if (!sites.length) continue;
      const start = parseClock(raw.windowStart);
      const end = parseClock(raw.windowEnd);
      const windowed = start !== null && end !== null && start !== end;
      out.push({
        id: raw.id,
        name: typeof raw.name === "string" ? raw.name.trim() : "",
        sites,
        enabled: raw.enabled !== false,
        dailyMinutes: minutesOrNull(raw.dailyMinutes),
        sessionMinutes: (() => {
          const m = minutesOrNull(raw.sessionMinutes);
          return m && m > 0 ? m : null;
        })(),
        sessionsPerDay: minutesOrNull(raw.sessionsPerDay),
        cooldownMinutes: minutesOrNull(raw.cooldownMinutes),
        days: (Array.isArray(raw.days) ? raw.days : [])
          .map(Number)
          .filter((d) => Number.isInteger(d) && d >= 1 && d <= 7)
          .filter((d, i, all) => all.indexOf(d) === i)
          .sort((a, b) => a - b),
        windowStart: windowed ? raw.windowStart : null,
        windowEnd: windowed ? raw.windowEnd : null,
      });
    }
    return out;
  }

  // ----- Covering ----------------------------------------------------------

  // The host of an http(s) address, lower case, or null. `about:reader`
  // and other schemes are not sites a limit can cover.
  function hostOfUrl(address) {
    if (typeof address !== "string" || !address) return null;
    let url;
    try {
      url = new URL(address);
    } catch (_) {
      return null;
    }
    if (url.protocol !== "http:" && url.protocol !== "https:") return null;
    const host = url.hostname.toLowerCase().replace(/\.$/, "");
    return host || null;
  }

  // The site of the limit that `host` is, or is under; null when none.
  // `notyoutube.com` is not under `youtube.com`: the dot is required.
  function coveringSite(limit, host) {
    if (typeof host !== "string" || !host) return null;
    const h = host.toLowerCase().replace(/\.$/, "");
    for (const site of limit.sites || []) {
      if (h === site || h.endsWith("." + site)) return site;
    }
    return null;
  }

  function covers(limit, host) {
    return coveringSite(limit, host) !== null;
  }

  // ----- Days and the clock ------------------------------------------------

  function two(n) {
    return String(n).padStart(2, "0");
  }

  // The local day as "YYYY-MM-DD".
  function dayKey(ms) {
    const d = new Date(ms);
    return (
      d.getFullYear() + "-" + two(d.getMonth() + 1) + "-" + two(d.getDate())
    );
  }

  // Local midnight at the start of the day `ms` is in, plus `days` days
  // (the calendar's days, so a daylight-saving day is 23 or 25 hours).
  function startOfDay(ms, days) {
    const d = new Date(ms);
    return new Date(
      d.getFullYear(),
      d.getMonth(),
      d.getDate() + (days || 0),
    ).getTime();
  }

  // ISO weekday: 1 Monday to 7 Sunday.
  function isoWeekday(ms) {
    const d = new Date(ms).getDay();
    return d === 0 ? 7 : d;
  }

  function minuteOfDay(ms) {
    const d = new Date(ms);
    return d.getHours() * 60 + d.getMinutes();
  }

  function dayApplies(limit, weekday) {
    return !limit.days || !limit.days.length || limit.days.includes(weekday);
  }

  // Is the limit in force at `now`? A disabled one never is.
  function inForce(limit, now) {
    if (!limit || limit.enabled === false) return false;
    const start = parseClock(limit.windowStart);
    const end = parseClock(limit.windowEnd);
    const today = isoWeekday(now);
    if (start === null || end === null || start === end) {
      return dayApplies(limit, today);
    }
    const mins = minuteOfDay(now);
    if (start < end) {
      return dayApplies(limit, today) && mins >= start && mins < end;
    }
    // Over midnight: the evening belongs to today, the small hours to the
    // day the window began on.
    if (mins >= start) return dayApplies(limit, today);
    if (mins < end) return dayApplies(limit, today === 1 ? 7 : today - 1);
    return false;
  }

  // Why it is not in force: "off", "not-today" or "outside-hours"; null when
  // it is.
  function whyNotInForce(limit, now) {
    if (limit.enabled === false) return "off";
    if (inForce(limit, now)) return null;
    if (!dayApplies(limit, isoWeekday(now))) {
      // An overnight window's small hours are the previous day's.
      const start = parseClock(limit.windowStart);
      const end = parseClock(limit.windowEnd);
      const overnight = start !== null && end !== null && start > end;
      if (!(
        overnight &&
        minuteOfDay(now) < end &&
        dayApplies(limit, isoWeekday(now) === 1 ? 7 : isoWeekday(now) - 1)
      )) {
        return "not-today";
      }
    }
    return "outside-hours";
  }

  // The first moment after `now` the limit is not in force, or null when it
  // never stops being (no days, no window, enabled). Only the times
  // something can change are tried: midnights and the window's two ends.
  function nextOutOfForce(limit, now) {
    if (limit.enabled === false) return now;
    const start = parseClock(limit.windowStart);
    const end = parseClock(limit.windowEnd);
    const candidates = [];
    for (let i = 0; i <= 8; i++) {
      candidates.push(startOfDay(now, i));
      for (const m of [start, end]) {
        if (m !== null) {
          const d = new Date(now);
          candidates.push(
            new Date(
              d.getFullYear(),
              d.getMonth(),
              d.getDate() + i,
              0,
              m,
            ).getTime(),
          );
        }
      }
    }
    candidates.sort((a, b) => a - b);
    for (const t of candidates) {
      if (t > now && !inForce(limit, t)) return t;
    }
    return null;
  }

  // ----- The state ---------------------------------------------------------

  function emptyState(now) {
    return { day: dayKey(now), used: {}, sessions: {}, last: null };
  }

  function plainObject(value) {
    return value && typeof value === "object" && !Array.isArray(value)
      ? value
      : {};
  }

  // Whatever storage gave back, as a state for the day `now` is in: a new
  // day starts with nothing used and no sessions counted. The previous
  // session of each limit is kept a day more, because a cooldown can run
  // past midnight; sessions are counted by the day they started on.
  function normalizeState(value, now) {
    const v = plainObject(value);
    const used = {};
    for (const [id, secs] of Object.entries(plainObject(v.used))) {
      if (Number.isFinite(secs) && secs > 0) used[id] = secs;
    }
    const sessions = {};
    for (const [id, list] of Object.entries(plainObject(v.sessions))) {
      const kept = (Array.isArray(list) ? list : [])
        .filter(
          (s) =>
            s &&
            Number.isFinite(s.start) &&
            Number.isFinite(s.end) &&
            s.end > s.start &&
            s.end > startOfDay(now, -1),
        )
        .map((s) => ({ start: s.start, end: s.end }))
        .sort((a, b) => a.start - b.start);
      if (kept.length) sessions[id] = kept;
    }
    const last =
      v.last &&
      typeof v.last.host === "string" &&
      v.last.host &&
      Number.isFinite(v.last.at)
        ? { host: v.last.host, at: v.last.at }
        : null;
    const today = dayKey(now);
    if (v.day !== today) {
      return { day: today, used: {}, sessions, last: null };
    }
    return { day: today, used, sessions, last };
  }

  // ----- Counting ----------------------------------------------------------

  // Fold one look into the state. `host` is the counted site, or null when
  // nothing counted (idle, unfocused, locked, private, not a site). The time
  // since the previous look is added to each limit that covers both looks'
  // hosts and is in force, if both looks counted and are at most 45 s
  // apart; a look that did not count breaks the chain, so a lunch break is
  // never counted as use.
  function count(limits, state, host, now) {
    const s = normalizeState(state, now);
    const prev = s.last;
    const used = { ...s.used };
    if (host && prev) {
      const gap = now - prev.at;
      if (gap > 0 && gap <= MAX_GAP_MS) {
        for (const limit of limits) {
          if (
            covers(limit, host) &&
            covers(limit, prev.host) &&
            inForce(limit, now) &&
            inForce(limit, prev.at)
          ) {
            used[limit.id] = (used[limit.id] || 0) + gap / 1000;
          }
        }
      }
    }
    return { ...s, used, last: host ? { host, at: now } : null };
  }

  // ----- Sessions ----------------------------------------------------------

  function sessionsOf(state, id) {
    return (state.sessions && state.sessions[id]) || [];
  }

  function activeSession(state, id, now) {
    return (
      sessionsOf(state, id).find((s) => s.start <= now && now < s.end) || null
    );
  }

  function sessionsToday(state, id, now) {
    const from = startOfDay(now, 0);
    return sessionsOf(state, id).filter(
      (s) => s.start >= from && s.start <= now,
    ).length;
  }

  function lastSessionEnd(state, id, now) {
    let end = null;
    for (const s of sessionsOf(state, id)) {
      if (s.start <= now && (end === null || s.end > end)) end = s.end;
    }
    return end;
  }

  // ----- What a limit says right now ---------------------------------------

  function usedSecs(limit, state) {
    return Math.max(0, Number((state.used || {})[limit.id]) || 0);
  }

  // Minutes of a day used up? (A hair of slack: counted seconds are
  // fractions.)
  function usedUp(limit, state) {
    return (
      limit.dailyMinutes !== null &&
      limit.dailyMinutes !== undefined &&
      limit.dailyMinutes > 0 &&
      usedSecs(limit, state) >= limit.dailyMinutes * 60 - 0.001
    );
  }

  // `state` is taken as it is stored; the day is rolled to `now` first.
  function status(limit, rawState, now) {
    const state = normalizeState(rawState, now);
    const dailyMinutes =
      limit.dailyMinutes === undefined ? null : limit.dailyMinutes;
    const sessionMinutes =
      limit.sessionMinutes === undefined ? null : limit.sessionMinutes;
    const sessionsPerDay =
      limit.sessionsPerDay === undefined ? null : limit.sessionsPerDay;
    const cooldownMinutes =
      limit.cooldownMinutes === undefined ? null : limit.cooldownMinutes;
    const session = activeSession(state, limit.id, now);
    const sessionsUsed = sessionsToday(state, limit.id, now);
    const lastEnd = lastSessionEnd(state, limit.id, now);
    const forced = inForce(limit, now);

    let reason = "open";
    let nextAt = null;
    if (limit.enabled === false) {
      reason = "off";
    } else if (!forced) {
      reason = whyNotInForce(limit, now);
    } else if (dailyMinutes === 0) {
      reason = "blocked";
      nextAt = nextOutOfForce(limit, now);
    } else if (usedUp(limit, state)) {
      reason = "used-up";
      nextAt = earliest(nextOutOfForce(limit, now), startOfDay(now, 1));
    } else if (sessionMinutes !== null && !session) {
      const left =
        sessionsPerDay === null ? Infinity : sessionsPerDay - sessionsUsed;
      const coolEnd =
        cooldownMinutes && lastEnd !== null
          ? lastEnd + cooldownMinutes * 60 * 1000
          : null;
      if (left <= 0) {
        reason = "no-sessions-left";
        nextAt = earliest(nextOutOfForce(limit, now), startOfDay(now, 1));
      } else if (coolEnd !== null && coolEnd > now) {
        reason = "cooldown";
        nextAt = earliest(coolEnd, nextOutOfForce(limit, now));
      } else {
        reason = "needs-session";
      }
    }

    const out = {
      id: limit.id,
      name: limit.name || "",
      sites: limit.sites.slice(),
      enabled: limit.enabled !== false,
      inForce: forced,
      open:
        reason === "open" ||
        reason === "off" ||
        reason === "not-today" ||
        reason === "outside-hours",
      reason,
      usedSecs: Math.floor(usedSecs(limit, state)),
      dailySecs: dailyMinutes === null ? null : dailyMinutes * 60,
      sessionsUsed,
      sessionsPerDay,
      session: session ? { start: session.start, end: session.end } : null,
      nextAt,
      // Beyond the plan's shape, for the blocked page's words.
      sessionMinutes,
      cooldownMinutes,
      days: (limit.days || []).slice(),
      windowStart: limit.windowStart || null,
      windowEnd: limit.windowEnd || null,
      lastSessionEnd: lastEnd,
      summary: "",
    };
    out.summary = summarize(out, now);
    return out;
  }

  function earliest(a, b) {
    if (a === null || a === undefined) return b;
    if (b === null || b === undefined) return a;
    return Math.min(a, b);
  }

  // The first limit that covers `host` and says "not now", or null.
  function blockedNow(limits, rawState, host, now) {
    if (!host) return null;
    const state = normalizeState(rawState, now);
    for (const limit of limits) {
      if (!covers(limit, host)) continue;
      if (!status(limit, state, now).open) return limit;
    }
    return null;
  }

  // Start a session of `limit`. Allowed only when the limit asks for one
  // (reason "needs-session"): refused with no sessions left, in a cooldown,
  // with the day's minutes used up, or when no session is needed (not in
  // force, no sessions at all). Asking again during a session answers that
  // session and changes nothing. Answers `{ok, state, session, endsAt}` or
  // `{ok: false, reason, state}`. `endsAt` is when the session ends: its
  // length from now, or sooner when the day's minutes run out first -- the
  // stored session keeps its full length, and the minutes ending it is
  // `status`'s doing.
  function startSession(limit, rawState, now) {
    const state = normalizeState(rawState, now);
    const st = status(limit, state, now);
    if (st.session) {
      return {
        ok: true,
        state,
        session: st.session,
        endsAt: endsAt(limit, state, st.session, now),
      };
    }
    if (st.reason !== "needs-session") {
      return { ok: false, reason: st.reason, state };
    }
    const session = { start: now, end: now + limit.sessionMinutes * 60 * 1000 };
    const next = {
      ...state,
      sessions: {
        ...state.sessions,
        [limit.id]: [...sessionsOf(state, limit.id), session],
      },
    };
    return {
      ok: true,
      state: next,
      session,
      endsAt: endsAt(limit, next, session, now),
    };
  }

  function endsAt(limit, state, session, now) {
    if (limit.dailyMinutes && limit.dailyMinutes > 0) {
      const left = limit.dailyMinutes * 60 - usedSecs(limit, state);
      return Math.min(session.end, now + Math.max(0, left) * 1000);
    }
    return session.end;
  }

  // ----- Words -------------------------------------------------------------

  function plural(n, one, many) {
    return n + " " + (n === 1 ? one : many || one + "s");
  }

  // 30 -> "30 minutes", 60 -> "1 hour", 90 -> "1 hour 30 minutes".
  function minutesText(minutes) {
    const m = Math.round(minutes);
    if (m < 60) return plural(m, "minute");
    const h = Math.floor(m / 60);
    const rest = m % 60;
    return plural(h, "hour") + (rest ? " " + plural(rest, "minute") : "");
  }

  function clockText(ms) {
    const d = new Date(ms);
    return d.getHours() + ":" + two(d.getMinutes());
  }

  // "at 14:35", "tomorrow", "tomorrow at 9:00", "on Monday at 9:00".
  function whenText(ms, now) {
    const diff = Math.round((startOfDay(ms, 0) - startOfDay(now, 0)) / DAY_MS);
    const midnight = minuteOfDay(ms) === 0;
    if (diff <= 0) return "at " + clockText(ms);
    if (diff === 1)
      return midnight ? "tomorrow" : "tomorrow at " + clockText(ms);
    const name = WEEKDAY_NAMES[isoWeekday(ms) - 1];
    return midnight ? "on " + name : "on " + name + " at " + clockText(ms);
  }

  // "every day", "weekdays", "weekends", "Monday, Wednesday and Friday".
  function daysText(days) {
    const d = (days || []).slice().sort((a, b) => a - b);
    if (!d.length || d.length === 7) return "every day";
    const key = d.join("");
    if (key === "12345") return "weekdays";
    if (key === "67") return "weekends";
    const names = d.map((n) => WEEKDAY_NAMES[n - 1]);
    if (names.length === 1) return names[0];
    return names.slice(0, -1).join(", ") + " and " + names[names.length - 1];
  }

  // "9:00–17:00" for a window, "" without one.
  function windowText(limit) {
    const s = parseClock(limit.windowStart);
    const e = parseClock(limit.windowEnd);
    if (s === null || e === null) return "";
    const f = (m) => Math.floor(m / 60) + ":" + two(m % 60);
    return f(s) + "–" + f(e);
  }

  // When a limit applies, in words: "weekdays 9:00–17:00", "every day",
  // "every day 22:00–6:00". Empty when always, to be left out.
  function whenItApplies(limit) {
    const days = limit.days && limit.days.length && limit.days.length < 7;
    const win = windowText(limit);
    if (!days && !win) return "";
    return (days ? daysText(limit.days) : "every day") + (win ? " " + win : "");
  }

  // What the sites are called in a sentence.
  function siteLabel(limit, host) {
    if (limit.sites.length === 1) return limit.sites[0];
    const site = host ? coveringSite(limit, host) : null;
    if (limit.name) return limit.name;
    if (site) return site;
    return listText(limit.sites);
  }

  function listText(items) {
    if (items.length <= 1) return items.join("");
    return items.slice(0, -1).join(", ") + " and " + items[items.length - 1];
  }

  function sessionsLeftText(st) {
    if (st.sessionsPerDay === null) return "";
    const left = Math.max(0, st.sessionsPerDay - st.sessionsUsed);
    return left + " of " + st.sessionsPerDay + " left today";
  }

  // The one line the popup shows for a limit.
  function summarize(st, now) {
    const used = Math.floor(st.usedSecs / 60);
    const daily = st.dailySecs === null ? null : st.dailySecs / 60;
    switch (st.reason) {
      case "off":
        return "Off";
      case "not-today":
        return "Not limited today";
      case "outside-hours":
        return (
          "Not limited right now" +
          (windowText(st) ? " (applies " + windowText(st) + ")" : "")
        );
      case "blocked": {
        const when = whenItApplies(st);
        return "Blocked" + (when ? " " + when : "");
      }
      case "used-up":
        return (
          "Used up: " +
          Math.min(used, daily) +
          " of " +
          daily +
          " min today" +
          (st.nextAt ? ", opens " + whenText(st.nextAt, now) : "")
        );
      case "needs-session": {
        const left = sessionsLeftText(st);
        return (
          "Closed: start a " +
          st.sessionMinutes +
          "-minute session" +
          (left ? " (" + left + ")" : "")
        );
      }
      case "cooldown":
        return "Next session " + whenText(st.nextAt, now);
      case "no-sessions-left":
        return (
          "No sessions left today" +
          (st.nextAt ? ", opens " + whenText(st.nextAt, now) : "")
        );
      default: {
        const parts = [];
        if (daily !== null) parts.push(used + " of " + daily + " min today");
        if (st.session)
          parts.push("session until " + clockText(st.session.end));
        const left = sessionsLeftText(st);
        if (left) parts.push(left);
        return parts.length ? parts.join(", ") : "Open";
      }
    }
  }

  // What the blocked page says. `st` is `status`'s answer for `limit`,
  // `host` the page that was asked for (or null). Answers
  //   {title, detail, opens, startLabel}
  // `opens` is a sentence about when it opens again -- for a limit that
  // never opens by itself, that it stays blocked until the limit is changed
  // -- or "" when that cannot be said; `startLabel` is the session button's
  // text, or "" when no session can be started now. The phone's block screen
  // says the same in the same words (Limits.kt), so keep the two together.
  function words(limit, st, now, host) {
    const label = siteLabel(limit, host);
    let title = "";
    let detail = "";
    switch (st.reason) {
      case "used-up":
        title =
          "You’ve used your " +
          minutesText(st.dailySecs / 60) +
          " on " +
          label +
          " today";
        break;
      case "blocked": {
        const when = whenItApplies(st);
        title = label + " is blocked" + (when ? " on " + when : "");
        break;
      }
      case "needs-session":
        if (st.sessionsUsed > 0 || st.lastSessionEnd) {
          title = "Your session has ended";
          detail =
            label +
            " opens in sessions of " +
            minutesText(st.sessionMinutes) +
            ".";
        } else {
          title = label + " opens in sessions";
          detail =
            "You can use it for " +
            minutesText(st.sessionMinutes) +
            " at a time.";
        }
        break;
      case "cooldown":
        title = "Your session has ended";
        detail = "Take a break before the next one.";
        break;
      case "no-sessions-left":
        title =
          "You’ve used your " +
          plural(st.sessionsPerDay, "session") +
          " on " +
          label +
          " today";
        break;
      case "off":
      case "not-today":
      case "outside-hours":
      case "open":
        title = label + " is open";
        detail = "This limit does not stop it right now.";
        break;
      default:
        title = label + " is not open right now";
    }
    const opens =
      st.nextAt && !st.open
        ? "It opens again " + whenText(st.nextAt, now) + "."
        : !st.open && st.reason === "blocked"
          ? "It stays blocked until you change this limit in Screen time."
          : "";
    return { title, detail, opens, startLabel: startLabel(st) };
  }

  // The session button's text, or "" when a session cannot be started.
  function startLabel(st) {
    if (st.reason !== "needs-session") return "";
    const left = sessionsLeftText(st);
    return (
      "Start a " +
      st.sessionMinutes +
      "-minute session" +
      (left ? " (" + left + ")" : "")
    );
  }

  return {
    MAX_GAP_MS,
    REASONS,
    normalizeLimits,
    parseClock,
    hostOfUrl,
    coveringSite,
    covers,
    dayKey,
    startOfDay,
    isoWeekday,
    inForce,
    nextOutOfForce,
    emptyState,
    normalizeState,
    count,
    status,
    blockedNow,
    startSession,
    minutesText,
    whenText,
    daysText,
    words,
    startLabel,
  };
});
