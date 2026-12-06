import type { CamKey } from '../lib/camera'
import { seqLayer, still, type Clock, type SeqMeta, type Shot } from './Roll-kit'
import { PHONE, phoneY, touchFrames, type Life, type PhoneShot, type TouchPt } from './Roll-phone'
import mailOpen from '../../public/shots/roll-mail/open/index.json'
import calDrag from '../../public/shots/roll-calendar/drag/index.json'
import notesFill from '../../public/shots/roll-notes/fill/index.json'
import filesOpen from '../../public/shots/roll-files/open/index.json'
import podPhone from '../../public/shots/mobile/podcast-playing/index.json'
import bookScroll from '../../public/shots/roll-read/book-scroll/index.json'
import letterOpen from '../../public/shots/roll-read/letter-open/index.json'
import money from '../../public/shots/roll-life/money.json'
import screentime from '../../public/shots/roll-life/screentime.json'

// The seven beats of the roll call. Each beat is a function of its context,
// all in frames local to the beat's Sequence:
//   H    the cut (the slot is halfway through its push in; settled at H + P/2)
//   P    the push's length (the carousel moves over [cut - P/2, cut + P/2])
//   out  when the slot starts to leave (the next push, or the scene's crossfade)
//   w,h  the slot's size (px), for the phone and life beats
// Paced to be followed (Dec 5 review): every app is first seen wide, whole
// enough to recognise, for about half a second before the camera moves in;
// actions play at real speed (never above 1.1x on the film, 1.4x on the
// social cut); and each ends on a legible state held ~0.5 s (film) / ~0.3 s
// (social) before `out`.
//
// On the 16:10 captures, zoom 1 shows the whole width (the 1500x820 film
// slot crops the bottom); on the tall cut the narrowest view (zoom ~1.9)
// shows about half the app, so its beats frame the action from the start.

