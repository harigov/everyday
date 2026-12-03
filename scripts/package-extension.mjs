#!/usr/bin/env node
// Builds the browser extension in extensions/browser for Chrome, Firefox and
// Safari: one folder per browser, each with the manifest that browser takes,
// and a zip for Chrome and for Firefox.
//
//   node scripts/package-extension.mjs [--version X.Y.Z] [--out DIR]
//        [--browsers chrome,firefox,safari] [--no-zip] [--check]
//
// Plain Node 20+, built-ins only (the zip is written here, by hand), so the
// release workflow runs it with no install. Deterministic: sorted entries and
// a fixed timestamp, so the same sources make the same bytes.
//
// --check builds into a temporary directory, validates, removes it and exits
// 0 or 1; it is what the Check workflow runs.
//
// Why one manifest, three outputs: Chrome wants `background.service_worker`
// and `side_panel`; Firefox wants `background.scripts` and `sidebar_action`
// and does not know the `sidePanel` permission; each warns or refuses what
// it does not know. extensions/browser/manifest.json carries the union and
// this script takes each browser's share of it.
//
// ---- Safari: what was kept and dropped, and why -------------------------
// Safari 17/18 on macOS runs Safari Web Extensions, converted to an app by
// `xcrun safari-web-extension-converter`. Sources:
//   https://developer.apple.com/documentation/safariservices/safari-web-extensions
//   https://developer.apple.com/documentation/safariservices/converting-a-web-extension-for-safari
//   https://developer.mozilla.org/docs/Mozilla/Add-ons/WebExtensions/manifest.json/background
//   https://developer.mozilla.org/docs/Mozilla/Add-ons/WebExtensions/Browser_support_for_JavaScript_APIs
// - background: MDN says Safari supports both `scripts` and `service_worker`,
//   and runs `scripts` as a non-persistent event page when both are given.
//   We write `scripts` + `persistent: false` (and no `service_worker`): the
//   same shape as Firefox's, and background.js only calls `importScripts`
//   when it exists, so the list order does the loading. (A manifest-v3
//   `persistent: true` is an error, so it is never written as true.)
// - dropped `side_panel` and the `sidePanel` permission (Chrome only) and
//   `sidebar_action` (Firefox only): Safari has neither. The popup carries
//   the assistant there.
// - dropped `idle`: Safari has no `chrome.idle`; the README says the
//   extension then counts while the window is focused. Asking for a
//   permission it cannot grant only draws a warning.
// - dropped `browser_specific_settings` (the gecko id); Safari reads its own
//   `safari` key, which we do not need.
// - kept `commands`, `contextMenus`, `webNavigation`, `scripting`,
//   `activeTab`, `alarms`, `storage`, `tabs`, `host_permissions` and
//   `optional_host_permissions`. I could NOT verify each of these against a
//   Safari release from here (no Mac, and Apple's compatibility table was
//   not readable); they are the conservative choice because Safari ignores
//   a key it does not know rather than rejecting the extension, and the
//   converter prints what it will not convert. If the macOS job's converter
//   output names a key, drop it here.
// -------------------------------------------------------------------------

import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import zlib from "node:zlib";
import { fileURLToPath } from "node:url";

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const SRC = path.join(ROOT, "extensions", "browser");
const ALL = ["chrome", "firefox", "safari"];
const ZIPPED = new Set(["chrome", "firefox"]);
// What goes in the package: what the manifest and pages load, by kind.
// Anything else in the folder (test/, package.json, README.md) stays out.
const RUNTIME = /\.(js|html|css)$/;

function fail(msg) {
  console.error(`package-extension: ${msg}`);
  process.exit(1);
}

function parseArgs(argv) {
  const o = { version: null, out: null, browsers: ALL, zip: true, check: false };
  for (let i = 0; i < argv.length; i++) {
    const a = argv[i];
    const val = () => {
      if (i + 1 >= argv.length) fail(`${a} needs a value`);
      return argv[++i];
    };
    if (a === "--version") o.version = val();
    else if (a === "--out") o.out = path.resolve(val());
    else if (a === "--browsers") o.browsers = val().split(",").map((s) => s.trim()).filter(Boolean);
    else if (a === "--no-zip") o.zip = false;
    else if (a === "--check") o.check = true;
    else fail(`unknown argument ${a}`);
  }
  for (const b of o.browsers) if (!ALL.includes(b)) fail(`unknown browser ${b} (chrome, firefox, safari)`);
  return o;
}

// Browsers take 1 to 4 dot-separated integers. A pre-release or build suffix
// ("0.2.0-beta.1") is cut off, and said so.
function browserVersion(v) {
  const core = v.replace(/[-+].*$/, "");
  if (core !== v) console.log(`version ${v} has a suffix browsers refuse; using ${core}`);
  if (!/^\d+(\.\d+){0,3}$/.test(core)) fail(`version ${v} is not 1-4 dot-separated integers`);
  for (const part of core.split(".")) if (Number(part) > 65535) fail(`version part ${part} is over 65535`);
  return core;
}

