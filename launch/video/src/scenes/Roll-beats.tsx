import type { CamKey } from '../lib/camera'
import { seqLayer, still, type Clock, type SeqMeta, type Shot } from './Roll-kit'
import mailOpen from '../../public/shots/roll-mail/open/index.json'
import calDrag from '../../public/shots/roll-calendar/drag/index.json'
import notesFill from '../../public/shots/roll-notes/fill/index.json'
import filesOpen from '../../public/shots/roll-files/open/index.json'
import podScrub from '../../public/shots/roll-podcast/scrub/index.json'
import bookScroll from '../../public/shots/roll-read/book-scroll/index.json'
import letterOpen from '../../public/shots/roll-read/letter-open/index.json'
import health from '../../public/shots/roll-life/health.json'
import money from '../../public/shots/roll-life/money.json'
import screentime from '../../public/shots/roll-life/screentime.json'

// The seven beats of the roll call. Each beat is a function of its context,
// all in frames local to the beat window's Sequence:
//   H    the cut (the window is halfway through its push in; settled ~H+5)
//   L    frames to the next cut
//   out  when the window starts to leave (the next push, or the crossfade)
// Paced for reading: actions play at real speed where they fit (never above
// 1.5x; dead frames are trimmed instead), and each ends on a legible state
// held ~0.5 s (film) / ~0.35 s (social) before `out`.

export type Ctx = { H: number; L: number; out: number; tall: boolean }
export type Sfx = { at: number; file: string; vol: number }
export type Beat = {
  caption: string
  /** word index -> extra delay (frames after H), for phrase-timed captions */
  phrases?: Array<{ from: number; at: number }>
  shots: Shot[]
  /** the 9:16 life beat stacks three cards instead of one window */
  stack?: Array<{ shot: Shot; at: number }>
  sfx: Sfx[]
}

const M = (j: unknown) => j as SeqMeta
const W = (j: { width: number; height: number }) => ({ imgW: j.width, imgH: j.height })

const CLICK = 'audio/sfx/ui_click.wav' // peak 6 frames in
const TAP = 'audio/sfx/ui_tap.wav' // peak at 0
const POP = 'audio/sfx/card_pop.wav' // peak at 1

/** ui_click so its peak lands on frame `at`. */
const click = (at: number, vol = 0.45): Sfx => ({ at: at - 6, file: CLICK, vol })

// ------------------------------------------------------------------ 1. mail
function mail({ H, L, tall }: Ctx): Beat {
  const m = M(mailOpen)
  // film: from under the opening's crossfade the inbox scrolls (captured 10-35)
  // and the pointer goes to Marta's thread and clicks (56), at 1.1x; the thread
  // opens, the camera glides onto it and holds.
  // tall: the pointer is already near the row; click, pan to the thread, hold.
  const press = tall ? H + 3 : H + 30
  const k: Clock = { c0: 56, at: press, rate: tall ? 1.2 : 1.1 }
  const open = press + 1
  const cam: CamKey[] = tall
    ? [
        { at: 0, cx: 1620, cy: 820, zoom: 2.2 },
        { at: open, cx: 1600, cy: 810, zoom: 2.24 },
        { at: open + 13, cx: 2165, cy: 800, zoom: 2.26 },
        { at: H + L + 14, cx: 2165, cy: 790, zoom: 2.32 },
      ]
    : [
        { at: 0, cx: 1720, cy: 880, zoom: 1.1 },
        { at: open - 1, cx: 1660, cy: 820, zoom: 1.26 },
        { at: open + 18, cx: 2050, cy: 650, zoom: 1.8 },
        { at: H + L + 14, cx: 2060, cy: 660, zoom: 1.86 },
      ]
  return {
    caption: 'Read and write your mail.',
    shots: [
      {
        layers: [seqLayer('shots/roll-mail/open', m, k)],
        ...W(m),
        cam,
        pointer: { track: m.cursor!, clock: k, show: tall ? [0, open + 9] : [2, open + 12] },
      },
    ],
    sfx: [click(press)],
  }
}

