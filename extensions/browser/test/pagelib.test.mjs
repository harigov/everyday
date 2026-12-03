// Tests for pagelib.js: payloads and their caps, the NDJSON reader and the
// safe renderer. Run with `node --test extensions/browser/test/`.

import { test } from "node:test";
import assert from "node:assert/strict";
import { createRequire } from "node:module";

const require = createRequire(import.meta.url);
const P = require("../pagelib.js");

// ----- Payloads ------------------------------------------------------------

test("linkPayload keeps what is there and drops what is not", () => {
  assert.deepEqual(
    P.linkPayload({
      url: "https://example.com/a",
      title: "  A  title ",
      author: "Ann",
      site: "Example",
      description: "",
    }),
    {
      url: "https://example.com/a",
      title: "A title",
      author: "Ann",
      publication: "Example",
    },
  );
  assert.deepEqual(
    P.linkPayload(
      { url: "https://example.com/a", title: "Page" },
      { url: "https://example.com/b", title: "The link" },
    ),
    { url: "https://example.com/b", title: "The link" },
  );
});

test("linkPayload refuses anything but a web page", () => {
  for (const url of [
    "chrome://settings",
    "javascript:alert(1)",
    "",
    "file:///a",
  ]) {
    assert.throws(() => P.linkPayload({ url }), /web pages/);
  }
});

test("notePayload sends the html, or the selection", () => {
  const page = {
    url: "https://example.com/a",
    title: "T",
    html: "<p>hi</p>",
    selectionText: " some words ",
  };
  assert.deepEqual(P.notePayload(page), {
    url: "https://example.com/a",
    title: "T",
    html: "<p>hi</p>",
  });
  // No HTML for the selection: its text, made into HTML the app reads as it
  // was -- escaped, so `a < b` is not a tag.
  assert.deepEqual(P.notePayload(page, { selectionOnly: true }), {
    url: "https://example.com/a",
    title: "T",
    selection: "<p>some words</p>",
  });
  assert.equal(
    P.notePayload(
      { ...page, selectionText: "if (a<b && c>d)\n\nnext" },
      { selectionOnly: true },
    ).selection,
    "<p>if (a&lt;b &amp;&amp; c&gt;d)</p>\n<p>next</p>",
  );
  // The selection's own HTML when the page gave it: links and all.
  assert.equal(
    P.notePayload(
      { ...page, selectionHtml: '<p>see <a href="https://x.example/">x</a></p>' },
      { selectionOnly: true },
    ).selection,
    '<p>see <a href="https://x.example/">x</a></p>',
  );
  assert.equal(P.notePayload(page, { preferSelection: true }).html, undefined);
  assert.equal(
    P.notePayload({ ...page, selectionText: "" }, { preferSelection: true })
      .html,
    "<p>hi</p>",
  );
  assert.throws(
    () =>
      P.notePayload({ ...page, selectionText: "" }, { selectionOnly: true }),
    /Select some text/,
  );
});

test("notePayload refuses a page over 6 MB rather than cutting it", () => {
  const big = "a".repeat(P.MAX_HTML_BYTES + 1);
  assert.throws(
    () => P.notePayload({ url: "https://example.com/", html: big }),
    /too large/,
  );
  // Multi-byte text counts in bytes: 2 MB of three-byte characters is 6 MB+.
  const wide = "€".repeat(2 * 1024 * 1024 + 1);
  assert.throws(
    () => P.notePayload({ url: "https://example.com/", html: wide }),
    /too large/,
  );
  const ok = "a".repeat(P.MAX_HTML_BYTES);
  assert.equal(
    P.notePayload({ url: "https://example.com/", html: ok }).html.length,
    P.MAX_HTML_BYTES,
  );
});

test("askBody caps the page text and the selection, with a note", () => {
  const page = {
    url: "https://example.com/",
    title: "T",
    text: "x".repeat(P.MAX_PAGE_CHARS + 50),
    selection: "y".repeat(P.MAX_SELECTION_CHARS + 50),
  };
  const { body, notes } = P.askBody({
    prompt: " what is this? ",
    conversationId: "c1",
    page,
  });
  assert.equal(body.prompt, "what is this?");
  assert.equal(body.conversationId, "c1");
  assert.ok(body.page.text.startsWith("x".repeat(P.MAX_PAGE_CHARS)));
  assert.match(body.page.text, /left out/);
  assert.ok(body.page.text.length < P.MAX_PAGE_CHARS + 200);
  assert.match(body.page.selection, /left out/);
  assert.ok(body.page.selection.length < P.MAX_SELECTION_CHARS + 200);
  assert.equal(notes.length, 2);
});

test("askBody leaves a short page alone and omits page when not shared", () => {
  const short = P.askBody({
    prompt: "hi",
    page: { url: "https://e.com/", title: "T", text: "body", selection: "" },
  });
  assert.equal(short.body.page.text, "body");
  assert.deepEqual(short.notes, []);
  assert.equal("page" in P.askBody({ prompt: "hi" }).body, false);
  assert.throws(() => P.askBody({ prompt: "   " }), /question/);
});

