import React from 'react'
import { Audio, Img, interpolate, Sequence, staticFile, useCurrentFrame, useVideoConfig } from 'remotion'
import { Cursor, cursorAt, type CursorKey } from '../components/Cursor'
import { seqIndex, seqSrc, type Seq } from '../components/Frames'
import { clamp, fall, glide, rise } from '../lib/ease'
import type { Rect } from '../lib/camera'
import { color, font, type } from '../theme'

// Helpers for the Thursday scene: a keyframe track, a time map for captured
// sequences, the panel card floating over the desktop, the day label with a
// rolling clock, and SFX one-shots.

type Ease = (t: number) => number

/** Piecewise value over [frame, value] points, eased per segment (held outside). */
export function track(f: number, pts: Array<[number, number]>, ease: Ease = glide) {
  if (f <= pts[0][0]) return pts[0][1]
  for (let i = 0; i < pts.length - 1; i++) {
    const [a, va] = pts[i]
    const [b, vb] = pts[i + 1]
    if (f <= b) return b === a ? vb : va + (vb - va) * ease(Math.min(1, Math.max(0, (f - a) / (b - a))))
  }
  return pts[pts.length - 1][1]
}

/**
 * A time map from film frames to captured frames: knots [film, captured],
 * linear between (1 captured frame per film frame = real time for a 30 fps
 * capture). Two knots on one film frame make a cut -- used to drop the
 * still holds of a capture instead of speeding the whole of it up.
 */
export type Knot = [number, number]
export function warpAt(f: number, knots: Knot[]) {
  if (f <= knots[0][0]) return knots[0][1]
  for (let k = 0; k < knots.length - 1; k++) {
    const [a, ia] = knots[k]
    const [b, ib] = knots[k + 1]
    if (f < b) return ia + ((ib - ia) * (f - a)) / (b - a)
  }
  return knots[knots.length - 1][1]
}
/** The film frame at which captured frame `i` shows (a frame inside a cut maps to the cut). */
export function warpInv(i: number, knots: Knot[]) {
  for (let k = 0; k < knots.length - 1; k++) {
    const [a, ia] = knots[k]
    const [b, ib] = knots[k + 1]
    if (ib > ia && i >= ia && i <= ib) return a + ((i - ia) * (b - a)) / (ib - ia)
  }
  return i < knots[0][1] ? knots[0][0] : knots[knots.length - 1][0]
}

/** A captured cursor track (image px) turned into sparse film keys through a time map. */
export type TrackPt = { i: number; x: number; y: number; down: boolean }
export function cursorKeys(trackPts: TrackPt[], pick: number[], knots: Knot[]): CursorKey[] {
  return pick.map((i) => {
    const p = trackPts[Math.min(trackPts.length - 1, i)]
    const prevDown = i > 0 && trackPts[i - 1]?.down
    return { at: warpInv(i, knots), x: p.x, y: p.y, click: p.down && !prevDown }
  })
}

/**
 * A panel card (transparent PNG still or sequence, image px) placed at
 * (x, y) with scale k (image px -> frame px). Draws an optional pointer
 * (image px keys) and a gold "look here" outline around `mark`.
 */
export const PanelCard: React.FC<{
  still?: string
  seq?: Seq
  frame?: number // with `seq`: show this captured frame (e.g. from a time map) instead of playing it
  imgW: number
  imgH: number
  x: number
  y: number
  k: number
  opacity?: number
  blur?: number
  lift?: number // 0..1 extra shadow as it comes forward
  cardH?: number // height of the card body in image px (for the shadow under it)
  cursor?: CursorKey[]
  cursorOpacity?: number
  cursorScale?: number
  mark?: { rect: Rect; t: number; glow?: number }
}> = ({ still, seq, frame, imgW, imgH, x, y, k, opacity = 1, blur = 0, lift = 0, cardH, cursor, cursorOpacity = 1, cursorScale = 1, mark }) => {
  const f = useCurrentFrame()
  const { fps } = useVideoConfig()
  if (opacity <= 0.001) return null
  const last = seq ? (seq.to ?? seq.frames - 1) : 0
  const src = seq ? seqSrc(seq, frame !== undefined ? Math.max(0, Math.min(last, Math.floor(frame))) : seqIndex(seq, f, fps)) : staticFile(still!)
  const cur = cursor ? cursorAt(f, cursor) : null
  // The capture carries its own soft shadow; add a deeper one under the card
  // body (inset by the 36 px margin the capture leaves) as it lifts.
  const m = 36 * k
  return (
    <div style={{ position: 'absolute', left: x, top: y, width: imgW * k, height: imgH * k, opacity, filter: blur > 0.05 ? `blur(${blur}px)` : undefined }}>
      <div
        style={{
          position: 'absolute',
          left: m,
          top: m,
          right: m,
          height: (cardH ?? imgH - 72) * k,
          borderRadius: 40 * k,
          boxShadow: `0 ${30 + 40 * lift}px ${70 + 60 * lift}px rgba(2,3,20,${0.45 + 0.2 * lift}), 0 0 0 1px rgba(255,255,255,0.06)`,
        }}
      />
      <Img src={src} style={{ position: 'absolute', left: 0, top: 0, width: imgW * k, height: imgH * k }} />
      {mark && mark.t > 0 && <GoldMark rect={mark.rect} k={k} t={mark.t} glow={mark.glow ?? 1} />}
      {cur && cursorOpacity > 0 && (
        <Cursor x={cur.x * k} y={cur.y * k} press={cur.press} ring={cur.ring} scale={cursorScale} opacity={cursorOpacity} />
      )}
    </div>
  )
}

