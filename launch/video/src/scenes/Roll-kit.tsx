import React from 'react'
import { interpolate, useCurrentFrame } from 'remotion'
import { AppWindow, type Source } from '../components/AppWindow'
import { Cursor } from '../components/Cursor'
import type { Seq } from '../components/Frames'
import { camAt, mapPoint, type CamKey } from '../lib/camera'
import { clamp, fall, rise } from '../lib/ease'
import { win } from '../theme'

// Helpers for the roll call: captured sequences timed by "captured frame c0
// shows at local frame `at`, played at `rate`", a pointer that follows the
// captured cursor track on the same clock (and can fade, which AppWindow's
// built-in pointer cannot), and a window that holds several shots under one
// frame (hard cuts or short dissolves between them).

export type TrackPt = { i: number; x: number; y: number; down: boolean }
export type SeqMeta = { frames: number; fps: number; ext: string; width: number; height: number; cursor?: TrackPt[] }

/** Captured clock: captured frame `c0` shows at local frame `at`, advancing `rate` captured frames per film frame. */
export type Clock = { c0: number; at: number; rate: number }
export const capAt = (k: Clock, f: number) => k.c0 + (f - k.at) * k.rate
export const filmAt = (k: Clock, c: number) => k.at + (c - k.c0) / k.rate

/** An AppWindow layer playing a captured sequence on a clock, visible over [from, to). */
export function seqLayer(
  dir: string,
  meta: SeqMeta,
  k: Clock,
  opts: { from?: number; to?: number; fade?: number; first?: number; last?: number } = {},
): { source: Source; from?: number; to?: number; fade?: number } {
  const from = opts.from ?? 0
  // Frames.seqIndex shows i = seq.from + floor((f - (seq.start + layer.from)) * rate),
  // clamped to [seq.from, seq.to]. Using seq.from = first (the clamp floor), the clock
  // i(f) = c0 + (f - at) * rate holds when seq.start + layer.from = filmAt(k, first).
  const first = Math.max(0, opts.first ?? 0)
  const last = Math.min(meta.frames - 1, opts.last ?? meta.frames - 1)
  const startAbs = filmAt(k, first)
  const seq: Seq = {
    dir,
    frames: meta.frames,
    ext: meta.ext as 'jpg' | 'png',
    fps: 30,
    rate: k.rate,
    from: first,
    to: last,
    start: startAbs - from,
  }
  return { source: { seq }, from, to: opts.to, fade: opts.fade }
}

export const still = (path: string, opts: { from?: number; to?: number; fade?: number } = {}) => ({
  source: { still: path } as Source,
  ...opts,
})

/** Pointer driven by a captured cursor track on a clock. */
export type Pointer = {
  track: TrackPt[]
  clock: Clock
  /** visible over [show[0], show[1]] local frames (with short fades) */
  show: [number, number]
  /** ignore track samples after this captured index (headless teleports the pointer away) */
  cut?: number
}

function trackPos(track: TrackPt[], c: number) {
  const n = track.length
  const cc = Math.max(0, Math.min(n - 1, c))
  const a = Math.floor(cc)
  const b = Math.min(n - 1, a + 1)
  const t = cc - a
  return { x: track[a].x + (track[b].x - track[a].x) * t, y: track[a].y + (track[b].y - track[a].y) * t }
}

/** Down ranges [first, last] in captured indices. */
function downRanges(track: TrackPt[]) {
  const out: Array<[number, number]> = []
  let s = -1
  track.forEach((p, i) => {
    if (p.down && s < 0) s = i
    if (!p.down && s >= 0) {
      out.push([s, i - 1])
      s = -1
    }
  })
  if (s >= 0) out.push([s, track.length - 1])
  return out
}

