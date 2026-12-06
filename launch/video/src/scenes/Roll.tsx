import React from 'react'
import { AbsoluteFill, Audio, interpolate, Sequence, staticFile, useCurrentFrame } from 'remotion'
import { Backdrop } from '../components/Backdrop'
import { clamp, inOut, rise } from '../lib/ease'
import { useLayout } from '../lib/layout'
import { XFADE } from '../timeline'
import type { SceneProps } from './registry'
import { BEATS } from './Roll-beats'
import { RollCaption } from './Roll-caption'
import { BeatWindow } from './Roll-kit'
import { LifeView, PhoneView } from './Roll-phone'

// 2. Roll call: seven real apps, one caption and one real human action each.
// The slots ride a carousel: on every cut the strip pushes one slot left,
// eased in and out over P frames centred on the cut (the camera easing back
// a little mid-move so both apps are seen side by side), and the caption
// swaps. Podcasts play on a phone, and the life beat puts Health on the phone
// in front of Money and Screen time (Roll-phone).
//
// Paced to be followed (Dec 5 review: "transitions too fast, unclear what's
// happening"): each app keeps its mark (spec.marks.beat, 2.4 s on the film);
// the push takes P = 26 frames (film) / 16 (social); inside its beat each app
// is seen wide first, the action plays at or near real speed and the finished
// state holds ~0.5 s before the strip moves on (Roll-beats).
//
// Readability over beat-snapping: a film cut moves to the score's nearest
// beat only when that is <= SNAP frames away, else it stays on its mark. The
// roll-call section of public/audio/music/film.wav (film-v3-v1) measures
// ~110 BPM by its onsets (spectral flux, fitted over the section's 33 strong
// beats), the first beat ~3.3 frames into the scene: 85, 298 and 445 snap,
// 12, 156, 228 and 372 keep their marks. Re-measure if the score changes.
// The social cut's cuts sit on its marks.

const FILM_GRID = { first: 3.3, period: (60 * 30) / 110 }
const SNAP = 4

const FILM = { winW: 1500, winH: 820, top: 200, capBottom: 160, gap: 200, push: 26, dip: 0.05, capSize: 64, capMax: 1700, capLead: 6, stagger: 1.5, inDur: 12, outDur: 10 }
const TALL = { winW: 960, winH: 1140, top: 440, capBottom: 400, gap: 120, push: 16, dip: 0.04, capSize: 66, capMax: 960, capLead: 4, stagger: 1.1, inDur: 9, outDur: 7 }

const WHOOSH = 'audio/sfx/whoosh_soft.wav' // peak ~4 frames in

/** Scene frames of the cuts: the marks, each moved to the nearest beat if that is within SNAP frames. */
function cutFrames(n: number, lead: number, L: number, grid: { first: number; period: number } | null) {
  return Array.from({ length: n }, (_, i) => {
    const m = lead + i * L
    if (!grid) return m
    const b = grid.first + Math.round((m - grid.first) / grid.period) * grid.period
    return Math.abs(b - m) <= SNAP ? Math.round(b) : m
  })
}

/** Progress through each push, 0..1 per cut, over `dur` frames centred on it. */
const through = (f: number, c: number, dur: number) => interpolate(f, [c - dur / 2, c + dur / 2], [0, 1], clamp)

/** Carousel position at frame f: one slot per cut, eased in and out. */
function strip(f: number, cuts: number[], dur: number) {
  let p = 0
  for (const c of cuts) p += inOut(through(f, c, dur))
  return p
}

/** How far the camera has eased back (0..1): a sine bump over each push. */
function dipAt(f: number, cuts: number[], dur: number) {
  let d = 0
  for (const c of cuts) d += Math.sin(Math.PI * through(f, c, dur))
  return d
}

/** A horizontal-only motion blur for the push (SVG filter, std dev in px). */
const HBlur: React.FC<{ id: string; sd: number }> = ({ id, sd }) => (
  <svg width={0} height={0} style={{ position: 'absolute' }}>
    <filter id={id} x="-10%" y="0%" width="120%" height="100%">
      <feGaussianBlur stdDeviation={`${sd.toFixed(2)} 0`} />
    </filter>
  </svg>
)

