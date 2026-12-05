import React from 'react'
import { AbsoluteFill, Audio, interpolate, Sequence, staticFile, useCurrentFrame } from 'remotion'
import { Backdrop } from '../components/Backdrop'
import { clamp, rise } from '../lib/ease'
import { useLayout } from '../lib/layout'
import { win } from '../theme'
import type { SceneProps } from './registry'
import { BEATS, type Beat } from './Roll-beats'
import { RollCaption } from './Roll-caption'
import { BeatWindow, ShotView } from './Roll-kit'

// 2. Roll call: seven real apps, one caption and one real human action each,
// on the music's pulse. The windows ride a carousel: on every cut the strip
// whips one slot left (fast out, long settle) and the caption swaps.
//
// Film: the score's beat grid starts with the scene (100 BPM = 18 frames) and
// the 12-frame lead sits off it, so each cut lands on the next beat (lead + 6
// + i*54); each beat keeps its 54 frames. Social: cuts on the marks.

const FILM = { winW: 1500, winH: 820, top: 200, capBottom: 160, gap: 270, slide: 14, capSize: 64, capMax: 1700, stagger: 1.8, inDur: 13 }
const TALL = { winW: 960, winH: 1140, top: 440, capBottom: 400, gap: 120, slide: 10, capSize: 66, capMax: 960, stagger: 1.1, inDur: 9 }

const WHOOSH = 'audio/sfx/whoosh_soft.wav' // peak ~4 frames in

/** Carousel position at frame f: one slot per cut, eased with `rise`. */
function strip(f: number, starts: number[], dur: number) {
  let p = 0
  for (const s of starts) p += interpolate(f, [s, s + dur], [0, 1], { ...clamp, easing: rise })
  return p
}

/** A horizontal-only motion blur for the whip (SVG filter, std dev in px). */
const HBlur: React.FC<{ id: string; sd: number }> = ({ id, sd }) => (
  <svg width={0} height={0} style={{ position: 'absolute' }}>
    <filter id={id} x="-10%" y="0%" width="120%" height="100%">
      <feGaussianBlur stdDeviation={`${sd.toFixed(2)} 0`} />
    </filter>
  </svg>
)

/** The tall cut's life beat: three cards dropping into the slot one by one. */
const Stack: React.FC<{ beat: Beat; w: number; h: number }> = ({ beat, w, h }) => {
  const f = useCurrentFrame()
  const items = beat.stack ?? []
  const gap = 30
  const ch = (h - gap * (items.length - 1)) / items.length
  return (
    <div style={{ position: 'relative', width: w, height: h }}>
      {items.map((it, k) => {
        const t = k === 0 ? 1 : interpolate(f, [it.at, it.at + 9], [0, 1], { ...clamp, easing: rise })
        if (t <= 0) return null
        return (
          <div
            key={k}
            style={{
              position: 'absolute',
              left: 0,
              top: k * (ch + gap),
              width: w,
              height: ch,
              borderRadius: win.radius,
              overflow: 'hidden',
              opacity: t,
              transform: `translateY(${(1 - t) * 60}px) scale(${0.96 + 0.04 * t})`,
              background: '#0b0d2a',
              boxShadow: '0 40px 90px rgba(0,0,0,0.5), 0 14px 30px rgba(0,0,0,0.3), 0 0 0 1px rgba(255,255,255,0.10), inset 0 1px 0 rgba(255,255,255,0.10)',
            }}
          >
            <ShotView shot={it.shot} w={w} h={ch} radius={win.radius} />
          </div>
        )
      })}
    </div>
  )
}

export const Roll: React.FC<SceneProps> = ({ spec }) => {
  const f = useCurrentFrame()
  const { tall, W } = useLayout()
  const G = tall ? TALL : FILM
  const lead = spec.marks?.lead ?? (tall ? 6 : 12)
  const L = spec.marks?.beat ?? (tall ? 27 : 54)
  const P = L / 3
  const phase = tall ? 0 : (P - (lead % P)) % P
  const hits = BEATS.map((_, i) => lead + phase + i * L)
  // window i's Sequence starts `pre` frames before its hit (the first is there from the start)
  const pre = hits.map((h, i) => (i === 0 ? h : 2))
  const beats = BEATS.map((fn, i) => fn({ H: pre[i], L, tall }))
  const slideStarts = hits.slice(1).map((h) => h - 1)
  const p = strip(f, slideStarts, G.slide)
  const v = p - strip(f - 1, slideStarts, G.slide)
  const slot = G.winW + G.gap
  const blur = Math.min(9, (v * slot) / 50)
  const left = (W - G.winW) / 2

  // first window settles in under the crossfade from the opening
  const enter = interpolate(f, [0, 26], [0, 1], { ...clamp, easing: rise })

  return (
    <Backdrop>
      <HBlur id="roll-whip" sd={blur} />
      <AbsoluteFill style={{ filter: blur > 0.3 ? 'url(#roll-whip)' : undefined }}>
        {beats.map((b, i) => {
          const from = hits[i] - pre[i]
          const until = i < beats.length - 1 ? hits[i + 1] - 1 + G.slide + 1 : spec.duration
          const x = left + (i - p) * slot
          if (f < from || f >= until || x > W + 40 || x + G.winW < -40) return null
          const first = i === 0 ? { transform: `translateY(${(1 - enter) * 26}px) scale(${0.95 + 0.05 * enter})` } : {}
          return (
            <div key={i} style={{ position: 'absolute', left: x, top: G.top, width: G.winW, height: G.winH, ...first }}>
              <Sequence from={from} durationInFrames={until - from} layout="none" name={`roll:${i + 1}`}>
                {b.stack ? <Stack beat={b} w={G.winW} h={G.winH} /> : <BeatWindow shots={b.shots} w={G.winW} h={G.winH} />}
              </Sequence>
            </div>
          )
        })}
      </AbsoluteFill>

      {/* captions: one per beat, swapped on the cut */}
      <AbsoluteFill>
        <div style={{ position: 'absolute', left: 0, right: 0, top: 0, height: G.capBottom, display: 'flex', alignItems: 'flex-end', justifyContent: 'center' }}>
          {beats.map((b, i) => (
            <div key={i} style={{ position: 'absolute', bottom: 0, left: 0, right: 0, display: 'flex', justifyContent: 'center' }}>
              <RollCaption
                text={b.caption}
                at={hits[i]}
                until={i < beats.length - 1 ? hits[i + 1] + 1 : Infinity}
                phrases={b.phrases}
                stagger={G.stagger}
                inDur={G.inDur}
                outDur={tall ? 6 : 8}
                size={G.capSize}
                maxWidth={G.capMax}
              />
            </div>
          ))}
        </div>
      </AbsoluteFill>

      {/* sound: a soft whoosh under each whip, the clicks and drops of the captured hands */}
      {slideStarts.map((s, i) => (
        <Sequence key={`w${i}`} from={Math.max(0, s - 3)} durationInFrames={24} layout="none">
          <Audio src={staticFile(WHOOSH)} volume={tall ? 0.16 : 0.2} />
        </Sequence>
      ))}
      {beats.flatMap((b, i) =>
        b.sfx.map((s, j) => (
          <Sequence key={`s${i}-${j}`} from={Math.max(0, Math.round(hits[i] - pre[i] + s.at))} durationInFrames={20} layout="none">
            <Audio src={staticFile(s.file)} volume={s.vol} />
          </Sequence>
        )),
      )}
    </Backdrop>
  )
}
