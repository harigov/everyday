import { interpolate } from 'remotion'
import { clamp, glide } from './ease'

export type Rect = { x: number; y: number; w: number; h: number }
/** Camera over a captured image: centre (image px) and zoom (1 = fit width). */
export type Cam = { cx: number; cy: number; zoom: number }
/** A keyframe: either an explicit camera, or "frame this rect" with padding. */
export type CamKey = { at: number; ease?: (t: number) => number } & (
  | { cx: number; cy: number; zoom: number }
  | { rect: Rect; pad?: number; maxZoom?: number }
  | { full: true }
)

export function fullCam(imgW: number, imgH: number): Cam {
  return { cx: imgW / 2, cy: imgH / 2, zoom: 1 }
}

/** The camera that frames `rect` inside a viewport of vw x vh. */
export function camFor(rect: Rect, imgW: number, vw: number, vh: number, pad = 1.25, maxZoom = 3): Cam {
  const s0 = vw / imgW
  const zoom = Math.min(vw / (rect.w * pad), vh / (rect.h * pad)) / s0
  return { cx: rect.x + rect.w / 2, cy: rect.y + rect.h / 2, zoom: Math.max(1, Math.min(maxZoom, zoom)) }
}

function resolve(k: CamKey, imgW: number, imgH: number, vw: number, vh: number): Cam {
  if ('full' in k) return fullCam(imgW, imgH)
  if ('rect' in k) return camFor(k.rect, imgW, vw, vh, k.pad ?? 1.25, k.maxZoom ?? 3)
  return { cx: k.cx, cy: k.cy, zoom: k.zoom }
}

/** Camera at `frame` from keyframes (eased between neighbours; zoom in log space). */
export function camAt(frame: number, keys: CamKey[], imgW: number, imgH: number, vw: number, vh: number): Cam {
  if (!keys.length) return fullCam(imgW, imgH)
  const sorted = [...keys].sort((a, b) => a.at - b.at)
  if (frame <= sorted[0].at) return clampCam(resolve(sorted[0], imgW, imgH, vw, vh), imgW, imgH, vw, vh)
  for (let i = 0; i < sorted.length - 1; i++) {
    const a = sorted[i]
    const b = sorted[i + 1]
    if (frame >= a.at && frame <= b.at) {
      const ca = resolve(a, imgW, imgH, vw, vh)
      const cb = resolve(b, imgW, imgH, vw, vh)
      const t = interpolate(frame, [a.at, b.at], [0, 1], { ...clamp, easing: b.ease ?? glide })
      const zoom = Math.exp(Math.log(ca.zoom) + (Math.log(cb.zoom) - Math.log(ca.zoom)) * t)
      return clampCam({ cx: ca.cx + (cb.cx - ca.cx) * t, cy: ca.cy + (cb.cy - ca.cy) * t, zoom }, imgW, imgH, vw, vh)
    }
  }
  return clampCam(resolve(sorted[sorted.length - 1], imgW, imgH, vw, vh), imgW, imgH, vw, vh)
}

/** Keep the image covering the viewport (no empty edges). */
export function clampCam(c0: Cam, imgW: number, imgH: number, vw: number, vh: number): Cam {
  // A viewport taller than the image's aspect (the 9:16 cut) needs a zoom
  // that still covers its height.
  const cover = (vh * imgW) / (vw * imgH)
  const c = { ...c0, zoom: Math.max(c0.zoom, cover, 1) }
  const s = (vw / imgW) * c.zoom
  const halfW = vw / 2 / s
  const halfH = vh / 2 / s
  const cx = imgW <= halfW * 2 ? imgW / 2 : Math.min(imgW - halfW, Math.max(halfW, c.cx))
  const cy = imgH <= halfH * 2 ? imgH / 2 : Math.min(imgH - halfH, Math.max(halfH, c.cy))
  return { cx, cy, zoom: c.zoom }
}

/** CSS transform placing the image for camera `c` in a vw x vh viewport. */
export function camTransform(c: Cam, imgW: number, vw: number, vh: number) {
  const s = (vw / imgW) * c.zoom
  const tx = vw / 2 - c.cx * s
  const ty = vh / 2 - c.cy * s
  return { transform: `translate(${tx}px, ${ty}px) scale(${s})`, transformOrigin: '0 0', scale: s, tx, ty }
}

/** Map an image-px point to viewport px under camera `c`. */
export function mapPoint(p: { x: number; y: number }, c: Cam, imgW: number, vw: number, vh: number) {
  const s = (vw / imgW) * c.zoom
  return { x: vw / 2 + (p.x - c.cx) * s, y: vh / 2 + (p.y - c.cy) * s }
}