export function pointerState(p: Pointer, f: number) {
  const c = Math.min(capAt(p.clock, f), p.cut ?? Infinity)
  const pos = trackPos(p.track, c)
  let press = 0
  let ring = 0
  for (const [a, b] of downRanges(p.track)) {
    const fs = filmAt(p.clock, a)
    const fe = filmAt(p.clock, b + 1)
    // press: ramps in over 3 frames before the press, out over 3 after release
    const pin = interpolate(f, [fs - 3, fs], [0, 1], clamp)
    const pout = interpolate(f, [fe, fe + 3], [1, 0], clamp)
    press = Math.max(press, Math.min(pin, pout))
    if (f >= fs && f <= fs + 16) ring = Math.max(ring, (f - fs) / 16)
  }
  const o = Math.min(
    interpolate(f, [p.show[0], p.show[0] + 5], [0, 1], { ...clamp, easing: rise }),
    interpolate(f, [p.show[1] - 6, p.show[1]], [1, 0], { ...clamp, easing: fall }),
  )
  return { ...pos, press, ring, opacity: o }
}

/** Film frames (local) where the track presses down. */
export const pressFrames = (p: { track: TrackPt[]; clock: Clock }) => downRanges(p.track).map(([a]) => filmAt(p.clock, a))

export type Shot = {
  layers: Array<{ source: Source; from?: number; to?: number; fade?: number }>
  imgW: number
  imgH: number
  cam: CamKey[]
  pointer?: Pointer
  /** visible over [range[0], range[1]) local frames; `dissolve` frames of crossfade at the start (0 = hard cut) */
  range?: [number, number]
  dissolve?: number
}

const PointerOverlay: React.FC<{ p: Pointer; cam: CamKey[]; imgW: number; imgH: number; w: number; h: number }> = ({ p, cam, imgW, imgH, w, h }) => {
  const f = useCurrentFrame()
  const st = pointerState(p, f)
  if (st.opacity <= 0.001) return null
  const c = camAt(f, cam, imgW, imgH, w, h)
  const s = (w / imgW) * c.zoom
  const pt = mapPoint(st, c, imgW, w, h)
  const scale = Math.max(0.9, Math.min(1.5, s * 1.25))
  return <Cursor x={pt.x} y={pt.y} press={st.press} ring={st.ring} scale={scale} opacity={st.opacity} />
}

/** One captured shot (no chrome: the BeatWindow draws the frame). */
export const ShotView: React.FC<{ shot: Shot; w: number; h: number; radius: number }> = ({ shot, w, h, radius }) => (
  <AppWindow layers={shot.layers} imgW={shot.imgW} imgH={shot.imgH} w={w} h={h} cam={shot.cam} chrome={false} radius={radius} style={{ position: 'absolute', left: 0, top: 0 }}>
    {shot.pointer && <PointerOverlay p={shot.pointer} cam={shot.cam} imgW={shot.imgW} imgH={shot.imgH} w={w} h={h} />}
  </AppWindow>
)

/** The floating window for one beat: soft shadow + hairline, and its shots stacked in time. */
export const BeatWindow: React.FC<{ shots: Shot[]; w: number; h: number; radius?: number }> = ({ shots, w, h, radius = win.radius }) => {
  const f = useCurrentFrame()
  return (
    <div
      style={{
        position: 'relative',
        width: w,
        height: h,
        borderRadius: radius,
        overflow: 'hidden',
        background: '#0b0d2a',
        boxShadow:
          '0 50px 120px rgba(0,0,0,0.55), 0 18px 40px rgba(0,0,0,0.35), 0 0 0 1px rgba(255,255,255,0.10), inset 0 1px 0 rgba(255,255,255,0.10)',
      }}
    >
      {shots.map((s, i) => {
        const [a, b] = s.range ?? [-Infinity, Infinity]
        const d = s.dissolve ?? 0
        // keep the previous shot under the next one through its dissolve
        const next = shots[i + 1]
        const holdTo = next ? (next.range?.[0] ?? b) + (next.dissolve ?? 0) : b
        if (f < a || f >= Math.max(b, holdTo)) return null
        const o = d > 0 ? interpolate(f, [a, a + d], [0, 1], clamp) : 1
        return (
          <div key={i} style={{ position: 'absolute', inset: 0, opacity: o }}>
            <ShotView shot={s} w={w} h={h} radius={radius} />
          </div>
        )
      })}
      {/* glass hairline on top of the capture */}
      <div style={{ position: 'absolute', inset: 0, borderRadius: radius, boxShadow: 'inset 0 0 0 1px rgba(255,255,255,0.08)', pointerEvents: 'none' }} />
    </div>
  )
}
