import React from 'react'
import { AbsoluteFill, interpolate, useCurrentFrame } from 'remotion'
import { AppWindow } from '../components/AppWindow'
import { Backdrop } from '../components/Backdrop'
import type { CamKey } from '../lib/camera'
import { clamp, glide, inOut, prog, rise } from '../lib/ease'
import { useLayout } from '../lib/layout'
import { XFADE } from '../timeline'
import { Bloom, Sfx, TITLE_FORM, TitleLockup } from './Open-parts'
import type { SceneProps } from './registry'

// 1. Open: the morning brief. Darkness; the voice says good morning as the
// ground warms like a dawn; Home rises in with the brief being read aloud
// (Listen pressed: "Stop" on the card, the top-bar player on "Morning
// brief"), the camera settling on the headline while it is said; then the
// window steps back into the dark and the title arrives -- and stays, whole,
// long enough to be seen before the roll call.

const IMG = { w: 2880, h: 1800 } // shots/open/home-listen.json
const SHOT = 'shots/open/home-listen.png'

// How long the title is held whole before the cut starts (film, social).
const TITLE_HOLD = { film: 46, social: 31 }
const RECEDE = 44 // the window stepping back into the dark
const PUSH_HOLD = 40 // the headline held, framed, before the window goes

export const Open: React.FC<SceneProps> = ({ spec }) => {
  const f = useCurrentFrame()
  const { tall } = useLayout()
  const D = spec.duration
  const homeIn = spec.marks?.homeIn ?? 46
  const titleIn = spec.marks?.titleIn ?? D - 58

  // The title starts at its mark unless that would leave it too little time
  // whole before the scene's end; then it comes in on the voice's last words.
  const hold = tall ? TITLE_HOLD.social : TITLE_HOLD.film
  const titleAt = Math.min(titleIn + 4, D - XFADE - hold - TITLE_FORM)
  const recede = titleAt - 8
  // one slow push to the headline, landing well before the window goes
  const pushEnd = Math.max(homeIn + 60, Math.min(homeIn + 100, recede - PUSH_HOLD))

  // The dawn: from black, the ground warms through the first line.
  const black = 1 - prog(f, 2, 30, inOut)
  const dawn = prog(f, 0, homeIn + 56, inOut)
  const bloomT = prog(f, titleAt - 4, 46, glide)
  const tone = 0.06 + 0.94 * dawn
  const glow = 0.15 + 0.85 * dawn

  // The window: rises in at homeIn, recedes before the title.
  const inT = prog(f, homeIn, 42, rise)
  const outT = prog(f, recede, RECEDE, glide)
  const win = tall ? { w: 1000, h: 940, cx: 540, cy: 820 } : { w: 1560, h: 975, cx: 960, cy: 540 }

  const cam: CamKey[] = tall
    ? [
        { at: homeIn, cx: 1010, cy: 760, zoom: 1.52 },
        { at: pushEnd, cx: 906, cy: 560, zoom: 2.14 },
        { at: D, cx: 906, cy: 546, zoom: 2.26, ease: (t) => t },
      ]
    : [
        { at: homeIn, cx: 1440, cy: 900, zoom: 1 },
        { at: pushEnd, cx: 958, cy: 488, zoom: 1.8 },
        { at: D, cx: 970, cy: 492, zoom: 1.94, ease: (t) => t },
      ]

  const scale = (0.955 + 0.045 * inT) * (1 - 0.12 * outT)
  const lift = (1 - inT) * 70 - outT * (tall ? 30 : 24)
  const blur = (1 - inT) * 10 + outT * 18
  const opacity = inT * (1 - outT)

  const titleY = tall ? 800 : 540
  return (
    <Backdrop tone={tone} glow={glow}>
      <AbsoluteFill>
        <div
          style={{
            position: 'absolute',
            left: win.cx - win.w / 2,
            top: win.cy - win.h / 2,
            transform: `translateY(${lift}px) scale(${scale})`,
            opacity,
            filter: blur > 0.05 ? `blur(${blur}px) brightness(${1 - 0.35 * outT})` : undefined,
          }}
        >
          <AppWindow layers={[{ source: { still: SHOT } }]} imgW={IMG.w} imgH={IMG.h} w={win.w} h={win.h} cam={cam} />
        </div>

        {/* the title */}
        <Bloom x={tall ? 540 : 960} y={titleY} size={tall ? 1100 : 1300} strength={0.62 * bloomT} />
        <AbsoluteFill style={{ justifyContent: 'center', alignItems: 'center', top: titleY - (tall ? 960 : 540) }}>
          {tall ? (
            <TitleLockup at={titleAt} markSize={250} wordSize={168} vertical gap={34} />
          ) : (
            <TitleLockup at={titleAt} markSize={196} wordSize={176} gap={30} />
          )}
        </AbsoluteFill>

        {/* the first frame is true black */}
        <AbsoluteFill style={{ backgroundColor: '#000', opacity: black }} />
        {/* a breath of vignette while the window is near */}
        <AbsoluteFill
          style={{
            background: 'radial-gradient(120% 100% at 50% 50%, transparent 60%, rgba(0,0,0,0.35) 100%)',
            opacity: interpolate(f, [homeIn, titleAt], [0.6, 1], clamp),
          }}
        />
      </AbsoluteFill>
      <Sfx name="whoosh_soft" at={homeIn - 2} volume={0.22} />
      <Sfx name="whoosh_soft" at={recede + 2} volume={0.32} />
    </Backdrop>
  )
}
