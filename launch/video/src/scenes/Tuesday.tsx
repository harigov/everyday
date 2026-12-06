import React, { useMemo } from 'react'
import { AbsoluteFill, useCurrentFrame } from 'remotion'
import { AppWindow } from '../components/AppWindow'
import { Backdrop } from '../components/Backdrop'
import { Eyebrow } from '../components/Caption'
import { mapPoint, type Cam } from '../lib/camera'
import { glide, prog, rise } from '../lib/ease'
import { useLayout } from '../lib/layout'
import { XFADE, type SceneSpec } from '../timeline'
import { boxAt, camPath, frameOf, join, pl, retimed, Sfx, still, Underline, type Box, type BoxKey, type CK } from './Monday-kit'
import type { SceneProps } from './registry'

// TUESDAY -- a novel, in chat. Quiet: no voice.
//
// The book is the star. Wide on the reader -- The Hound of the Baskervilles,
// Chapter II, "said Dr. James Mortimer" picked out on the page -- with the
// Jatayu rail beside it, held so it reads as reading a novel; a gentle push
// that keeps the page and the rail together while Sam types "Remind me who
// Mortimer is."; it is sent, the search_document card runs, and the answer
// streams in beside the page; held, book and answer together.
//
// Tall cut: the page on top (shown first, alone), the rail rising in below it.

const IMG = { imgW: 2880, imgH: 1800 }
const SHOT = 'shots/tuesday'
const R = {
  mortimer: { x: 1203, y: 374.7, w: 129.7, h: 48 },
}

// Film windows: one under the day label for the wide opening (the whole app);
// then a larger one so the page and the answer both read.
const W0: Box = { x: 192, y: 150, w: 1536, h: 900 }
const WB: Box = { x: 90, y: 30, w: 1740, h: 1020 }
// Tall: the page alone, centred; then the stack -- the page, large, on top;
// the rail below it, a composer strip while Sam types that opens into the
// thread once the question is sent.
const TP0: Box = { x: 40, y: 480, w: 1000, h: 920 }
const TP: Box = { x: 40, y: 230, w: 1000, h: 920 }
const TR_TYPE: Box = { x: 40, y: 1180, w: 1000, h: 330 }
const TR: Box = { x: 40, y: 1180, w: 1000, h: 620 }

// The capture types the question's 26 characters in 43 frames (typing/0000 to
// 0043: 17 a second at 1x); the reply sequence runs the search card to frame
// 24, streams the answer one word a frame over 30-55 and is finished at 57.
const LAST_KEY = 43
const KEYS_PER_S_1X = 25 / (LAST_KEY / 30)
const clampTo = (v: number, lo: number, hi: number) => Math.min(hi, Math.max(lo, v))

// Paced for reading (Dec 5 reviews: "moves too fast", "the main aspect is
// missing"), derived from the marks: the book held alone first, the question
// typed at 12-15 characters a second, a beat before it is sent, the search
// card at 1x (at most 1.5x), the answer streamed and then held, finished, for
// two seconds before the cut; every move at least 0.6 s, eased, and none ever
// takes the page out of frame.
function plan(spec: SceneSpec, tall: boolean) {
  const m = spec.marks ?? {}
  const D = spec.duration
  const T = m.typeStart
  const RS = m.replyStart

  const ts = T + (tall ? 2 : 4)
  const beat = tall ? 4 : 12
  const typeRate = clampTo(LAST_KEY / Math.max(1, RS - beat - ts), 12 / KEYS_PER_S_1X, 15.3 / KEYS_PER_S_1X)
  const typeLen = Math.ceil(LAST_KEY / typeRate) + 3

  // the answer: finished two seconds before the cut into the next scene
  const fin = D - XFADE - 62
  const avail = fin - RS
  const cardDur = Math.round(clampTo(avail * 0.32, 16, 24))
  const think = Math.round(clampTo(avail * 0.12, 4, 10))
  const w0 = RS + cardDur + think

  const layers = join(
    still(`${SHOT}/reader-rail.png`, 0, ts),
    retimed(`${SHOT}/typing`, (f) => Math.min(52, (f - ts) * typeRate), ts, RS),
    // sent: the card runs, a breath, then the answer streams; held to the end
    retimed(`${SHOT}/reply`, (f) => pl(f, [[RS, 0], [RS + cardDur, 24], [w0, 30], [fin - 2, 55], [fin, 57], [fin + 17, 74]]), RS, D + 1),
  )

  // beats: the book alone (held), in as Sam types, up to the answer as it's sent
  const hold = tall ? 12 : Math.max(36, T - 4)
  const in1 = tall ? hold + 36 : hold + 64
  const up0 = RS - (tall ? 2 : 6)
  const up1 = RS + (tall ? 32 : 40)

  // film: one window over the whole app. Zoom is relative to its width.
  const cam: CK[] = [
    // the reader and the rail beside it, the book's title in the header
    { at: 0, cx: 1440, cy: 934, zoom: 1 },
    { at: hold, cx: 1440, cy: 930, zoom: 1.015 },
    // in a little as Sam types: the chapter, the Mortimer paragraph, the composer
    { at: in1, cx: 1571, cy: 1028, zoom: 1.1 },
    { at: up0, cx: 1578, cy: 1028, zoom: 1.11 },
    // sent: up to the answer, the page still whole beside it
    { at: up1, cx: 1668, cy: 935, zoom: 1.19 },
    { at: D, cx: 1670, cy: 930, zoom: 1.2 },
  ]
  const boxes: BoxKey[] = [
    { at: 0, ...W0 },
    { at: hold, ...W0 },
    { at: in1, ...WB },
  ]

  // tall: the page (header, chapter, the Mortimer paragraph and on), and the
  // rail below it: its composer while Sam types, the thread once it's sent.
  const pBoxes: BoxKey[] = [
    { at: 0, ...TP0 },
    { at: hold, ...TP0 },
    { at: in1, ...TP },
  ]
  const pcam: CK[] = [
    // the book's header (its title) down to the page's foot
    { at: 0, cx: 1034, cy: 800, s: 0.654 },
    { at: hold, cx: 1034, cy: 798, s: 0.656 },
    // in to the text column, whole: the chapter, the Mortimer paragraph and on
    { at: in1, cx: 1132, cy: 862, s: 0.745 },
    { at: D, cx: 1132, cy: 865, s: 0.755 },
  ]
  const rIn = [hold + 4, hold + 38] as const
  const rBoxes: BoxKey[] = [
    { at: 0, ...TR_TYPE },
    { at: up0, ...TR_TYPE },
    { at: up1, ...TR },
  ]
  // the context chip (Library > the book) and the composer while Sam types;
  // once sent, the thread (the question, the search card, the answer)
  // dissolves in as the strip opens -- no pan through the empty rail
  const rcamType: CK[] = [{ at: 0, cx: 2482, cy: 1653, s: 1.3 }]
  // (pinned at the question's top, so it shows while the strip is opening)
  const threadTop = 355
  const threadS = (f: number) => 1.25 + 0.01 * prog(f, RS, D - RS, (t) => t)
  const rSwap = [RS, RS + 18] as const
  return { D, T, RS, ts, hold, in1, layers, cam, boxes, pBoxes, pcam, rBoxes, rcamType, threadTop, threadS, rSwap, rIn, typeLen }
}