// -------------------------------------------------------------- 2. calendar
function calendar({ H, L, tall }: Ctx): Beat {
  const m = M(calDrag)
  // film: the pointer reaches the block as the window settles, press (captured
  // 18) and drag at 1x, release (51) with a full half second left to read it.
  // tall: the block is already lifting as the window arrives (press during the
  // push); the rest of the drag at 1.4x.
  const k: Clock = tall ? { c0: 26, at: H, rate: 1.4 } : { c0: 18, at: H + 10, rate: 1 }
  const press = k.at + (18 - k.c0) / k.rate
  const release = k.at + (51 - k.c0) / k.rate
  const cam: CamKey[] = tall
    ? [
        { at: 0, cx: 700, cy: 1110, zoom: 3.05 },
        { at: release + 2, cx: 730, cy: 930, zoom: 3.15 },
        { at: H + L + 12, cx: 735, cy: 915, zoom: 3.2 },
      ]
    : [
        { at: 0, cx: 980, cy: 1000, zoom: 1.45 },
        { at: release + 4, cx: 960, cy: 810, zoom: 1.53 },
        { at: H + L + 14, cx: 960, cy: 800, zoom: 1.57 },
      ]
  return {
    caption: 'Plan your days on a real calendar.',
    shots: [
      {
        layers: [seqLayer('shots/roll-calendar/drag', m, k)],
        ...W(m),
        cam,
        pointer: { track: m.cursor!, clock: k, show: [H - (tall ? 5 : 6), release + (tall ? 6 : 10)], cut: 55 },
      },
    ],
    // (the tall press happens under the push: only the drop is heard)
    sfx: [...(tall ? [] : [click(press, 0.4)]), { at: Math.round(release), file: TAP, vol: 0.3 }],
  }
}

// ----------------------------------------------------------------- 3. notes
function notes({ H, L, tall }: Ctx): Beat {
  const m = M(notesFill)
  // The draft ("Writing the summary…") arrives with the window; the summary
  // lands in one write (captured 18; a short dissolve is honest). Film: a
  // breath on the landed summary, then the note scrolls to its next steps at
  // 1x (31-61) and rests there. Tall: no room for the scroll; the landed
  // summary holds under a slow push.
  const swap = tall ? H + 3 : H + 6
  const d = tall ? 4 : 5
  const pre: Clock = { c0: 17, at: swap, rate: 1 }
  // captured 18-30 are one still frame: the scroll (31) starts `breath` after the swap
  const post: Clock = tall ? { c0: 18, at: swap, rate: 1 } : { c0: 31, at: swap + 8, rate: 1 }
  const cam: CamKey[] = tall
    ? [
        { at: 0, cx: 1565, cy: 860, zoom: 2.08 },
        { at: H + L + 12, cx: 1565, cy: 880, zoom: 2.18 },
      ]
    : [
        { at: 0, cx: 1640, cy: 690, zoom: 1.62 },
        { at: post.at, cx: 1640, cy: 705, zoom: 1.65 },
        // follow the scroll down so the rest shows the next steps whole
        { at: post.at + 32, cx: 1640, cy: 975, zoom: 1.64 },
        { at: H + L + 14, cx: 1640, cy: 995, zoom: 1.67 },
      ]
  return {
    caption: 'Notes from every meeting, written for you.',
    shots: [
      {
        layers: [
          seqLayer('shots/roll-notes/fill', m, pre, { to: swap + d, last: 17 }),
          seqLayer('shots/roll-notes/fill', m, post, { from: swap, fade: d, first: 18, last: tall ? 29 : undefined }),
        ],
        ...W(m),
        cam,
      },
    ],
    sfx: [{ at: swap - 1, file: POP, vol: 0.22 }],
  }
}

