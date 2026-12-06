// The film's first card: "Introducing" in small gold capitals, the gold wing
// and "Jatayu", and one quiet line under them. It forms in three calm steps
// (eyebrow, lockup, line), is held whole, and then dissolves -- fading, a
// little blurred, drifting a touch towards the viewer -- into Home.
import React from 'react'
import { interpolate, useCurrentFrame } from 'remotion'
import { clamp, glide, inOut, prog, rise } from '../lib/ease'
import { color, font } from '../theme'
import { Bloom, TITLE_FORM, TitleLockup } from './Open-parts'

export const SUBLINE = 'A private assistant for everything you do.'

/** When each part of the card starts, from the scene's marks. */
export function introTimes(introIn: number, tall: boolean) {
  const eyebrow = introIn
  const lockup = introIn + (tall ? 5 : 6)
  const sub = lockup + TITLE_FORM - (tall ? 12 : 12)
  const subDur = tall ? 22 : 24
  return { eyebrow, lockup, sub, whole: sub + subDur, subDur }
}

/** "INTRODUCING" between two hairlines that draw outwards as it arrives. */
const IntroEyebrow: React.FC<{ at: number; size: number }> = ({ at, size }) => {
  const f = useCurrentFrame()
  const t = prog(f, at, 24, rise)
  const line = prog(f, at + 4, 30, glide)
  const track = interpolate(f, [at, at + 40], [0.5, 0.34], { ...clamp, easing: rise })
  const hair = (dir: 'l' | 'r'): React.CSSProperties => ({
    width: size * 2.2 * line,
    height: 1.5,
    background: `linear-gradient(${dir === 'l' ? 90 : 270}deg, transparent, ${color.gold})`,
    opacity: 0.7 * line,
  })
  return (
    <div style={{ display: 'flex', alignItems: 'center', justifyContent: 'center', gap: size * 0.8 }}>
      <span style={hair('l')} />
      <span
        style={{
          fontFamily: font.sans,
          fontSize: size,
          fontWeight: 650,
          letterSpacing: `${track}em`,
          // the tracking hangs off the last letter: pull it back so the word sits centred
          marginRight: `-${track}em`,
          textTransform: 'uppercase',
          color: color.gold,
          opacity: t,
          transform: `translateY(${(1 - t) * 10}px)`,
          filter: t < 1 ? `blur(${(1 - t) * 6}px)` : undefined,
        }}
      >
        Introducing
      </span>
      <span style={hair('r')} />
    </div>
  )
}

/**
 * The intro card, centred on (cx, cy). `outAt`/`outDur`: the dissolve.
 */
export const IntroCard: React.FC<{ introIn: number; outAt: number; outDur: number; tall: boolean }> = ({ introIn, outAt, outDur, tall }) => {
  const f = useCurrentFrame()
  const T = introTimes(introIn, tall)
  const out = prog(f, outAt, outDur, inOut)
  if (out >= 1) return null
  const subT = prog(f, T.sub, T.subDur, rise)
  const bloom = prog(f, T.lockup, 50, glide)

  const L = tall
    ? { cx: 540, cy: 900, eyebrow: 30, mark: 230, word: 156, gap: 34, sub: 46, subW: 760, stack: 54 }
    : { cx: 960, cy: 526, eyebrow: 25, mark: 150, word: 150, gap: 26, sub: 38, subW: 1400, stack: 46 }

  return (
    <>
      <Bloom x={L.cx} y={L.cy} size={tall ? 1100 : 1200} strength={0.55 * bloom * (1 - out)} />
      <div
        style={{
          position: 'absolute',
          left: 0,
          right: 0,
          top: 0,
          bottom: 0,
          display: 'flex',
          flexDirection: 'column',
          alignItems: 'center',
          justifyContent: 'center',
          gap: L.stack,
          transform: `translateY(${L.cy - (tall ? 960 : 540)}px) scale(${1 + 0.05 * out})`,
          opacity: 1 - out,
          filter: out > 0.002 ? `blur(${out * 14}px)` : undefined,
        }}
      >
        <IntroEyebrow at={T.eyebrow} size={L.eyebrow} />
        {/* fixed box: the lockup draws nothing before it starts */}
        <div style={{ height: tall ? L.mark + L.gap + L.word : L.mark, display: 'flex', alignItems: 'center', justifyContent: 'center' }}>
          <TitleLockup at={T.lockup} markSize={L.mark} wordSize={L.word} vertical={tall} gap={L.gap} />
        </div>
        <div
          style={{
            maxWidth: L.subW,
            textAlign: 'center',
            fontFamily: font.display,
            fontSize: L.sub,
            fontWeight: 500,
            letterSpacing: '-0.012em',
            lineHeight: 1.25,
            color: 'rgba(245, 243, 238, 0.74)',
            opacity: subT,
            transform: `translateY(${(1 - subT) * 16}px)`,
            filter: subT < 1 ? `blur(${(1 - subT) * 8}px)` : undefined,
          }}
        >
          {tall ? (
            <>
              A private assistant
              <br />
              for everything you do.
            </>
          ) : (
            SUBLINE
          )}
        </div>
      </div>
    </>
  )
}
