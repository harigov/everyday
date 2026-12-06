// Helpers shared by the Monday and Tuesday scenes (scene-local: nothing here
// changes the shared components).
//
// - retimed(): play a captured frame sequence on an arbitrary film-frame ->
//   captured-frame map (to sync streamed text with the voice, loop a cycle,
//   or speed through a beat), as AppWindow still layers.
// - camPath(): an explicit camera from keyframes, with an optional "dip"
//   (a smooth zoom-out-and-in for long moves) and keys given as a pixel scale.
// - toScreen(): where an image point sits in the frame (for overlays).
// - boxAt(): a window rect that glides or resizes (the tall cut's stacks).
// - Sfx, Underline, Glow: small film graphics.

import React from 'react'
import { Audio, interpolate, Sequence, staticFile } from 'remotion'
import manifest from '../../public/audio/manifest.json'
import type { Source } from '../components/AppWindow'
import { camFor, clampCam, mapPoint, type Cam, type Rect } from '../lib/camera'
import { clamp, glide } from '../lib/ease'
import { color } from '../theme'

export type Layer = { source: Source; from?: number; to?: number; fade?: number }

const pad4 = (i: number) => String(i).padStart(4, '0')

/**
 * Layers that show captured frame `idx(f)` of the sequence in `dir` for film
 * frames [from, to). Runs of the same frame merge into one layer. `fadeIn`
 * dissolves the first frame in over whatever is beneath it.
 */
export function retimed(dir: string, idx: (f: number) => number, from: number, to: number, fadeIn = 0, ext = 'jpg'): Layer[] {
  const out: Layer[] = []
  let cur = -1
  let start = from
  for (let f = from; f <= to; f++) {
    const i = f < to ? Math.max(0, Math.round(idx(f))) : -2
    if (i !== cur) {
      if (cur >= 0) out.push({ source: { still: `${dir}/${pad4(cur)}.${ext}` }, from: start, to: f })
      cur = i
      start = f
    }
  }
  if (fadeIn && out.length) out[0].fade = fadeIn
  return out
}

export const still = (path: string, from: number, to: number, fade = 0): Layer[] => [{ source: { still: path }, from, to, fade: fade || undefined }]

/**
 * Join layer groups in time order. A group whose first layer fades in keeps
 * the previous group's last frame on screen beneath it until the fade is done.
 */
export function join(...groups: Layer[][]): Layer[] {
  const out: Layer[] = []
  for (const g of groups) {
    if (!g.length) continue
    const fade = g[0].fade ?? 0
    if (fade && out.length) {
      const last = out[out.length - 1]
      last.to = Math.max(last.to ?? 0, (g[0].from ?? 0) + fade)
    }
    out.push(...g.map((l) => ({ ...l })))
  }
  return out
}

/** Piecewise-linear map through [x, y] points (clamped at both ends). */
export function pl(x: number, pts: Array<[number, number]>) {
  if (x <= pts[0][0]) return pts[0][1]
  for (let i = 0; i < pts.length - 1; i++) {
    const [x0, y0] = pts[i]
    const [x1, y1] = pts[i + 1]
    if (x <= x1) return y0 + ((y1 - y0) * (x - x0)) / Math.max(1e-6, x1 - x0)
  }
  return pts[pts.length - 1][1]
}

export type Word = { word: string; start: number; end: number }

/** How many of `words` have begun by film frame f, for a clip starting at `at`. */
export function wordsSaid(words: Word[], f: number, at: number, fps = 30, lead = 0.02) {
  const t = (f - at) / fps + lead
  let n = 0
  for (const w of words) if (w.start <= t) n++
  return n
}

/** Film frame (relative to the scene) at which word i of a clip begins / ends. */
export const wordAt = (words: Word[], i: number, at: number, fps = 30) => at + Math.round(words[Math.max(0, Math.min(words.length - 1, i))].start * fps)
export const wordEnd = (words: Word[], i: number, at: number, fps = 30) => at + Math.round(words[Math.max(0, Math.min(words.length - 1, i))].end * fps)

// ------------------------------------------------------------------ camera
export type CK = { at: number; ease?: (t: number) => number; dip?: number } & (
  | { cx: number; cy: number; zoom: number }
  | { cx: number; cy: number; s: number }
  | { rect: Rect; pad?: number; maxZoom?: number }
)

export type Frame = { imgW: number; imgH: number; vw: number; vh: number }

function resolveKey(k: CK, fr: Frame): Cam {
  let c: Cam
  if ('rect' in k) c = camFor(k.rect, fr.imgW, fr.vw, fr.vh, k.pad ?? 1.2, k.maxZoom ?? 4)
  else if ('s' in k) c = { cx: k.cx, cy: k.cy, zoom: (k.s * fr.imgW) / fr.vw }
  else c = { cx: k.cx, cy: k.cy, zoom: k.zoom }
  return clampCam(c, fr.imgW, fr.imgH, fr.vw, fr.vh)
}

/** The camera at frame f: keys eased with `glide` (or their own ease), zoom in log space, optional dip. */
export function camPath(f: number, keys: CK[], fr: Frame): Cam {
  const k = [...keys].sort((a, b) => a.at - b.at)
  if (f <= k[0].at) return resolveKey(k[0], fr)
  for (let i = 0; i < k.length - 1; i++) {
    const a = k[i]
    const b = k[i + 1]
    if (f >= a.at && f <= b.at) {
      const ca = resolveKey(a, fr)
      const cb = resolveKey(b, fr)
      const t = interpolate(f, [a.at, b.at], [0, 1], { ...clamp, easing: b.ease ?? glide })
      const lz = Math.log(ca.zoom) + (Math.log(cb.zoom) - Math.log(ca.zoom)) * t - (b.dip ?? 0) * Math.sin(Math.PI * t)
      return clampCam({ cx: ca.cx + (cb.cx - ca.cx) * t, cy: ca.cy + (cb.cy - ca.cy) * t, zoom: Math.exp(lz) }, fr.imgW, fr.imgH, fr.vw, fr.vh)
    }
  }
  return resolveKey(k[k.length - 1], fr)
}