// ----------------------------------------------------------------- 4. files
function files({ H, L, tall }: Ctx): Beat {
  const m = M(filesOpen)
  // the pointer travels to the project folder as the window settles and one
  // click (captured 26) opens it, at 1x; the film camera then pulls back over
  // the sketches and holds.
  const press = tall ? H + 4 : H + 16
  const k: Clock = { c0: 26, at: press, rate: 1 }
  const open = press + 1
  const cam: CamKey[] = tall
    ? [
        { at: 0, cx: 2310, cy: 600, zoom: 3.3 },
        { at: H + L + 12, cx: 2310, cy: 590, zoom: 3.42 },
      ]
    : [
        { at: 0, cx: 2190, cy: 410, zoom: 2.1 },
        { at: open, cx: 2190, cy: 400, zoom: 2.15 },
        { at: open + 22, cx: 1770, cy: 590, zoom: 1.35 },
        { at: H + L + 14, cx: 1860, cy: 565, zoom: 1.44 },
      ]
  return {
    caption: 'Keep your files.',
    shots: [
      {
        layers: [seqLayer('shots/roll-files/open', m, k)],
        ...W(m),
        cam,
        pointer: { track: m.cursor!, clock: k, show: [H - (tall ? 5 : 6), open + (tall ? 8 : 12)], cut: 33 },
      },
    ],
    sfx: [click(press)],
  }
}

// --------------------------------------------------------------- 5. podcast
function podcast({ H, L, tall }: Ctx): Beat {
  const m = M(podScrub)
  // press the scrubber (captured 26), drag it forward and let go (47): 1x on
  // the film, 1.3x on the tall cut; then the episode plays on (its readout
  // ticking) for the hold.
  const press = tall ? H + 1 : H + 16
  const rate = tall ? 1.3 : 1
  const k: Clock = { c0: 26, at: press, rate }
  const release = press + 21 / rate
  const cam: CamKey[] = tall
    ? [
        { at: 0, cx: 2456, cy: 640, zoom: 3.42 },
        { at: H + L + 12, cx: 2456, cy: 620, zoom: 3.52 },
      ]
    : [
        { at: 0, cx: 2130, cy: 480, zoom: 1.95 },
        { at: release, cx: 2160, cy: 470, zoom: 2.08 },
        { at: H + L + 14, cx: 2172, cy: 470, zoom: 2.14 },
      ]
  return {
    caption: 'Listen to podcasts.',
    shots: [
      {
        layers: [seqLayer('shots/roll-podcast/scrub', m, k)],
        ...W(m),
        cam,
        pointer: { track: m.cursor!, clock: k, show: [press - (tall ? 8 : 12), release + (tall ? 6 : 10)], cut: 53 },
      },
    ],
    sfx: [click(press, 0.4), { at: Math.round(release), file: TAP, vol: 0.25 }],
  }
}

// ------------------------------------------------------------------ 6. read
function read({ H, L, tall }: Ctx): Beat {
  const b = M(bookScroll)
  const l = M(letterOpen)
  // the novel is mid-scroll as the window arrives (1.3x film, 1.5x tall: the
  // column moves 560 px in the capture); a 3-frame dissolve to Feed, where...
  const cutAt = tall ? H + 10 : H + 18
  const book: Clock = tall ? { c0: 10, at: H - 6, rate: 1.5 } : { c0: 8, at: H - 6, rate: 1.3 }
  const end = H + L + 16
  if (tall) {
    // ...the issue is already open, its drawing on top (captured 22-38 are one frame)
    const lk: Clock = { c0: 24, at: cutAt, rate: 1 }
    return {
      caption: 'Read books and newsletters.',
      shots: [
        {
          layers: [seqLayer('shots/roll-read/book-scroll', b, book)],
          ...W(b),
          cam: [
            { at: 0, cx: 1500, cy: 800, zoom: 2.08 },
            { at: cutAt + 4, cx: 1500, cy: 800, zoom: 2.14 },
          ],
          range: [-Infinity, cutAt],
        },
        {
          layers: [seqLayer('shots/roll-read/letter-open', l, lk, { last: 38 })],
          ...W(l),
          cam: [
            { at: cutAt, cx: 2155, cy: 960, zoom: 2.12 },
            { at: end, cx: 2155, cy: 960, zoom: 2.2 },
          ],
          range: [cutAt, Infinity],
          dissolve: 3,
        },
      ],
      sfx: [],
    }
  }
  // ...film: the pointer goes to a newsletter and opens it at 1x (press 21);
  // the camera glides down onto its drawing and holds (before the issue's own
  // scroll at captured 39)
  const lk: Clock = { c0: 9, at: cutAt, rate: 1 }
  const press = cutAt + 12
  return {
    caption: 'Read books and newsletters.',
    shots: [
      {
        layers: [seqLayer('shots/roll-read/book-scroll', b, book)],
        ...W(b),
        cam: [
          { at: 0, cx: 1518, cy: 540, zoom: 1.72 },
          { at: cutAt + 5, cx: 1518, cy: 600, zoom: 1.78 },
        ],
        range: [-Infinity, cutAt],
      },
      {
        layers: [seqLayer('shots/roll-read/letter-open', l, lk, { last: 38 })],
        ...W(l),
        cam: [
          { at: cutAt, cx: 1520, cy: 640, zoom: 1.42 },
          { at: press + 1, cx: 1560, cy: 680, zoom: 1.45 },
          { at: press + 19, cx: 1680, cy: 950, zoom: 1.45 },
          { at: end, cx: 1690, cy: 962, zoom: 1.5 },
        ],
        pointer: { track: l.cursor!, clock: lk, show: [cutAt + 2, press + 10], cut: 31 },
        range: [cutAt, Infinity],
        dissolve: 3,
      },
    ],
    sfx: [click(press)],
  }
}