export type Ctx = { H: number; P: number; L: number; out: number; tall: boolean; w: number; h: number }
export type Sfx = { at: number; file: string; vol: number }
export type Beat = {
  caption: string
  /** later phrases of the caption: word index -> frames after the cut */
  phrases?: Array<{ from: number; at: number }>
  /** a desktop window (BeatWindow) of these shots, unless `phone` or `life` is given */
  shots: Shot[]
  phone?: PhoneShot
  life?: Life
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
function mail({ H, out, tall }: Ctx): Beat {
  const m = M(mailOpen)
  // film: the whole inbox from under the opening's crossfade, finishing its
  // scroll (captured 8-37); the pointer goes to Marta's thread and clicks
  // (56) at 1x; the thread opens and the camera glides onto it and holds.
  // tall: the list and the start of the reading pane; click, pan, hold.
  const press = tall ? H + 4 : H + 24
  const k: Clock = { c0: 56, at: press, rate: 1 }
  const open = press + 1
  const cam: CamKey[] = tall
    ? [
        { at: 0, cx: 1330, cy: 860, zoom: 1.95 },
        { at: open, cx: 1340, cy: 860, zoom: 1.97 },
        { at: open + 13, cx: 2130, cy: 820, zoom: 2.05 },
        { at: out + 10, cx: 2135, cy: 815, zoom: 2.12 },
      ]
    : [
        { at: 0, cx: 1440, cy: 787, zoom: 1.0 },
        { at: press - 2, cx: 1400, cy: 760, zoom: 1.06 },
        { at: open + 18, cx: 1980, cy: 730, zoom: 1.6 },
        { at: out + 14, cx: 1990, cy: 740, zoom: 1.66 },
      ]
  return {
    caption: 'Read and write your mail.',
    shots: [
      {
        layers: [seqLayer('shots/roll-mail/open', m, k)],
        ...W(m),
        cam,
        pointer: { track: m.cursor!, clock: k, show: tall ? [0, open + 9] : [H + 2, open + 12] },
      },
    ],
    sfx: [click(press)],
  }
}

// -------------------------------------------------------------- 2. calendar
function calendar({ H, out, tall }: Ctx): Beat {
  const m = M(calDrag)
  // film: the whole week first; the pointer reaches the block (captured
  // 6-17), presses (18) and drags it to Wednesday morning at 1.1x while the
  // camera moves in on the week and the side panel's new time; release (51),
  // then a good half second to read it.
  // tall: the block is already lifting as the slot arrives; the rest of the
  // drag at 1.4x.
  const k: Clock = tall ? { c0: 26, at: H, rate: 1.4 } : { c0: 18, at: H + 12, rate: 1.1 }
  const press = k.at + (18 - k.c0) / k.rate
  const release = k.at + (51 - k.c0) / k.rate
  const cam: CamKey[] = tall
    ? [
        { at: 0, cx: 720, cy: 1060, zoom: 2.3 },
        { at: release + 2, cx: 740, cy: 980, zoom: 2.38 },
        { at: out + 10, cx: 745, cy: 965, zoom: 2.44 },
      ]
    : [
        { at: 0, cx: 1440, cy: 787, zoom: 1.0 },
        { at: press, cx: 1420, cy: 790, zoom: 1.02 },
        { at: release + 4, cx: 1300, cy: 760, zoom: 1.25 },
        { at: out + 14, cx: 1300, cy: 765, zoom: 1.29 },
      ]
  return {
    caption: 'Plan your days on a real calendar.',
    shots: [
      {
        layers: [seqLayer('shots/roll-calendar/drag', m, k)],
        ...W(m),
        cam,
        pointer: { track: m.cursor!, clock: k, show: [tall ? H - 5 : press - 12, release + (tall ? 6 : 10)], cut: 55 },
      },
    ],
    // (the tall press happens under the push: only the drop is heard)
    sfx: [...(tall ? [] : [click(press, 0.4)]), { at: Math.round(release), file: TAP, vol: 0.3 }],
  }
}

// ----------------------------------------------------------------- 3. notes
function notes({ H, out, tall }: Ctx): Beat {
  const m = M(notesFill)
  // The meeting note's draft ("Writing the summary…") is seen whole; the
  // summary lands in one write (captured 18; a short dissolve is honest);
  // then the camera moves in on it and it holds to be read (the capture's
  // later scroll is left out: a still page reads better in 2.4 s).
  const swap = tall ? H + 8 : H + 12
  const d = 4
  const pre: Clock = { c0: 17, at: swap, rate: 1 }
  const post: Clock = { c0: 18, at: swap, rate: 1 } // captured 18-27 are one still frame
  const cam: CamKey[] = tall
    ? [
        { at: 0, cx: 1565, cy: 860, zoom: 2.0 },
        { at: out + 10, cx: 1565, cy: 880, zoom: 2.12 },
      ]
    : [
        { at: 0, cx: 1440, cy: 787, zoom: 1.0 },
        { at: swap + 2, cx: 1460, cy: 787, zoom: 1.03 },
        { at: swap + 22, cx: 1600, cy: 770, zoom: 1.5 },
        { at: out + 14, cx: 1600, cy: 785, zoom: 1.55 },
      ]
  return {
    caption: 'Notes from every meeting, written for you.',
    shots: [
      {
        layers: [
          seqLayer('shots/roll-notes/fill', m, pre, { to: swap + d, last: 17 }),
          seqLayer('shots/roll-notes/fill', m, post, { from: swap, fade: d, first: 18, last: 27 }),
        ],
        ...W(m),
        cam,
      },
    ],
    sfx: [{ at: swap - 1, file: POP, vol: 0.22 }],
  }
}

// ----------------------------------------------------------------- 4. files
function files({ H, out, tall }: Ctx): Beat {
  const m = M(filesOpen)
  // Files, whole (the film) or its folders (tall); the pointer travels to
  // the picture-book folder and one click (captured 26) opens it, at 1x; the
  // camera settles on what is inside -- the sketches and the documents, the
  // ones the caption says you can search inside -- and holds.
  const press = tall ? H + 6 : H + 18
  const k: Clock = { c0: 26, at: press, rate: 1 }
  const open = press + 1
  const cam: CamKey[] = tall
    ? [
        { at: 0, cx: 1960, cy: 700, zoom: 2.2 },
        { at: open, cx: 1940, cy: 700, zoom: 2.22 },
        { at: open + 14, cx: 1480, cy: 760, zoom: 2.26 },
        { at: out + 10, cx: 1470, cy: 760, zoom: 2.34 },
      ]
    : [
        { at: 0, cx: 1440, cy: 787, zoom: 1.0 },
        { at: H + 10, cx: 1450, cy: 780, zoom: 1.01 },
        { at: open + 16, cx: 1775, cy: 560, zoom: 1.365 },
        { at: out + 14, cx: 1790, cy: 548, zoom: 1.4 },
      ]
  return {
    caption: tall ? 'Keep your files,\nand search inside every one.' : 'Keep your files, and search inside every one.',
    shots: [
      {
        layers: [seqLayer('shots/roll-files/open', m, k)],
        ...W(m),
        cam,
        pointer: { track: m.cursor!, clock: k, show: [tall ? 4 : H, open + (tall ? 8 : 12)], cut: 33 },
      },
    ],
    sfx: [click(press)],
  }
}

// --------------------------------------------------------------- 5. podcast
function podcast({ H, out, tall, w, h }: Ctx): Beat {
  const m = M(podPhone) as SeqMeta & { touch: TouchPt[] }
  // On the phone: Lantern plays on the player page; a fingertip presses the
  // scrubber's thumb (captured 14), drags it from 12:40 to 18:40 and lifts
  // (40); it plays on. Film: the whole phone first, then it glides closer
  // around the scrubber before the finger lands (1.1x). Tall: the phone is
  // large from the start (1.4x).
  const seekY = m.touch[0].y // the scrubber's line (capture px)
  const rate = tall ? 1.4 : 1.1
  const k: Clock = { c0: 14, at: tall ? H + 2 : H + 26, rate }
  const touch = { track: m.touch, clock: k }
  const { press } = touchFrames(touch)
  // keep the scrubber at slot y `sy` while the phone scales
  const at = (s: number, sy: number) => sy + (PHONE.h / 2 - phoneY(seekY)) * s
  const cx = w / 2
  const place = tall
    ? (() => {
        const s0 = 1.5
        const y0 = h / 2 + 40
        const sy = y0 - (PHONE.h / 2 - phoneY(seekY)) * s0
        return [
          { at: 0, s: s0, x: cx, y: y0 },
          { at: out + 10, s: 1.55, x: cx, y: at(1.55, sy) },
        ]
      })()
    : [
        { at: 0, s: 0.9, x: cx, y: h / 2 },
        { at: H + 12, s: 0.92, x: cx, y: h / 2 },
        { at: H + 28, s: 1.3, x: cx, y: at(1.3, 350) },
        { at: out + 14, s: 1.34, x: cx, y: at(1.34, 350) },
      ]
  return {
    caption: 'Listen to podcasts.',
    shots: [],
    phone: {
      screen: { seq: { dir: 'shots/mobile/podcast-playing', frames: m.frames, ext: m.ext }, clock: k },
      place,
      touch,
    },
    sfx: [{ at: Math.round(press), file: TAP, vol: 0.22 }],
  }
}

// ------------------------------------------------------------------ 6. read
function read({ H, out, tall }: Ctx): Beat {
  const b = M(bookScroll)
  const l = M(letterOpen)
  // The novel in the reader, whole and mid-scroll as the slot arrives (1.2x
  // film, 1.5x tall: the column moves 560 px in the capture); a dissolve to
  // Feed's newsletters, where...
  const cutAt = tall ? H + 10 : H + 14
  const book: Clock = tall ? { c0: 10, at: H - 6, rate: 1.5 } : { c0: 8, at: H - 13, rate: 1.2 }
  const end = out + 16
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
            { at: 0, cx: 1500, cy: 800, zoom: 2.0 },
            { at: cutAt + 4, cx: 1500, cy: 800, zoom: 2.06 },
          ],
          range: [-Infinity, cutAt],
        },
        {
          layers: [seqLayer('shots/roll-read/letter-open', l, lk, { last: 38 })],
          ...W(l),
          cam: [
            { at: cutAt, cx: 2155, cy: 960, zoom: 2.1 },
            { at: end, cx: 2155, cy: 960, zoom: 2.18 },
          ],
          range: [cutAt, Infinity],
          dissolve: 4,
        },
      ],
      sfx: [],
    }
  }
  // ...film: the list of letters, whole; the pointer goes to one and opens it
  // at 1x (press 21); the camera glides onto the issue and its drawing and
  // holds (before the issue's own scroll at captured 39).
  const press = cutAt + 14
  const lk: Clock = { c0: 21, at: press, rate: 1 }
  return {
    caption: 'Read books and newsletters.',
    shots: [
      {
        layers: [seqLayer('shots/roll-read/book-scroll', b, book)],
        ...W(b),
        cam: [
          { at: 0, cx: 1440, cy: 787, zoom: 1.0 },
          { at: cutAt + 6, cx: 1440, cy: 810, zoom: 1.05 },
        ],
        range: [-Infinity, cutAt],
      },
      {
        layers: [seqLayer('shots/roll-read/letter-open', l, lk, { last: 38 })],
        ...W(l),
        cam: [
          { at: cutAt, cx: 1440, cy: 787, zoom: 1.0 },
          { at: press + 1, cx: 1420, cy: 800, zoom: 1.04 },
          { at: press + 19, cx: 1890, cy: 935, zoom: 1.45 },
          { at: end, cx: 1895, cy: 945, zoom: 1.5 },
        ],
        pointer: { track: l.cursor!, clock: lk, show: [cutAt + 3, press + 10], cut: 31 },
        range: [cutAt, Infinity],
        dissolve: 6,
      },
    ],
    sfx: [click(press)],
  }
}

