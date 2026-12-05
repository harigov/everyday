import React from 'react'
import { Img, staticFile, useCurrentFrame, useVideoConfig } from 'remotion'

export type Seq = {
  /** folder under public/, e.g. 'shots/roll-mail/scroll' */
  dir: string
  frames: number
  ext?: 'jpg' | 'png'
  /** fps the sequence was captured for (index.json fps, usually 30) */
  fps?: number
  /** film frame (relative to the enclosing Sequence) at which playback starts */
  start?: number
  /** 1 = real time; 0.5 = half speed (frames repeat) */
  rate?: number
  /** first captured frame to show (trim the head) */
  from?: number
  /** last captured frame to show (inclusive; trims the tail) */
  to?: number
}

/** Which captured frame shows at film frame `f`. Holds the first/last frame outside. */
export function seqIndex(seq: Seq, f: number, filmFps: number) {
  const from = seq.from ?? 0
  const to = seq.to ?? seq.frames - 1
  const t = (f - (seq.start ?? 0)) / filmFps
  const i = from + Math.floor(t * (seq.fps ?? 30) * (seq.rate ?? 1))
  return Math.max(from, Math.min(to, i))
}

export function seqSrc(seq: Seq, i: number) {
  return staticFile(`${seq.dir}/${String(i).padStart(4, '0')}.${seq.ext ?? 'jpg'}`)
}

/** Plays a captured frame sequence, sized by its parent. */
export const Frames: React.FC<{ seq: Seq; style?: React.CSSProperties }> = ({ seq, style }) => {
  const f = useCurrentFrame()
  const { fps } = useVideoConfig()
  const i = seqIndex(seq, f, fps)
  return <Img src={seqSrc(seq, i)} style={{ display: 'block', width: '100%', height: '100%', ...style }} />
}
