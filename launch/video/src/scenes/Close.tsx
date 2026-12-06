import React from 'react'
import { AbsoluteFill, interpolate, useCurrentFrame } from 'remotion'
import { Backdrop } from '../components/Backdrop'
import { AppIcon } from '../components/Mark'
import { clamp, glide, inOut, prog, rise } from '../lib/ease'
import { useLayout } from '../lib/layout'
import { Bloom, RevealLines } from './Open-parts'
import { color, font } from '../theme'
import type { SceneProps } from './registry'

// 6. Close. The page's headline, "always beside you." in the site's gold;
// then the end card: the app icon, "Jatayu", the promise -- a gold lock
// that clicks shut, "Private and encrypted. On your computer." -- where it
// runs, and the link. The film fades out on it while the music resolves.

const FADE = 16
// The end card is whole BUILD frames after it starts, and is then held whole
// for at least HOLD frames before the fade (film; the social cut is shorter).
const BUILD = 48
const HOLD = { film: 75, social: 44 }
const LOCK_GAP = 18

/** A small padlock in the brand gold; `shut` 0..1 lowers the shackle home. */
const Lock: React.FC<{ size: number; shut: number }> = ({ size, shut }) => (
  <svg width={size} height={size} viewBox="0 0 24 24" style={{ overflow: 'visible', filter: 'drop-shadow(0 0 10px rgba(255,154,61,0.45))' }}>
    <defs>
      <linearGradient id="close-lock-gold" x1="0" y1="0" x2="0.35" y2="1">
        <stop offset="0" stopColor={color.goldHi} />
        <stop offset="0.45" stopColor={color.gold} />
        <stop offset="1" stopColor={color.goldLo} />
      </linearGradient>
    </defs>
    <path
      d="M7.4 11.2V8.1a4.6 4.6 0 0 1 9.2 0v3.1"
      fill="none"
      stroke="url(#close-lock-gold)"
      strokeWidth={2.3}
      strokeLinecap="round"
      transform={`translate(0 ${-2.6 * (1 - shut)})`}
    />
    <rect x={4.2} y={10.4} width={15.6} height={11.2} rx={2.8} fill="url(#close-lock-gold)" />
    <circle cx={12} cy={15.2} r={1.55} fill={color.midnightLo} />
    <rect x={11.25} y={15.6} width={1.5} height={3} rx={0.75} fill={color.midnightLo} />
  </svg>
)