export const Tuesday: React.FC<SceneProps> = ({ spec }) => {
  const f = useCurrentFrame()
  const { tall } = useLayout()
  const P = useMemo(() => plan(spec, tall), [spec, tall])
  const settle = prog(f, 0, 20, rise)
  const sc = 1 - 0.015 * (1 - settle)

  // the book's window: the whole app (film) / the page (tall)
  const W = boxAt(f, tall ? P.pBoxes : P.boxes)
  const cam = camPath(f, tall ? P.pcam : P.cam, frameOf(W))

  // "Mortimer" on the page, picked out from the start and kept
  const mort = (c: Cam, b: Box) => {
    const a = mapPoint({ x: R.mortimer.x, y: R.mortimer.y + R.mortimer.h - 2 }, c, IMG.imgW, b.w, b.h)
    const e = mapPoint({ x: R.mortimer.x + R.mortimer.w, y: R.mortimer.y }, c, IMG.imgW, b.w, b.h)
    return <Underline x={a.x} y={a.y + 2} w={e.x - a.x} p={prog(f, 6, 12, rise)} o={0.9} thick={tall ? 3 : 4} />
  }

  // tall: the rail, rising in from under the page
  const RB = boxAt(f, P.rBoxes)
  const rcamA = camPath(f, P.rcamType, frameOf(RB))
  const tS = P.threadS(f)
  const rcamB = { cx: 2482, cy: P.threadTop + RB.h / 2 / tS, zoom: (tS * IMG.imgW) / RB.w }
  const rp = prog(f, P.rIn[0], P.rIn[1] - P.rIn[0], rise)
  const rx = prog(f, P.rSwap[0], P.rSwap[1] - P.rSwap[0], glide)
  const rail = (
    <div style={{ position: 'relative', width: RB.w, height: RB.h }}>
      {rx < 1 && <AppWindow layers={P.layers} w={RB.w} h={RB.h} cam={[{ at: 0, ...rcamA }]} />}
      {rx > 0 && <AppWindow layers={P.layers} w={RB.w} h={RB.h} cam={[{ at: 0, ...rcamB }]} style={{ position: 'absolute', left: 0, top: 0, opacity: rx }} />}
    </div>
  )

  const win = (b: Box, children: React.ReactNode, style?: React.CSSProperties) => (
    <div style={{ position: 'absolute', left: b.x, top: b.y, width: b.w, height: b.h, transform: `scale(${sc})`, transformOrigin: '50% 50%', ...style }}>
      {children}
    </div>
  )

  return (
    <Backdrop>
      {/* tall: the rail, drawn first so it slides out from under the page */}
      {tall &&
        rp > 0 &&
        win(RB, rail, {
          opacity: rp,
          transform: `translateY(${-(1 - rp) * 120}px) scale(${sc})`,
        })}
      {win(
        W,
        <AppWindow layers={P.layers} w={W.w} h={W.h} cam={[{ at: 0, ...cam }]}>
          {mort(cam, W)}
        </AppWindow>,
      )}

      <AbsoluteFill style={{ pointerEvents: 'none' }}>
        <Eyebrow
          text="Tuesday · evening"
          at={2}
          until={tall ? P.in1 + 10 : P.hold + 14}
          style={{ position: 'absolute', left: tall ? 70 : 150, top: tall ? 150 : 104 }}
        />
      </AbsoluteFill>

      <Sfx name="key_typing" at={P.ts} dur={P.typeLen} volume={0.32} fadeOut={5} />
      <Sfx name="ui_tap" at={P.RS - 1} volume={0.32} />
    </Backdrop>
  )
}
