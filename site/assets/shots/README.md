# assets/shots

Screenshots of the app the page shows. They are stills from the launch film's
captures (`launch/video/public/shots/`, each described in the
`*.manifest.json` beside them): the real interface in the Dusk theme, with the
film's fictional persona, Sam, an illustrator in Lisbon, in the week of
5-13 December 2026. Every slot is 1600x1000 (16:10) WebP at quality 84,
resized with Lanczos from a 1440x900 window captured at device scale 2.

| Slot | Where on the page | Source in `launch/video/public/shots/` | What it shows |
|---|---|---|---|
| `home.webp` | Under the headline, until the film is published | `open/home.png` | Overview, Home, Saturday 5 Dec 08:10: Today's brief ("Your morning's clear until one — a good time to finish the chapter four sketches."), 2 meetings, 5h free, 1 due, 16°, the day strip, Read and Listen; Today's events, Tasks for today, Weather beneath |
| `mail.webp` | One quiet place, large | `roll-mail/thread.png` | Mail, All inboxes: mailboxes, the split inbox, and Marta's note from Tinta Press about the chapter four sketches open, with Reply, Reply all, Forward |
| `calendar.webp` | One quiet place, left | `roll-calendar/moved.png` | Week of 7-13 Dec: meetings, tasks due on their days, and the chapter four sketches block on Wednesday 09:30-12:00, open in the pane on the right |
| `podcast.webp` | One quiet place, right | `monday/player-panel.png` | Feed on Lantern: "Seneca and the shortness of life" playing, its Notes/Transcript/Summary tabs, the top-bar player, and the player opened out (scrubber at 18:40, speeds, Ask about this, Up Next) |
| `reader.webp` | Beside you: reading and listening | `tuesday/answered.png` | The Hound of the Baskervilles at Chapter II in the reader; the rail beside it with "Remind me who Mortimer is.", the Searched document card and Jatayu's answer |
| `meeting-card.webp` | Beside you: meetings | `thu-card/meeting-card.png` over `roll-files/folder.png` | The meeting card a minute before Studio plans (11:00-12:00, Ferreira Studio, Ana Ferreira; To raise "Seneca: time, not control — from Monday"; Worth covering "Ana is waiting on your reply about the spring schedule"; Start recording), composed in the top-right corner over the top right of Files on the Lighthouse book folder, dimmed to 52 % and softly blurred |

The meeting card is the corner panel alone in the film's captures (a
transparent PNG at device scale 3), so it is the one composed image: the card
at 948 px tall, 14 px from the right edge, over a 2160x1350 crop of the Files
window resized to 1600x1000. The Files still was chosen because its top bar's
next event reads 11:00, the meeting's start, and it is what Sam would be
working on.

## Regenerating

```sh
python3 site/_build/film-shots.py     # reads launch/video/public/shots/, needs Pillow
```

The script holds the slot-to-source map above. To use another capture, change
its entry there, re-run, look at the result, and update the image's `alt` text
in `index.html` if what it shows changes.

## Replacing one by hand

Keep the file name. The page declares every slot as `width="1600"
height="1000"` (16:10), so a replacement should be 16:10 too, or the
`width`/`height` attributes in `index.html` should change with it (they stop
the layout jumping while images load). Around 1600 px wide and WebP at
quality ~84 keeps each one under ~150 KB:

```sh
cwebp -q 84 -resize 1600 0 capture.png -o site/assets/shots/mail.webp
```

Rules every image follows: no real third-party brands legible, the assistant
is always called Jatayu, only the fictional persona's data on screen, and
nothing on screen claims more than the app does.

## The older placeholders

Before the film's captures existed, the slots held stills from the
interface's in-browser mock backend, made by `site/_build/shots.mjs` (needs
the mock on port 5461) and `site/_build/shots.py`. Those scripts still work,
but `shots.py` writes into this folder and would replace the film stills.
