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

// The seven beats of the roll call. Each beat is a function of its context:
// H = the local frame of the beat's hit (the cut), L = beat length, tall =
// the 9:16 cut. All times below are local to the beat window's Sequence.

export type Ctx = { H: number; L: number; tall: boolean }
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
  // the press (captured 56) lands on the musical beat after the hit
  const press = tall ? H + 10 : H + L / 3
  const k: Clock = { c0: 56, at: press, rate: tall ? 1.2 : 1.4 }
  const open = press + 1
  const cam: CamKey[] = tall
    ? [
        { at: 0, cx: 1620, cy: 820, zoom: 2.2 },
        { at: open, cx: 1600, cy: 810, zoom: 2.24 },
        { at: open + 12, cx: 2165, cy: 800, zoom: 2.26 },
        { at: H + L + 14, cx: 2165, cy: 790, zoom: 2.32 },
      ]
    : [
        { at: 0, cx: 1720, cy: 880, zoom: 1.1 },
        { at: open - 1, cx: 1660, cy: 820, zoom: 1.26 },
        { at: open + 20, cx: 2050, cy: 650, zoom: 1.8 },
        { at: H + L + 14, cx: 2060, cy: 660, zoom: 1.88 },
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
  // press (captured 18) early, release (51) on the beat
  const press = tall ? H + 4 : H + 10
  const rate = tall ? 1.75 : 1.25
  const k: Clock = { c0: 18, at: press, rate }
  const release = press + 33 / rate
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
        pointer: { track: m.cursor!, clock: k, show: [0, release + (tall ? 6 : 10)], cut: 55 },
      },
    ],
    sfx: [click(press, 0.4), { at: Math.round(release), file: TAP, vol: 0.3 }],
  }
}