export const Close: React.FC<SceneProps> = ({ spec }) => {
  const f = useCurrentFrame()
  const { tall } = useLayout()
  const D = spec.duration
  const tagIn = spec.marks?.tagIn ?? 16
  // The end card starts at its mark, or earlier if that would cut its hold.
  const cardIn = Math.min(spec.marks?.cardIn ?? 100, D - FADE - (tall ? HOLD.social : HOLD.film) - BUILD)

  // the headline is gone as the icon begins to show
  const tagOut = cardIn + 4
  const push = 1 + 0.035 * prog(f, tagIn, tagOut - tagIn, (t) => t)

  // end card
  const t = f - cardIn
  const iconIn = prog(t, 0, 30, rise)
  const wordIn = prog(t, 6, 26, rise)
  const wordWipe = interpolate(t, [6, 34], [-12, 120], { ...clamp, easing: glide })
  const track = interpolate(t, [6, 50], [0.05, -0.015], { ...clamp, easing: rise })
  const lockIn = prog(t, 14, 20, rise)
  const shut = prog(t, 24, 9, inOut)
  const privAt = cardIn + 15 // its words (relative to the scene): whole by BUILD
  const metaIn = prog(t, 27, 20, rise)
  const linkIn = prog(t, 31, BUILD - 31, rise)
  const cardBreathe = 1 + 0.02 * prog(t, 0, D - cardIn, (x) => x)
  const fadeOut = interpolate(f, [D - FADE, D], [0, 1], { ...clamp, easing: inOut })

  const headline: React.CSSProperties = {
    fontFamily: font.display,
    fontSize: tall ? 92 : 104,
    fontWeight: 700,
    letterSpacing: '-0.038em',
    lineHeight: 1.05,
    color: color.text,
    textAlign: 'center',
  }

  const L = tall
    ? { iconY: 666, icon: 280, word: 132, wordY: 852, privY: 1034, priv: 52, lock: 52, metaY: 1212, linkY: 1346, meta: 40, tagY: 900 }
    : { iconY: 352, icon: 216, word: 112, wordY: 490, privY: 640, priv: 48, lock: 48, metaY: 738, linkY: 790, meta: 34, tagY: 540 }
  const cx = tall ? 540 : 960

  const row = (top: number, k: number): React.CSSProperties => ({
    position: 'absolute',
    left: 0,
    right: 0,
    top,
    textAlign: 'center',
    opacity: k,
    transform: `translateY(${(1 - k) * 14}px)`,
  })

  return (
    <Backdrop glow={1.1}>
      <AbsoluteFill>
        {/* the headline */}
        <AbsoluteFill style={{ justifyContent: 'center', alignItems: 'center', top: L.tagY - (tall ? 960 : 540), transform: `scale(${push})` }}>
          <RevealLines
            lines={
              tall
                ? [{ text: 'The assistant' }, { text: 'who knows you,' }, { text: 'always beside you.', gold: true }]
                : [{ text: 'The assistant who knows you,' }, { text: 'always beside you.', gold: true }]
            }
            at={tagIn}
            until={tagOut}
            stagger={tall ? 2.6 : 3}
            inDur={22}
            outDur={16}
            style={headline}
          />
        </AbsoluteFill>

        {/* the end card */}
        {t > -1 && (
          <AbsoluteFill style={{ transform: `scale(${cardBreathe})`, opacity: 1 }}>
            <Bloom x={cx} y={L.iconY} size={tall ? 900 : 820} strength={0.5 * iconIn} />
            <div
              style={{
                position: 'absolute',
                left: cx - L.icon / 2,
                top: L.iconY - L.icon / 2,
                opacity: iconIn,
                transform: `translateY(${(1 - iconIn) * 26}px) scale(${0.9 + 0.1 * iconIn})`,
                filter: iconIn < 1 ? `blur(${(1 - iconIn) * 10}px)` : undefined,
              }}
            >
              <AppIcon size={L.icon} />
            </div>
            <div
              style={{
                position: 'absolute',
                left: 0,
                right: 0,
                top: L.wordY,
                textAlign: 'center',
                fontFamily: font.word,
                fontWeight: 650,
                fontSize: L.word,
                lineHeight: 1,
                letterSpacing: `${track}em`,
                color: color.text,
                opacity: wordIn,
                transform: `translateY(${(1 - wordIn) * 0.14}em)`,
                filter: wordIn < 1 ? `blur(${(1 - wordIn) * 9}px)` : undefined,
                WebkitMaskImage: `linear-gradient(90deg, #000 ${wordWipe - 20}%, transparent ${wordWipe + 12}%)`,
                maskImage: `linear-gradient(90deg, #000 ${wordWipe - 20}%, transparent ${wordWipe + 12}%)`,
              }}
            >
              Jatayu
            </div>

            {/* the promise: a gold lock that clicks shut, then the words. In
                the tall cut the lock hangs before the first of two lines, so
                both stay on the centre axis. */}
            <div
              style={{
                position: 'absolute',
                left: 0,
                right: 0,
                top: L.privY,
                display: 'flex',
                flexDirection: 'column',
                alignItems: 'center',
                fontFamily: font.display,
                fontSize: L.priv,
                fontWeight: 600,
                letterSpacing: '-0.02em',
                lineHeight: 1.18,
                color: color.text,
              }}
            >
              <div style={{ position: 'relative', display: 'flex', alignItems: 'center', gap: LOCK_GAP }}>
                <div
                  style={{
                    position: tall ? 'absolute' : 'relative',
                    right: tall ? `calc(100% + ${LOCK_GAP}px)` : undefined,
                    top: tall ? `calc(50% - ${L.lock / 2}px)` : undefined,
                    height: L.lock,
                    opacity: lockIn,
                    transform: `translateY(${(1 - lockIn) * 12}px) scale(${0.86 + 0.14 * lockIn})`,
                    filter: lockIn < 1 ? `blur(${(1 - lockIn) * 6}px)` : undefined,
                  }}
                >
                  <Lock size={L.lock} shut={shut} />
                </div>
                <RevealLines lines={[{ text: tall ? 'Private and encrypted.' : 'Private and encrypted. On your computer.' }]} at={privAt} stagger={2.6} inDur={20} />
              </div>
              {tall && <RevealLines lines={[{ text: 'On your computer.' }]} at={privAt + 3 * 2.6} stagger={2.6} inDur={20} />}
            </div>

            <div
              style={{
                ...row(L.metaY, metaIn),
                fontFamily: font.sans,
                fontSize: L.meta,
                fontWeight: 500,
                letterSpacing: '-0.005em',
                lineHeight: 1.35,
                color: color.textDim,
              }}
            >
              {tall ? (
                <>
                  Free and open source
                  <br />
                  macOS · Windows · Linux
                </>
              ) : (
                'Free and open source · macOS · Windows · Linux'
              )}
            </div>
            <div
              style={{
                ...row(L.linkY, linkIn),
                fontFamily: font.sans,
                fontSize: L.meta,
                fontWeight: 600,
                letterSpacing: '-0.005em',
                color: color.gold,
              }}
            >
              github.com/harigov/jatayu
            </div>
          </AbsoluteFill>
        )}

        {/* the film ends: fade to black with the music */}
        <AbsoluteFill style={{ backgroundColor: '#000', opacity: fadeOut }} />
      </AbsoluteFill>
    </Backdrop>
  )
}
