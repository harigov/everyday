import React from 'react'
import { interpolate, useCurrentFrame } from 'remotion'
import { clamp, fall, rise } from '../lib/ease'
import { color, font, type } from '../theme'

/**
 * The house Caption's motion (words rise and un-blur, the line drifts up and
 * fades), with per-phrase start times: `phrases` = [{from: word index, at:
 * frame offset}] so "Track your health, / your money, / your screen time."
 * can land with the three glances it names. Frames are local.
 */
export const RollCaption: React.FC<{
  text: string
  at: number
  until?: number
  phrases?: Array<{ from: number; at: number }>
  stagger?: number
  inDur?: number
  outDur?: number
  size?: number
  maxWidth?: number
  accent?: string[]
  style?: React.CSSProperties
}> = ({ text, at, until = Infinity, phrases, stagger = 1.8, inDur = 13, outDur = 8, size, maxWidth = 1600, accent = [], style }) => {
  const f = useCurrentFrame()
  if (f < at - 1 || f > until) return null
  const outT = until === Infinity ? 0 : interpolate(f, [until - outDur, until], [0, 1], { ...clamp, easing: fall })
  const lines = text.split('\n').map((ln) => ln.split(' '))
  const ph = phrases ?? [{ from: 0, at: 0 }]
  const startOf = (i: number) => {
    let p = ph[0]
    for (const q of ph) if (i >= q.from) p = q
    return at + p.at + (i - p.from) * stagger
  }
  return (
    <div
      style={{
        fontFamily: font.display,
        color: color.text,
        textAlign: 'center',
        maxWidth,
        ...type.line,
        ...(size ? { fontSize: size } : {}),
        opacity: 1 - outT,
        transform: `translateY(${-outT * 16}px)`,
        filter: outT > 0 ? `blur(${outT * 6}px)` : undefined,
        textWrap: 'balance' as React.CSSProperties['textWrap'],
        ...style,
      }}
    >
      {lines.map((words, li) => {
        const base = lines.slice(0, li).reduce((n, l) => n + l.length, 0)
        return (
          <div key={li}>
            {words.map((w, wi) => {
              const i = base + wi
              const s = startOf(i)
              const t = interpolate(f, [s, s + inDur], [0, 1], { ...clamp, easing: rise })
              const plain = w.replace(/[.,!?;:]+$/, '')
              return (
                <span
                  key={wi}
                  style={{
                    display: 'inline-block',
                    whiteSpace: 'pre',
                    opacity: t,
                    transform: `translateY(${(1 - t) * 0.42}em)`,
                    filter: t < 1 ? `blur(${(1 - t) * 10}px)` : undefined,
                    color: accent.includes(plain) ? color.gold : undefined,
                  }}
                >
                  {w}
                  {wi < words.length - 1 ? ' ' : ''}
                </span>
              )
            })}
          </div>
        )
      })}
    </div>
  )
}
