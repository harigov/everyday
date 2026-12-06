import React from 'react'
import { interpolate } from 'remotion'
import { clamp, rise } from '../lib/ease'

/**
 * A macOS-style arrow pointer with a soft click ring. Position in the
 * parent's px. `press` 0..1 shrinks it slightly; `ring` 0..1 plays the ripple.
 */
export const Cursor: React.FC<{ x: number; y: number; press?: number; ring?: number; scale?: number; opacity?: number }> = ({
  x,
  y,
  press = 0,
  ring = 0,
  scale = 1,
  opacity = 1,
}) => {
  const s = scale * (1 - press * 0.12)
  return (
    <div style={{ position: 'absolute', left: x, top: y, width: 0, height: 0, opacity, pointerEvents: 'none' }}>
      {ring > 0 && ring < 1 && (
        <div
          style={{
            position: 'absolute',
            left: -34 * scale,
            top: -34 * scale,
            width: 68 * scale,
            height: 68 * scale,
            borderRadius: '50%',
            border: `${3 * scale}px solid rgba(255,255,255,${0.55 * (1 - ring)})`,
            transform: `scale(${0.4 + ring * 0.9})`,
            boxShadow: `0 0 ${24 * scale}px rgba(255,180,90,${0.35 * (1 - ring)})`,
          }}
        />
      )}
      <svg
        width={34 * s}
        height={34 * s}
        viewBox="0 0 28 28"
        style={{ position: 'absolute', left: -6 * s, top: -3 * s, filter: 'drop-shadow(0 3px 6px rgba(0,0,0,0.45))' }}
      >
        <path d="M6 3 L6 23 L11 18.5 L14.5 26 L18 24.5 L14.6 17.2 L21.5 17.2 Z" fill="#111" stroke="#fff" strokeWidth="1.8" strokeLinejoin="round" />
      </svg>
    </div>
  )
}

export type CursorKey = { at: number; x: number; y: number; click?: boolean }

/** Cursor state at frame f from keyframes (glides between, clicks at keys with click). */
export function cursorAt(f: number, keys: CursorKey[]) {
  if (!keys.length) return null
  const k = [...keys].sort((a, b) => a.at - b.at)
  let x = k[0].x
  let y = k[0].y
  for (let i = 0; i < k.length - 1; i++) {
    if (f >= k[i].at && f <= k[i + 1].at) {
      const t = interpolate(f, [k[i].at, k[i + 1].at], [0, 1], { ...clamp, easing: rise })
      x = k[i].x + (k[i + 1].x - k[i].x) * t
      y = k[i].y + (k[i + 1].y - k[i].y) * t
    }
  }
  if (f > k[k.length - 1].at) {
    x = k[k.length - 1].x
    y = k[k.length - 1].y
  }
  let press = 0
  let ring = 0
  for (const c of k) {
    if (!c.click) continue
    const d = f - c.at
    if (d >= -3 && d <= 4) press = Math.max(press, 1 - Math.abs(d) / 4)
    if (d >= 0 && d <= 16) ring = Math.max(ring, d / 16)
  }
  return { x, y, press, ring }
}
