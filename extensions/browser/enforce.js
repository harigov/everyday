// Jatayu in the browser: keeping to the website limits, the background's
// half. Uses `globalThis.JatayuLimits` (limits.js) for every decision and
// `globalThis.JatayuBackground` (background.js) for the config.
//
// The contract with background.js (docs/plans/browser-extension.md,
// "The background's modules"):
//
//   JatayuEnforce.listen()                    called once at the top level,
//                                             adds this file's listeners
//   JatayuEnforce.observe(now, host, reason)  after every look; `host` is
//                                             the counted site or null
//   JatayuEnforce.handlers                    message handlers merged into
//                                             background.js's
//
// # What is kept
//
// `chrome.storage.local` `limitsState` (limits.js says what is in it): what
// has been used today and the sessions started. It is local, not session,
// storage, because a browser restart must not give a person their minutes
// back. The limits themselves are the ones the last hello brought, kept in
// the connection's config, so they hold while the app is shut; with no
// connection there are none.
//
// # What it does
//
// Every look counts (`observe`), then every open tab on a site whose limit
// says "not now" is sent to blocked.html -- so a session that ends, or the
// day's minutes running out, closes the site wherever it is open, within
// the thirty seconds of the background's tick. On top of that a top-frame
// navigation to such a site is turned away as it starts, so a blocked site
// never gets to load.
//
// Nothing here may throw while loading: an API a browser lacks (Safari has
// no `webNavigation` in every version) is simply not used.

"use strict";

