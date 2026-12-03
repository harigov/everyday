// Jatayu in the browser: the blocked page. A site under a limit that says
// "not now" is sent here (enforce.js) with `?limit=<id>&to=<the address>`.
// It says which limit and why, when the site opens again, and for a session
// limit that allows one now, offers to start it.
//
// The words come from limits.js (`words`); the facts from the background
// (`limitFor`), so what the page shows is what the background enforces. The
// page asks again every few seconds while it is open: a minute passing, a
// session ending elsewhere, or a limit changed in Jatayu all show up, and
// when the site opens the tab goes on to it by itself.
//
// `to` is read from the address, where anybody can write anything, so it is
// only ever used as a link or navigated to when it is an http(s) address.

"use strict";

(function () {
  const J = globalThis.JatayuLimits;
  const ext = globalThis.browser || globalThis.chrome;

  const params = new URLSearchParams(location.search);
  const limitId = params.get("limit") || "";
  const to = J.hostOfUrl(params.get("to")) ? params.get("to") : "";

  const el = (id) => document.getElementById(id);
  const POLL_MS = 10 * 1000;

  function ask(message) {
    return new Promise((resolve) => {
      try {
        const p = ext.runtime.sendMessage(message, (answer) => resolve(answer));
        // Firefox answers with a promise instead.
        if (p && typeof p.then === "function")
          p.then(resolve, () => resolve(null));
      } catch (_) {
        resolve(null);
      }
    });
  }

  function say(id, text) {
    const node = el(id);
    node.textContent = text || "";
  }

  function problem(text) {
    const node = el("problem");
    node.textContent = text || "";
    node.hidden = !text;
  }

  function goOn() {
    if (to) location.replace(to);
  }

  let current = null;

  function show(status) {
    current = status;
    const start = el("start");
    if (!status) {
      document.title = "Closed for now - Jatayu";
      say("title", "This limit has been removed");
      say("detail", "The site is no longer limited.");
      say("opens", "");
      say("summary", "");
      start.hidden = true;
      if (to) goOn();
      return;
    }
    if (status.open) {
      // Changed in Jatayu, or time has passed: nothing stops it now.
      say("title", "Opening…");
      say("detail", "");
      say("opens", "");
      say("summary", "");
      start.hidden = true;
      goOn();
      return;
    }
    const host = to ? J.hostOfUrl(to) : null;
    // `words` reads the same fields the status has.
    const w = J.words(status, status, Date.now(), host);
    document.title = w.title + " - Jatayu";
    say("title", w.title);
    say("detail", w.detail);
    say("opens", w.opens);
    say("summary", status.summary);
    start.hidden = !w.startLabel;
    start.textContent = w.startLabel;
    start.disabled = false;
  }

  async function check(quietly) {
    const answer = await ask({
      type: "limitFor",
      limitId,
      url: to,
    });
    if (!answer || answer.ok === false) {
      if (!quietly) problem("Could not reach the extension. Try again.");
      return;
    }
    problem("");
    show(answer.status);
  }

  el("again").addEventListener("click", async (event) => {
    event.preventDefault();
    say("note", "Checking…");
    await check(false);
    // Still closed? Then say so, rather than seem to do nothing.
    if (current && !current.open) say("note", "Still closed.");
    else say("note", "");
  });

  el("start").addEventListener("click", async () => {
    const start = el("start");
    start.disabled = true;
    problem("");
    const answer = await ask({ type: "startSession", limitId, to });
    if (!answer || !answer.ok) {
      problem(
        (answer && answer.error) || "Could not start a session. Try again.",
      );
      await check(true);
      return;
    }
    say("title", "Session started");
    say("note", "");
    // The background sends this tab on; if it could not, go there here.
    setTimeout(goOn, 800);
  });

  if (!to) el("again").removeAttribute("href");
  else el("again").href = to;

  check(false);
  setInterval(() => {
    if (!document.hidden) check(true);
  }, POLL_MS);
  document.addEventListener("visibilitychange", () => {
    if (!document.hidden) check(true);
  });
})();
