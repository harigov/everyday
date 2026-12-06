import React, { useMemo } from 'react'
import { AbsoluteFill, useCurrentFrame } from 'remotion'
import { AppWindow } from '../components/AppWindow'
import { Backdrop } from '../components/Backdrop'
import { Eyebrow } from '../components/Caption'
import { mapPoint } from '../lib/camera'
import { envelope, glide, prog, rise } from '../lib/ease'
import { useLayout } from '../lib/layout'
import { XFADE, type SceneSpec } from '../timeline'
import { camPath, join, pl, retimed, Sfx, still, Underline, type CK, type Frame } from './Monday-kit'
import type { SceneProps } from './registry'

// TUESDAY -- a novel, in chat. Quiet: no voice.
//
// The Hound of the Baskervilles in the reader, "said Dr. James Mortimer" on
// the page; the camera glides to the rail beside it, where Sam types "Remind
// me who Mortimer is."; it is sent, the search_document card runs, and the
// answer streams in under the question.

const IMG = { imgW: 2880, imgH: 1800 }
const SHOT = 'shots/tuesday'
const R = {
  mortimer: { x: 1203, y: 374.7, w: 129.7, h: 48 },
}

// The capture types the question's 26 characters in 43 frames (typing/0000 to
// 0043: 17 a second at 1x); the reply sequence runs the search card to frame
// 24, streams the answer one word a frame over 30-55 and is finished at 57.
const LAST_KEY = 43
const KEYS_PER_S_1X = 25 / (LAST_KEY / 30)
const clampTo = (v: number, lo: number, hi: number) => Math.min(hi, Math.max(lo, v))

// Paced for reading (Dec 5 review: "moves too fast"), derived from the marks:
// the question typed at 12-15 characters a second, a beat before it is sent,
// the search card at 1x (at most 1.5x), the answer streamed and then held,
// finished, for two seconds before the cut; one camera move per idea.
function plan(spec: SceneSpec, tall: boolean) {
  const m = spec.marks ?? {}
  const D = spec.duration
  const T = m.typeStart
  const RS = m.replyStart

  // the book first, then one move to the rail as Sam types
  const mv0 = T + (tall ? 2 : 4)
  const mv1 = mv0 + (tall ? 42 : 50)
  const ts = T + (tall ? 0 : 10)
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

  // film: up from the composer to the answer as it is sent
  const up0 = RS - 8
  const up1 = Math.max(up0 + 40, w0 + 1)

  const cam: CK[] = tall
    ? [
        // the page ("Mortimer") and, at the right, the rail's composer
        { at: 0, cx: 1860, cy: 900, s: 0.756 },
        { at: mv0, cx: 1870, cy: 900, s: 0.765 },
        // the rail, from the composer up to where the question will land
        { at: mv1, cx: 2354, cy: 1066, s: 0.97, dip: 0.06 },
        // sent: in to the conversation as the answer comes
        { at: RS + 2, cx: 2356, cy: 1060, s: 0.98 },
        { at: RS + 42, cx: 2450, cy: 600, s: 1.2 },
        { at: D, cx: 2450, cy: 610, s: 1.26 },
      ]
    : [
        // the book with the rail beside it, "Mortimer" picked out
        { at: 0, cx: 1660, cy: 1020, zoom: 1.18 },
        { at: mv0, cx: 1670, cy: 1026, zoom: 1.21 },
        // in to the composer as Sam types
        { at: mv1, cx: 2240, cy: 1400, zoom: 2.1 },
        { at: up0, cx: 2240, cy: 1404, zoom: 2.12 },
        // up to the answer, the book's page beside it
        { at: up1, cx: 2080, cy: 560, zoom: 1.8, dip: 0.06 },
        { at: D, cx: 2100, cy: 590, zoom: 1.9 },
      ]
  return { D, T, RS, ts, mv0, mv1, layers, cam, typeLen }
}

export const Tuesday: React.FC<SceneProps> = ({ spec }) => {
  const f = useCurrentFrame()
  const { tall } = useLayout()
  const P = useMemo(() => plan(spec, tall), [spec, tall])

  const W = tall ? { x: 40, y: 220, w: 1000, h: 1360 } : { x: 180, y: 52, w: 1560, h: 975 }
  const FR: Frame = { ...IMG, vw: W.w, vh: W.h }
  const cam = camPath(f, P.cam, FR)

  // film: the window sits a little low and small under the eyebrow, then settles
  const settle = tall ? 1 : prog(f, P.mv0, P.mv1 - P.mv0, glide)
  const wsc = tall ? 1 : 0.9 + 0.1 * settle
  const wty = tall ? 0 : 44 * (1 - settle)

  // "Mortimer" on the page, picked out before the question
  const a = mapPoint({ x: R.mortimer.x, y: R.mortimer.y + R.mortimer.h - 2 }, cam, IMG.imgW, W.w, W.h)
  const b = mapPoint({ x: R.mortimer.x + R.mortimer.w, y: R.mortimer.y }, cam, IMG.imgW, W.w, W.h)
  const ulO = envelope(f, 4, P.mv0 + 24, 6, 12)

  // the page steps back while the rail talks
  const spot = prog(f, P.mv0 + 6, 36, glide)
  const railL = mapPoint({ x: 2096, y: 0 }, cam, IMG.imgW, W.w, W.h).x

  return (
    <Backdrop>
      <div
        style={{
          position: 'absolute',
          left: W.x,
          top: W.y,
          width: W.w,
          height: W.h,
          transform: `translateY(${wty}px) scale(${wsc})`,
          transformOrigin: '50% 50%',
        }}
      >
        <AppWindow layers={P.layers} w={W.w} h={W.h} cam={[{ at: 0, ...cam }]}>
          <Underline x={a.x} y={a.y + 2} w={b.x - a.x} p={prog(f, 5, 12, rise)} o={ulO} thick={tall ? 3 : 4} />
          {spot > 0 && railL > 0 && (
            <div
              style={{
                position: 'absolute',
                left: 0,
                top: 0,
                bottom: 0,
                width: railL,
                background: `linear-gradient(90deg, rgba(5,6,26,${0.5 * spot}) 0%, rgba(5,6,26,${0.45 * spot}) 70%, rgba(5,6,26,${0.28 * spot}) 100%)`,
              }}
            />
          )}
        </AppWindow>
      </div>

      <AbsoluteFill style={{ pointerEvents: 'none' }}>
        <Eyebrow text="Tuesday · evening" at={2} until={tall ? P.mv1 - 6 : P.mv0 + 12} style={{ position: 'absolute', left: tall ? 70 : 150, top: tall ? 150 : 104 }} />
      </AbsoluteFill>

      <Sfx name="key_typing" at={P.ts} dur={P.typeLen} volume={0.32} fadeOut={5} />
      <Sfx name="ui_tap" at={P.RS - 1} volume={0.32} />
    </Backdrop>
  )
}