(function (root) {
  const KEY = "limitsState";

  const J = () => root.JatayuLimits;
  const B = () => root.JatayuBackground;
  const ext = () => B().ext;

  // ----- State, one change at a time --------------------------------------

  // The same care background.js takes with the runs: two changes arriving
  // together must not both read the old state and each write theirs.
  let chain = Promise.resolve();
  function serial(fn) {
    const run = chain.then(fn, fn);
    chain = run.catch(() => {});
    return run;
  }

  async function loadLimits() {
    const config = await B().getConfig();
    return config ? J().normalizeLimits(config.limits) : [];
  }

  async function loadState(now) {
    const got = await ext().storage.local.get(KEY);
    return J().normalizeState(got[KEY], now);
  }

  async function saveState(state) {
    await ext().storage.local.set({ [KEY]: state });
  }

  // ----- Sending a tab to the blocked page --------------------------------

  function blockedUrl(limitId, to) {
    return (
      ext().runtime.getURL("blocked.html") +
      "?limit=" +
      encodeURIComponent(limitId) +
      "&to=" +
      encodeURIComponent(to)
    );
  }

  // Never an extension page, and so never the blocked page itself: only an
  // http(s) address has a host.
  async function turnAway(tabId, address, limits, state, now) {
    const host = J().hostOfUrl(address);
    if (!host) return false;
    const limit = J().blockedNow(limits, state, host, now);
    if (!limit) return false;
    try {
      await ext().tabs.update(tabId, { url: blockedUrl(limit.id, address) });
      return true;
    } catch (_) {
      // The tab closed, or the browser would not: nothing to do about it.
      return false;
    }
  }

  // Every open tab on a blocked site.
  async function sweep(limits, state, now) {
    if (!limits.length || !ext().tabs || !ext().tabs.query) return;
    let tabs = [];
    try {
      tabs = await ext().tabs.query({});
    } catch (_) {
      return;
    }
    for (const tab of tabs) {
      if (tab.id === undefined || tab.id < 0) continue;
      await turnAway(tab.id, tab.url || tab.pendingUrl, limits, state, now);
    }
  }

  // ----- After every look --------------------------------------------------

  // Count what was seen, then close what is now closed. `reason` is the
  // look's (counting, idle, unfocused, ...); only `host` matters here, null
  // meaning nothing counted -- which also breaks the chain of looks, so time
  // away is never added.
  async function observe(now, host, _reason) {
    await serial(async () => {
      const limits = await loadLimits();
      let state = await loadState(now);
      if (limits.length) {
        state = J().count(limits, state, host, now);
        await saveState(state);
      } else if (state.last) {
        state = { ...state, last: null };
        await saveState(state);
      }
      await sweep(limits, state, now);
    });
  }

  // A navigation, before or as it happens: decided from what is stored,
  // without waiting for a count.
  async function guard(tabId, address) {
    if (!address || tabId === undefined || tabId < 0) return;
    const limits = await loadLimits();
    if (!limits.length) return;
    const now = Date.now();
    await turnAway(tabId, address, limits, await loadState(now), now);
  }

  function quietly(promise) {
    return promise.catch((e) => console.warn("limits:", e));
  }

  function listen() {
    const e = ext();
    // Safari may lack some of these; each is optional.
    const nav = e.webNavigation;
    if (nav && nav.onBeforeNavigate) {
      nav.onBeforeNavigate.addListener((details) => {
        if (details.frameId === 0) quietly(guard(details.tabId, details.url));
      });
    }
    if (nav && nav.onHistoryStateUpdated) {
      // A page that changes its address without loading (a single-page app).
      nav.onHistoryStateUpdated.addListener((details) => {
        if (details.frameId === 0) quietly(guard(details.tabId, details.url));
      });
    }
    if (e.tabs && e.tabs.onUpdated) {
      e.tabs.onUpdated.addListener((tabId, change) => {
        if (change && change.url) quietly(guard(tabId, change.url));
      });
    }
  }

  // ----- What the popup and the blocked page ask --------------------------

  const REFUSED = {
    "used-up": "You have used up the minutes for today.",
    "no-sessions-left": "There are no sessions left today.",
    cooldown: "You have to wait a while before the next session.",
    blocked: "This site is blocked.",
    off: "This limit is off.",
    "not-today": "This limit does not apply today.",
    "outside-hours": "This limit does not apply right now.",
    open: "This site is open.",
  };

  async function limitsStatus() {
    const now = Date.now();
    const limits = await loadLimits();
    const state = await loadState(now);
    return {
      ok: true,
      day: state.day,
      limits: limits.map((l) => J().status(l, state, now)),
    };
  }

  // The limit that has something to say about this address: the one that
  // says "not now" if there is one, else the first that covers it.
  async function limitFor(msg) {
    const now = Date.now();
    const limits = await loadLimits();
    const state = await loadState(now);
    const host = J().hostOfUrl(msg && msg.url);
    let limit = null;
    if (msg && typeof msg.limitId === "string") {
      limit = limits.find((l) => l.id === msg.limitId) || null;
    }
    if (!limit && host) {
      limit =
        J().blockedNow(limits, state, host, now) ||
        limits.find((l) => J().covers(l, host)) ||
        null;
    }
    return { ok: true, status: limit ? J().status(limit, state, now) : null };
  }

  async function startSession(msg, sender) {
    const limitId = msg && msg.limitId;
    const result = await serial(async () => {
      const now = Date.now();
      const limits = await loadLimits();
      const limit = limits.find((l) => l.id === limitId);
      if (!limit) {
        return { ok: false, error: "That limit is gone. Try again." };
      }
      const r = J().startSession(limit, await loadState(now), now);
      if (!r.ok) {
        return {
          ok: false,
          reason: r.reason,
          error: REFUSED[r.reason] || "A session cannot start now.",
        };
      }
      await saveState(r.state);
      return { ok: true, endsAt: r.endsAt, limit };
    });
    if (!result.ok) return result;

    // Send the page that asked on its way, but only to an ordinary web
    // address the limit covers: the blocked page's `to` is in its own
    // address, where anybody can write anything.
    const to = msg && msg.to;
    const host = J().hostOfUrl(to);
    const tabId = sender && sender.tab && sender.tab.id;
    if (host && J().covers(result.limit, host) && tabId !== undefined) {
      try {
        await ext().tabs.update(tabId, { url: to });
      } catch (_) {
        // The tab went away; the session is started all the same.
      }
    }
    return { ok: true, endsAt: result.endsAt };
  }

  root.JatayuEnforce = {
    listen,
    observe,
    handlers: { limitsStatus, limitFor, startSession },
  };
})(globalThis);
