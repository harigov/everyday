import React from 'react'
import { AbsoluteFill, interpolate, useCurrentFrame } from 'remotion'
import { AppWindow } from '../components/AppWindow'
import { Backdrop } from '../components/Backdrop'
import type { CamKey } from '../lib/camera'
import { clamp, glide, inOut, lerp, prog } from '../lib/ease'
import { useLayout } from '../lib/layout'
import { Sfx } from './Open-parts'
import { IntroCard } from './Open-intro'
import type { SceneProps } from './registry'

// 1. Open. Near-black dawn: "Introducing" -- the gold wing and "Jatayu" -- "A
// private assistant for everything you do." The card forms in calm steps,
// is held whole (about 2 s), then dissolves slowly into Home as the ground
// warms: the window rises in and is first seen whole -- an app's home
// screen, Today's brief on top, the brief being read aloud (Listen pressed:
// "Stop" on the card, the top-bar player on "Morning brief") -- and only
// then glides in to the brief's headline as Jatayu says it. It ends on the
// brief, held. No title at the end: the intro carries it.

const IMG = { w: 2880, h: 1800 } // shots/open/home-listen.json
const SHOT = 'shots/open/home-listen.png'

export const Open: React.FC<SceneProps> = ({ spec }) => {
  const f = useCurrentFrame()
  const { tall } = useLayout()
  const D = spec.duration
  const m = spec.marks ?? {}
  const introIn = m.introIn ?? 8
  const introOut = m.introOut ?? 128
  const homeIn = m.homeIn ?? introOut - 8
  const voAt = spec.vo[0]?.at ?? homeIn + 30

  // The intro dissolves (>= 0.8 s) as the window rises in under it.
  const outAt = introOut - (tall ? 2 : 6)
  const outDur = tall ? 26 : 32
  const riseDur = tall ? 40 : 44
  // The window is seen whole for about a second once it has settled; the push
  // to the headline starts on "Your morning's clear..." (1.43 s into the line)
  // and takes about two seconds.
  const settled = homeIn + riseDur
  const pushAt = Math.max(settled + (tall ? 22 : 30), voAt + 43)
  const pushEnd = pushAt + (tall ? 56 : 62)

  // The dawn: from black to a near-black ground under the intro, then warm as
  // Home arrives.
  const black = 1 - prog(f, 0, introIn + 16, inOut)
  const dawn = prog(f, outAt - 10, 70, inOut)
  const tone = 0.08 + 0.92 * dawn
  const glow = 0.3 + 0.7 * dawn

  // The window rising in.
  const inT = prog(f, homeIn, riseDur, glide)
  // (its light lags the motion a little, so the intro's words have mostly
  // gone before the screen behind them is clear)
  const inO = prog(f, homeIn + 6, riseDur - 2, inOut)
  // In the tall cut the window first shows the whole app (16:10), then opens
  // out downwards into a taller viewport as the camera pushes in.
  const grow = tall ? prog(f, pushAt, pushEnd - pushAt, glide) : 0
  const win = tall ? { w: 1000, h: lerp(625, 960, grow), cx: 540, cy: lerp(820, 860, grow) } : { w: 1560, h: 975, cx: 960, cy: 540 }

  const cam: CamKey[] = tall
    ? [
        { at: homeIn, full: true },
        { at: pushAt, full: true },
        { at: pushEnd, cx: 880, cy: 560, zoom: 2.0 },
        { at: D, cx: 884, cy: 552, zoom: 2.08, ease: (t) => t },
      ]
    : [
        { at: homeIn, full: true },
        { at: pushAt, full: true },
        { at: pushEnd, cx: 958, cy: 488, zoom: 1.8 },
        { at: D, cx: 970, cy: 492, zoom: 1.9, ease: (t) => t },
      ]

  // seen whole, the window still breathes (the camera stays wide: any zoom
  // would crop the sidebar)
  const breathe = 0.012 * prog(f, settled - 10, pushAt - settled + 10, inOut)
  const scale = 0.94 + 0.06 * inT + breathe
  const lift = (1 - inT) * (tall ? 60 : 70)
  const blur = (1 - inT) * 12

  return (
    <Backdrop tone={tone} glow={glow}>
      <AbsoluteFill>
        {inO > 0.001 && (
          <div
            style={{
              position: 'absolute',
              left: win.cx - win.w / 2,
              top: win.cy - win.h / 2,
              transform: `translateY(${lift}px) scale(${scale})`,
              opacity: inO,
              filter: blur > 0.05 ? `blur(${blur}px)` : undefined,
            }}
          >
            <AppWindow layers={[{ source: { still: SHOT } }]} imgW={IMG.w} imgH={IMG.h} w={win.w} h={win.h} cam={cam} />
          </div>
        )}

        <IntroCard introIn={introIn} outAt={outAt} outDur={outDur} tall={tall} />

        {/* the first frame is true black */}
        <AbsoluteFill style={{ backgroundColor: '#000', opacity: black }} />
        {/* a breath of vignette while the window is near */}
        <AbsoluteFill
          style={{
            background: 'radial-gradient(120% 100% at 50% 50%, transparent 60%, rgba(0,0,0,0.35) 100%)',
            opacity: interpolate(f, [homeIn, D], [0.6, 1], clamp),
          }}
        />
      </AbsoluteFill>
      <Sfx name="whoosh_soft" at={outAt} volume={0.2} />
      <Sfx name="whoosh_soft" at={pushAt + 2} volume={0.12} />
    </Backdrop>
  )
}
