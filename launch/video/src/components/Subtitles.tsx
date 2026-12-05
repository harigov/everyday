import React from 'react'
import { interpolate, useCurrentFrame, useVideoConfig } from 'remotion'
import { clamp } from '../lib/ease'
import { font } from '../theme'

export type Cue = { start: number; end: number; text: string; who?: string } // seconds, film-absolute

/** Burned-in subtitles for the social cut (muted autoplay). One cue at a time. */
export const Subtitles: React.FC<{ cues: Cue[]; bottom?: number; size?: number; width?: number }> = ({ cues, bottom = 160, size = 44, width = 940 }) => {
  const f = useCurrentFrame()
  const { fps } = useVideoConfig()
  const t = f / fps
  const cue = cues.find((c) => t >= c.start && t <= c.end + 0.15)
  if (!cue) return null
  const o = Math.min(
    interpolate(t, [cue.start, cue.start + 0.12], [0, 1], clamp),
    interpolate(t, [cue.end, cue.end + 0.15], [1, 0], clamp),
  )
  return (
    <div style={{ position: 'absolute', left: 0, right: 0, bottom, display: 'flex', justifyContent: 'center', opacity: o }}>
      <div
        style={{
          maxWidth: width, padding: '14px 26px', borderRadius: 18, background: 'rgba(5,6,26,0.72)', backdropFilter: 'blur(10px)',
          color: '#fff', fontFamily: font.sans, fontSize: size, fontWeight: 560, lineHeight: 1.25, textAlign: 'center', letterSpacing: '-0.01em',
        }}
      >
        {cue.who && <span style={{ color: '#ffb347', fontWeight: 650 }}>{cue.who} </span>}
        {cue.text}
      </div>
    </div>
  )
}