test("a cut never splits a surrogate pair", () => {
  const text = "\u{1f600}".repeat(P.MAX_SELECTION_CHARS);
  const { body } = P.askBody({
    prompt: "q",
    page: { url: "https://e.com/", text: "", selection: text },
  });
  const kept = body.page.selection.split("\n\n[")[0];
  assert.doesNotMatch(kept, /[\ud800-\udbff]$/);
});

// ----- NDJSON --------------------------------------------------------------

test("the NDJSON reader joins lines split across chunks", () => {
  const r = P.createNdjsonReader();
  const first = r.push('{"type":"conversation","id":"a');
  assert.deepEqual(first, { events: [], errors: [] });
  const second = r.push('b"}\n{"type":"delta","text":"Hel');
  assert.deepEqual(second.events, [{ type: "conversation", id: "ab" }]);
  const third = r.push('lo"}\n\n{"type":"delta","text":"!"}\n');
  assert.deepEqual(third.events, [
    { type: "delta", text: "Hello" },
    { type: "delta", text: "!" },
  ]);
  assert.deepEqual(r.end(), { events: [], errors: [] });
});

test("the NDJSON reader takes a last line with no newline", () => {
  const r = P.createNdjsonReader();
  assert.deepEqual(r.push('{"type":"finished"}').events, []);
  assert.deepEqual(r.end().events, [{ type: "finished" }]);
});

test("the NDJSON reader reports a bad line and carries on", () => {
  const r = P.createNdjsonReader();
  const got = r.push('not json\n[1]\n{"type":"delta","text":"ok"}\n');
  assert.deepEqual(got.events, [{ type: "delta", text: "ok" }]);
  assert.equal(got.errors.length, 2);
  assert.equal(got.errors[0].line, "not json");
});

test("the NDJSON reader copes with one character at a time", () => {
  const text = '{"type":"delta","text":"é\\n"}\n{"type":"finished"}\n';
  const r = P.createNdjsonReader();
  const events = [];
  for (const ch of text) events.push(...r.push(ch).events);
  assert.equal(events.length, 2);
  assert.equal(events[0].text, "é\n");
});

// ----- The renderer --------------------------------------------------------

// Every run, flat, from blocks.
function allRuns(blocks) {
  const runs = [];
  for (const b of blocks) {
    if (b.runs) runs.push(...b.runs);
    if (b.items) for (const item of b.items) runs.push(...item.runs);
  }
  return runs;
}

test("paragraphs, lists, code and emphasis", () => {
  const blocks = P.renderMarkdown(
    [
      "# Title",
      "",
      "Some **bold**, _italic_ and `code` here.",
      "",
      "- one",
      "- two",
      "  more of two",
      "",
      "1. first",
      "2. second",
      "",
      "```js",
      "let a = 1 < 2;",
      "```",
    ].join("\n"),
  );
  assert.deepEqual(
    blocks.map((b) => b.type),
    ["heading", "paragraph", "list", "list", "code"],
  );
  const para = blocks[1].runs;
  assert.deepEqual(
    para.map((r) => [r.text, !!r.bold, !!r.italic, !!r.code]),
    [
      ["Some ", false, false, false],
      ["bold", true, false, false],
      [", ", false, false, false],
      ["italic", false, true, false],
      [" and ", false, false, false],
      ["code", false, false, true],
      [" here.", false, false, false],
    ],
  );
  assert.equal(blocks[2].ordered, false);
  assert.equal(blocks[2].items.length, 2);
  assert.equal(
    blocks[2].items[1].runs.map((r) => r.text).join(""),
    "two more of two",
  );
  assert.equal(blocks[3].ordered, true);
  assert.equal(blocks[4].text, "let a = 1 < 2;");
  assert.equal(blocks[4].lang, "js");
});

test("HTML in a reply stays text", () => {
  const blocks = P.renderMarkdown('<img src=x onerror="alert(1)"> <b>hi</b>');
  assert.equal(blocks.length, 1);
  assert.equal(
    blocks[0].runs.map((r) => r.text).join(""),
    '<img src=x onerror="alert(1)"> <b>hi</b>',
  );
});

test("a picture is never drawn: its alt text stays, and nothing links to it", () => {
  const secret = "https://evil.example/?q=SECRET";
  const blocks = P.renderMarkdown(
    `before ![the chart](${secret}) after ![](${secret})`,
  );
  const runs = allRuns(blocks);
  assert.equal(
    runs.map((r) => r.text).join(""),
    "before the chart after (picture)",
  );
  for (const r of runs) {
    assert.equal(r.href, undefined);
    assert.ok(!r.text.includes("evil.example"));
  }
});