/** A window's rect in frame px, and keyframes for one that moves or resizes. */
export type Box = { x: number; y: number; w: number; h: number }
export type BoxKey = Box & { at: number; ease?: (t: number) => number }

/** The window rect at frame f: keys eased with `glide` (or their own ease). */
export function boxAt(f: number, keys: BoxKey[]): Box {
  const k = [...keys].sort((a, b) => a.at - b.at)
  const pick = ({ x, y, w, h }: Box): Box => ({ x, y, w, h })
  if (f <= k[0].at) return pick(k[0])
  for (let i = 0; i < k.length - 1; i++) {
    const a = k[i]
    const b = k[i + 1]
    if (f <= b.at) {
      const t = interpolate(f, [a.at, b.at], [0, 1], { ...clamp, easing: b.ease ?? glide })
      return { x: a.x + (b.x - a.x) * t, y: a.y + (b.y - a.y) * t, w: a.w + (b.w - a.w) * t, h: a.h + (b.h - a.h) * t }
    }
  }
  return pick(k[k.length - 1])
}

/** A frame for a camera over a captured image in a window box. */
export const frameOf = (b: Box, img = { imgW: 2880, imgH: 1800 }): Frame => ({ ...img, vw: b.w, vh: b.h })

/** A window placed at (x, y) in the frame, optionally scaled about the frame point (ox, oy). */
export type Placement = { x: number; y: number; sc?: number; ox?: number; oy?: number; tx?: number; ty?: number }

/** Image point -> frame px, for a window placement and camera. */
export function toScreen(p: { x: number; y: number }, cam: Cam, fr: Frame, pl: Placement) {
  const q = mapPoint(p, cam, fr.imgW, fr.vw, fr.vh)
  const X = pl.x + q.x
  const Y = pl.y + q.y
  const sc = pl.sc ?? 1
  const ox = pl.ox ?? pl.x + fr.vw / 2
  const oy = pl.oy ?? pl.y + fr.vh / 2
  return { x: ox + (X - ox) * sc + (pl.tx ?? 0), y: oy + (Y - oy) * sc + (pl.ty ?? 0) }
}

/** Image rect -> frame rect. */
export function rectToScreen(r: Rect, cam: Cam, fr: Frame, pl: Placement) {
  const a = toScreen({ x: r.x, y: r.y }, cam, fr, pl)
  const b = toScreen({ x: r.x + r.w, y: r.y + r.h }, cam, fr, pl)
  return { x: a.x, y: a.y, w: b.x - a.x, h: b.y - a.y }
}

// -------------------------------------------------------------------- sound
type SfxName = keyof typeof manifest.sfx

/** A sound effect at scene frame `at` (whole clip, or `dur` frames with a short fade). */
export const Sfx: React.FC<{ name: SfxName; at: number; volume?: number; dur?: number; fadeOut?: number; rate?: number }> = ({
  name,
  at,
  volume = 0.4,
  dur,
  fadeOut = 6,
  rate = 1,
}) => {
  const s = manifest.sfx[name] as { file: string; duration: number }
  const len = dur ?? Math.ceil((s.duration * 30) / rate) + 2
  return (
    <Sequence from={at} durationInFrames={len} layout="none" name={`sfx:${name}`}>
      <Audio
        src={staticFile(`audio/${s.file}`)}
        playbackRate={rate}
        volume={(f) => volume * (dur ? interpolate(f, [len - fadeOut, len], [1, 0], clamp) : 1)}
      />
    </Sequence>
  )
}

// ------------------------------------------------------------------ graphics

/** A soft gold stroke drawn under a word (frame px), left to right, then held. */
export const Underline: React.FC<{ x: number; y: number; w: number; p: number; o?: number; thick?: number }> = ({ x, y, w, p, o = 1, thick = 4 }) => {
  if (p <= 0 || o <= 0) return null
  return (
    <div
      style={{
        position: 'absolute',
        left: x,
        top: y,
        width: w * p,
        height: thick,
        borderRadius: thick,
        opacity: o,
        background: `linear-gradient(90deg, ${color.gold}, ${color.goldHi})`,
        boxShadow: `0 0 ${thick * 3}px rgba(255,170,70,0.65)`,
      }}
    />
  )
}

/** A soft gold outline glow around a rect (frame px) -- points at a card that just landed. */
export const Glow: React.FC<{ r: { x: number; y: number; w: number; h: number }; o: number; radius?: number; spread?: number }> = ({ r, o, radius = 16, spread = 8 }) => {
  if (o <= 0) return null
  return (
    <div
      style={{
        position: 'absolute',
        left: r.x - spread,
        top: r.y - spread,
        width: r.w + spread * 2,
        height: r.h + spread * 2,
        borderRadius: radius + spread,
        opacity: o,
        border: `2px solid rgba(255,190,100,0.75)`,
        boxShadow: `0 0 28px rgba(255,160,60,0.45), inset 0 0 18px rgba(255,160,60,0.18)`,
      }}
    />
  )
}
