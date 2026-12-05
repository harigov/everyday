import React from 'react'
import { AbsoluteFill, Img, interpolate, staticFile, useCurrentFrame } from 'remotion'
import { AppWindow } from '../components/AppWindow'
import { Backdrop } from '../components/Backdrop'
import { Caption } from '../components/Caption'
import type { CamKey } from '../lib/camera'
import { clamp, glide, inOut, lerp, prog } from '../lib/ease'
import { useLayout } from '../lib/layout'
import { Sfx } from './Open-parts'
import type { SceneProps } from './registry'

// 3. The turn. Every app from the roll call, floating as its own window,
// glides in until the windows close into one tile-perfect mosaic -- which
// becomes a single Jatayu window. "Everything you do, in one place." Then
// the camera settles on the assistant beside it, whose empty rail says it
// can read and change the journal, notes, tasks, calendar, library, mail,
// health and files. "And one assistant who knows it all."

const FILM_TILES = [
  'shots/roll-mail/thread.png',
  'shots/roll-calendar/moved.png',
  'shots/roll-notes/summary.png',
  'shots/roll-files/folder.png',
  'shots/roll-podcast/player.png',
  'shots/roll-read/book.png',
  'shots/roll-life/health.png',
  'shots/roll-life/money.png',
  'shots/roll-life/screentime.png',
]
const TALL_TILES = [
  'shots/roll-mail/thread.png',
  'shots/roll-calendar/moved.png',
  'shots/roll-notes/summary.png',
  'shots/roll-files/folder.png',
  'shots/roll-podcast/player.png',
  'shots/roll-read/book.png',
  'shots/roll-life/health.png',
  'shots/roll-life/money.png',
]
// The one window: Mail with the Jatayu rail open and empty (2880x1800).
const ONE = 'shots/thu-mail/inbox.png'
const RAIL_TOP = { x: 2170, y: 96, w: 680, h: 640 } // eaglet, "Ask about anything in Jatayu", what it can read

type Geo = {
  cols: number
  rows: number
  final: { cx: number; cy: number; w: number; h: number }
  spreadX: number
  rowsY: number[]
  rowScale: number[]
  radius: number
}

const FILM_GEO: Geo = {
  cols: 3,
  rows: 3,
  final: { cx: 960, cy: 634, w: 1240, h: 775 },
  spreadX: 800,
  rowsY: [318, 724, 1130],
  rowScale: [1.26, 1.32, 1.38],
  radius: 18,
}
const TALL_GEO: Geo = {
  cols: 2,
  rows: 4,
  final: { cx: 540, cy: 1010, w: 960, h: 1200 },
  spreadX: 700,
  rowsY: [570, 965, 1360, 1755],
  rowScale: [1.08, 1.12, 1.16, 1.2],
  radius: 22,
}

// small fixed irregularities so the field doesn't look like a spreadsheet
const JX = [-18, 10, 22, -8, 0, 14, 20, -12, -24]
const JY = [12, -16, 6, -10, 0, 12, -6, 14, -8]
const JS = [0.03, -0.02, 0.01, -0.03, 0, 0.02, -0.01, 0.03, -0.02]
const DELAY = [3, 1, 4, 0, 2, 5, 2, 4, 1]