// ------------------------------------------------------------------ 7. life
function life({ H, out, tall, w, h }: Ctx): Beat {
  // tall: one line per glance
  const caption = tall ? 'Track your health,\nyour money,\nyour screen time.' : 'Track your health, your money, your screen time.'
  // words: Track(0) your(1) health,(2) your(3) money,(4) your(5) screen(6) time.(7)
  // Health arrives on the phone with the push; then Money and Screen time,
  // desktop windows, slide out from behind it one after the other, each
  // named as it comes; all three hold into the crossfade.
  const end = out + 16
  const card = (path: string, meta: { width: number; height: number }, cx: number, cy: number, zoom: number): Shot => ({
    layers: [still(path)],
    ...W(meta),
    cam: [
      { at: 0, cx, cy, zoom },
      { at: end, cx, cy, zoom: zoom * 1.03 },
    ],
  })
  const health = { still: 'shots/mobile/health.png' }
  if (tall) {
    // the phone arrives centred, then moves left as the windows fan out to
    // its right, stacked (their left edges tucked behind it)
    const s = 1.1
    const pw = (PHONE.w * s) / 2
    const left = pw - 28 // phone: 32 px from the frame's edge (the slot starts 60 px in)
    const cw = 711
    const ch = 444
    const gx = left + pw - 150 + cw / 2 // cards tucked 150 px behind the phone (their sub-menus)
    const py = h / 2 + 80
    const money0 = H + 5
    const screen0 = H + 13
    return {
      caption,
      phrases: [
        { from: 3, at: money0 - H - 1 },
        { from: 5, at: screen0 - H - 1 },
      ],
      shots: [],
      life: {
        phone: {
          screen: health,
          place: [
            { at: 0, s, x: w / 2, y: py },
            { at: H + 4, s, x: w / 2, y: py },
            { at: H + 18, s, x: left, y: py },
            { at: end, s: s * 1.01, x: left, y: py },
          ],
        },
        cards: [
          { shot: card('shots/roll-life/money.png', money, 1340, 562, 1.6), w: cw, h: ch, at: money0, dur: 16, from: { x: w / 2, y: py, s: 0.85 }, to: { x: gx, y: py - ch / 2 - 18 } },
          { shot: card('shots/roll-life/screentime.png', screentime, 1320, 562, 1.6), w: cw, h: ch, at: screen0, dur: 16, from: { x: w / 2, y: py, s: 0.85 }, to: { x: gx, y: py + ch / 2 + 18 } },
        ],
        end,
        grow: 1.02,
      },
      sfx: [
        { at: money0, file: TAP, vol: 0.16 },
        { at: screen0, file: TAP, vol: 0.16 },
      ],
    }
  }
  // film: the phone centred in front, Money behind it to the left and Screen
  // time to the right, each tucked 90 px behind the phone (the hidden edges
  // are the least telling parts: Money's far column, Screen time's sub-menu)
  const s = 0.88
  const pw = (PHONE.w * s) / 2
  const cw = 800
  const ch = 500
  const dx = pw + cw / 2 - 90
  const money0 = H + 16
  const screen0 = H + 32
  return {
    caption,
    phrases: [
      { from: 3, at: money0 - H - 2 },
      { from: 5, at: screen0 - H - 2 },
    ],
    shots: [],
    life: {
      phone: {
        screen: health,
        place: [
          { at: 0, s, x: w / 2, y: h / 2 },
          { at: end, s: s * 1.02, x: w / 2, y: h / 2 - 4 },
        ],
      },
      cards: [
        { shot: card('shots/roll-life/money.png', money, 1150, 719, 1.252), w: cw, h: ch, at: money0, dur: 20, from: { x: w / 2, y: h / 2, s: 0.86 }, to: { x: w / 2 - dx, y: h / 2 } },
        { shot: card('shots/roll-life/screentime.png', screentime, 1580, 719, 1.252), w: cw, h: ch, at: screen0, dur: 20, from: { x: w / 2, y: h / 2, s: 0.86 }, to: { x: w / 2 + dx, y: h / 2 } },
      ],
      end,
      grow: 1.03,
    },
    sfx: [
      { at: money0, file: TAP, vol: 0.16 },
      { at: screen0, file: TAP, vol: 0.16 },
    ],
  }
}

export const BEATS = [mail, calendar, notes, files, podcast, read, life]
