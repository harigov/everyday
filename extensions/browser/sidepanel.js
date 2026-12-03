// Jatayu in the browser: the side panel, where you ask the assistant about
// the page in front of you.
//
// What it does, in order, when you send a question:
//
//   1. If "Include this page" is on, asks the background to read the tab
//      (`readPage`, clip.js). If the browser has not allowed that, it says
//      so and offers the button that asks for the permission.
//   2. Posts `{conversationId?, prompt, page?}` to `/v1/extension/ask` and
//      reads the NDJSON stream (pagelib.js) as it arrives.
//   3. Draws the reply as it grows -- with `createElement` and `textContent`
//      only. The reply was written by a model that has read a stranger's
//      page, so it is never given to `innerHTML`, a picture in it is never
//      drawn, and a link is an anchor that opens only on a click
//      (pagelib.js's renderer decides which; this file only builds nodes).
//
// The panel talks to the app directly with `fetch` (the background could
// not hold a stream open for a long answer), using the `config` the options
// page saved. The page text goes nowhere else.

"use strict";

(function () {
  const { ext, ask } = globalThis.ScreenTimeUi;
  const P = globalThis.JatayuPage;
  const $ = (id) => document.getElementById(id);

  // Opened as a window of its own (Safari has no side panel).
  const standalone = /[?&]window=1\b/.test(location.search);
  const READ_ORIGINS = { origins: ["https://*/*", "http://*/*"] };

  let config = null;
  let windowId = null;
  let conversationId = null;
  let tab = null; // the page in front, for the switch's label
  let running = null; // {controller} while a question is being answered

  const sessionArea = ext.storage.session || ext.storage.local;
  const convKey = () => "conversation:" + (standalone ? "window" : windowId);

  // ----- What is on screen -------------------------------------------------

  function showProblem(text) {
    $("problem").textContent = text || "";
    $("problem").hidden = !text;
  }

  function can(what) {
    return !!config && Array.isArray(config.can) && config.can.includes(what);
  }

  // Which of the three panels shows: not connected, no leave to ask, or the
  // conversation.
  function gate() {
    const chat = $("chat");
    const box = $("gate");
    if (!config) {
      $("gate-text").textContent =
        "Jatayu is not connected. Paste the code from Settings → Screen time → Connect a browser in this extension's options.";
      $("gate-steps").hidden = true;
    } else if (!can("ask")) {
      $("gate-text").textContent =
        "This connection can't ask the assistant yet. To turn it on:";
      $("gate-steps").hidden = false;
    }
    const ready = !!config && can("ask");
    box.hidden = ready;
    chat.hidden = !ready;
    $("new").hidden = !ready;
  }

  $("open-options").addEventListener("click", () => {
    ext.runtime.openOptionsPage();
  });

  async function loadConfig() {
    const got = await ext.storage.local.get("config");
    const c = got.config;
    config = c && c.endpoint && c.token ? c : null;
    gate();
  }

  // ----- Which page -------------------------------------------------------

  async function refreshPage() {
    tab = await P.findActiveTab(ext, standalone ? undefined : windowId);
    const shareable = !!tab && !!P.safeHttpUrl(tab.url || "");
    const include = $("include");
    include.disabled = !shareable;
    if (!tab) {
      $("page").textContent = "No page open";
    } else if (!shareable) {
      $("page").textContent = "This page can't be shared (not a web page)";
    } else {
      const d = P.describePage({ url: tab.url, title: tab.title });
      $("page").textContent = d.title + " — " + d.host;
      $("page").title = tab.title || "";
    }
  }

  function watchTabs() {
    const again = () => void refreshPage();
    if (ext.tabs.onActivated) ext.tabs.onActivated.addListener(again);
    if (ext.tabs.onUpdated) {
      ext.tabs.onUpdated.addListener((_id, change, t) => {
        if (t && t.active && ("url" in change || "title" in change)) again();
      });
    }
    if (ext.windows && ext.windows.onFocusChanged) {
      ext.windows.onFocusChanged.addListener(again);
    }
  }

  // ----- Drawing a reply ---------------------------------------------------

  // Runs to nodes. Only text nodes and the few elements named here are ever
  // made, and their words go in through `textContent`.
  function drawRuns(parent, runs) {
    for (const run of runs) {
      let node = document.createTextNode(run.text);
      const wrap = (tag, el) => {
        const outer = el || document.createElement(tag);
        outer.appendChild(node);
        node = outer;
      };
      if (run.code) wrap("code");
      if (run.italic) wrap("em");
      if (run.bold) wrap("strong");
      if (run.href) {
        const a = document.createElement("a");
        a.href = run.href;
        a.target = "_blank";
        a.rel = "noopener noreferrer";
        wrap("a", a);
      }
      parent.appendChild(node);
    }
  }

  function drawBlocks(parent, blocks) {
    for (const block of blocks) {
      let el;
      switch (block.type) {
        case "heading":
          el = document.createElement(
            "h" + Math.min(5, Math.max(3, block.level + 2)),
          );
          drawRuns(el, block.runs);
          break;
        case "list":
          el = document.createElement(block.ordered ? "ol" : "ul");
          for (const item of block.items) {
            const li = document.createElement("li");
            if (item.depth) li.className = "depth-" + item.depth;
            drawRuns(li, item.runs);
            el.appendChild(li);
          }
          break;
        case "quote":
          el = document.createElement("blockquote");
          drawRuns(el, block.runs);
          break;
        case "code": {
          el = document.createElement("pre");
          const code = document.createElement("code");
          code.textContent = block.text;
          el.appendChild(code);
          break;
        }
        case "rule":
          el = document.createElement("hr");
          break;
        default:
          el = document.createElement("p");
          drawRuns(el, block.runs || []);
      }
      parent.appendChild(el);
    }
  }

  function addMessage(kind) {
    $("empty").hidden = true;
    const el = document.createElement("div");
    el.className = "msg " + kind;
    $("log").appendChild(el);
    scrollDown(true);
    return el;
  }

  function addNote(text) {
    $("empty").hidden = true;
    const p = document.createElement("p");
    p.className = "note";
    p.textContent = text;
    $("log").appendChild(p);
    return p;
  }

  function scrollDown(force) {
    const log = $("log");
    const near = log.scrollHeight - log.scrollTop - log.clientHeight < 80;
    if (force || near) log.scrollTop = log.scrollHeight;
  }

  // ----- Asking ------------------------------------------------------------

  function setRunning(on) {
    $("send").hidden = on;
    $("stop").hidden = !on;
    $("prompt").readOnly = on;
  }

  async function send(prompt) {
    showProblem("");
    $("grant").hidden = true;

    // 1. The page.
    let page = null;
    if (!$("include").disabled && $("include").checked) {
      try {
        const reply = await ask("readPage", {
          tabId: tab ? tab.id : undefined,
        });
        page = reply.page;
      } catch (e) {
        showProblem(e.message);
        $("grant").hidden = !(e.reply && e.reply.needsPermission);
        return false;
      }
    }

    let prepared;
    try {
      prepared = P.askBody({ conversationId, prompt, page });
    } catch (e) {
      showProblem(e.message);
      return false;
    }

    // 2. The question and the reply's place on screen.
    addMessage("you").textContent = prompt;
    for (const note of prepared.notes) addNote(note);
    if (page) {
      const d = P.describePage(page);
      addNote("Shared: " + d.title + (d.host ? " — " + d.host : ""));
    }
    const reply = addMessage("jatayu");
    reply.setAttribute("aria-busy", "true");
    const activity = document.createElement("p");
    activity.className = "activity";
    activity.textContent = "Thinking…";
    const body = document.createElement("div");
    reply.append(body, activity);

    const controller = new AbortController();
    running = { controller };
    setRunning(true);

    let text = "";
    let frame = 0;
    const draw = () => {
      frame = 0;
      body.textContent = "";
      drawBlocks(body, P.renderMarkdown(text));
      scrollDown(false);
    };
    const schedule = () => {
      if (!frame) frame = requestAnimationFrame(draw);
    };
    const problem = (message) => {
      const p = document.createElement("p");
      p.className = "problem";
      p.setAttribute("role", "alert");
      p.textContent = message;
      reply.appendChild(p);
    };

    let finished = false;
    let failed = false;
    try {
      const res = await fetch(config.endpoint + "/v1/extension/ask", {
        method: "POST",
        headers: {
          Authorization: "Bearer " + config.token,
          "Content-Type": "application/json",
        },
        body: JSON.stringify(prepared.body),
        signal: controller.signal,
        cache: "no-store",
        credentials: "omit",
      });
      if (!res.ok) {
        const said = await P.refusalMessage(res);
        throw new Refusal(
          P.explainRefusal(res.status, "ask", where(), said),
          res.status,
        );
      }
      const reader = res.body.getReader();
      const decoder = new TextDecoder();
      const lines = P.createNdjsonReader();

      const handle = (event) => {
        switch (event.type) {
          case "conversation":
            if (typeof event.id === "string" && event.id) {
              conversationId = event.id;
              sessionArea.set({ [convKey()]: event.id }).catch(() => {});
            }
            break;
          case "delta":
            if (typeof event.text === "string") {
              text += event.text;
              activity.hidden = true;
              schedule();
            }
            break;
          case "retrying":
            // The step is asked again from its start: what it had said so
            // far is replaced by what the app says it stood at.
            text = typeof event.text === "string" ? event.text : "";
            schedule();
            break;
          case "thinking":
            if (!text) activity.textContent = "Thinking…";
            break;
          case "toolPreparing":
          case "toolStarted":
            activity.textContent = P.describeTool(event.name);
            activity.hidden = false;
            break;
          case "finished":
            finished = true;
            break;
          case "failed":
            failed = true;
            problem(event.message || "Something went wrong.");
            break;
          default:
        }
      };
      const feed = (out) => {
        for (const event of out.events) handle(event);
      };

      for (;;) {
        const { done, value } = await reader.read();
        if (done) break;
        feed(lines.push(decoder.decode(value, { stream: true })));
      }
      feed(lines.push(decoder.decode()));
      feed(lines.end());
    } catch (e) {
      if (controller.signal.aborted) {
        const p = document.createElement("p");
        p.className = "note";
        p.textContent = "Stopped.";
        reply.appendChild(p);
      } else if (e instanceof Refusal) {
        problem(e.message);
      } else {
        problem(
          failed || finished
            ? "The connection dropped."
            : P.unreachable(where()),
        );
      }
    } finally {
      if (frame) cancelAnimationFrame(frame);
      draw();
      activity.remove();
      if (!finished && !failed && !controller.signal.aborted && !text) {
        problem("The reply ended before it said anything. Try again.");
      }
      reply.removeAttribute("aria-busy");
      running = null;
      setRunning(false);
      $("prompt").focus();
    }
    return true;
  }

  // A refusal before any stream: its words are already the person's.
  class Refusal extends Error {
    constructor(message, status) {
      super(message);
      this.status = status;
    }
  }

  function where() {
    const endpoint = (config && config.endpoint) || "";
    return /^https?:\/\/(127\.0\.0\.1|localhost)(:|\/|$)/.test(endpoint)
      ? "the Jatayu app on this computer"
      : endpoint || "Jatayu";
  }

  // ----- The composer ------------------------------------------------------

  $("composer").addEventListener("submit", async (event) => {
    event.preventDefault();
    if (running || !config) return;
    const prompt = $("prompt").value.trim();
    if (!prompt) return;
    $("prompt").value = "";
    const sent = await send(prompt);
    // Nothing was sent: the question is still the person's to fix.
    if (!sent) $("prompt").value = prompt;
  });

  $("prompt").addEventListener("keydown", (event) => {
    if (
      event.key === "Enter" &&
      !event.shiftKey &&
      !event.isComposing &&
      !event.ctrlKey &&
      !event.altKey &&
      !event.metaKey
    ) {
      event.preventDefault();
      $("composer").requestSubmit();
    }
  });

  $("stop").addEventListener("click", () => {
    if (running) running.controller.abort();
  });

  $("new").addEventListener("click", () => {
    if (running) running.controller.abort();
    conversationId = null;
    sessionArea.remove(convKey()).catch(() => {});
    for (const el of [...$("log").children]) {
      if (el.id !== "empty") el.remove();
    }
    $("empty").hidden = false;
    showProblem("");
    $("grant").hidden = true;
    $("prompt").focus();
  });

  // In the click, so the browser will show its prompt.
  $("grant-read").addEventListener("click", () => {
    let asked;
    try {
      asked = ext.permissions.request(READ_ORIGINS);
    } catch (e) {
      asked = Promise.reject(e);
    }
    Promise.resolve(asked).then(
      (granted) => {
        if (granted) {
          $("grant").hidden = true;
          showProblem("");
          addNote("Allowed. Send your question again.");
        } else {
          showProblem(
            "The browser did not allow it. Switch off “Include this page”, or use the Jatayu button on the page first.",
          );
        }
      },
      (e) => showProblem((e && e.message) || String(e)),
    );
  });

  // ----- Start -------------------------------------------------------------

  ext.storage.onChanged.addListener((changes, area) => {
    if (area === "local" && changes.config) void loadConfig();
  });

  (async () => {
    if (!standalone) {
      try {
        windowId = (await ext.windows.getCurrent()).id;
      } catch (_) {
        windowId = null;
      }
    }
    await loadConfig();
    await refreshPage();
    watchTabs();
    try {
      const got = await sessionArea.get(convKey());
      if (typeof got[convKey()] === "string" && got[convKey()]) {
        conversationId = got[convKey()];
        addNote(
          "Continuing your earlier conversation in this window. Choose “New conversation” to start fresh.",
        );
      }
    } catch (_) {
      // A fresh conversation, then.
    }
    if (!$("chat").hidden) $("prompt").focus();
  })();
})();
