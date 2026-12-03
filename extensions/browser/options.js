// Jatayu in the browser: the options page. Paste a connection code,
// connect, see what the extension is doing and what the connection may do,
// allow reading pages, disconnect.

"use strict";

(function () {
  const L = globalThis.ScreenTimeLib;
  const { ext, ask, ago, liveText, destination, plural } =
    globalThis.ScreenTimeUi;

  // What "Reading pages" is: the optional permission to read any page the
  // person asks about without first clicking the extension on it.
  const READ_ORIGINS = { origins: ["https://*/*", "http://*/*"] };

  const $ = (id) => document.getElementById(id);
  const form = $("connect-form");
  const code = $("code");
  const connectButton = $("connect");
  const connectError = $("connect-error");

  function show(el, text) {
    el.textContent = text || "";
    el.hidden = !text;
  }

  function render(status) {
    $("connected").hidden = !status.connected;
    $("abilities").hidden = !status.connected;
    if (status.connected) renderAbilities(status);
    $("connect-title").textContent = status.connected
      ? "Connect with a new code"
      : "Connect to Jatayu";
    if (!status.connected) return;

    $("live").textContent = liveText(status);
    $("dest").textContent =
      destination(status) +
      (status.version ? " (version " + status.version + ")" : "");
    $("device").textContent = status.device || "named by the app";
    $("browser").textContent =
      status.browser + ', sent as "' + status.collector + '"';
    $("last-sent").textContent = status.lastSent
      ? ago(status.lastSent) +
        (status.lastAccepted ? ", " + plural(status.lastAccepted, "run") : "")
      : "nothing yet";
    $("queued").textContent =
      plural(status.queuedToday, "run") +
      " from today" +
      (status.queued > status.queuedToday
        ? ", " + status.queued + " in all"
        : "") +
      (status.dropped
        ? ". " +
          plural(status.dropped, "older run") +
          " were let go while the app could not be reached."
        : "");
    $("titles").textContent = status.keepTitles
      ? "sent"
      : "not sent (Jatayu does not keep them)";
    $("idle").textContent =
      plural(status.idleMinutes, "minute") + " without input, as set in Jatayu";

    let problem = "";
    if (status.revoked) {
      problem =
        status.lastError ||
        "The app no longer accepts this connection code. Connect again with a new one.";
    } else if (status.lastError) {
      problem = status.lastError + " (" + ago(status.lastErrorAt) + ")";
    }
    show($("last-error"), problem);
  }

  // The three things a connection may do, from `status.can`.
  function renderAbilities(status) {
    const can = Array.isArray(status.can) ? status.can : [];
    const rows = {
      "can-heartbeats": can.includes("heartbeats") || can.length === 0,
      "can-clip": can.includes("clip"),
      "can-ask": can.includes("ask"),
    };
    let missing = false;
    for (const [id, on] of Object.entries(rows)) {
      const row = $(id);
      row.querySelector(".state").textContent = on ? "on" : "off";
      row.classList.toggle("off", !on);
      if (!on) missing = true;
    }
    $("abilities-how").hidden = !missing;
    refreshReading();
  }

  async function hasReadPermission() {
    try {
      return await ext.permissions.contains(READ_ORIGINS);
    } catch (_) {
      return false;
    }
  }

  async function refreshReading() {
    const granted = await hasReadPermission();
    $("read-state").textContent = granted
      ? "allowed on every page"
      : "only the page you act on";
    $("grant-read").hidden = granted;
    $("read-help").textContent = granted
      ? "Jatayu can read the page in front of you when you ask about it, without a click on its button first."
      : "Without this, Jatayu reads a page only when you use its menu, shortcut or button on that page. Allowing it lets the side panel read the page you ask about as you move between tabs. It reads nothing until you send a question.";
  }

  // Asked here, in the click: a browser shows its permission prompt only for
  // a request a person's action made.
  $("grant-read").addEventListener("click", () => {
    show($("read-error"), "");
    let asked;
    try {
      asked = ext.permissions.request(READ_ORIGINS);
    } catch (e) {
      asked = Promise.reject(e);
    }
    Promise.resolve(asked)
      .then((granted) => {
        if (!granted) {
          show(
            $("read-error"),
            "The browser did not allow it. Jatayu still reads the page you act on.",
          );
        }
        return refreshReading();
      })
      .catch((e) => show($("read-error"), (e && e.message) || String(e)));
  });

  async function refresh() {
    try {
      render(await ask("status"));
    } catch (e) {
      show(connectError, e.message);
    }
  }

  form.addEventListener("submit", (event) => {
    event.preventDefault();
    show(connectError, "");
    let parsed;
    try {
      parsed = L.parseConnectionCode(code.value);
    } catch (e) {
      show(connectError, e.message);
      code.focus();
      return;
    }

    // The permission to reach the address has to be asked for right here,
    // in the click, before anything is waited on: browsers only show the
    // prompt for a request a person's action made. For the app on this
    // computer it is already granted and nothing is shown.
    let asked;
    try {
      asked = ext.permissions.request({
        origins: [L.originPattern(parsed.endpoint)],
      });
    } catch (e) {
      asked = Promise.reject(e);
    }

    connectButton.disabled = true;
    connectButton.textContent = "Connecting…";
    Promise.resolve(asked)
      .then((granted) => {
        if (!granted) {
          throw new Error(
            "The extension needs your permission to reach " +
              parsed.endpoint +
              " before it can send there.",
          );
        }
        return ask("connect", { code: code.value });
      })
      .then((status) => {
        code.value = "";
        render(status);
      })
      .catch((e) => show(connectError, (e && e.message) || String(e)))
      .finally(() => {
        connectButton.disabled = false;
        connectButton.textContent = "Connect";
      });
  });

  $("disconnect").addEventListener("click", async () => {
    if (
      !confirm(
        "Disconnect? What is waiting to be sent is thrown away, and nothing more is counted until you connect again.",
      )
    ) {
      return;
    }
    try {
      render(await ask("disconnect"));
    } catch (e) {
      show($("last-error"), e.message);
    }
  });

  $("send").addEventListener("click", async () => {
    const button = $("send");
    button.disabled = true;
    try {
      render(await ask("send"));
    } catch (e) {
      show($("last-error"), e.message);
    } finally {
      button.disabled = false;
    }
  });

  refresh();
  // Keep "last sent" and the live line honest while the page is open.
  setInterval(() => {
    if (!document.hidden) refresh();
  }, 15 * 1000);
})();
