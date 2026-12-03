// Jatayu in the browser: saving links and pages, the background's half --
// the context menus, the keyboard commands, reading the page, and the calls
// to the app. Uses `globalThis.JatayuPage` (pagelib.js) and, at call time,
// `globalThis.JatayuBackground` (background.js publishes it after this file
// has loaded).
//
// The contract with background.js (docs/plans/browser-extension.md, "The
// background's modules"):
//
//   JatayuClip.listen()     called once at the top level: adds this file's
//                           listeners (menus, commands, storage changes)
//   JatayuClip.handlers     message handlers merged into background.js's:
//                           saveLink, saveNote, readPage, openAssistant
//
// # Reading a page
//
// The extension asks for no standing permission to read pages. What it may
// read is the tab the person just acted on: choosing a menu item, pressing a
// shortcut or opening the popup grants `activeTab` for that tab, and
// `scripting.executeScript` then runs one small function in it. If the person
// has granted the optional "all sites" permission (options page, "Reading
// pages") it reads any tab. When neither holds, or the tab is a browser's own
// page, the answer says so plainly instead of a bare browser error.
//
// # Telling the person how it went
//
// There is no notifications permission, so a save from a menu or a shortcut
// puts a short mark on the toolbar button ("✓" or "!") and the outcome in its
// tooltip, and clears both after a few seconds. The popup shows its own
// outcome inline.

"use strict";

