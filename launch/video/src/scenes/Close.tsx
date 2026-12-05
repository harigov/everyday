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
// then the end card: the app icon, "Jatayu", where it runs, and the link.
// The film fades out on it while the music resolves.

export const Close: React.FC<SceneProps> = ({ spec }) => {
  const f = useCurrentFrame()
  const { tall } = useLayout()
  const D = spec.duration
  const tagIn = spec.marks?.tagIn ?? 14
  const cardIn = spec.marks?.cardIn ?? 84

  const tagOut = cardIn + 4
  const push = 1 + 0.035 * prog(f, tagIn, tagOut - tagIn, (t) => t)

  // end card
  const t = f - cardIn
  const iconIn = prog(t, 0, 30, rise)
  const wordIn = prog(t, 6, 26, rise)
  const wordWipe = interpolate(t, [6, 32], [-12, 120], { ...clamp, easing: glide })
  const track = interpolate(t, [6, 46], [0.05, -0.015], { ...clamp, easing: rise })
  const metaIn = prog(t, 16, 22, rise)
  const linkIn = prog(t, 22, 22, rise)
  const cardBreathe = 1 + 0.02 * prog(t, 0, D - cardIn, (x) => x)
  const fadeOut = interpolate(f, [D - 22, D], [0, 1], { ...clamp, easing: inOut })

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
    ? { iconY: 716, icon: 300, word: 140, wordY: 908, metaY: 1076, linkY: 1200, meta: 42, tagY: 900 }
    : { iconY: 384, icon: 236, word: 118, wordY: 538, metaY: 694, linkY: 756, meta: 37, tagY: 540 }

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
            stagger={3}
            inDur={20}
            outDur={14}
            style={headline}
          />
        </AbsoluteFill>

        {/* the end card */}
        {t > -1 && (
          <AbsoluteFill style={{ transform: `scale(${cardBreathe})`, opacity: 1 }}>
            <Bloom x={tall ? 540 : 960} y={L.iconY} size={tall ? 900 : 820} strength={0.5 * iconIn} />
            <div
              style={{
                position: 'absolute',
                left: (tall ? 540 : 960) - L.icon / 2,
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
            <div
              style={{
                position: 'absolute',
                left: 0,
                right: 0,
                top: L.metaY,
                textAlign: 'center',
                fontFamily: font.sans,
                fontSize: L.meta,
                fontWeight: 500,
                letterSpacing: '-0.005em',
                lineHeight: 1.35,
                color: color.textDim,
                opacity: metaIn,
                transform: `translateY(${(1 - metaIn) * 14}px)`,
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
                position: 'absolute',
                left: 0,
                right: 0,
                top: L.linkY,
                textAlign: 'center',
                fontFamily: font.sans,
                fontSize: L.meta,
                fontWeight: 600,
                letterSpacing: '-0.005em',
                color: color.gold,
                opacity: linkIn,
                transform: `translateY(${(1 - linkIn) * 14}px)`,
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

