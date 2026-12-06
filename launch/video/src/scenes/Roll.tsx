import React from 'react'
import { AbsoluteFill, Audio, interpolate, Sequence, staticFile, useCurrentFrame } from 'remotion'
import { Backdrop } from '../components/Backdrop'
import { clamp, inOut, rise } from '../lib/ease'
import { useLayout } from '../lib/layout'
import { win } from '../theme'
import { XFADE } from '../timeline'
import type { SceneProps } from './registry'
import { BEATS, type Beat } from './Roll-beats'
import { RollCaption } from './Roll-caption'
import { BeatWindow, ShotView } from './Roll-kit'

// 2. Roll call: seven real apps, one caption and one real human action each,
// on the music's pulse. The windows ride a carousel: on every cut the strip
// pushes one slot left, eased in and out and centred on the cut, and the
// caption swaps.
//
// Paced for reading (Dec 5): each app has its beat (spec.marks.beat), and
// inside it the window arrives, the action plays at or near real speed and
// the finished state holds ~0.5 s before the strip moves on (Roll-beats).
//
// Film cuts sit on the score's beat grid. The roll-call section of
// public/audio/music/film.wav (film-final2-v0) measures 106.75 BPM by its
// onsets, the first beat 2.1 frames into the scene: the first cut is the beat
// nearest the lead and the rest follow every round(beat / period) beats (4 =
// 67.4 frames against the 66-frame mark). Re-measure if the score is
// regenerated.
// The social track's roll call measures 75 BPM (24-frame beats), which
// 33-frame apps can't follow, so social cuts sit on the marks.

const FILM_GRID = { first: 2.1, period: (60 * 30) / 106.75 } // measured on film-final2-v0 (spectral-flux onsets)

const FILM = { winW: 1500, winH: 820, top: 200, capBottom: 160, gap: 270, slide: 18, capSize: 64, capMax: 1700, stagger: 1.8, inDur: 13, outDur: 8 }
const TALL = { winW: 960, winH: 1140, top: 440, capBottom: 400, gap: 120, slide: 12, capSize: 66, capMax: 960, stagger: 1.3, inDur: 10, outDur: 6 }

const WHOOSH = 'audio/sfx/whoosh_soft.wav' // peak ~4 frames in

/** Scene frames of the seven cuts: on the marks, or snapped to a beat grid (keeping whole beats per app). */
function cutFrames(n: number, lead: number, L: number, end: number, grid: { first: number; period: number } | null) {
  const marks = Array.from({ length: n }, (_, i) => lead + i * L)
  if (!grid) return marks
  const per = Math.max(1, Math.round(L / grid.period))
  const t0 = grid.first + Math.round((lead - grid.first) / grid.period) * grid.period
  const hits = marks.map((_, i) => Math.round(t0 + i * per * grid.period))
  // the last app still needs (nearly) a whole beat before the scene's crossfade
  return hits[n - 1] + L - 4 <= end ? hits : marks
}

/** Carousel position at frame f: one slot per cut, eased in and out over `dur` centred on each cut. */
function strip(f: number, cuts: number[], dur: number) {
  let p = 0
  for (const c of cuts) p += interpolate(f, [c - dur / 2, c + dur / 2], [0, 1], { ...clamp, easing: inOut })
  return p
}

/** A horizontal-only motion blur for the push (SVG filter, std dev in px). */
const HBlur: React.FC<{ id: string; sd: number }> = ({ id, sd }) => (
  <svg width={0} height={0} style={{ position: 'absolute' }}>
    <filter id={id} x="-10%" y="0%" width="120%" height="100%">
      <feGaussianBlur stdDeviation={`${sd.toFixed(2)} 0`} />
    </filter>
  </svg>
)

/** The tall cut's life beat: three cards settling into the slot one by one. */
const Stack: React.FC<{ beat: Beat; w: number; h: number }> = ({ beat, w, h }) => {
  const f = useCurrentFrame()
  const items = beat.stack ?? []
  const gap = 30
  const ch = (h - gap * (items.length - 1)) / items.length
  return (
    <div style={{ position: 'relative', width: w, height: h }}>
      {items.map((it, k) => {
        const t = k === 0 ? 1 : interpolate(f, [it.at, it.at + 12], [0, 1], { ...clamp, easing: rise })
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
              transform: `translateY(${(1 - t) * 48}px) scale(${0.97 + 0.03 * t})`,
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
  const L = spec.marks?.beat ?? (tall ? 33 : 66)
  const end = spec.duration - XFADE // the scene's crossfade into the turn starts here
  const n = BEATS.length
  const hits = cutFrames(n, lead, L, end, tall ? null : FILM_GRID)
  const half = G.slide / 2
  // window i's Sequence starts as its push begins (the first is there from the start)
  const pre = hits.map((h, i) => (i === 0 ? h : Math.ceil(half) + 1))
  const from = hits.map((h, i) => h - pre[i])
  const beats = BEATS.map((fn, i) => {
    const next = i < n - 1 ? hits[i + 1] : end + half
    // `out`: when this window starts to leave (its successor's push, or the scene's crossfade)
    return fn({ H: pre[i], L: next - hits[i], out: next - half - from[i], tall })
  })
  const cuts = hits.slice(1)
  const p = strip(f, cuts, G.slide)
  const v = p - strip(f - 1, cuts, G.slide)
  const slot = G.winW + G.gap
  const blur = Math.min(6, (v * slot) / 60)
  const left = (W - G.winW) / 2

  // first window settles in under the crossfade from the opening
  const enter = interpolate(f, [0, 26], [0, 1], { ...clamp, easing: rise })

  return (
    <Backdrop>
      <HBlur id="roll-whip" sd={blur} />
      <AbsoluteFill style={{ filter: blur > 0.3 ? 'url(#roll-whip)' : undefined }}>
        {beats.map((b, i) => {
          const until = i < n - 1 ? Math.ceil(hits[i + 1] + half) + 1 : spec.duration
          const x = left + (i - p) * slot
          if (f < from[i] || f >= until || x > W + 40 || x + G.winW < -40) return null
          const first = i === 0 ? { transform: `translateY(${(1 - enter) * 26}px) scale(${0.95 + 0.05 * enter})` } : {}
          return (
            <div key={i} style={{ position: 'absolute', left: x, top: G.top, width: G.winW, height: G.winH, ...first }}>
              <Sequence from={from[i]} durationInFrames={until - from[i]} layout="none" name={`roll:${i + 1}`}>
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
                until={i < n - 1 ? hits[i + 1] + 1 : Infinity}
                phrases={b.phrases}
                stagger={G.stagger}
                inDur={G.inDur}
                outDur={G.outDur}
                size={G.capSize}
                maxWidth={G.capMax}
              />
            </div>
          ))}
        </div>
      </AbsoluteFill>

      {/* sound: a soft whoosh under each push (peaking on the cut), the clicks and drops of the captured hands */}
      {cuts.map((c, i) => (
        <Sequence key={`w${i}`} from={Math.max(0, c - 4)} durationInFrames={24} layout="none">
          <Audio src={staticFile(WHOOSH)} volume={tall ? 0.14 : 0.18} />
        </Sequence>
      ))}
      {beats.flatMap((b, i) =>
        b.sfx.map((s, j) => (
          <Sequence key={`s${i}-${j}`} from={Math.max(0, Math.round(from[i] + s.at))} durationInFrames={20} layout="none">
            <Audio src={staticFile(s.file)} volume={s.vol} />
          </Sequence>
        )),
      )}
    </Backdrop>
  )
}
