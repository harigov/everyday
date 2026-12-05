import React, { useMemo } from 'react'
import { AbsoluteFill, useCurrentFrame } from 'remotion'
import { AppWindow } from '../components/AppWindow'
import { Backdrop } from '../components/Backdrop'
import { Eyebrow } from '../components/Caption'
import { mapPoint } from '../lib/camera'
import { envelope, glide, prog, rise } from '../lib/ease'
import { useLayout } from '../lib/layout'
import type { SceneSpec } from '../timeline'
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

function plan(spec: SceneSpec, tall: boolean) {
  const m = spec.marks ?? {}
  const D = spec.duration
  const T = m.typeStart
  const RS = m.replyStart
  const typeRate = Math.min(1.6, Math.max(1, 52 / Math.max(1, RS - T - (tall ? 0 : 10))))

  const layers = join(
    still(`${SHOT}/reader-rail.png`, 0, T),
    retimed(`${SHOT}/typing`, (f) => Math.min(52, (f - T) * typeRate), T, RS),
    // sent: the card runs at real speed; the answer streams at a reading pace
    retimed(
      `${SHOT}/reply`,
      (f) =>
        tall
          ? pl(f, [[RS, 0], [RS + 20, 29], [RS + 21, 30], [RS + 60, 55], [RS + 63, 57], [RS + 80, 74]])
          : pl(f, [[RS, 0], [RS + 29, 29], [RS + 30, 30], [RS + 80, 55], [RS + 84, 57], [RS + 100, 74]]),
      RS,
      D + 1,
    ),
  )

  const cam: CK[] = tall
    ? [
        { at: 0, cx: 1132, cy: 600, s: 0.8 },
        { at: T, cx: 1150, cy: 560, s: 0.84 },
        { at: T + 22, cx: 2450, cy: 1330, s: 1.3, dip: 0.22 },
        { at: RS, cx: 2450, cy: 1340, s: 1.36 },
        { at: RS + 20, cx: 2450, cy: 640, s: 1.17, dip: 0.12 },
        { at: D, cx: 2450, cy: 640, s: 1.24 },
      ]
    : [
        { at: 0, cx: 1060, cy: 470, zoom: 1.85 },
        { at: T, cx: 1110, cy: 450, zoom: 1.94 },
        { at: T + 28, cx: 2240, cy: 1400, zoom: 2.1, dip: 0.28 },
        { at: RS, cx: 2240, cy: 1420, zoom: 2.2 },
        { at: RS + 24, cx: 2262, cy: 548, zoom: 2.0, dip: 0.14 },
        { at: D - 34, cx: 2266, cy: 612, zoom: 2.24 },
        // breathe out: the book and the answer, side by side
        { at: D, cx: 1650, cy: 840, zoom: 1.2 },
      ]
  const typeLen = Math.min(RS - T - 1, Math.ceil(52 / typeRate) + 3)
  return { D, T, RS, layers, cam, typeLen }
}

export const Tuesday: React.FC<SceneProps> = ({ spec }) => {
  const f = useCurrentFrame()
  const { tall } = useLayout()
  const P = useMemo(() => plan(spec, tall), [spec, tall])

  const W = tall ? { x: 40, y: 220, w: 1000, h: 1360 } : { x: 180, y: 52, w: 1560, h: 975 }
  const FR: Frame = { ...IMG, vw: W.w, vh: W.h }
  const cam = camPath(f, P.cam, FR)

  // film: the window sits a little low and small under the eyebrow, then settles
  const settle = tall ? 1 : prog(f, P.T + 14, 36, glide)
  const wsc = tall ? 1 : 0.9 + 0.1 * settle
  const wty = tall ? 0 : 44 * (1 - settle)

  // "Mortimer" on the page, picked out before the question
  const a = mapPoint({ x: R.mortimer.x, y: R.mortimer.y + R.mortimer.h - 2 }, cam, IMG.imgW, W.w, W.h)
  const b = mapPoint({ x: R.mortimer.x + R.mortimer.w, y: R.mortimer.y }, cam, IMG.imgW, W.w, W.h)
  const ulO = envelope(f, 4, P.T + 16, 6, 12)

  // the page steps back while the rail talks
  const spot = prog(f, P.T + 4, 26, glide) * (tall ? 1 : 1 - prog(f, P.D - 34, 30, glide))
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
        <Eyebrow text="Tuesday · evening" at={2} until={tall ? P.T + 40 : P.T + 22} style={{ position: 'absolute', left: tall ? 70 : 150, top: tall ? 150 : 104 }} />
      </AbsoluteFill>

      <Sfx name="key_typing" at={P.T} dur={P.typeLen} volume={0.32} fadeOut={5} />
      <Sfx name="ui_tap" at={P.RS - 1} volume={0.32} />
    </Backdrop>
  )
}