export const Roll: React.FC<SceneProps> = ({ spec }) => {
  const f = useCurrentFrame()
  const { tall, W } = useLayout()
  const G = tall ? TALL : FILM
  const lead = spec.marks?.lead ?? (tall ? 6 : 12)
  const L = spec.marks?.beat ?? (tall ? 36 : 72)
  const end = spec.duration - XFADE // the scene's crossfade into the turn starts here
  const n = BEATS.length
  const hits = cutFrames(n, lead, L, tall ? null : FILM_GRID)
  const P = G.push
  const half = P / 2
  // slot i's Sequence starts as its push begins (the first is there from the start)
  const pre = hits.map((h, i) => (i === 0 ? h : Math.ceil(half) + 1))
  const from = hits.map((h, i) => h - pre[i])
  const beats = BEATS.map((fn, i) => {
    const next = i < n - 1 ? hits[i + 1] : end + half
    // `out`: when this slot starts to leave (its successor's push, or the scene's crossfade)
    return fn({ H: pre[i], P, L: next - hits[i], out: next - half - from[i], tall, w: G.winW, h: G.winH })
  })
  const cuts = hits.slice(1)
  const p = strip(f, cuts, P)
  const v = p - strip(f - 1, cuts, P)
  const slot = G.winW + G.gap
  const blur = Math.min(5, (v * slot) / 60)
  const left = (W - G.winW) / 2
  const back = 1 - G.dip * dipAt(f, cuts, P)

  // first window settles in under the crossfade from the opening
  const enter = interpolate(f, [0, 26], [0, 1], { ...clamp, easing: rise })

  return (
    <Backdrop>
      <HBlur id="roll-whip" sd={blur} />
      <AbsoluteFill
        style={{
          filter: blur > 0.3 ? 'url(#roll-whip)' : undefined,
          transform: back < 0.9999 ? `scale(${back})` : undefined,
          transformOrigin: `${W / 2}px ${G.top + G.winH / 2}px`,
        }}
      >
        {beats.map((b, i) => {
          const until = i < n - 1 ? Math.ceil(hits[i + 1] + half) + 1 : spec.duration
          const x = left + (i - p) * slot
          if (f < from[i] || f >= until || x > W + 40 || x + G.winW < -40) return null
          const first = i === 0 ? { transform: `translateY(${(1 - enter) * 26}px) scale(${0.95 + 0.05 * enter})` } : {}
          return (
            <div key={i} style={{ position: 'absolute', left: x, top: G.top, width: G.winW, height: G.winH, ...first }}>
              <Sequence from={from[i]} durationInFrames={until - from[i]} layout="none" name={`roll:${i + 1}`}>
                {b.life ? (
                  <LifeView life={b.life} w={G.winW} h={G.winH} />
                ) : b.phone ? (
                  <PhoneView shot={b.phone} />
                ) : (
                  <BeatWindow shots={b.shots} w={G.winW} h={G.winH} />
                )}
              </Sequence>
            </div>
          )
        })}
      </AbsoluteFill>

      {/* captions: one per beat, arriving with its slot just before the cut, gone before the next one arrives */}
      <AbsoluteFill>
        <div style={{ position: 'absolute', left: 0, right: 0, top: 0, height: G.capBottom, display: 'flex', alignItems: 'flex-end', justifyContent: 'center' }}>
          {beats.map((b, i) => (
            <div key={i} style={{ position: 'absolute', bottom: 0, left: 0, right: 0, display: 'flex', justifyContent: 'center' }}>
              <RollCaption
                text={b.caption}
                at={hits[i] - (i === 0 ? 0 : G.capLead)}
                until={i < n - 1 ? hits[i + 1] - G.capLead + 1 : Infinity}
                phrases={b.phrases && [{ from: 0, at: 0 }, ...b.phrases.map((q) => ({ from: q.from, at: q.at + (i === 0 ? 0 : G.capLead) }))]}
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

      {/* sound: a soft whoosh under each push (peaking on the cut), the clicks, taps and drops of the captured hands */}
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
