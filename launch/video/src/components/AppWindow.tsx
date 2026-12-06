import React from 'react'
import { Img, staticFile, useCurrentFrame, useVideoConfig } from 'remotion'
import { camAt, camTransform, mapPoint, type CamKey } from '../lib/camera'
import { win } from '../theme'
import { cursorAt, Cursor, type CursorKey } from './Cursor'
import { seqIndex, seqSrc, type Seq } from './Frames'

export type Source = { still: string } | { seq: Seq }

/**
 * The app, as a floating window: a captured still or frame sequence (2880x1800
 * by default) inside a rounded, softly shadowed frame, with a camera that can
 * glide and push in over the capture, and an optional pointer whose track is
 * in IMAGE px (it follows the camera).
 *
 * Several sources can be listed in `layers` with their own [from, to) film
 * frames and a crossfade -- e.g. a still, then an action sequence, then the
 * after-still -- all under one continuous camera.
 */
export const AppWindow: React.FC<{
  layers: Array<{ source: Source; from?: number; to?: number; fade?: number }>
  imgW?: number
  imgH?: number
  w?: number
  h?: number
  cam?: CamKey[]
  cursor?: CursorKey[]
  chrome?: boolean
  radius?: number
  style?: React.CSSProperties
  children?: React.ReactNode // overlay in viewport px (absolute)
}> = ({ layers, imgW = 2880, imgH = 1800, w = win.w, h = win.h, cam = [], cursor, chrome = true, radius = win.radius, style, children }) => {
  const f = useCurrentFrame()
  const { fps } = useVideoConfig()
  const c = camAt(f, cam, imgW, imgH, w, h)
  const t = camTransform(c, imgW, w, h)
  const cur = cursor ? cursorAt(f, cursor) : null
  const curP = cur ? mapPoint(cur, c, imgW, w, h) : null

  return (
    <div
      style={{
        position: 'relative',
        width: w,
        height: h,
        borderRadius: radius,
        overflow: 'hidden',
        background: '#0b0d2a',
        boxShadow: chrome
          ? '0 50px 120px rgba(0,0,0,0.55), 0 18px 40px rgba(0,0,0,0.35), 0 0 0 1px rgba(255,255,255,0.10), inset 0 1px 0 rgba(255,255,255,0.10)'
          : undefined,
        ...style,
      }}
    >
      {layers.map((l, idx) => {
        const from = l.from ?? 0
        const to = l.to ?? Infinity
        const fade = l.fade ?? 0
        if (f < from - 0 || f >= to + fade) return null
        let o = 1
        if (fade > 0 && idx > 0) o = Math.min(1, (f - from) / fade)
        if (fade > 0 && f >= to) o = Math.max(0, 1 - (f - to) / fade)
        const src =
          'still' in l.source ? staticFile(l.source.still) : seqSrc(l.source.seq, seqIndex({ ...l.source.seq, start: (l.source.seq.start ?? 0) + from }, f, fps))
        return (
          <Img
            key={idx}
            src={src}
            style={{ position: 'absolute', left: 0, top: 0, width: imgW, height: imgH, transform: t.transform, transformOrigin: '0 0', opacity: o }}
          />
        )
      })}
      {curP && cur && <Cursor x={curP.x} y={curP.y} press={cur.press} ring={cur.ring} scale={Math.min(1.6, Math.max(1, c.zoom * 0.9))} />}
      {children}
    </div>
  )
}
