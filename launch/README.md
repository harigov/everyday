# Launch: the film and the page

- `storyboard.md` -- the film's script (v2), every line checked against the
  code. What is claimed, and why it is true, is noted beat by beat.
- `video/` -- the film, made in [Remotion](https://www.remotion.dev) from real
  screens of the app captured from the UI's mock backend.
- `../site/` -- the GitHub Pages site (see `site/README.md`), published by
  `.github/workflows/pages.yml`.

## How the film is made

1. **Screens** (`video/capture/`): `lib.mjs` drives the mock UI (`make ui`,
   or vite on any port, `JL_URL=http://127.0.0.1:<port>`) in headless Chrome
   with the clock pinned to each day of the film's week, the Dusk theme, and
   the fictional persona (Sam Weatherby, Lisbon). Each group's script under
   `capture/scenes/` stages its world at capture time -- through the app's own
   stores, mock commands and in-flight rewrites of the mock modules -- and
   never edits product code. Output: `public/shots/<scene>/` stills (2x) and
   frame sequences with JSON sidecars (rects, cursor tracks), plus a manifest
   per group. `capture/SHOTS.md` is the contract.

       cd launch/video && npm ci
       node capture/scenes/opening.mjs     # rollcall, media, thursday, friday

2. **Voice, sound and music** (`video/scripts/audio.py`, `music.py`):
   ElevenLabs (key read from a local file, never committed). Voices: Jatayu =
   Lily, Sam = River, the podcast host = Matilda, model `eleven_v4`; every take
   checked word for word with a local Parakeet model, loudness-normalised.
   Picks are pinned in `scripts/audio.picks.json` and
   `public/audio/music/picks.json`; outputs in `public/audio/`.

3. **Scenes** (`video/src/`): `timeline.ts` is the single source of truth for
   scene lengths and voice cue frames (film 16:9 and social 9:16). `Cut.tsx`
   joins the scenes with crossfades, plays the voice lines, ducks the score
   under them and burns subtitles into the social cut. Each scene is a file in
   `src/scenes/`. Design rules: `src/DESIGN.md`.

       npx remotion studio src/index.ts          # browse; F-<scene>/S-<scene> preview one scene
       node scripts/render.mjs film social encode # out/ and out/web/

4. **Publish**: upload `out/web/{jatayu-film.mp4, jatayu-film.webm,
   jatayu-film.vtt, poster.jpg, hero-loop.mp4}` to a GitHub release tagged
   `launch-film`, then run the Pages workflow (see `site/README.md`). The
   social cut is `out/web/jatayu-social.mp4` (+ `jatayu-social.vtt`).

`public/shots/`, the audio files under `public/audio/`, `out/` and
`node_modules/` are not committed (about 1 GB). Re-run the capture scripts to
rebuild the screens, and `scripts/audio.py` / `scripts/music.py` (with an
ElevenLabs key in `~/.cache/jatayu-launch/eleven.key`) to rebuild the sound;
the manifests, word timings and pinned picks are committed, and both scripts
cache every API result so a re-run reproduces the same files.

Remotion's licence is free for individuals and companies of up to three
people; a larger company needs a Remotion company licence.
