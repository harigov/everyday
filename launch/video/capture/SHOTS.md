# Capture contract

Everything on screen in the film is a real screen of the app, captured from
the UI's mock backend, staged at capture time. Read `../../storyboard.md` (the
script, v2) and the code-check reports in `~/.cache/jatayu-launch/check/`
(especially `capture.md`: URL switches, stores, chat-turn injection, voice
bar, panel rewrite, clock; plus the report for your beats).

## Rules
- **Never edit product code** (`ui/`, `crates/`). Stage everything from your
  capture script: the app's own stores via `window.__jl.mod(path)` (exact-URL
  import), mock commands, `page.route` module rewrites for the panel's fixed
  samples, injected CSS for cosmetic-only things (hide the demo hint).
- Dev server: `http://127.0.0.1:5461` (vite, mock backend). It is shared; do
  not stop or restart it. If it is down, restart it from `ui/` with
  `PATH=$HOME/.nvm/versions/node/v24.13.0/bin:$PATH CHOKIDAR_USEPOLLING=1 npx vite --port 5461 --strictPort`
  and wait for "ready".
- Node: `PATH=$HOME/.nvm/versions/node/v24.13.0/bin:$PATH node capture/scenes/<you>.mjs`
  from `launch/video/`. Use `capture/lib.mjs` (open, unlock, installHelpers,
  shot, sequence, rects, settle, done). Don't open windows on the real display.
- Theme **dusk**, viewport 1440x900 at DPR 2 (2880x1800 images) unless a shot
  needs otherwise. One browser context per film day (`open({ day })`): the
  mock seeds from page-load time.
- Persona: Sam Weatherby (they/them), Lisbon. Assistant is always "Jatayu"
  (never "Asha"). Ana is **Ana Ferreira** <ana@ferreira.studio>. No real
  third-party brands legible on screen (The Economist, GitHub, Amazon, MIT
  Technology Review, TLDR, Netflix, Spotify, Blue Bottle...): restage or
  rename to fictional ones, or frame them out.
- Look at every image you produce (Read the PNG/JPG) and fix what looks
  broken, empty, cluttered, cut off, mid-animation, or unconvincing. Quality
  bar: an Apple keynote. Clean, uncluttered, purposeful.
- No tool card whose label is wrong ("Whatted was said"); real tool names only.
- Elapsed-time readouts freeze under the pinned clock: set startedAt/endedAt
  on injected turns.

## Outputs
- Stills: `public/shots/<scene>/<name>.png` + `<name>.json` (rects in image px).
- Actions: `public/shots/<scene>/<name>/0000.jpg...` + `index.json` (frames,
  fps 30, cursor track, rects). Capture only what the film needs (an action is
  1-3 s: 30-90 frames). Cursor: headless has none; return `{cursor:{x,y,down}}`
  from each step (CSS px) so the film draws one.
- Rects to record (`marks`): whatever the film should zoom into or point at
  (the brief card, the chat rail, the composer, the reply, a button to click).
- Your script(s): `capture/scenes/<group>.mjs`, re-runnable end to end.
- A manifest: `public/shots/<group>.manifest.json`, an array of
  `{ scene, name, kind: 'still'|'sequence', frames?, shows, beat, rects: [names], notes }`
  with one entry per asset -- the film's scene builders work from this alone.

## Groups and scenes
| group | scenes (folders) | storyboard beats |
|---|---|---|
| opening | `open`, `sunday` | 1 (Saturday Home + brief), Sunday weekly brief, "Keep Wednesday evening free" → block lands on Wednesday |
| rollcall | `roll-mail`, `roll-calendar`, `roll-notes`, `roll-files`, `roll-podcast`, `roll-read`, `roll-life` | 2 |
| media | `monday`, `tuesday` | Monday podcast + voice + journal flash + talking point; Tuesday reader + chat |
| thursday | `thu-card`, `thu-notes`, `thu-mail` | Thursday before/after/email |
| friday | `friday`, `private` | Friday rail request + routine card + Files proposals + sent mail; Lock → lock screen → unlock |
