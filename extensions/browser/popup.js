// Jatayu in the browser: the toolbar popup. Save this page's link or the
// page itself, open the assistant, what is being counted right now, what the
// website limits say today, and the way to the options.
//
// Each button acts on the tab that was in front when the popup opened:
// opening the popup is what grants the extension that tab (`activeTab`), and
// the background reads it. The assistant is opened from this click, not by
// the background: a browser opens a side panel only for a person's own
// action.

"use strict";

(function () {
  const { ext, ask, ago, liveText, destination } = globalThis.ScreenTimeUi;
  const P = globalThis.JatayuPage;
  const $ = (id) => document.getElementById(id);

  // The tab, kept from the moment the popup opened so the click that opens
  // the side panel has nothing to wait for.
  let tab = null;

  $("options").addEventListener("click", (event) => {
    event.preventDefault();
    ext.runtime.openOptionsPage();
    window.close();
  });

  function outcome(text, problem) {
    const el = $("outcome");
    el.textContent = text;
    el.hidden = !text;
    el.classList.toggle("problem", !!problem);
  }

  // Run one of the three actions with its button busy, and say how it went.
  async function act(button, busy, type, extra, wording) {
    const label = button.textContent;
    for (const b of document.querySelectorAll("#actions button")) {
      b.disabled = true;
    }
    button.textContent = busy;
    outcome("");
    try {
      const reply = await ask(type, {
        tabId: tab ? tab.id : undefined,
        ...extra,
      });
      outcome(wording(reply), false);
    } catch (e) {
      outcome(e.message, true);
    } finally {
      button.textContent = label;
      for (const b of document.querySelectorAll("#actions button")) {
        b.disabled = false;
      }
    }
  }

  $("save-link").addEventListener("click", () =>
    act($("save-link"), "Saving…", "saveLink", {}, (r) =>
      r.existed
        ? "Already in your Library: " + r.title
        : "Saved to your Library: " + r.title,
    ),
  );

  $("save-note").addEventListener("click", () =>
    act(
      $("save-note"),
      "Saving…",
      "saveNote",
      {},
      (r) => "Saved as a note: " + r.title,
    ),
  );

  $("ask").addEventListener("click", () => {
    // Straight from the click, nothing awaited first.
    P.openAssistant(ext, {
      windowId: tab ? tab.windowId : undefined,
      tabId: tab ? tab.id : undefined,
    }).then(
      () => window.close(),
      (e) => outcome((e && e.message) || "Could not open the assistant.", true),
    );
  });

  function showActions(status) {
    const clip = status.can.includes("clip");
    const askOn = status.can.includes("ask");
    $("save-link").hidden = !clip;
    $("save-note").hidden = !clip;
    $("ask").hidden = !askOn;
    $("actions").hidden = !(clip || askOn);
  }

  // The limits that are on, one line each: "<name or first site> — <summary>".
  function showLimits(reply) {
    const list = $("limits-list");
    list.textContent = "";
    const on = (reply.limits || []).filter((l) => l && l.enabled);
    for (const limit of on) {
      const li = document.createElement("li");
      const name =
        (limit.name && String(limit.name).trim()) ||
        (limit.sites && limit.sites[0]) ||
        "A limit";
      li.textContent = name + " — " + (limit.summary || "");
      list.appendChild(li);
    }
    $("limits").hidden = on.length === 0;
  }

  P.findActiveTab(ext).then((t) => {
    tab = t;
  });

  ask("status")
    .then((status) => {
      $("live").textContent = liveText(status);
      if (!status.connected) {
        $("where").textContent =
          "Open the options and paste the code from Settings → Screen time.";
        return;
      }
      showActions(status);
      $("where").textContent =
        "Sending to " +
        destination(status) +
        ". Last sent " +
        ago(status.lastSent) +
        ".";
      if (status.revoked) {
        $("problem").textContent =
          "The app no longer accepts this browser. Connect again in the options.";
        $("problem").hidden = false;
      } else if (status.lastError) {
        $("problem").textContent = status.lastError;
        $("problem").hidden = false;
      }
      // Hidden unless the background can say: an old background, a failed
      // call or no limits at all all look the same to the person.
      ask("limitsStatus").then(showLimits, () => {});
    })
    .catch((e) => {
      $("live").textContent = e.message;
    });
})();