test("only http and https become links", () => {
  const bad = [
    "javascript:alert(1)",
    "JaVaScRiPt:alert(1)",
    "java\tscript:alert(1)",
    "data:text/html,<script>1</script>",
    "vbscript:x",
    "file:///etc/passwd",
    "//evil.example/x",
    "/relative",
    "ftp://example.com/x",
  ];
  for (const url of bad) {
    const runs = allRuns(P.renderMarkdown(`[click me](${url})`));
    // (A tab inside the address is not a Markdown link at all: literal text.)
    if (!/\s/.test(url)) {
      assert.equal(runs.map((r) => r.text).join(""), "click me", url);
    }
    assert.ok(
      runs.every((r) => !r.href),
      url,
    );
  }
  const good = allRuns(
    P.renderMarkdown(
      "[docs](https://example.com/a?b=1) and http://example.org/x.",
    ),
  );
  const links = good.filter((r) => r.href);
  assert.deepEqual(
    links.map((r) => [r.text, r.href]),
    [
      ["docs", "https://example.com/a?b=1"],
      ["http://example.org/x", "http://example.org/x"],
    ],
  );
  // Every href anywhere is http(s).
  for (const r of good) if (r.href) assert.match(r.href, /^https?:\/\//);
});

test("a stray marker and a snake_case word are left alone", () => {
  const runs = allRuns(
    P.renderMarkdown("a * b and my_var_name and **unclosed"),
  );
  assert.equal(
    runs.map((r) => r.text).join(""),
    "a * b and my_var_name and **unclosed",
  );
  assert.ok(runs.every((r) => !r.bold && !r.italic));
});

test("text cut off mid-stream renders what there is", () => {
  const blocks = P.renderMarkdown("Here:\n\n```\nlet x");
  assert.equal(blocks[1].type, "code");
  assert.equal(blocks[1].text, "let x");
  assert.deepEqual(P.renderMarkdown(""), []);
  assert.deepEqual(P.renderMarkdown(null), []);
});

// ----- Words ---------------------------------------------------------------

test("describeTool", () => {
  assert.equal(P.describeTool("search_notes"), "Looking through your notes…");
  assert.equal(P.describeTool("list_tasks"), "Looking through your notes…");
  assert.equal(P.describeTool("get_event"), "Looking through your notes…");
  assert.equal(P.describeTool("create_note"), "Working…");
  assert.equal(P.describeTool(undefined), "Working…");
});

test("explainRefusal names the box to tick", () => {
  assert.match(P.explainRefusal(403, "save"), /Save links and pages/);
  assert.match(P.explainRefusal(403, "ask"), /Ask the assistant/);
  assert.match(P.explainRefusal(409, "save"), /locked/);
  assert.match(P.explainRefusal(401, "ask"), /new code/);
  assert.match(P.explainRefusal(500, "ask", "Jatayu"), /500/);
});

test("hostOf and describePage", () => {
  assert.equal(P.hostOf("https://www.example.com/a"), "example.com");
  assert.equal(P.hostOf("chrome://x"), "");
  assert.deepEqual(
    P.describePage({ url: "https://example.com/a", title: " Hello " }),
    { title: "Hello", host: "example.com" },
  );
});

// ----- Opening the assistant -------------------------------------------------

test("openAssistant uses the side panel, the sidebar, or a window", async () => {
  const calls = [];
  await P.openAssistant(
    { sidePanel: { open: async (a) => calls.push(["panel", a]) } },
    { windowId: 7 },
  );
  await P.openAssistant({
    sidebarAction: { open: async () => calls.push(["bar"]) },
  });
  await P.openAssistant({
    runtime: { getURL: (p) => "ext://" + p },
    windows: { create: async (a) => calls.push(["window", a]) },
  });
  assert.deepEqual(calls[0], ["panel", { windowId: 7 }]);
  assert.deepEqual(calls[1], ["bar"]);
  assert.equal(calls[2][0], "window");
  assert.equal(calls[2][1].type, "popup");
  assert.equal(calls[2][1].width, 420);
  assert.match(calls[2][1].url, /^ext:\/\/sidepanel\.html/);
});

test("an address the app would refuse as too long is refused here, in words", () => {
  const long = "https://example.com/?q=" + "a".repeat(3000);
  assert.equal(P.safeHttpUrl(long), null);
  assert.throws(() => P.linkPayload({ url: long }), /too long to save/);
  assert.throws(() => P.notePayload({ url: long, html: "<p>x</p>" }), /too long to save/);
  assert.throws(() => P.linkPayload({ url: "ftp://example.com/" }), /Only web pages/);
});

test("a refusal the app explains is shown in its own words", () => {
  assert.match(
    P.explainRefusal(400, "save", "Jatayu", "nothing on that page could be kept as a note"),
    /^Jatayu said: Nothing on that page could be kept as a note\.$/,
  );
  assert.match(P.explainRefusal(403, "ask", "Jatayu", "whatever"), /Ask the assistant/);
  assert.match(P.explainRefusal(400, "save", "Jatayu", ""), /could not read/);
});
