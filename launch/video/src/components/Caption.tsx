import React from 'react'
import { interpolate, useCurrentFrame } from 'remotion'
import { clamp, fall, rise } from '../lib/ease'
import { color, font, type } from '../theme'

type Variant = keyof typeof type

/**
 * Apple-style caption: words rise and un-blur in sequence, hold, then the
 * whole line drifts up and fades. Frames are relative to the enclosing
 * <Sequence>. `lines` may contain '\n' for manual breaks.
 */
export const Caption: React.FC<{
  text: string
  at?: number
  until?: number
  variant?: Variant
  align?: 'left' | 'center' | 'right'
  stagger?: number
  inDur?: number
  outDur?: number
  color?: string
  accent?: string[] // words to tint gold
  maxWidth?: number
  style?: React.CSSProperties
  family?: string
}> = ({
  text,
  at = 0,
  until = Infinity,
  variant = 'line',
  align = 'center',
  stagger = 2.2,
  inDur = 16,
  outDur = 12,
  color: fg = color.text,
  accent = [],
  maxWidth = 1500,
  style,
  family,
}) => {
  const f = useCurrentFrame()
  const outT = until === Infinity ? 0 : interpolate(f, [until - outDur, until], [0, 1], { ...clamp, easing: fall })
  if (f < at - 1 || (until !== Infinity && f > until)) return null
  const lines = text.split('\n')
  let wi = 0
  return (
    <div
      style={{
        fontFamily: family ?? font.display,
        color: fg,
        textAlign: align,
        maxWidth,
        ...type[variant],
        opacity: 1 - outT,
        transform: `translateY(${-outT * 14}px)`,
        filter: outT > 0 ? `blur(${outT * 6}px)` : undefined,
        ...style,
      }}
    >
      {lines.map((ln, li) => (
        <div key={li}>
          {ln.split(' ').map((word, i) => {
            const k = wi++
            const t = interpolate(f, [at + k * stagger, at + k * stagger + inDur], [0, 1], { ...clamp, easing: rise })
            const plain = word.replace(/[.,!?;:—–-]+$/, '')
            const tint = accent.includes(plain)
            return (
              <span
                key={i}
                style={{
                  display: 'inline-block',
                  whiteSpace: 'pre',
                  opacity: t,
                  transform: `translateY(${(1 - t) * 0.42}em)`,
                  filter: t < 1 ? `blur(${(1 - t) * 10}px)` : undefined,
                  color: tint ? color.gold : undefined,
                }}
              >
                {word}
                {i < ln.split(' ').length - 1 ? ' ' : ''}
              </span>
            )
          })}
        </div>
      ))}
    </div>
  )
}

/** Small gold day label ("SUNDAY") with a hairline, for the week beats. */
export const Eyebrow: React.FC<{ text: string; at?: number; until?: number; style?: React.CSSProperties }> = ({ text, at = 0, until = Infinity, style }) => {
  const f = useCurrentFrame()
  const a = interpolate(f, [at, at + 14], [0, 1], { ...clamp, easing: rise })
  const b = until === Infinity ? 1 : interpolate(f, [until - 10, until], [1, 0], { ...clamp, easing: fall })
  const o = Math.min(a, b)
  return (
    <div style={{ display: 'flex', alignItems: 'center', gap: 18, opacity: o, fontFamily: font.sans, color: color.gold, ...type.eyebrow, ...style }}>
      <span style={{ width: 48 * a, height: 2, background: `linear-gradient(90deg, transparent, ${color.gold})` }} />
      <span style={{ transform: `translateX(${(1 - a) * -10}px)` }}>{text}</span>
    </div>
  )
}