/** A thin gold rounded outline that draws itself around a rect, with a soft glow. */
export const GoldMark: React.FC<{ rect: Rect; k: number; t: number; glow: number }> = ({ rect, k, t, glow }) => {
  const w = rect.w * k
  const h = rect.h * k
  const r = Math.min(26, 30 * k)
  const draw = interpolate(t, [0, 1], [0, 1], { ...clamp, easing: glide })
  const fill = interpolate(t, [0.4, 1], [0, 1], clamp)
  const sw = 2.5
  return (
    <div style={{ position: 'absolute', left: rect.x * k, top: rect.y * k, width: w, height: h }}>
      <div
        style={{
          position: 'absolute',
          inset: 0,
          borderRadius: r,
          background: `rgba(255,179,71,${0.075 * fill})`,
          boxShadow: `0 0 ${34 * glow}px rgba(255,170,70,${0.32 * fill * glow}), inset 0 0 ${20 * glow}px rgba(255,190,90,${0.12 * fill * glow})`,
        }}
      />
      <svg width={w + sw * 2} height={h + sw * 2} style={{ position: 'absolute', left: -sw, top: -sw, overflow: 'visible' }}>
        <rect
          x={sw}
          y={sw}
          width={w}
          height={h}
          rx={r}
          fill="none"
          stroke={color.gold}
          strokeWidth={sw}
          pathLength={1}
          strokeDasharray="1 1"
          strokeDashoffset={1 - draw}
          strokeLinecap="round"
          style={{ filter: `drop-shadow(0 0 6px rgba(255,170,70,${0.7 * glow}))` }}
        />
      </svg>
    </div>
  )
}

/**
 * The gold day label with the time beside it; the digits roll (old up and
 * out, new up from below) when the time changes, like a clock face.
 */
export const DayClock: React.FC<{
  day: string
  times: Array<{ at: number; t: string }>
  at?: number
  until?: number
  style?: React.CSSProperties
}> = ({ day, times, at = 0, until = Infinity, style }) => {
  const f = useCurrentFrame()
  const a = interpolate(f, [at, at + 14], [0, 1], { ...clamp, easing: rise })
  const b = until === Infinity ? 1 : interpolate(f, [until - 10, until], [1, 0], { ...clamp, easing: fall })
  const o = Math.min(a, b)
  if (o <= 0) return null
  // current and previous time strings
  let idx = 0
  for (let i = 0; i < times.length; i++) if (f >= times[i].at) idx = i
  const cur = times[idx].t
  const prev = idx > 0 ? times[idx - 1].t : cur
  const since = f - times[idx].at
  return (
    <div style={{ display: 'flex', alignItems: 'center', gap: 18, opacity: o, fontFamily: font.sans, ...type.eyebrow, ...style }}>
      <span style={{ width: 48 * a, height: 2, background: `linear-gradient(90deg, transparent, ${color.gold})` }} />
      <span style={{ color: color.gold, transform: `translateX(${(1 - a) * -10}px)` }}>{day}</span>
      <span style={{ width: 5, height: 5, borderRadius: 3, background: color.textFaint, opacity: a }} />
      <span style={{ display: 'flex', color: color.text, opacity: 0.86 * a, letterSpacing: '0.12em', fontVariantNumeric: 'tabular-nums' }}>
        {cur.split('').map((ch, i) => {
          const was = prev[i] ?? ch
          if (was === ch || idx === 0) return <span key={i} style={{ display: 'inline-block' }}>{ch}</span>
          const t = interpolate(since, [i * 1.6, i * 1.6 + 11], [0, 1], { ...clamp, easing: rise })
          return (
            <span key={i} style={{ position: 'relative', display: 'inline-block', overflow: 'hidden', height: '1.15em', lineHeight: '1.15em', margin: '-0.075em 0' }}>
              <span style={{ display: 'inline-block', transform: `translateY(${-t * 100}%)`, opacity: 1 - t, filter: `blur(${t * 3}px)` }}>{was}</span>
              <span style={{ position: 'absolute', left: 0, top: 0, transform: `translateY(${(1 - t) * 100}%)`, opacity: t, filter: `blur(${(1 - t) * 3}px)` }}>{ch}</span>
            </span>
          )
        })}
      </span>
    </div>
  )
}

/** One sound at a frame. */
export const Sfx: React.FC<{ id: string; at: number; volume?: number; dur?: number; rate?: number; fadeOut?: number }> = ({ id, at, volume = 0.4, dur = 60, rate = 1, fadeOut = 0 }) => (
  <Sequence from={Math.round(at)} durationInFrames={dur} layout="none" name={`sfx:${id}`}>
    <Audio
      src={staticFile(`audio/sfx/${id}.wav`)}
      playbackRate={rate}
      volume={(fr) => (fadeOut ? volume * interpolate(fr, [dur - fadeOut, dur], [1, 0], clamp) : volume)}
    />
  </Sequence>
)
