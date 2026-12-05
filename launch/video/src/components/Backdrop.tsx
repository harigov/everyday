import React from 'react'
import { AbsoluteFill, useCurrentFrame } from 'remotion'
import { color } from '../theme'

/**
 * The film's ground: deep midnight with a slow, faint gold glow drifting
 * behind the content. `tone` lifts it a little for scenes that want air.
 */
export const Backdrop: React.FC<{ tone?: number; glow?: number; children?: React.ReactNode }> = ({
  tone = 1,
  glow = 1,
  children,
}) => {
  const f = useCurrentFrame()
  const gx = 50 + Math.sin(f / 240) * 12
  const gy = 58 + Math.cos(f / 310) * 8
  return (
    <AbsoluteFill style={{ backgroundColor: color.ink }}>
      <AbsoluteFill
        style={{
          background: `radial-gradient(120% 90% at 50% 0%, ${color.midnightHi}${toHex(0.55 * tone)} 0%, ${color.midnight}${toHex(0.75 * tone)} 38%, ${color.midnightLo} 72%, ${color.ink} 100%)`,
        }}
      />
      <AbsoluteFill
        style={{
          background: `radial-gradient(40% 32% at ${gx}% ${gy}%, ${color.glow}${toHex(0.16 * glow)} 0%, transparent 70%)`,
          filter: 'blur(40px)',
        }}
      />
      {/* fine vignette */}
      <AbsoluteFill
        style={{ background: 'radial-gradient(140% 110% at 50% 45%, transparent 55%, rgba(0,0,0,0.55) 100%)' }}
      />
      {children}
    </AbsoluteFill>
  )
}

function toHex(a: number) {
  const v = Math.round(Math.max(0, Math.min(1, a)) * 255)
  return v.toString(16).padStart(2, '0')
}