export const Turn: React.FC<SceneProps> = ({ spec }) => {
  const f = useCurrentFrame()
  const { tall } = useLayout()
  const D = spec.duration
  const line1 = spec.marks?.line1 ?? 22
  const line2 = spec.marks?.line2 ?? 62
  const g = tall ? TALL_GEO : FILM_GEO
  const tiles = tall ? TALL_TILES : FILM_TILES
  const merge = line2 - 8 // the mosaic closes here
  const fin = g.final
  const tw = fin.w / g.cols
  const th = fin.h / g.rows

  // the one window, fading in over the closed mosaic
  const oneIn = prog(f, merge - 3, 10, inOut)
  const settle = 1 - 0.012 * (1 - prog(f, merge - 3, 24, glide))
  const sweep = interpolate(f, [merge - 6, merge + 16], [-30, 130], { ...clamp, easing: glide })

  const cam: CamKey[] = tall
    ? [
        { at: 0, cx: 2160, cy: 900, zoom: 2 },
        { at: line2 + 2, cx: 2190, cy: 880, zoom: 2.06 },
        { at: line2 + 36, rect: RAIL_TOP, pad: 1.2 },
        { at: D, cx: 2400, cy: 600, zoom: 3.08, ease: (t) => t },
      ]
    : [
        { at: 0, full: true },
        { at: line2 + 2, cx: 1460, cy: 900, zoom: 1.03 },
        { at: line2 + 40, rect: RAIL_TOP, pad: 1.25 },
        { at: D, cx: 2300, cy: 440, zoom: 2.34, ease: (t) => t },
      ]

  const cards = tiles.map((src, i) => {
    const r = Math.floor(i / g.cols)
    const c = i % g.cols
    const oc = c - (g.cols - 1) / 2
    const or = r - (g.rows - 1) / 2
    const p = prog(f, DELAY[i] ?? 0, merge - (DELAY[i] ?? 0), glide)
    const sway = (1 - p) * 7
    const ix = fin.cx + oc * g.spreadX + JX[i] + Math.sin(f / 26 + i * 1.7) * sway
    const iy = g.rowsY[r] + JY[i] + Math.cos(f / 31 + i) * sway
    const s0 = g.rowScale[r] + JS[i]
    const x = lerp(ix, fin.cx + oc * tw, p)
    const y = lerp(iy, fin.cy + or * th, p)
    const s = lerp(s0, 1, p)
    const w = tw * s
    const h = th * s
    // inner corners square off as the tiles meet; the mosaic's own corners
    // become the window's
    const inner = lerp(14, 0, p)
    const outer = lerp(14, g.radius, p)
    const top = r === 0
    const bot = r === g.rows - 1
    const left = c === 0
    const right = c === g.cols - 1
    const radius = `${top && left ? outer : inner}px ${top && right ? outer : inner}px ${bot && right ? outer : inner}px ${bot && left ? outer : inner}px`
    return { src, x, y, w, h, p, radius, i }
  })

  return (
    <Backdrop>
      <AbsoluteFill>
        {/* shadows first, so no window's shadow falls on its neighbour */}
        {cards.map((k) => (
          <div
            key={`s${k.i}`}
            style={{
              position: 'absolute',
              left: k.x - k.w / 2,
              top: k.y - k.h / 2,
              width: k.w,
              height: k.h,
              borderRadius: k.radius,
              boxShadow: `0 ${lerp(26, 40, k.p)}px ${lerp(60, 110, k.p)}px rgba(0,0,0,${lerp(0.5, 0.42, k.p)})`,
              opacity: 1 - oneIn,
            }}
          />
        ))}
        {cards.map((k) => (
          <div
            key={k.i}
            style={{
              position: 'absolute',
              left: k.x - k.w / 2,
              top: k.y - k.h / 2,
              width: k.w,
              height: k.h,
              borderRadius: k.radius,
              overflow: 'hidden',
              filter: `brightness(${lerp(0.8, 1, k.p)})`,
              boxShadow: `inset 0 0 0 1px rgba(255,255,255,${0.14 * (1 - k.p)})`,
              opacity: oneIn >= 1 ? 0 : 1,
            }}
          >
            <Img src={staticFile(k.src)} style={{ width: '100%', height: '100%', display: 'block' }} />
          </div>
        ))}

        {/* the one window */}
        <div
          style={{
            position: 'absolute',
            left: fin.cx - fin.w / 2,
            top: fin.cy - fin.h / 2,
            opacity: oneIn,
            transform: `scale(${settle})`,
          }}
        >
          <AppWindow layers={[{ source: { still: ONE } }]} imgW={2880} imgH={1800} w={fin.w} h={fin.h} cam={cam} radius={g.radius} />
        </div>

        {/* a soft light passes as nine become one */}
        <div
          style={{
            position: 'absolute',
            left: fin.cx - fin.w / 2,
            top: fin.cy - fin.h / 2,
            width: fin.w,
            height: fin.h,
            borderRadius: g.radius,
            overflow: 'hidden',
            pointerEvents: 'none',
            opacity: f > merge - 7 && f < merge + 17 ? 1 : 0,
          }}
        >
          <div
            style={{
              position: 'absolute',
              inset: 0,
              background: `linear-gradient(105deg, transparent ${sweep - 18}%, rgba(255,236,200,0.20) ${sweep}%, transparent ${sweep + 18}%)`,
              mixBlendMode: 'screen',
            }}
          />
        </div>

        {/* the words */}
        <AbsoluteFill style={{ alignItems: 'center', top: tall ? 176 : 78, height: 'auto', bottom: 'auto' }}>
          {tall ? (
            <>
              <Caption text={'Everything you do,\nin one place.'} variant="title" at={line1} until={line2 - 2} maxWidth={1000} style={{ position: 'absolute' }} />
              <Caption text={'And one assistant\nwho knows it all.'} variant="title" at={line2} until={D - 2} accent={['assistant']} maxWidth={1000} style={{ position: 'absolute' }} />
            </>
          ) : (
            <>
              <Caption text="Everything you do, in one place." variant="title" at={line1} until={line2 - 2} style={{ position: 'absolute' }} />
              <Caption text="And one assistant who knows it all." variant="title" at={line2} until={D - 2} accent={['assistant']} style={{ position: 'absolute' }} />
            </>
          )}
        </AbsoluteFill>
      </AbsoluteFill>
      <Sfx name="whoosh_slide" at={1} volume={0.42} />
      <Sfx name="card_pop" at={merge - 2} volume={0.32} />
      <Sfx name="whoosh_soft" at={line2 + 2} volume={0.18} />
    </Backdrop>
  )
}