function appVersion() {
  const conf = JSON.parse(fs.readFileSync(path.join(ROOT, "crates", "jatayu-app", "tauri.conf.json"), "utf8"));
  if (!conf.version) fail("crates/jatayu-app/tauri.conf.json has no version");
  return conf.version;
}

// ---- manifests -----------------------------------------------------------

function manifestFor(browser, base, version) {
  const m = JSON.parse(JSON.stringify(base));
  m.version = version;
  const scripts = base.background?.scripts;
  const worker = base.background?.service_worker;
  const perms = (m.permissions ?? []).slice();
  const without = (...drop) => perms.filter((p) => !drop.includes(p));
  if (browser === "chrome") {
    if (!worker) fail("manifest.json has no background.service_worker");
    m.background = { service_worker: worker };
    delete m.sidebar_action;
    delete m.browser_specific_settings;
  } else if (browser === "firefox") {
    if (!scripts?.length) fail("manifest.json has no background.scripts");
    m.background = { scripts };
    delete m.side_panel;
    m.permissions = without("sidePanel");
    // Firefox runs the shortcut for the sidebar through its own key; the
    // sidebar_action stays as the contract has it.
  } else {
    if (!scripts?.length) fail("manifest.json has no background.scripts");
    m.background = { scripts, persistent: false };
    delete m.side_panel;
    delete m.sidebar_action;
    delete m.browser_specific_settings;
    m.permissions = without("sidePanel", "idle");
  }
  return m;
}

// Every file a manifest names, as paths relative to the extension's root.
function manifestRefs(m) {
  const refs = new Set();
  const add = (p) => p && refs.add(p);
  for (const p of Object.values(m.icons ?? {})) add(p);
  add(m.background?.service_worker);
  for (const s of m.background?.scripts ?? []) add(s);
  add(m.options_ui?.page);
  add(m.action?.default_popup);
  for (const p of Object.values(m.action?.default_icon ?? {})) add(p);
  add(m.side_panel?.default_path);
  add(m.sidebar_action?.default_panel);
  for (const p of Object.values(m.sidebar_action?.default_icon ?? {})) add(p);
  return refs;
}

