// Shared bits for Open, Turn, Private and Close (helpers local to these
// scenes; nothing here changes the shared components).
import React from 'react'
import { Audio, interpolate, Sequence, staticFile, useCurrentFrame } from 'remotion'
import { Cursor, cursorAt, type CursorKey } from '../components/Cursor'
import { Mark } from '../components/Mark'
import { camAt, mapPoint, type CamKey } from '../lib/camera'
import { clamp, fall, glide, prog, rise } from '../lib/ease'
import { color, font } from '../theme'

/** A sound effect from public/audio/sfx at a scene frame. */
export const Sfx: React.FC<{ name: string; at: number; volume?: number; dur?: number; fadeOut?: number }> = ({ name, at, volume = 0.4, dur, fadeOut = 6 }) => {
  const len = dur ?? 150
  return (
    <Sequence from={Math.round(at)} durationInFrames={len} layout="none" name={`sfx:${name}`}>
      <Audio
        src={staticFile(`audio/sfx/${name}.wav`)}
        volume={(f) => (dur ? volume * interpolate(f, [len - fadeOut, len], [1, 0], clamp) : volume)}
      />
    </Sequence>
  )
}

export type Track = Array<{ i: number; x: number; y: number; down: boolean }>

/**
 * Cursor keys (image px) from a capture's index.json track: one key per
 * captured frame in [i0, i1], placed at the film frame `toFilm(i)` gives;
 * the frame where the button went down becomes the click.
 */
export function trackKeys(track: Track, toFilm: (i: number) => number, i0: number, i1: number): CursorKey[] {
  const keys: CursorKey[] = []
  let last = -Infinity
  for (const p of track) {
    if (p.i < i0 || p.i > i1) continue
    const at = toFilm(p.i)
    if (at <= last && !p.down) continue
    keys.push({ at, x: p.x, y: p.y, click: p.down || undefined })
    last = at
  }
  return keys
}

/**
 * The pointer drawn over an AppWindow (as its child), following the same
 * camera, with an opacity -- so it can leave once the human action is done.
 */
export const Pointer: React.FC<{ keys: CursorKey[]; cam: CamKey[]; imgW: number; imgH: number; w: number; h: number; opacity?: number }> = ({
  keys,
  cam,
  imgW,
  imgH,
  w,
  h,
  opacity = 1,
}) => {
  const f = useCurrentFrame()
  const cur = cursorAt(f, keys)
  if (!cur || opacity <= 0.001) return null
  const c = camAt(f, cam, imgW, imgH, w, h)
  const p = mapPoint(cur, c, imgW, w, h)
  return <Cursor x={p.x} y={p.y} press={cur.press} ring={cur.ring} opacity={opacity} scale={Math.min(1.6, Math.max(1, c.zoom * 0.9))} />
}

// ---------------------------------------------------------------- gold type

// The site's gold text (site/assets/css: --gold-text).
const GOLD_STOPS: Array<[number, [number, number, number]]> = [
  [0, [0xff, 0xf3, 0xc4]],
  [0.3, [0xff, 0xd6, 0x5c]],
  [0.68, [0xff, 0xa5, 0x36]],
  [1, [0xff, 0x8a, 0x3a]],
]
function goldAt(t: number) {
  for (let i = 0; i < GOLD_STOPS.length - 1; i++) {
    const [a, ca] = GOLD_STOPS[i]
    const [b, cb] = GOLD_STOPS[i + 1]
    if (t >= a && t <= b) {
      const k = (t - a) / (b - a)
      const c = ca.map((v, j) => Math.round(v + (cb[j] - v) * k))
      return `rgb(${c[0]},${c[1]},${c[2]})`
    }
  }
  return 'rgb(255,138,58)'
}
/** The slice [t0, t1] of the gold gradient, for one word of a gold run. */
export function goldSlice(t0: number, t1: number) {
  const n = 4
  const stops = Array.from({ length: n + 1 }, (_, i) => goldAt(t0 + ((t1 - t0) * i) / n))
  return `linear-gradient(100deg, ${stops.join(', ')})`
}

/**
 * Words that rise and un-blur one after another (like <Caption>), where a
 * line may be set in the site's gold gradient. `lines` are rendered as
 * blocks; `gold` marks a line gold. Frames are relative to the parent.
 */
export const RevealLines: React.FC<{
  lines: Array<{ text: string; gold?: boolean }>
  at: number
  until?: number
  stagger?: number
  inDur?: number
  outDur?: number
  style?: React.CSSProperties
  lineStyle?: React.CSSProperties
}> = ({ lines, at, until = Infinity, stagger = 2.4, inDur = 18, outDur = 14, style, lineStyle }) => {
  const f = useCurrentFrame()
  if (f < at - 1) return null
  const outT = until === Infinity ? 0 : interpolate(f, [until - outDur, until], [0, 1], { ...clamp, easing: fall })
  if (outT >= 1) return null
  let k = 0
  return (
    <div style={{ opacity: 1 - outT, transform: `translateY(${-outT * 16}px)`, filter: outT > 0 ? `blur(${outT * 8}px)` : undefined, ...style }}>
      {lines.map((ln, li) => {
        const words = ln.text.split(' ')
        const total = ln.text.length
        let pos = 0
        return (
          <div key={li} style={lineStyle}>
            {words.map((w, wi) => {
              const t = interpolate(f, [at + k * stagger, at + k * stagger + inDur], [0, 1], { ...clamp, easing: rise })
              k++
              const t0 = pos / total
              pos += w.length + 1
              const t1 = Math.min(1, pos / total)
              const gold: React.CSSProperties = ln.gold
                ? { backgroundImage: goldSlice(t0, t1), WebkitBackgroundClip: 'text', backgroundClip: 'text', color: 'transparent' }
                : {}
              return (
                <span
                  key={wi}
                  style={{
                    display: 'inline-block',
                    whiteSpace: 'pre',
                    opacity: t,
                    transform: `translateY(${(1 - t) * 0.38}em)`,
                    filter: t < 1 ? `blur(${(1 - t) * 10}px)` : undefined,
                    ...gold,
                  }}
                >
                  {w}
                </span>
              )
            }).reduce<React.ReactNode[]>((acc, el, i) => (i ? [...acc, ' ', el] : [el]), [])}
          </div>
        )
      })}
    </div>
  )
}

