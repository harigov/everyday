import React from 'react'
import { Img, staticFile } from 'remotion'
import { color, font } from '../theme'

/** The Jatayu wing in gold (one-ink mark, masked with the brand gradient). */
export const Mark: React.FC<{ size: number; glow?: number; style?: React.CSSProperties }> = ({ size, glow = 0.6, style }) => (
  <div
    style={{
      width: size,
      height: size,
      background: `linear-gradient(160deg, ${color.goldHi} 0%, ${color.gold} 45%, ${color.goldLo} 100%)`,
      WebkitMaskImage: `url(${staticFile('brand/mark.svg')})`,
      WebkitMaskSize: 'contain',
      WebkitMaskRepeat: 'no-repeat',
      WebkitMaskPosition: 'center',
      filter: glow ? `drop-shadow(0 0 ${size * 0.12}px rgba(255,154,61,${0.5 * glow}))` : undefined,
      ...style,
    }}
  />
)

/** The app icon tile (midnight squircle + gold wing). */
export const AppIcon: React.FC<{ size: number; style?: React.CSSProperties }> = ({ size, style }) => (
  <Img src={staticFile('brand/icon.svg')} style={{ width: size, height: size, filter: 'drop-shadow(0 20px 40px rgba(0,0,0,0.5))', ...style }} />
)

/** "Jatayu" wordmark, set like the lock screen (Source Sans 3, 650, -0.015em). */
export const Wordmark: React.FC<{ size: number; style?: React.CSSProperties }> = ({ size, style }) => (
  <div style={{ fontFamily: font.word, fontWeight: 650, fontSize: size, letterSpacing: '-0.015em', color: color.text, lineHeight: 1, ...style }}>Jatayu</div>
)