// Local files an HTML page loads (script src, stylesheet/icon href) and
// the pages it links to; absolute URLs and fragments are not files.
function htmlRefs(html) {
  const refs = new Set();
  const re = /<(?:script|link|a|img)\b[^>]*?\b(?:src|href)\s*=\s*["']([^"']+)["']/gi;
  for (const m of html.matchAll(re)) {
    const u = m[1].split(/[?#]/)[0];
    if (!u || /^[a-z][a-z0-9+.-]*:/i.test(u) || u.startsWith("//")) continue;
    refs.add(u.replace(/^\//, ""));
  }
  return refs;
}

// ---- files ---------------------------------------------------------------

function listRuntime() {
  const out = [];
  const walk = (dir) => {
    for (const e of fs.readdirSync(dir, { withFileTypes: true })) {
      const rel = path.relative(SRC, path.join(dir, e.name)).split(path.sep).join("/");
      if (e.isDirectory()) {
        if (e.name === "test" || e.name === "node_modules") continue;
        walk(path.join(dir, e.name));
      } else if (rel === "manifest.json") continue;
      else if (rel.startsWith("icons/") || RUNTIME.test(e.name)) out.push(rel);
    }
  };
  walk(SRC);
  return out.sort();
}

function validate(browser, dir, manifest) {
  const problems = [];
  const missing = (ref, from) => {
    if (!fs.existsSync(path.join(dir, ref))) problems.push(`${from} references ${ref}, which is not in the package`);
  };
  for (const r of manifestRefs(manifest)) missing(r, "manifest.json");
  for (const f of fs.readdirSync(dir)) {
    if (!f.endsWith(".html")) continue;
    const html = fs.readFileSync(path.join(dir, f), "utf8");
    for (const r of htmlRefs(html)) missing(r, f);
  }
  if (problems.length) fail(`${browser}:\n  ${problems.join("\n  ")}`);
}

function build(browser, outDir, base, version) {
  const dir = path.join(outDir, browser);
  fs.rmSync(dir, { recursive: true, force: true });
  for (const rel of listRuntime()) {
    const to = path.join(dir, rel);
    fs.mkdirSync(path.dirname(to), { recursive: true });
    fs.copyFileSync(path.join(SRC, rel), to);
  }
  const manifest = manifestFor(browser, base, version);
  fs.writeFileSync(path.join(dir, "manifest.json"), JSON.stringify(manifest, null, 2) + "\n");
  validate(browser, dir, manifest);
  return dir;
}

// ---- zip -----------------------------------------------------------------

const CRC = (() => {
  const t = new Uint32Array(256);
  for (let n = 0; n < 256; n++) {
    let c = n;
    for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
    t[n] = c >>> 0;
  }
  return t;
})();
function crc32(buf) {
  let c = 0xffffffff;
  for (const b of buf) c = CRC[(c ^ b) & 0xff] ^ (c >>> 8);
  return (c ^ 0xffffffff) >>> 0;
}

// DOS time/date for 1980-01-01 00:00:00, the earliest a zip can say.
const DOS_TIME = 0;
const DOS_DATE = (0 << 9) | (1 << 5) | 1;

function zipDir(dir, file) {
  const names = [];
  const walk = (d) => {
    for (const e of fs.readdirSync(d, { withFileTypes: true })) {
      const p = path.join(d, e.name);
      if (e.isDirectory()) walk(p);
      else names.push(path.relative(dir, p).split(path.sep).join("/"));
    }
  };
  walk(dir);
  names.sort();
  const parts = [];
  const central = [];
  let offset = 0;
  for (const name of names) {
    const data = fs.readFileSync(path.join(dir, name));
    const comp = zlib.deflateRawSync(data, { level: 9 });
    const useDeflate = comp.length < data.length;
    const body = useDeflate ? comp : data;
    const method = useDeflate ? 8 : 0;
    const nameBuf = Buffer.from(name, "utf8");
    const crc = crc32(data);
    const local = Buffer.alloc(30);
    local.writeUInt32LE(0x04034b50, 0);
    local.writeUInt16LE(20, 4); // version needed
    local.writeUInt16LE(0x0800, 6); // flags: UTF-8 names
    local.writeUInt16LE(method, 8);
    local.writeUInt16LE(DOS_TIME, 10);
    local.writeUInt16LE(DOS_DATE, 12);
    local.writeUInt32LE(crc, 14);
    local.writeUInt32LE(body.length, 18);
    local.writeUInt32LE(data.length, 22);
    local.writeUInt16LE(nameBuf.length, 26);
    local.writeUInt16LE(0, 28);
    parts.push(local, nameBuf, body);
    const cd = Buffer.alloc(46);
    cd.writeUInt32LE(0x02014b50, 0);
    cd.writeUInt16LE(0x031e, 4); // made by: Unix, 3.0
    cd.writeUInt16LE(20, 6);
    cd.writeUInt16LE(0x0800, 8);
    cd.writeUInt16LE(method, 10);
    cd.writeUInt16LE(DOS_TIME, 12);
    cd.writeUInt16LE(DOS_DATE, 14);
    cd.writeUInt32LE(crc, 16);
    cd.writeUInt32LE(body.length, 20);
    cd.writeUInt32LE(data.length, 24);
    cd.writeUInt16LE(nameBuf.length, 28);
    cd.writeUInt32LE(((0o100644 << 16) >>> 0), 38); // external attrs: -rw-r--r--
    cd.writeUInt32LE(offset, 42);
    central.push(cd, nameBuf);
    offset += local.length + nameBuf.length + body.length;
  }
  const cdBuf = Buffer.concat(central);
  const end = Buffer.alloc(22);
  end.writeUInt32LE(0x06054b50, 0);
  end.writeUInt16LE(names.length, 8);
  end.writeUInt16LE(names.length, 10);
  end.writeUInt32LE(cdBuf.length, 12);
  end.writeUInt32LE(offset, 16);
  fs.writeFileSync(file, Buffer.concat([...parts, cdBuf, end]));
}

// ---- main ----------------------------------------------------------------

const opts = parseArgs(process.argv.slice(2));
const version = browserVersion(opts.version ?? appVersion());
const base = JSON.parse(fs.readFileSync(path.join(SRC, "manifest.json"), "utf8"));
const outDir = opts.check
  ? fs.mkdtempSync(path.join(os.tmpdir(), "jatayu-extension-"))
  : opts.out ?? path.join(ROOT, "target", "extension");

try {
  fs.mkdirSync(outDir, { recursive: true });
  for (const b of opts.browsers) {
    const dir = build(b, outDir, base, version);
    console.log(`${b}: ${dir}`);
    if (opts.zip && !opts.check && ZIPPED.has(b)) {
      const zip = path.join(outDir, `jatayu-extension-${b}-${version}.zip`);
      zipDir(dir, zip);
      console.log(`${b}: ${zip}`);
    }
  }
  if (opts.check) console.log(`ok: ${opts.browsers.join(", ")} at ${version}`);
} finally {
  if (opts.check) fs.rmSync(outDir, { recursive: true, force: true });
}
