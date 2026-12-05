# assets/film

Empty in git, on purpose. At deploy time `.github/workflows/pages.yml` copies
these files here from the GitHub release tagged `launch-film`; each one is
optional and the page copes with any of them missing.

| File | What | Used by |
|---|---|---|
| `jatayu-film.mp4` | The main cut, H.264 + AAC, 1920x1080 | The film section's player |
| `jatayu-film.webm` | The same cut, VP9 or AV1 + Opus (optional) | The player, tried first |
| `jatayu-film.vtt` | English captions, WebVTT | The player's captions track (on by default) |
| `poster.jpg` | Poster frame, 1920x1080, JPEG | The player before it plays; the hero loop when paused; shown alone if there is no film |
| `hero-loop.mp4` | A short silent loop, H.264 with no audio track, 16:10 or 16:9, a few MB | Behind the top of the page, muted, looping; never autoplays under reduced motion |

How the page decides (in `assets/js/site.js`): it asks for each file with a
`HEAD` request. No film file: the player is replaced by the poster with "The
film is on its way."; no poster either: the film section and the "Watch the
film" links are hidden. No loop: the Overview screenshot stays at the top.

To preview locally, put the files here (the `.gitignore` keeps them out of
commits) and serve `site/`. To publish them, see `site/README.md`.