// ------------------------------------------------------------------ 7. life
function life({ H, out, tall }: Ctx): Beat {
  // tall: one line per glance, each arriving with its card
  const caption = tall ? 'Track your health,\nyour money,\nyour screen time.' : 'Track your health, your money, your screen time.'
  // words: Track(0) your(1) health,(2) your(3) money,(4) your(5) screen(6) time.(7)
  // film: three glances sharing the beat up to the crossfade (~22 frames each,
  // the last also fading under the crossfade); tall: three cards stacked in
  // the frame, each staying once it lands.
  const step = Math.round((out - H) / (tall ? 4 : 3))
  // the words lead their glance by a hair, so each phrase is read with its picture
  const lead = tall ? 0 : 2
  const phrases = [
    { from: 0, at: 0 },
    { from: 3, at: step - lead },
    { from: 5, at: 2 * step - lead },
  ]
  const end = out + 16
  if (tall) {
    const card = (path: string, meta: { width: number; height: number }, cam: CamKey[], at: number) => ({
      shot: { layers: [still(path)], ...W(meta), cam } as Shot,
      at,
    })
    return {
      caption,
      phrases,
      shots: [],
      stack: [
        card('shots/roll-life/health.png', health, [
          { at: 0, cx: 1700, cy: 515, zoom: 1.4 },
          { at: end, cx: 1690, cy: 520, zoom: 1.5 },
        ], H),
        card('shots/roll-life/money.png', money, [
          { at: 0, cx: 1700, cy: 470, zoom: 1.45 },
          { at: end, cx: 1690, cy: 475, zoom: 1.55 },
        ], H + step),
        card('shots/roll-life/screentime.png', screentime, [
          { at: 0, cx: 1700, cy: 515, zoom: 1.4 },
          { at: end, cx: 1690, cy: 520, zoom: 1.5 },
        ], H + 2 * step),
      ],
      sfx: [
        { at: H + step, file: TAP, vol: 0.2 },
        { at: H + 2 * step, file: TAP, vol: 0.2 },
      ],
    }
  }
  // film: each glance pushes in gently; short dissolves between them
  const g = (path: string, meta: { width: number; height: number }, cy: number, a: number, b: number): Shot => ({
    layers: [still(path)],
    ...W(meta),
    cam: [
      { at: a === H ? 0 : a, cx: 1745, cy, zoom: 1.42 },
      { at: b + 4, cx: 1712, cy: cy + 6, zoom: 1.47 },
    ],
    range: [a === H ? -Infinity : a, b],
    dissolve: a === H ? 0 : 4,
  })
  return {
    caption,
    phrases,
    shots: [
      g('shots/roll-life/health.png', health, 600, H, H + step),
      g('shots/roll-life/money.png', money, 640, H + step, H + 2 * step),
      g('shots/roll-life/screentime.png', screentime, 600, H + 2 * step, end),
    ],
    sfx: [],
  }
}

export const BEATS = [mail, calendar, notes, files, podcast, read, life]
