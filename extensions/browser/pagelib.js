// Jatayu in the browser: the pure part of clipping and asking.
//
// Nothing here reaches for `chrome.*`, storage or the network on its own.
// Loaded like lib.js, and found on `globalThis.JatayuPage`: by the
// background (clip.js), the side panel and the popup, and by the tests under
// `test/` through node's `require`. Where a function must touch the browser
// (opening the assistant, finding the tab in front) it is handed the
// extension object, so a test can hand it a fake.
//
// Four jobs:
//
//   1. Shaping what is sent: the bodies of `/v1/extension/link`, `/note` and
//      `/ask` (docs/plans/browser-extension.md, "The wire"), with the caps.
//   2. Reading the ask route's NDJSON stream a chunk at a time.
//   3. Drawing the assistant's reply safely. The reply is words written by a
//      model that has just read a stranger's page, so it is never HTML: the
//      renderer turns Markdown-ish text into a plain description (blocks of
//      runs) and the side panel makes nodes from it with `createElement` and
//      `textContent`. No picture is ever described, and a link is described
//      only if it is http or https.
//   4. Words for a person: what a tool call is doing, what a refusal means.

(function (root, factory) {
  const lib = factory();
  root.JatayuPage = lib;
  if (typeof module === "object" && module && module.exports) {
    module.exports = lib;
  }
})(typeof globalThis !== "undefined" ? globalThis : this, function () {
  "use strict";

  // ----- Caps --------------------------------------------------------------

  // The app takes a note body up to 8 MB; the page's HTML is kept under 6 so
  // the JSON around it (escapes, the selection) still fits. Over it, saving
  // is refused with a plain message rather than sending half a page: a note
  // made of the first part of an article would look finished and not be.
  const MAX_HTML_BYTES = 6 * 1024 * 1024;
  // What the assistant is shown of a page, and of a selection in it. Cut,
  // with a note saying so, since a model told nothing would take the cut for
  // the end of the page.
  // The same as the app's own cap (`agent::page::MAX_PAGE_CHARS`), so the
  // panel says the page was cut exactly when the model is told it was.
  const MAX_PAGE_CHARS = 60000;
  const MAX_SELECTION_CHARS = 10000;
  // The question itself.
  const MAX_PROMPT_CHARS = 20000;
  // The link route's body is 64 KB; each field is held well inside that.
  const MAX_TITLE = 300;
  const MAX_FACT = 500;
  const MAX_SUMMARY = 2000;
  // The app refuses a longer address (`clip.rs`'s `MAX_URL_BYTES`); a link
  // written out by the URL parser is ASCII, so characters are bytes.
  const MAX_URL = 2048;
  // A line of NDJSON longer than this is a stream gone wrong, not an event.
  const MAX_LINE_CHARS = 4 * 1024 * 1024;

  // ----- Small helpers -----------------------------------------------------

  function clean(value) {
    return typeof value === "string" ? value.replace(/\s+/g, " ").trim() : "";
  }

  // Cut at `max` characters without splitting a surrogate pair.
  function cut(text, max) {
    if (text.length <= max) return text;
    let end = max;
    const code = text.charCodeAt(end - 1);
    if (code >= 0xd800 && code <= 0xdbff) end -= 1;
    return text.slice(0, end);
  }

  function cutWithEllipsis(text, max) {
    return text.length <= max ? text : cut(text, max - 1) + "…";
  }

  function byteLength(text) {
    if (typeof TextEncoder === "function") {
      return new TextEncoder().encode(text).length;
    }
    return unescape(encodeURIComponent(text)).length;
  }

  // The address as a safe link: http or https only, written out by the URL
  // parser (so tabs and newlines hidden inside "java\nscript:" are not a way
  // round it), or null.
  function safeHttpUrl(value) {
    if (typeof value !== "string") return null;
    const text = value.trim();
    if (
      !text ||
      text.length > MAX_URL ||
      /[\u0000-\u001f\u007f\s]/.test(text)
    ) {
      return null;
    }
    let url;
    try {
      url = new URL(text);
    } catch (_) {
      return null;
    }
    if (url.protocol !== "http:" && url.protocol !== "https:") return null;
    if (!url.hostname) return null;
    // Percent-encoding can make the written-out address longer than what
    // was typed.
    if (url.href.length > MAX_URL) return null;
    return url.href;
  }

  // "example.com" for an address, "" when it is not one.
  function hostOf(value) {
    const href = safeHttpUrl(value);
    if (!href) return "";
    try {
      return new URL(href).hostname.replace(/^www\./, "");
    } catch (_) {
      return "";
    }
  }

  // Title and host of a page, for "this page will be shared".
  function describePage(page) {
    const p = page || {};
    const host = hostOf(p.url);
    return { title: clean(p.title) || host || "This page", host };
  }

  // ----- Shaping what is sent ---------------------------------------------

  // What `readPage` in clip.js sends back is `{url, title, html, selectionHtml,
  // selectionText, text, author, site, description}`; these take it.

  // `POST /v1/extension/link`. Throws an Error with a message to show when
  // the page is not one that can be saved.
  // Why an address cannot be saved: too long for the app, or not a web
  // page at all.
  function unsavable(value, where) {
    return typeof value === "string" && /^https?:/i.test(value.trim())
      ? "This page's address is too long to save (over " +
          MAX_URL.toLocaleString("en-US") +
          " characters)."
      : "Only web pages (http or https) can be saved " + where + ".";
  }

  // Text as HTML a sanitiser keeps as it was: escaped, a paragraph to each
  // blank-line-separated block and a line break to each newline -- for a
  // selection the page gave no HTML for.
  function textAsHtml(text) {
    const escape = (t) =>
      t
        .replace(/&/g, "&amp;")
        .replace(/</g, "&lt;")
        .replace(/>/g, "&gt;")
        .replace(/"/g, "&quot;");
    return text
      .split(/\n\s*\n/)
      .map((block) => block.trim())
      .filter(Boolean)
      .map((block) => "<p>" + escape(block).replace(/\n/g, "<br>") + "</p>")
      .join("\n");
  }

  function linkPayload(page, overrides) {
    const p = { ...(page || {}), ...(overrides || {}) };
    const url = safeHttpUrl(p.url);
    if (!url) {
      throw new Error(unsavable(p.url, "to your Library"));
    }
    const body = { url };
    const title = cutWithEllipsis(clean(p.title), MAX_TITLE);
    if (title) body.title = title;
    const author = cutWithEllipsis(clean(p.author), MAX_FACT);
    if (author) body.author = author;
    const publication = cutWithEllipsis(
      clean(p.site || p.publication),
      MAX_FACT,
    );
    if (publication) body.publication = publication;
    const summary = cutWithEllipsis(
      clean(p.description || p.summary),
      MAX_SUMMARY,
    );
    if (summary) body.summary = summary;
    return body;
  }

  // `POST /v1/extension/note`. With `selectionOnly` the selection alone is
  // sent (and it must exist); with `preferSelection` a selection, when there
  // is one, stands in for the page. Otherwise the page's HTML goes and the
  // app finds the article in it. Throws an Error to show when there is
  // nothing to send or the page is too big to send whole.
  function notePayload(page, options) {
    const p = page || {};
    const o = options || {};
    const url = safeHttpUrl(p.url);
    if (!url) {
      throw new Error(unsavable(p.url, "as a note"));
    }
    const body = { url };
    const title = cutWithEllipsis(clean(p.title), MAX_TITLE);
    if (title) body.title = title;

    const selection =
      typeof p.selectionText === "string" ? p.selectionText.trim() : "";
    if (o.selectionOnly && !selection) {
      throw new Error("Select some text on the page first.");
    }
    if (selection && (o.selectionOnly || o.preferSelection)) {
      // The app reads a selection as HTML (it keeps links, paragraphs and
      // lists, and sanitises it as it does a page), so the selection's own
      // HTML goes when the page gave it, and the text made into HTML when
      // not -- never bare text, whose `a < b` would read as a tag.
      const html =
        typeof p.selectionHtml === "string" && p.selectionHtml.trim()
          ? p.selectionHtml
          : textAsHtml(selection);
      if (html.length > MAX_HTML_BYTES || byteLength(html) > MAX_HTML_BYTES) {
        throw new Error(
          "That selection is too large to save as a note (over 6 MB). Select less.",
        );
      }
      body.selection = html;
      return body;
    }

    const html = typeof p.html === "string" ? p.html : "";
    if (!html) throw new Error("There was nothing on the page to save.");
    // A page's HTML is mostly ASCII, so length is a cheap first test and the
    // exact count is made only when it could matter.
    if (html.length > MAX_HTML_BYTES || byteLength(html) > MAX_HTML_BYTES) {
      throw new Error(
        "This page is too large to save as a note (over 6 MB of HTML). Select the part you want and save the selection instead.",
      );
    }
    body.html = html;
    return body;
  }

  // Cut text to `max` characters, with a note for the model on the end and
  // `true` for "cut" so the panel can say so.
  function capText(text, max, what) {
    const t = typeof text === "string" ? text.trim() : "";
    if (t.length <= max) return { text: t, cut: false };
    return {
      text:
        cut(t, max) +
        "\n\n[The rest of the " +
        what +
        " was left out: it is longer than " +
        max.toLocaleString("en-US") +
        " characters.]",
      cut: true,
    };
  }

  // `POST /v1/extension/ask`: `{conversationId?, prompt, page?}`. Answers
  // `{body, notes}`: `notes` are sentences for the person about anything cut.
  // Throws an Error to show when there is no question.
  function askBody(args) {
    const a = args || {};
    const prompt = typeof a.prompt === "string" ? a.prompt.trim() : "";
    if (!prompt) throw new Error("Write a question first.");
    if (prompt.length > MAX_PROMPT_CHARS) {
      throw new Error("That question is too long. Shorten it and try again.");
    }
    const body = { prompt };
    const notes = [];
    if (typeof a.conversationId === "string" && a.conversationId) {
      body.conversationId = a.conversationId;
    }
    const p = a.page;
    if (p && typeof p === "object") {
      const text = capText(p.text, MAX_PAGE_CHARS, "page");
      const selection = capText(
        p.selection || p.selectionText,
        MAX_SELECTION_CHARS,
        "selection",
      );
      if (text.cut) {
        notes.push(
          "The page is long, so only its first " +
            MAX_PAGE_CHARS.toLocaleString("en-US") +
            " characters were shared.",
        );
      }
      if (selection.cut) {
        notes.push(
          "The selection is long, so only its first " +
            MAX_SELECTION_CHARS.toLocaleString("en-US") +
            " characters were shared.",
        );
      }
      body.page = {
        url: typeof p.url === "string" ? cut(p.url, MAX_URL) : "",
        title: cutWithEllipsis(clean(p.title), MAX_TITLE),
        text: text.text,
        selection: selection.text,
      };
    }
    return { body, notes };
  }

  // ----- The NDJSON stream -------------------------------------------------

  // Feed it chunks of text as they arrive; `push` answers the lines that
  // were completed by it, parsed. A line that is not a JSON object is
  // reported in `errors` and skipped, so one bad line does not end a reply.
  // `end` handles a last line that had no newline. Chunks may split a line
  // (or a character's worth of JSON) anywhere.
  function createNdjsonReader() {
    let buffer = "";

    function lines(complete) {
      const events = [];
      const errors = [];
      const take = (line) => {
        const text = line.trim();
        if (!text) return;
        try {
          const value = JSON.parse(text);
          if (value && typeof value === "object" && !Array.isArray(value)) {
            events.push(value);
          } else {
            errors.push({ line: cut(text, 200), message: "not an object" });
          }
        } catch (e) {
          errors.push({ line: cut(text, 200), message: String(e.message) });
        }
      };
      let at;
      while ((at = buffer.indexOf("\n")) >= 0) {
        take(buffer.slice(0, at));
        buffer = buffer.slice(at + 1);
      }
      if (buffer.length > MAX_LINE_CHARS) {
        errors.push({ line: "", message: "a line was too long to read" });
        buffer = "";
      }
      if (complete && buffer) {
        take(buffer);
        buffer = "";
      }
      return { events, errors };
    }

    return {
      push(chunk) {
        buffer += typeof chunk === "string" ? chunk : "";
        return lines(false);
      },
      end() {
        return lines(true);
      },
    };
  }

  // ----- Drawing the reply -------------------------------------------------
  //
  // `renderMarkdown(text)` answers an array of blocks:
  //
  //   {type: "paragraph", runs}
  //   {type: "heading", level: 1..6, runs}
  //   {type: "list", ordered, items: [{runs, depth}]}
  //   {type: "quote", runs}
  //   {type: "code", text, lang}
  //   {type: "rule"}
  //
  // and a run is `{text, bold?, italic?, code?, href?}`. `href`, when there,
  // is an http(s) address `safeHttpUrl` wrote. There is no run for a picture:
  // `![alt](url)` becomes its alt text, as text. Nothing is HTML; "<b>" in a
  // reply is the five characters it is.
  //
  // It is forgiving of text cut off mid-stream (an unclosed fence is code to
  // the end; an unclosed `**` is just stars), because it is run again after
  // every delta.

  const FENCE = /^\s{0,3}(```+|~~~+)\s*([\w+#.-]*)[^`]*$/;
  const HEADING = /^\s{0,3}(#{1,6})\s+(.*?)\s*#*\s*$/;
  const BULLET = /^(\s*)[-*+•]\s+(.*)$/;
  const ORDERED = /^(\s*)\d{1,9}[.)]\s+(.*)$/;
  const QUOTE = /^\s{0,3}>\s?(.*)$/;
  const RULE = /^\s{0,3}([-*_])(\s*\1){2,}\s*$/;

  function isAlnum(ch) {
    return !!ch && /[\p{L}\p{N}]/u.test(ch);
  }

  function pushRun(runs, text, style) {
    if (!text) return;
    const last = runs[runs.length - 1];
    if (
      last &&
      !last.href &&
      !style.href &&
      !!last.bold === !!style.bold &&
      !!last.italic === !!style.italic &&
      !!last.code === !!style.code
    ) {
      last.text += text;
      return;
    }
    const run = { text };
    if (style.bold) run.bold = true;
    if (style.italic) run.italic = true;
    if (style.code) run.code = true;
    if (style.href) run.href = style.href;
    runs.push(run);
  }

  // An address may hold one level of parentheses (Wikipedia's do).
  const DEST = String.raw`(?:[^()\s]|\([^()\s]*\))`;
  const IMAGE = new RegExp(
    String.raw`^!\[([^\]\n]*)\]\(\s*${DEST}*(?:\s+"[^"\n]*")?\s*\)`,
  );
  const LINK = new RegExp(
    String.raw`^\[([^\]\n]+)\]\(\s*(${DEST}+)(?:\s+"[^"\n]*")?\s*\)`,
  );
  const BARE_URL = /^https?:\/\/[^\s<>"'`]+/i;

  // Inline Markdown to runs. `style` is what is already on (bold inside a
  // link, say); `noLinks` stops a link's label from holding another link.
  function inline(text, style, noLinks) {
    const runs = [];
    let plain = "";
    const flush = () => {
      pushRun(runs, plain, style);
      plain = "";
    };
    let i = 0;
    while (i < text.length) {
      const ch = text[i];
      const rest = text.slice(i);

      if (ch === "`") {
        let ticks = 1;
        while (text[i + ticks] === "`") ticks++;
        const marker = "`".repeat(ticks);
        const close = text.indexOf(marker, i + ticks);
        if (close > i + ticks - 1 && close >= 0) {
          flush();
          pushRun(runs, text.slice(i + ticks, close).trim() || " ", {
            ...style,
            code: true,
          });
          i = close + ticks;
          continue;
        }
        plain += marker;
        i += ticks;
        continue;
      }

      if (ch === "!" && text[i + 1] === "[") {
        const m = IMAGE.exec(rest);
        if (m) {
          // A picture is never drawn, and never fetched: its alt text, as
          // text, is all that is left of it.
          plain += m[1].trim() || "(picture)";
          i += m[0].length;
          continue;
        }
      }

      if (ch === "[") {
        const m = LINK.exec(rest);
        if (m) {
          const href = safeHttpUrl(m[2]);
          flush();
          if (href && !noLinks) {
            for (const r of inline(m[1], { ...style, href }, true)) {
              runs.push(r);
            }
          } else {
            // Not a link we draw (javascript:, data:, a relative path): the
            // label alone, as text.
            for (const r of inline(m[1], style, true)) runs.push(r);
          }
          i += m[0].length;
          continue;
        }
      }

      if (
        (ch === "h" || ch === "H") &&
        !noLinks &&
        !style.href &&
        !isAlnum(text[i - 1])
      ) {
        const m = BARE_URL.exec(rest);
        if (m) {
          let url = m[0].replace(/[.,;:!?)\]}'"*_]+$/, "");
          const href = safeHttpUrl(url);
          if (href) {
            flush();
            pushRun(runs, url, { ...style, href });
            i += url.length;
            continue;
          }
        }
      }

      if ((ch === "*" || ch === "_") && text[i + 1] === ch) {
        const marker = ch + ch;
        const close = text.indexOf(marker, i + 2);
        if (
          close > i + 2 &&
          !/\s/.test(text[i + 2]) &&
          !/\s/.test(text[close - 1]) &&
          (ch === "*" || (!isAlnum(text[i - 1]) && !isAlnum(text[close + 2])))
        ) {
          flush();
          for (const r of inline(
            text.slice(i + 2, close),
            { ...style, bold: true },
            noLinks,
          )) {
            runs.push(r);
          }
          i = close + 2;
          continue;
        }
      }

      if (ch === "*" || ch === "_") {
        const close = text.indexOf(ch, i + 1);
        if (
          close > i + 1 &&
          text[i + 1] !== ch &&
          !/\s/.test(text[i + 1]) &&
          !/\s/.test(text[close - 1]) &&
          (ch === "*" || (!isAlnum(text[i - 1]) && !isAlnum(text[close + 1])))
        ) {
          flush();
          for (const r of inline(
            text.slice(i + 1, close),
            { ...style, italic: true },
            noLinks,
          )) {
            runs.push(r);
          }
          i = close + 1;
          continue;
        }
      }

      plain += ch;
      i += 1;
    }
    flush();
    return runs;
  }

  function renderMarkdown(source) {
    const text =
      typeof source === "string" ? source.replace(/\r\n?/g, "\n") : "";
    const rows = text.split("\n");
    const blocks = [];
    let paragraph = [];
    let list = null;
    let quote = [];

    const endParagraph = () => {
      if (paragraph.length) {
        blocks.push({
          type: "paragraph",
          runs: inline(paragraph.join("\n"), {}, false),
        });
        paragraph = [];
      }
    };
    const endList = () => {
      if (list) blocks.push(list);
      list = null;
    };
    const endQuote = () => {
      if (quote.length) {
        blocks.push({
          type: "quote",
          runs: inline(quote.join("\n"), {}, false),
        });
        quote = [];
      }
    };
    const endAll = () => {
      endParagraph();
      endList();
      endQuote();
    };

    for (let n = 0; n < rows.length; n++) {
      const row = rows[n];

      const fence = FENCE.exec(row);
      if (fence) {
        endAll();
        const marker = fence[1];
        const body = [];
        n += 1;
        for (; n < rows.length; n++) {
          const t = rows[n].trim();
          if (
            t.startsWith(marker[0].repeat(marker.length)) &&
            /^[`~]+$/.test(t)
          ) {
            break;
          }
          body.push(rows[n]);
        }
        blocks.push({
          type: "code",
          text: body.join("\n"),
          lang: fence[2] || "",
        });
        continue;
      }

      if (!row.trim()) {
        endAll();
        continue;
      }

      const heading = HEADING.exec(row);
      if (heading) {
        endAll();
        blocks.push({
          type: "heading",
          level: heading[1].length,
          runs: inline(heading[2], {}, false),
        });
        continue;
      }

      if (RULE.test(row)) {
        endAll();
        blocks.push({ type: "rule" });
        continue;
      }

      const q = QUOTE.exec(row);
      if (q) {
        endParagraph();
        endList();
        quote.push(q[1]);
        continue;
      }
      endQuote();

      const bullet = BULLET.exec(row);
      const ordered = bullet ? null : ORDERED.exec(row);
      const item = bullet || ordered;
      if (item) {
        endParagraph();
        const isOrdered = !!ordered;
        if (list && list.ordered !== isOrdered && item[1].length === 0) {
          endList();
        }
        if (!list) list = { type: "list", ordered: isOrdered, items: [] };
        const depth = Math.min(
          3,
          Math.floor(item[1].replace(/\t/g, "  ").length / 2),
        );
        list.items.push({ runs: inline(item[2], {}, false), depth });
        continue;
      }

      if (list && /^\s+\S/.test(row)) {
        // A continuation line of the item above.
        const last = list.items[list.items.length - 1];
        for (const r of inline(" " + row.trim(), {}, false)) last.runs.push(r);
        continue;
      }

      endList();
      paragraph.push(row.replace(/\s+$/, ""));
    }
    endAll();
    return blocks;
  }

  // ----- Words for a person ------------------------------------------------

  // What a tool call is doing, from its name alone (the arguments are not
  // shown: they may be as long as a note). The assistant on this route is
  // read-only, so what it runs is looking.
  function describeTool(name) {
    const n = typeof name === "string" ? name : "";
    if (/^(search_|list_|get_)/.test(n)) return "Looking through your notes…";
    return "Working…";
  }

  // What a refusal means, in words, for `what` = "save" or "ask".
  // `where` names where the extension was talking ("the Jatayu app on this
  // computer").
  // A refusal in words: ours for a status that always means the same thing,
  // and the app's own message (`said`, from its `{code, message}` body) for
  // a request it found wrong -- an address too long, a page with nothing to
  // keep -- which only it can name.
  function explainRefusal(status, what, where, said) {
    const place = where || "Jatayu";
    const own =
      typeof said === "string" && said.trim()
        ? place +
          " said: " +
          said.trim().replace(/^./, (c) => c.toUpperCase()) +
          (/[.!?]$/.test(said.trim()) ? "" : ".")
        : "";
    if (own && (status === 400 || status === 404 || status === 422)) {
      return own;
    }
    switch (status) {
      case 401:
        return "Jatayu no longer accepts this connection. In Jatayu, make a new code (Settings → Screen time → Connect a browser) and connect again in the extension's options.";
      case 403:
        return what === "ask"
          ? "This connection can't ask the assistant. Connect again with “Ask the assistant about pages” ticked in Jatayu (Settings → Screen time → Connect a browser)."
          : "This connection can't save pages. Connect again with “Save links and pages” ticked in Jatayu (Settings → Screen time → Connect a browser).";
      case 409:
        return "Jatayu is locked. Unlock it, then try again.";
      case 413:
        return what === "ask"
          ? "That page and question were too large for Jatayu to take. Try again with the page switched off, or select the part you mean."
          : "That page was too large for Jatayu to take. Select the part you want and save the selection instead.";
      case 400:
        return "Jatayu could not read what was sent. Update the extension and the app so they match.";
      default:
        return own || place + " answered " + status + ".";
    }
  }

  // The `message` of a refusal's `{code, message}` body, or "".
  async function refusalMessage(res) {
    try {
      const body = await res.json();
      return body && typeof body.message === "string" ? body.message : "";
    } catch (_) {
      return "";
    }
  }

  function unreachable(where) {
    return "Could not reach " + (where || "Jatayu") + ". Is it running?";
  }

  // ----- Browser helpers (handed the extension object) ---------------------

  // The tab in front: the active tab of `windowId`, or of the last focused
  // normal window (a popup window, as the assistant is in Safari, is not a
  // page to look at). Answers a tab or null.
  async function findActiveTab(ext, windowId) {
    try {
      if (windowId !== undefined && windowId !== null) {
        const tabs = await ext.tabs.query({ active: true, windowId });
        if (tabs && tabs[0]) return tabs[0];
      }
      let win = null;
      try {
        win = await ext.windows.getLastFocused({ windowTypes: ["normal"] });
      } catch (_) {
        win = null;
      }
      if (!win || (win.type && win.type !== "normal")) {
        const all = await ext.windows.getAll({ windowTypes: ["normal"] });
        win = (all || []).find((w) => w.focused) || (all || [])[0] || null;
      }
      if (!win) return null;
      const tabs = await ext.tabs.query({ active: true, windowId: win.id });
      return (tabs && tabs[0]) || null;
    } catch (_) {
      return null;
    }
  }

  // Open the assistant. This has to be called straight from the handler of
  // a click, a key or a menu choice: Chrome and Firefox open a side panel
  // only for a person's action, and an `await` before it can lose that.
  // Chrome has `sidePanel.open`, Firefox `sidebarAction.open`; where neither
  // is there (Safari) it is a small window of its own. Answers the promise
  // of the open (rejecting with a message if even the window failed).
  function openAssistant(ext, target) {
    const t = target || {};
    const openWindow = () =>
      Promise.resolve(
        ext.windows.create({
          type: "popup",
          url: ext.runtime.getURL("sidepanel.html") + "?window=1",
          width: 420,
          height: 680,
        }),
      );
    try {
      if (ext.sidePanel && typeof ext.sidePanel.open === "function") {
        const args =
          t.windowId !== undefined && t.windowId !== null
            ? { windowId: t.windowId }
            : { tabId: t.tabId };
        return Promise.resolve(ext.sidePanel.open(args)).catch(openWindow);
      }
      if (ext.sidebarAction && typeof ext.sidebarAction.open === "function") {
        return Promise.resolve(ext.sidebarAction.open()).catch(openWindow);
      }
    } catch (_) {
      // Fall through to a window.
    }
    return openWindow();
  }

  return {
    MAX_HTML_BYTES,
    MAX_PAGE_CHARS,
    MAX_SELECTION_CHARS,
    MAX_PROMPT_CHARS,
    safeHttpUrl,
    hostOf,
    describePage,
    linkPayload,
    notePayload,
    askBody,
    createNdjsonReader,
    renderMarkdown,
    describeTool,
    explainRefusal,
    refusalMessage,
    textAsHtml,
    unreachable,
    findActiveTab,
    openAssistant,
  };
});