(function (root) {
  const ext = root.browser || root.chrome;
  const P = root.JatayuPage;

  const MENU_LINK = "jatayu-save-link";
  const MENU_PAGE_NOTE = "jatayu-save-page-note";
  const MENU_SELECTION_NOTE = "jatayu-save-selection-note";
  const MENU_ASK = "jatayu-ask";
  const BADGE_MS = 4000;

  const bg = () => root.JatayuBackground;

  // ----- The connection ----------------------------------------------------

  async function readConfig() {
    const got = await ext.storage.local.get("config");
    const c = got.config;
    return c && c.endpoint && c.token ? c : null;
  }

  const can = (config, what) =>
    !!config && Array.isArray(config.can) && config.can.includes(what);

  async function requireConfig(what) {
    const config = await readConfig();
    if (!config) {
      throw new Error(
        "Jatayu is not connected. Open the extension's options and paste the code from Settings → Screen time → Connect a browser.",
      );
    }
    if (!can(config, what)) {
      throw new Error(
        "This connection can't save links and pages. Connect again with “Save links and pages” ticked in Jatayu (Settings → Screen time → Connect a browser).",
      );
    }
    return config;
  }

  // POST to the app and answer its JSON, or throw an Error in words. A
  // refusal body is `{code, message}`; the status is what is explained, with
  // the app's own message added only for a status we have no sentence for.
  async function post(config, path, body) {
    let res;
    try {
      res = await bg().call(config, "POST", path, body);
    } catch (_) {
      throw new Error(P.unreachable(bg().where(config)));
    }
    if (!res.ok) {
      const said = await P.refusalMessage(res);
      throw new Error(
        P.explainRefusal(res.status, "save", bg().where(config), said),
      );
    }
    try {
      return await res.json();
    } catch (_) {
      throw new Error(bg().where(config) + " did not answer like Jatayu.");
    }
  }

  // ----- Which tab, and reading it ----------------------------------------

  async function tabFor(tabId) {
    if (tabId !== undefined && tabId !== null) {
      try {
        return await ext.tabs.get(tabId);
      } catch (_) {
        throw new Error("That tab is gone.");
      }
    }
    const tab = await P.findActiveTab(ext);
    if (!tab) throw new Error("There is no page open to use.");
    return tab;
  }

  // Runs inside the page, so it can use nothing from this file. Answers
  // plain data (it is copied out of the page).
  function inPage(wantHtml) {
    const meta = (...names) => {
      for (const name of names) {
        const el = document.querySelector(
          'meta[name="' + name + '"], meta[property="' + name + '"]',
        );
        const value = el && el.content && el.content.trim();
        if (value) return value;
      }
      return "";
    };
    let selectionText = "";
    let selectionHtml = "";
    const sel = window.getSelection && window.getSelection();
    if (sel && !sel.isCollapsed) {
      selectionText = sel.toString();
      // The selection's HTML always: it is what a note keeps, whether the
      // whole page is wanted or not.
      if (sel.rangeCount) {
        const box = document.createElement("div");
        for (let i = 0; i < sel.rangeCount; i++) {
          box.appendChild(sel.getRangeAt(i).cloneContents());
        }
        selectionHtml = box.innerHTML;
      }
    }
    const body = document.body;
    return {
      url: location.href,
      title: document.title || "",
      html: wantHtml ? document.documentElement.outerHTML : "",
      selectionHtml,
      selectionText,
      text: body ? body.innerText || "" : "",
      author: meta("author", "article:author", "parsely-author"),
      site: meta("og:site_name", "application-name"),
      description: meta("og:description", "description", "twitter:description"),
    };
  }

  const cannotRead = (tab) => {
    const err = new Error(
      "Jatayu can't read this page. Browsers keep their own pages, other extensions' pages and some stores closed to extensions.",
    );
    err.reply = { needsPermission: false };
    err.tab = tab;
    return err;
  };

  // Read a tab. Throws an Error whose `reply` (when set) is merged into the
  // handler's answer: `needsPermission` asks the side panel to offer its
  // "Let Jatayu read the pages you ask about" button.
  async function readTab(tab, wantHtml) {
    if (!P.safeHttpUrl(tab.url || "")) throw cannotRead(tab);
    let results;
    try {
      results = await ext.scripting.executeScript({
        target: { tabId: tab.id },
        func: inPage,
        args: [!!wantHtml],
      });
    } catch (e) {
      const err = new Error(
        "Jatayu isn't allowed to read this page yet. Click the Jatayu button on the page, use its menu or shortcut, or allow reading pages in the extension's options.",
      );
      err.reply = { needsPermission: true };
      err.cause = e;
      throw err;
    }
    const page = results && results[0] && results[0].result;
    if (!page) throw cannotRead(tab);
    // The tab's own answer for the address wins when the page changed it.
    return {
      ...page,
      url: page.url || tab.url,
      title: page.title || tab.title,
    };
  }

  // ----- Handlers ----------------------------------------------------------

  function fail(e) {
    return { ok: false, error: e.message, ...(e.reply || {}) };
  }

  // `{tabId?, url?, title?}`: the page of a tab (its address and title are
  // enough, so this works with no permission to read), or a link's address
  // when a menu was used on a link. Reading the page's meta tags for author
  // and summary is a bonus, tried and let go.
  async function saveLink(msg) {
    const m = msg || {};
    const config = await requireConfig("clip");
    let facts;
    if (m.url) {
      facts = { url: m.url, title: m.title };
    } else {
      const tab = await tabFor(m.tabId);
      facts = { url: tab.url, title: tab.title };
      try {
        const page = await readTab(tab, false);
        facts = { ...page };
      } catch (_) {
        // Fine: the tab knows the address and the title.
      }
    }
    const body = P.linkPayload(facts);
    const answer = await post(config, "/v1/extension/link", body);
    return {
      ok: true,
      existed: !!answer.existed,
      itemId: answer.itemId,
      title: body.title || body.url,
    };
  }

  // `{tabId?, selectionOnly?, preferSelection?}`.
  async function saveNote(msg) {
    const m = msg || {};
    const config = await requireConfig("clip");
    const tab = await tabFor(m.tabId);
    const page = await readTab(tab, !m.selectionOnly);
    const body = P.notePayload(page, {
      selectionOnly: !!m.selectionOnly,
      preferSelection: !!m.preferSelection,
    });
    const answer = await post(config, "/v1/extension/note", body);
    return {
      ok: true,
      noteId: answer.noteId,
      title: answer.title || body.title || body.url,
    };
  }

  // `{tabId?}` for the side panel: what to show the assistant.
  async function readPage(msg) {
    const tab = await tabFor((msg || {}).tabId);
    const page = await readTab(tab, false);
    return {
      ok: true,
      page: {
        url: page.url,
        title: page.title,
        text: page.text,
        selection: page.selectionText,
      },
    };
  }

  // Opening a panel wants a person's action, which a message from the popup
  // is not -- the popup opens it itself (popup.js). This answers other
  // callers as well as it can, and a window needs no gesture.
  async function openAssistant() {
    const tab = await P.findActiveTab(ext);
    await P.openAssistant(ext, {
      windowId: tab ? tab.windowId : undefined,
      tabId: tab ? tab.id : undefined,
    });
    return { ok: true };
  }

  // A handler answers an object; a throw becomes `{ok: false, error}` here
  // so `needsPermission` can ride along.
  const guarded = (fn) => async (msg, sender) => {
    try {
      return await fn(msg, sender);
    } catch (e) {
      return fail(e);
    }
  };

  const handlers = {
    saveLink: guarded(saveLink),
    saveNote: guarded(saveNote),
    readPage: guarded(readPage),
    openAssistant: guarded(openAssistant),
  };

  // ----- A mark on the toolbar button --------------------------------------

  let badgeToken = 0;

  async function showOutcome(ok, text) {
    const action = ext.action;
    if (!action) return;
    const token = ++badgeToken;
    try {
      await action.setBadgeText({ text: ok ? "✓" : "!" });
      if (action.setBadgeBackgroundColor) {
        await action.setBadgeBackgroundColor({
          color: ok ? "#2f6f62" : "#a3371f",
        });
      }
      if (action.setTitle) {
        await action.setTitle({ title: "Jatayu: " + text });
      }
    } catch (_) {
      return;
    }
    setTimeout(async () => {
      if (token !== badgeToken) return;
      try {
        await action.setBadgeText({ text: "" });
        if (action.setTitle) {
          const manifest = ext.runtime.getManifest();
          await action.setTitle({
            title:
              (manifest.action && manifest.action.default_title) || "Jatayu",
          });
        }
      } catch (_) {
        // The button is gone with the window; nothing to tidy.
      }
    }, BADGE_MS);
  }

  // Run a save started by a menu or a key and show how it ended.
  function saved(promise, wording) {
    promise
      .then(
        (reply) => {
          if (reply.ok === false) return showOutcome(false, reply.error);
          return showOutcome(true, wording(reply));
        },
        (e) => showOutcome(false, e.message),
      )
      .catch(() => {});
  }

  const linkWording = (r) =>
    r.existed
      ? "already in your Library: " + r.title
      : "saved to your Library: " + r.title;
  const noteWording = (r) => "saved as a note: " + r.title;

  // ----- Menus -------------------------------------------------------------

  const menus = () => ext.contextMenus || ext.menus;

  let builtFor = null;
  let building = Promise.resolve();

  // Make the menus the config allows: one at a time (two rebuilds racing
  // would each make the same ids), and only the ones its `can` has.
  function rebuildMenus() {
    building = building.then(buildMenus, buildMenus).catch((e) => {
      console.warn("menus:", e);
    });
    return building;
  }

  async function buildMenus() {
    const api = menus();
    if (!api || !api.create) return;
    const config = await readConfig();
    const clip = can(config, "clip");
    const ask = can(config, "ask");
    builtFor = (clip ? "c" : "") + (ask ? "a" : "");
    try {
      await api.removeAll();
    } catch (_) {
      // Nothing to remove, or a browser without it: creating still works.
    }
    const make = (props) => {
      try {
        // A callback, so a duplicate-id complaint is read and not left as an
        // "unchecked runtime.lastError".
        api.create(props, () => void (ext.runtime.lastError || 0));
      } catch (e) {
        console.warn("menu:", e);
      }
    };
    if (clip) {
      make({
        id: MENU_LINK,
        title: "Save link to Jatayu Library",
        contexts: ["page", "link"],
      });
      make({
        id: MENU_PAGE_NOTE,
        title: "Save page as a note",
        contexts: ["page"],
      });
      make({
        id: MENU_SELECTION_NOTE,
        title: "Save selection as a note",
        contexts: ["selection"],
      });
    }
    if (ask) {
      make({
        id: MENU_ASK,
        title: "Ask Jatayu about this page",
        contexts: ["page", "selection"],
      });
    }
  }

  function onMenuClicked(info, tab) {
    // Open first, with nothing awaited before it: this is the person's click.
    if (info.menuItemId === MENU_ASK) {
      P.openAssistant(ext, {
        windowId: tab ? tab.windowId : undefined,
        tabId: tab ? tab.id : undefined,
      }).catch((e) => showOutcome(false, (e && e.message) || "Could not open"));
      return;
    }
    const tabId = tab ? tab.id : undefined;
    switch (info.menuItemId) {
      case MENU_LINK:
        if (info.linkUrl) {
          // A link: its own address, titled by its text where the browser
          // says (Firefox does; Chrome gives only a selection, if any).
          saved(
            saveLink({
              url: info.linkUrl,
              title: info.linkText || info.selectionText || "",
            }),
            linkWording,
          );
        } else {
          saved(saveLink({ tabId }), linkWording);
        }
        break;
      case MENU_PAGE_NOTE:
        saved(saveNote({ tabId }), noteWording);
        break;
      case MENU_SELECTION_NOTE:
        saved(saveNote({ tabId, selectionOnly: true }), noteWording);
        break;
      default:
    }
  }

  // ----- Keyboard ----------------------------------------------------------

  function onCommand(command, tab) {
    if (command === "open-assistant") {
      P.openAssistant(ext, {
        windowId: tab ? tab.windowId : undefined,
        tabId: tab ? tab.id : undefined,
      }).catch((e) => showOutcome(false, (e && e.message) || "Could not open"));
      return;
    }
    const tabId = tab ? tab.id : undefined;
    if (command === "save-link") {
      saved(saveLink({ tabId }), linkWording);
    } else if (command === "save-note") {
      // With text selected, the shortcut means "this part".
      saved(saveNote({ tabId, preferSelection: true }), noteWording);
    }
  }

  // ----- Listeners ---------------------------------------------------------

  function listen() {
    const api = menus();
    if (api && api.onClicked) api.onClicked.addListener(onMenuClicked);
    if (ext.commands && ext.commands.onCommand) {
      ext.commands.onCommand.addListener(onCommand);
    }
    if (ext.runtime.onInstalled) {
      ext.runtime.onInstalled.addListener(() => void rebuildMenus());
    }
    if (ext.runtime.onStartup) {
      ext.runtime.onStartup.addListener(() => void rebuildMenus());
    }
    // A new code, a hello that changed what the code may do, a disconnect.
    ext.storage.onChanged.addListener((changes, area) => {
      if (area !== "local" || !changes.config) return;
      const next = changes.config.newValue;
      const key =
        (can(next, "clip") ? "c" : "") + (can(next, "ask") ? "a" : "");
      if (key !== builtFor) void rebuildMenus();
    });
  }

  root.JatayuClip = { listen, handlers };
})(globalThis);