// ---------------------------------------------------------------- the title

/** Frames from a TitleLockup's start until the wing and the word are whole. */
export const TITLE_FORM = 36

/**
 * The film's title: the gold wing and "Jatayu". The wing is revealed by a
 * soft diagonal light from its root to its tips while it un-blurs; the
 * letters rise one by one as the tracking settles; one slow sheen passes
 * over the wing once it is whole. `at` is the frame the title starts; it is
 * whole TITLE_FORM frames later.
 */
export const TitleLockup: React.FC<{ at: number; markSize: number; wordSize: number; vertical?: boolean; gap?: number }> = ({
  at,
  markSize,
  wordSize,
  vertical = false,
  gap,
}) => {
  const f = useCurrentFrame()
  const t = f - at
  if (t < -1) return null
  const mIn = prog(t, 0, 32, rise)
  const wipe = interpolate(t, [0, 32], [-40, 140], { ...clamp, easing: glide })
  const sheen = interpolate(t, [32, 74], [-60, 160], { ...clamp, easing: glide })
  const wordDelay = 8
  const wordDur = TITLE_FORM - wordDelay
  const track = interpolate(t, [wordDelay, wordDelay + 46], [0.05, -0.015], { ...clamp, easing: rise })
  const breathe = 1 + 0.025 * prog(t, 0, 110, glide)
  const wIn = prog(t, wordDelay, wordDur, rise)
  const wWipe = interpolate(t, [wordDelay, wordDelay + wordDur], [-12, 120], { ...clamp, easing: glide })
  const g = gap ?? (vertical ? markSize * 0.16 : markSize * 0.16)
  return (
    <div
      style={{
        display: 'flex',
        flexDirection: vertical ? 'column' : 'row',
        alignItems: 'center',
        justifyContent: 'center',
        gap: g,
        transform: `scale(${breathe})`,
      }}
    >
      <div
        style={{
          position: 'relative',
          width: markSize,
          height: markSize,
          // room for the wing's glow inside the reveal mask
          padding: markSize * 0.22,
          margin: -markSize * 0.22,
          boxSizing: 'content-box',
          opacity: mIn,
          transform: `translateY(${(1 - mIn) * 14}px) scale(${0.9 + 0.1 * mIn})`,
          filter: mIn < 1 ? `blur(${(1 - mIn) * 12}px)` : undefined,
          WebkitMaskImage: `linear-gradient(45deg, #000 ${wipe - 30}%, transparent ${wipe + 10}%)`,
          maskImage: `linear-gradient(45deg, #000 ${wipe - 30}%, transparent ${wipe + 10}%)`,
        }}
      >
        <Mark size={markSize} glow={0.9} />
        {/* one sheen across the feathers */}
        <div
          style={{
            position: 'absolute',
            inset: markSize * 0.22,
            background: `linear-gradient(115deg, transparent ${sheen - 22}%, rgba(255,250,235,0.85) ${sheen}%, transparent ${sheen + 22}%)`,
            WebkitMaskImage: `url(${staticFile('brand/mark.svg')})`,
            WebkitMaskSize: 'contain',
            WebkitMaskRepeat: 'no-repeat',
            WebkitMaskPosition: 'center',
            mixBlendMode: 'soft-light',
            opacity: 0.9,
          }}
        />
      </div>
      <div
        style={{
          fontFamily: font.word,
          fontWeight: 650,
          fontSize: wordSize,
          lineHeight: 1,
          color: color.text,
          letterSpacing: `${track}em`,
          // optical: the wordmark's caps sit a touch high beside the wing
          marginTop: vertical ? 0 : wordSize * 0.04,
          opacity: wIn,
          transform: `translateY(${(1 - wIn) * 0.14}em)`,
          filter: wIn < 1 ? `blur(${(1 - wIn) * 10}px)` : undefined,
          WebkitMaskImage: `linear-gradient(90deg, #000 ${wWipe - 20}%, transparent ${wWipe + 12}%)`,
          maskImage: `linear-gradient(90deg, #000 ${wWipe - 20}%, transparent ${wWipe + 12}%)`,
          paddingRight: '0.05em',
        }}
      >
        Jatayu
      </div>
    </div>
  )
}

/** A warm glow (screen px) that blooms behind a title. */
export const Bloom: React.FC<{ x: number; y: number; size: number; strength: number }> = ({ x, y, size, strength }) => (
  <div
    style={{
      position: 'absolute',
      left: x - size / 2,
      top: y - size / 2,
      width: size,
      height: size,
      borderRadius: '50%',
      background: `radial-gradient(closest-side, rgba(255,154,61,${0.34 * strength}) 0%, rgba(255,120,40,${0.12 * strength}) 45%, transparent 100%)`,
      filter: 'blur(30px)',
      pointerEvents: 'none',
    }}
  />
)