// ----------------------------------------------------------------- 3. notes
function notes({ H, L, tall }: Ctx): Beat {
  const m = M(notesFill)
  // the summary lands (captured 18, one write) on the beat; a short dissolve is honest
  const swap = tall ? H + 9 : H + L / 3
  const d = tall ? 4 : 5
  const pre: Clock = { c0: 17, at: swap, rate: 1 }
  const post: Clock = { c0: 18, at: swap, rate: tall ? 1.4 : 1.25 }
  const cam: CamKey[] = tall
    ? [
        { at: 0, cx: 1565, cy: 860, zoom: 2.08 },
        { at: H + L + 12, cx: 1565, cy: 880, zoom: 2.18 },
      ]
    : [
        { at: 0, cx: 1640, cy: 690, zoom: 1.62 },
        { at: swap, cx: 1640, cy: 700, zoom: 1.65 },
        { at: H + L + 14, cx: 1640, cy: 730, zoom: 1.74 },
      ]
  return {
    caption: 'Notes from every meeting, written for you.',
    shots: [
      {
        layers: [
          seqLayer('shots/roll-notes/fill', m, pre, { to: swap + d, last: 17 }),
          seqLayer('shots/roll-notes/fill', m, post, { from: swap, fade: d, first: 18 }),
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
  const press = tall ? H + 5 : H + L / 3
  const k: Clock = { c0: 26, at: press, rate: tall ? 1.5 : 1 }
  const open = press + 1
  const cam: CamKey[] = tall
    ? [
        { at: 0, cx: 2310, cy: 600, zoom: 3.3 },
        { at: H + L + 12, cx: 2310, cy: 590, zoom: 3.42 },
      ]
    : [
        { at: 0, cx: 2190, cy: 410, zoom: 2.1 },
        { at: open, cx: 2190, cy: 400, zoom: 2.15 },
        { at: open + 20, cx: 1770, cy: 590, zoom: 1.35 },
        { at: H + L + 14, cx: 1880, cy: 560, zoom: 1.46 },
      ]
  return {
    caption: 'Keep your files.',
    shots: [
      {
        layers: [seqLayer('shots/roll-files/open', m, k)],
        ...W(m),
        cam,
        pointer: { track: m.cursor!, clock: k, show: [0, open + (tall ? 8 : 12)], cut: 33 },
      },
    ],
    sfx: [click(press)],
  }
}

// --------------------------------------------------------------- 5. podcast
function podcast({ H, L, tall }: Ctx): Beat {
  const m = M(podScrub)
  // press the scrubber (captured 26) on one beat, let go (47) on the next
  const press = tall ? H + 7 : H + L / 3
  const rate = tall ? 1.5 : 1.15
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
        pointer: { track: m.cursor!, clock: k, show: [press - 12, release + (tall ? 6 : 10)], cut: 53 },
      },
    ],
    sfx: [click(press, 0.4), { at: Math.round(release), file: TAP, vol: 0.25 }],
  }
}

// ------------------------------------------------------------------ 6. read
function read({ H, L, tall }: Ctx): Beat {
  const b = M(bookScroll)
  const l = M(letterOpen)
  const cutAt = tall ? H + 12 : H + L / 3
  const book: Clock = tall ? { c0: 8, at: H, rate: 2.4 } : { c0: 4, at: H, rate: 1.7 }
  const end = H + L + 16
  if (tall) {
    // no time for the click: the issue is already open, its drawing on top
    const lk: Clock = { c0: 24, at: cutAt, rate: 1 }
    return {
      caption: 'Read books and newsletters.',
      shots: [
        {
          layers: [seqLayer('shots/roll-read/book-scroll', b, book)],
          ...W(b),
          cam: [
            { at: 0, cx: 1500, cy: 800, zoom: 2.08 },
            { at: cutAt, cx: 1500, cy: 800, zoom: 2.14 },
          ],
          range: [-Infinity, cutAt],
        },
        {
          layers: [seqLayer('shots/roll-read/letter-open', l, lk)],
          ...W(l),
          cam: [
            { at: cutAt, cx: 2155, cy: 960, zoom: 2.12 },
            { at: end, cx: 2155, cy: 960, zoom: 2.2 },
          ],
          range: [cutAt, Infinity],
        },
      ],
      sfx: [],
    }
  }
  // film: the novel scrolls, then (on the beat) a newsletter is opened
  const press = cutAt + L / 3
  const lk: Clock = { c0: 21, at: press, rate: 1 }
  return {
    caption: 'Read books and newsletters.',
    shots: [
      {
        layers: [seqLayer('shots/roll-read/book-scroll', b, book)],
        ...W(b),
        cam: [
          { at: 0, cx: 1518, cy: 540, zoom: 1.72 },
          { at: cutAt, cx: 1518, cy: 600, zoom: 1.78 },
        ],
        range: [-Infinity, cutAt],
      },
      {
        layers: [seqLayer('shots/roll-read/letter-open', l, lk)],
        ...W(l),
        cam: [
          { at: cutAt, cx: 1520, cy: 640, zoom: 1.42 },
          { at: press + 1, cx: 1560, cy: 680, zoom: 1.45 },
          { at: press + 19, cx: 1680, cy: 950, zoom: 1.45 },
          { at: end, cx: 1690, cy: 962, zoom: 1.5 },
        ],
        pointer: { track: l.cursor!, clock: lk, show: [cutAt, press + 10], cut: 31 },
        range: [cutAt, Infinity],
      },
    ],
    sfx: [click(press)],
  }
}

// ------------------------------------------------------------------ 7. life
function life({ H, L, tall }: Ctx): Beat {
  // tall: one line per glance, each arriving with its card
  const caption = tall ? 'Track your health,\nyour money,\nyour screen time.' : 'Track your health, your money, your screen time.'
  // words: Track(0) your(1) health,(2) your(3) money,(4) your(5) screen(6) time.(7)
  const step = tall ? 6 : L / 3
  // the words lead their glance by a hair, so the last phrase is read before the scene's crossfade
  const lead = tall ? 0 : 3
  const phrases = [
    { from: 0, at: 0 },
    { from: 3, at: step - lead },
    { from: 5, at: 2 * step - 2 * lead },
  ]
  const end = H + L + 30
  if (tall) {
    // three cards stacked in the tall frame, one per glance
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
  // film: three quick glances, cut on the beat, the caption arriving phrase by phrase with them
  const g = (path: string, meta: { width: number; height: number }, cy: number, a: number, b: number): Shot => ({
    layers: [still(path)],
    ...W(meta),
    cam: [
      { at: a, cx: 1745, cy, zoom: 1.42 },
      { at: b + 2, cx: 1712, cy: cy + 6, zoom: 1.47 },
    ],
    range: [a === H ? -Infinity : a, b],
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
