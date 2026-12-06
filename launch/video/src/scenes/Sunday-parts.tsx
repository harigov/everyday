// Helpers for the Sunday scene: a window frame that can hold captures of
// different sizes (each with its own camera) under one shadow, a feathered
// "read-along" spotlight, and a soft ring for the block landing.
//
// (AppWindow gives every layer the same imgW/imgH and one camera; this scene
// moves from 2880-wide brief captures to 3840x2160 calendar frames inside one
// window, so it composes the same pieces from lib/camera itself.)

import React from 'react'
import { Img, interpolate, staticFile } from 'remotion'
import { camAt, camTransform, clampCam, mapPoint, type Cam, type CamKey, type Rect } from '../lib/camera'
import { clamp, glide } from '../lib/ease'
import { win } from '../theme'

/** The window's frame: rounded, softly shadowed, clips its children. */
export const Frame: React.FC<{ w: number; h: number; style?: React.CSSProperties; children?: React.ReactNode }> = ({ w, h, style, children }) => (
  <div
    style={{
      position: 'absolute',
      width: w,
      height: h,
      borderRadius: win.radius,
      overflow: 'hidden',
      background: '#0b0d2a',
      boxShadow:
        '0 50px 120px rgba(0,0,0,0.55), 0 18px 40px rgba(0,0,0,0.35), 0 0 0 1px rgba(255,255,255,0.10), inset 0 1px 0 rgba(255,255,255,0.10)',
      ...style,
    }}
  >
    {children}
  </div>
)

/** A camera over one capture, resolved for this frame. */
export type View = { cam: Cam; imgW: number; imgH: number; vw: number; vh: number }
export const viewAt = (f: number, keys: CamKey[], imgW: number, imgH: number, vw: number, vh: number): View => ({
  cam: camAt(f, keys, imgW, imgH, vw, vh),
  imgW,
  imgH,
  vw,
  vh,
})

/** A long move between the keys at `from` and `to` that pulls back as it travels. */
export type Arc = { from: number; to: number; dip: number }

/**
 * The camera from keyframes, except inside an arc: there the centre glides,
 * the zoom eases in log space and dips by `dip` (log units) mid-way, so a
 * long pan reads as one calm arc and its fastest frames move less on screen
 * than a straight glide at full zoom. Endpoints are clamped before blending.
 */
export function viewWithArcs(f: number, keys: CamKey[], arcs: Arc[], imgW: number, imgH: number, vw: number, vh: number): View {
  const arc = arcs.find((x) => f > x.from && f < x.to)
  if (!arc) return viewAt(f, keys, imgW, imgH, vw, vh)
  const { from: t0, to: t1, dip } = arc
  const a = camAt(t0, keys, imgW, imgH, vw, vh)
  const b = camAt(t1, keys, imgW, imgH, vw, vh)
  const e = interpolate(f, [t0, t1], [0, 1], { ...clamp, easing: glide })
  const lz = Math.log(a.zoom) + (Math.log(b.zoom) - Math.log(a.zoom)) * e - dip * Math.sin(Math.PI * e)
  const cam = clampCam({ cx: a.cx + (b.cx - a.cx) * e, cy: a.cy + (b.cy - a.cy) * e, zoom: Math.exp(lz) }, imgW, imgH, vw, vh)
  return { cam, imgW, imgH, vw, vh }
}

/** One capture placed under a camera. `src` is a path under public/. */
export const Shot: React.FC<{ src: string; view: View; opacity?: number }> = ({ src, view, opacity = 1 }) => {
  if (opacity <= 0) return null
  const t = camTransform(view.cam, view.imgW, view.vw, view.vh)
  return (
    <Img
      src={staticFile(src)}
      style={{ position: 'absolute', left: 0, top: 0, width: view.imgW, height: view.imgH, transform: t.transform, transformOrigin: '0 0', opacity }}
    />
  )
}

/** An image-px rect in viewport px under a view. */
export function toViewport(r: Rect, v: View): Rect {
  const a = mapPoint({ x: r.x, y: r.y }, v.cam, v.imgW, v.vw, v.vh)
  const b = mapPoint({ x: r.x + r.w, y: r.y + r.h }, v.cam, v.imgW, v.vw, v.vh)
  return { x: a.x, y: a.y, w: b.x - a.x, h: b.y - a.y }
}

export type Hole = Rect & { a: number }

/**
 * Dims the window except a few feathered holes (viewport px), so the line
 * being spoken reads while the rest of the real page stays in view.
 */
export const Spotlight: React.FC<{ id: string; w: number; h: number; holes: Hole[]; dim: number; feather?: number; radius?: number }> = ({
  id,
  w,
  h,
  holes,
  dim,
  feather = 9,
  radius = 12,
}) => {
  if (dim <= 0.001) return null
  return (
    <svg width={w} height={h} style={{ position: 'absolute', left: 0, top: 0, pointerEvents: 'none' }}>
      <defs>
        <filter id={`${id}-blur`} filterUnits="userSpaceOnUse" x={-50} y={-50} width={w + 100} height={h + 100}>
          <feGaussianBlur stdDeviation={feather} />
        </filter>
        <mask id={`${id}-mask`} maskUnits="userSpaceOnUse" x={0} y={0} width={w} height={h}>
          <rect x={0} y={0} width={w} height={h} fill="white" />
          <g filter={`url(#${id}-blur)`}>
            {holes
              .filter((o) => o.a > 0.001)
              .map((o, i) => (
                <rect key={i} x={o.x} y={o.y} width={Math.max(0, o.w)} height={Math.max(0, o.h)} rx={radius} fill="black" fillOpacity={o.a} />
              ))}
          </g>
        </mask>
      </defs>
      <rect x={0} y={0} width={w} height={h} fill="rgb(6, 7, 30)" fillOpacity={dim} mask={`url(#${id}-mask)`} />
    </svg>
  )
}

/** A soft gold ring that blooms around a rect (viewport px) and fades. t: 0..1. */
export const Bloom: React.FC<{ r: Rect; t: number; radius?: number }> = ({ r, t, radius = 10 }) => {
  if (t <= 0 || t >= 1) return null
  const grow = 4 + t * 16
  const o = t < 0.18 ? t / 0.18 : 1 - (t - 0.18) / 0.82
  return (
    <div
      style={{
        position: 'absolute',
        left: r.x - grow,
        top: r.y - grow,
        width: r.w + grow * 2,
        height: r.h + grow * 2,
        borderRadius: radius + grow,
        border: `2px solid rgba(255, 196, 120, ${0.85 * o})`,
        boxShadow: `0 0 ${18 + t * 30}px rgba(255, 170, 80, ${0.45 * o}), inset 0 0 ${14 + t * 20}px rgba(255, 170, 80, ${0.22 * o})`,
        pointerEvents: 'none',
      }}
    />
  )
}

/** A soft, steady gold outline around a rect (viewport px): "here". o: 0..1. */
export const Halo: React.FC<{ r: Rect; o: number; radius?: number }> = ({ r, o, radius = 10 }) => {
  if (o <= 0.001) return null
  return (
    <div
      style={{
        position: 'absolute',
        left: r.x,
        top: r.y,
        width: r.w,
        height: r.h,
        borderRadius: radius,
        border: `2px solid rgba(255, 196, 120, ${0.75 * o})`,
        background: `rgba(255, 190, 110, ${0.07 * o})`,
        boxShadow: `0 0 18px rgba(255, 170, 80, ${0.32 * o}), inset 0 0 12px rgba(255, 170, 80, ${0.12 * o})`,
        pointerEvents: 'none',
      }}
    />
  )
}
