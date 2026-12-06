# The Jatayu site

The project's web page: one hand-written `index.html`, a stylesheet, a small
script, and the app's own brand assets and fonts. No framework, no build step,
nothing fetched from anywhere else, no cookies, analytics or trackers.
`.github/workflows/pages.yml` publishes it to GitHub Pages.

```
index.html            the page
404.html              self-contained (served at any missing path)
site.webmanifest      name, colours, icons
favicon.ico           from ui/public
assets/css/site.css   all the styling
assets/js/site.js     film detection, the hero loop, reveal-on-scroll
assets/fonts/         Inter and Source Sans 3 (woff2, OFL-1.1, licences beside them)
assets/brand/         icon.svg (the master icon), tile.svg, tile-feathers.svg
assets/icons/         PNG icons from ui/public
assets/og.png         the 1200x630 link-preview card (source: _build/og-card.html)
assets/shots/         screenshots of the app (see its README)
assets/film/          the launch film, filled in at deploy time (see its README)
_build/               sources for og.png and the screenshots; not deployed
CNAME.example         how to add a custom domain later
```

Every URL in the page is relative, so it works as a project page
(`https://harigov.github.io/jatayu/`), under a custom domain, or from any
folder on disk. The link-preview tags (`og:image`, `og:url`,
`twitter:image`) need absolute URLs; the workflow fills in the address Pages
reports when it deploys.

## Preview it

```sh
cd site
python3 -m http.server 8000
# open http://localhost:8000/
```

To check it under a sub-path, the way a project page is served, run the server
from the repository root instead and open `http://localhost:8000/site/`.

Without the film files the page simply leaves the film out (a handful of
requests for them come back 404 in the console, which is expected). To see the
film sections, drop the files into `assets/film/`; a `.gitignore` there keeps
them out of commits.

## The film

Videos are too big for git, so they live on a GitHub release instead and the
workflow copies them in at deploy time.

1. Create a release tagged **`launch-film`** (it can be a pre-release; it is
   not a software release, so mark it as such and do not make it "latest").
2. Attach any of these assets, with exactly these names:
   - `jatayu-film.mp4`: the main cut, H.264/AAC, 16:9 (1920x1080)
   - `jatayu-film.webm`: the same cut in VP9 or AV1 with Opus (optional, smaller)
   - `jatayu-film.vtt`: English captions for it (WebVTT)
   - `poster.jpg`: the film's poster frame, 1920x1080
   - `hero-loop.mp4`: a short silent loop for the top of the page, H.264, no
     audio track, a few seconds and a few MB at most, 16:10 or 16:9
3. Publishing the release redeploys the page. If you add or replace assets on
   a release that is already published, run the workflow by hand: Actions,
   **Pages**, **Run workflow**.

Whatever is missing, the page copes: no film file, and the player becomes the
poster alone; no poster either, and the film section and its links go. No
loop, and the top of the page shows the Overview screenshot. With reduced
motion asked for, the loop never plays by itself; it waits, paused on the
poster, with a play button.

```sh
gh release create launch-film --prerelease --title "Launch film" \
  --notes "Video files for the web page; not a software release." \
  jatayu-film.mp4 jatayu-film.webm jatayu-film.vtt poster.jpg hero-loop.mp4
# later, to replace one:
gh release upload launch-film jatayu-film.mp4 --clobber
gh workflow run pages.yml
```

## Turn on GitHub Pages

Once, in the repository: **Settings, Pages, Build and deployment, Source:
GitHub Actions**. Then push a change under `site/` to `main`, or run the
**Pages** workflow by hand. The `github-pages` environment it creates only
deploys from `main` by default, which is what you want.

## A custom domain, later

See `CNAME.example`. In short: add the domain in Settings, Pages, put a file
named `CNAME` (one line, the domain) in `site/`, and point DNS at GitHub. The
page needs no other change, because nothing in it assumes where it is served
from.

## Screenshots and the preview card

- `assets/shots/` holds placeholder captures of the mock interface; see
  `assets/shots/README.md` for what each slot shows and how to replace them.
- `assets/og.png` is rendered from `_build/og-card.html` with headless Chrome
  (the command is at the top of that file).

## What the words may claim

The page's claims about privacy, the assistant and the apps were checked
against the code before launch. In particular: say "your vault" is sealed
(files that apps keep are plain files unless you choose otherwise), "bring
your own AI, or run every model on your own machine" (not "everything runs
offline"), and "speaks up on your terms" (not "only when something matters").
Do not copy the README's "What to call it" or "Not yet built" sections; both
are out of date.
