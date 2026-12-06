import React from 'react'
import { AbsoluteFill, Audio, interpolate, Sequence, staticFile, useCurrentFrame } from 'remotion'
import { AppWindow } from '../components/AppWindow'
import { Caption } from '../components/Caption'
import { Mark } from '../components/Mark'
import { clamp, fall, glide, rise } from '../lib/ease'
import { color, font } from '../theme'
import type { SceneSpec } from '../timeline'
import j05 from '../../public/audio/vo/j05_call.json'
import s04 from '../../public/audio/vo/s04_yes.json'
import j06 from '../../public/audio/vo/j06_approve.json'

// Helpers for the Friday scene (the walk, the call, the yes).

/** Piecewise keyframes for one number: [[frame, value], ...], eased between neighbours. */
export function kf(f: number, keys: Array<[number, number]>, ease: (t: number) => number = glide) {
  if (f <= keys[0][0]) return keys[0][1]
  for (let i = 0; i < keys.length - 1; i++) {
    const [a, va] = keys[i]
    const [b, vb] = keys[i + 1]
    if (f <= b) return va + (vb - va) * interpolate(f, [a, b], [0, 1], { ...clamp, easing: ease })
  }
  return keys[keys.length - 1][1]
}

// ------------------------------------------------------------------ sound

/** A one-shot (or trimmed) SFX at scene frame `at`. */
export const Sfx: React.FC<{ name: string; at: number; vol: number; dur?: number; fadeOut?: number; loop?: boolean; volume?: (f: number) => number }> = ({
  name,
  at,
  vol,
  dur,
  fadeOut = 4,
  loop,
  volume,
}) => {
  if (at < 0 && !loop) return null
  const len = dur ?? 120
  return (
    <Sequence from={Math.max(0, at)} durationInFrames={len} layout="none" name={`sfx:${name}`}>
      <Audio
        src={staticFile(`audio/sfx/${name}.wav`)}
        loop={loop}
        volume={(f) => {
          const base = volume ? volume(f + Math.max(0, at)) : vol
          return dur ? base * interpolate(f, [len - fadeOut, len], [1, 0], clamp) : base
        }}
      />
    </Sequence>
  )
}

// ------------------------------------------------------------- the call's voice level

type Words = { words: Array<{ word: string; start: number; end: number }> }
const smooth = (a: number, b: number, t: number) => {
  const x = Math.max(0, Math.min(1, (t - a) / (b - a)))
  return x * x * (3 - 2 * x)
}

/** 0..1 loudness of the call at scene frame f, from the clips' word timings (Jatayu loud, Sam a little softer). */
export function callLevel(f: number, cues: { j05: number; s04: number; j06: number }) {
  let lv = 0.04
  const runs: Array<[Words, number, number]> = [
    [j05 as Words, cues.j05, 1],
    [s04 as Words, cues.s04, 0.7],
    [j06 as Words, cues.j06, 1],
  ]
  for (const [w, at, gain] of runs) {
    const t = (f - at) / 30
    if (t < -0.2 || t > 12) continue
    w.words.forEach((x, i) => {
      const a = smooth(x.start - 0.07, x.start + 0.03, t) * (1 - smooth(x.end, x.end + 0.2, t))
      const stress = 0.78 + 0.22 * Math.abs(Math.sin(i * 2.17 + x.word.length))
      lv = Math.max(lv, a * gain * stress)
    })
  }
  return lv
}

export const vo = { j05: j05 as Words, s04: s04 as Words, j06: j06 as Words }
/** Scene frame at which word `i` of a clip starting at `at` begins. */
export const wordAt = (w: Words, at: number, i: number) => at + Math.round(w.words[i].start * 30)

/** Frames the approval is on screen, still, before the tap (about 2.4 s) where the cut allows. */
const READ = 72
/** Frames the closing line is on screen at least (2.5 s). */
const LINE = 76

/**
 * Every beat of the scene in scene frames, from the cut's marks and voice
 * cues (the same rules for the film and the tall cut).
 */
export function fridayTimes(spec: SceneSpec) {
  const m = spec.marks ?? {}
  const cue = (id: string) => spec.vo.find((c) => c.id === id)?.at ?? 0
  const J5 = cue('j05_call')
  const S4 = cue('s04_yes')
  const J6 = cue('j06_approve')
  const desk = (m.walk ?? -1) >= 0
  const tap = m.tap
  // The approval opens at its mark, or earlier if that leaves less than READ
  // to read it before the tap -- but not before Jatayu has said "approve"
  // (it opens on "...that in our chat", the thing he is talking about).
  const approveWord = wordAt(vo.j06, J6, 4)
  const chat = Math.max(approveWord + 16, Math.min(m.chat, tap - READ))
  return {
    J5,
    S4,
    J6,
    desk,
    walk: desk ? m.walk : 0,
    ring: m.ring,
    accept: m.accept,
    chat,
    tap,
    sent: m.sent,
    // the line at its mark, but up for at least LINE frames before the end
    caption: Math.min(m.caption, spec.duration - LINE),
    // the proposals come up as the call starts and stay, findings and all,
    // through the question, leaving on Sam's "Yes, do that."
    inAt: J5 + 2,
    outAt: wordAt(vo.s04, S4, 2) + 4,
    sweepAt: wordAt(vo.j05, J5, 1), // "read"
    pickAt: wordAt(vo.j05, J5, 5), // "second"
    fitsAt: wordAt(vo.j05, J5, 6), // "fits"
    clashAt: wordAt(vo.j05, J5, 12), // "clashes"
  }
}

// ------------------------------------------------------------- the walk

// Out-of-focus lights: a few big near ones (soft, faint, drifting faster), a
// middle layer, and small far points (crisper, brighter, slower).
const BOKEH = Array.from({ length: 30 }).map((_, i) => {
  const r = (n: number) => {
    const x = Math.sin(i * 127.1 + n * 311.7) * 43758.5453
    return x - Math.floor(x)
  }
  const tones = ['255,198,128', '255,172,100', '255,216,168', '255,150,112', '196,206,255', '255,228,196']
  const layer = i % 3 // 0 near, 1 middle, 2 far
  const size = layer === 0 ? 210 + r(3) * 130 : layer === 1 ? 90 + r(3) * 80 : 26 + r(3) * 34
  return {
    x: r(1),
    y: r(2),
    size,
    speed: layer === 0 ? 1.35 : layer === 1 ? 0.8 : 0.38,
    tone: tones[Math.floor(r(5) * tones.length)],
    a: layer === 0 ? 0.045 + r(6) * 0.04 : layer === 1 ? 0.07 + r(6) * 0.06 : 0.14 + r(6) * 0.12,
    edge: layer === 0 ? 0.6 : layer === 1 ? 0.75 : 0.85, // where the rim sits (softer when near)
    ph: r(7) * 6.28,
  }
})

/**
 * Out on a walk: the midnight ground warms towards late-afternoon gold, and
 * soft out-of-focus lights drift past (as if walking a street, the camera
 * focused on the phone). `on` 0..1 fades the whole thing in.
 */
export const WalkGround: React.FC<{ on: number; W: number; H: number; tall: boolean }> = ({ on, W, H, tall }) => {
  const f = useCurrentFrame()
  if (on <= 0) return null
  return (
    <AbsoluteFill style={{ opacity: on, pointerEvents: 'none' }}>
      {/* warm light from low and to one side */}
      <AbsoluteFill
        style={{
          background: tall
            ? 'linear-gradient(180deg, rgba(20,22,70,0) 0%, rgba(88,52,110,0.24) 50%, rgba(196,112,80,0.30) 80%, rgba(255,170,96,0.30) 100%)'
            : 'linear-gradient(180deg, rgba(20,22,70,0) 0%, rgba(88,52,110,0.22) 48%, rgba(190,108,78,0.28) 82%, rgba(255,170,96,0.30) 100%)',
        }}
      />
      <AbsoluteFill
        style={{
          background: `radial-gradient(${tall ? '90% 45% at 80% 92%' : '55% 70% at 88% 96%'}, rgba(255,176,96,${0.34 + Math.sin(f / 70) * 0.03}) 0%, rgba(255,140,80,0.10) 45%, transparent 72%)`,
        }}
      />
      {BOKEH.map((b, i) => {
        const sz = b.size * (tall ? 1.2 : 1)
        const span = W + sz * 2
        const x = (((b.x * span - f * b.speed) % span) + span) % span - sz
        // mostly in the warm lower part of the frame, bobbing a touch with the walk
        const y = H * (0.22 + b.y * 0.8) + Math.sin(f / 46 + b.ph) * 5 * b.speed - sz / 2
        const a = b.a * (0.8 + 0.2 * Math.sin(f / 33 + b.ph))
        const e = b.edge * 70
        return (
          <div
            key={i}
            style={{
              position: 'absolute',
              left: x,
              top: y,
              width: sz,
              height: sz,
              borderRadius: '50%',
              background: `radial-gradient(circle closest-side, rgba(${b.tone},${a * 0.62}) 0%, rgba(${b.tone},${a * 0.78}) ${e}%, rgba(${b.tone},${a}) ${e + 18}%, rgba(${b.tone},0) 100%)`,
            }}
          />
        )
      })}
      {/* keep the top calm for type */}
      <AbsoluteFill style={{ background: 'linear-gradient(180deg, rgba(5,6,26,0.55) 0%, rgba(5,6,26,0) 34%)' }} />
    </AbsoluteFill>
  )
}

// ------------------------------------------------------------- touches on the phone

/** A fingertip on glass: a soft disc that presses at `at` and lifts with a ripple. Phone-screen px. */
export const Touch: React.FC<{ x: number; y: number; at: number }> = ({ x, y, at }) => {
  const f = useCurrentFrame()
  const d = f - at
  if (d < -8 || d > 16) return null
  const inT = interpolate(d, [-8, -1], [0, 1], { ...clamp, easing: rise })
  const outT = interpolate(d, [3, 12], [0, 1], { ...clamp, easing: fall })
  const press = d >= -2 && d <= 3 ? 1 - Math.abs(d - 0.5) / 3 : 0
  const ring = interpolate(d, [0, 14], [0, 1], clamp)
  const r = 26
  return (
    <div style={{ position: 'absolute', left: x, top: y, width: 0, height: 0, zIndex: 20, pointerEvents: 'none' }}>
      {d >= 0 && (
        <div
          style={{
            position: 'absolute',
            left: -40,
            top: -40,
            width: 80,
            height: 80,
            borderRadius: '50%',
            border: '2px solid rgba(255,255,255,0.7)',
            opacity: (1 - ring) * 0.8,
            transform: `scale(${0.5 + ring * 0.8})`,
          }}
        />
      )}
      <div
        style={{
          position: 'absolute',
          left: -r,
          top: -r,
          width: r * 2,
          height: r * 2,
          borderRadius: '50%',
          background: 'radial-gradient(circle, rgba(255,255,255,0.30) 0%, rgba(255,255,255,0.22) 55%, rgba(255,255,255,0.08) 80%, rgba(255,255,255,0) 100%)',
          boxShadow: 'inset 0 0 0 1.5px rgba(255,255,255,0.35), 0 0 18px rgba(255,255,255,0.12)',
          opacity: inT * (1 - outT),
          transform: `scale(${(1.25 - inT * 0.25) * (1 - press * 0.18)})`,
        }}
      />
    </div>
  )
}

/** A message notification sliding down over the call (neutral phone UI; sender Jatayu, in the chat app). */
export const Banner: React.FC<{ at: number; until: number; text: string }> = ({ at, until, text }) => {
  const f = useCurrentFrame()
  const a = interpolate(f, [at, at + 10], [0, 1], { ...clamp, easing: rise })
  const b = interpolate(f, [until - 6, until], [1, 0], clamp)
  if (f < at || f > until) return null
  return (
    <div
      style={{
        position: 'absolute',
        top: 54,
        left: 10,
        right: 10,
        zIndex: 8,
        transform: `translateY(${(1 - a) * -90}px) scale(${0.96 + a * 0.04})`,
        opacity: Math.min(a * 1.4, 1) * b,
        background: 'rgba(36,38,72,0.92)',
        borderRadius: 24,
        padding: '13px 15px',
        display: 'flex',
        gap: 12,
        alignItems: 'center',
        boxShadow: '0 14px 40px rgba(0,0,0,0.45), inset 0 0 0 1px rgba(255,255,255,0.10)',
        fontFamily: font.sans,
      }}
    >
      <div
        style={{
          width: 40,
          height: 40,
          flex: 'none',
          borderRadius: '50%',
          background: `radial-gradient(circle at 50% 35%, ${color.midnightHi}, ${color.midnightLo})`,
          display: 'grid',
          placeItems: 'center',
          boxShadow: 'inset 0 0 0 1px rgba(255,255,255,0.12)',
        }}
      >
        <Mark size={25} glow={0.3} />
      </div>
      <div style={{ flex: 1, minWidth: 0 }}>
        <div style={{ display: 'flex', justifyContent: 'space-between', color: '#fff', fontSize: 15, fontWeight: 650 }}>
          <span>Jatayu</span>
          <span style={{ color: 'rgba(255,255,255,0.5)', fontWeight: 500, fontSize: 13 }}>now</span>
        </div>
        <div style={{ color: 'rgba(255,255,255,0.85)', fontSize: 14.5, marginTop: 2, whiteSpace: 'nowrap', overflow: 'hidden', textOverflow: 'ellipsis' }}>{text}</div>
      </div>
    </div>
  )
}

/** A faint diagonal light across the glass that slides as the phone turns (`turn` -1..1). Phone-screen px. */
export const Sheen: React.FC<{ turn: number }> = ({ turn }) => (
  <div
    style={{
      position: 'absolute',
      inset: 0,
      zIndex: 30,
      pointerEvents: 'none',
      background: `linear-gradient(115deg, rgba(255,255,255,0) ${18 + turn * 22}%, rgba(255,255,255,0.055) ${34 + turn * 22}%, rgba(255,255,255,0) ${52 + turn * 22}%)`,
    }}
  />
)

// ------------------------------------------------------------- what it found

// The proposals folder, cropped from the real Files capture (image px).
const CROP = { x: 716, y: 92, w: 844, h: 508 }
const ROWS = [280, 384, 488] // fileAtelier / fileCasaVerde / fileNorthlight tops, 104 tall

/**
 * The three proposals (a crop of the real Files list) floating beside the
 * phone while Jatayu reports: a reading sweep over the three rows on "read all
 * three", the second row picked out on "the second", and the two findings as
 * the line's own words when they are said.
 */
export const Findings: React.FC<{
  w: number
  inAt: number
  outAt: number
  sweepAt: number
  pickAt: number
  fitsAt: number
  clashAt: number
  findings: boolean
  textSize?: number
  gap?: number
}> = ({ w, inAt, outAt, sweepAt, pickAt, fitsAt, clashAt, findings, textSize = 40, gap = 40 }) => {
  const f = useCurrentFrame()
  if (f < inAt - 1 || f > outAt + 16) return null
  const s = w / CROP.w
  const h = Math.round(CROP.h * s)
  const zoom = (s * 2880) / w
  const a = interpolate(f, [inAt, inAt + 18], [0, 1], { ...clamp, easing: rise })
  const o = interpolate(f, [outAt, outAt + 14], [0, 1], { ...clamp, easing: fall })
  const pick = interpolate(f, [pickAt, pickAt + 10], [0, 1], { ...clamp, easing: rise })
  const rowY = (top: number) => (top - CROP.y) * s
  const rowH = 104 * s
  return (
    <div
      style={{
        opacity: a * (1 - o),
        transform: `translateX(${(1 - a) * -36 - o * 30}px) scale(${1 + 0.03 * interpolate(f, [inAt, outAt], [0, 1], clamp)})`,
        transformOrigin: '0% 30%',
        filter: a < 1 || o > 0 ? `blur(${(1 - a) * 10 + o * 8}px)` : undefined,
      }}
    >
      <AppWindow
        layers={[{ source: { still: 'shots/friday/files-proposals.png' } }]}
        w={w}
        h={h}
        radius={20}
        cam={[{ at: 0, cx: CROP.x + CROP.w / 2, cy: CROP.y + CROP.h / 2, zoom }]}
      >
        {ROWS.map((top, i) => {
          // reading sweep: a soft light passes each row in turn
          const d = f - (sweepAt + i * 7)
          const sweep = d > -2 && d < 12 ? Math.sin((Math.max(0, d + 2) / 14) * Math.PI) : 0
          const dim = i === 1 ? 0 : pick * 0.66
          return (
            <React.Fragment key={i}>
              {sweep > 0 && (
                <div
                  style={{
                    position: 'absolute',
                    left: 0,
                    right: 0,
                    top: rowY(top),
                    height: rowH,
                    background: `linear-gradient(90deg, rgba(255,214,150,0) 0%, rgba(255,214,150,${0.16 * sweep}) 30%, rgba(255,214,150,${0.05 * sweep}) 100%)`,
                  }}
                />
              )}
              {dim > 0 && <div style={{ position: 'absolute', left: 0, right: 0, top: rowY(top), height: rowH, background: `rgba(30,33,105,${dim})` }} />}
            </React.Fragment>
          )
        })}
        {pick > 0 && (
          <div
            style={{
              position: 'absolute',
              left: 10,
              right: 10,
              top: rowY(ROWS[1]) + 3,
              height: rowH - 6,
              borderRadius: 14,
              border: `2px solid rgba(255,179,71,${0.9 * pick})`,
              background: `rgba(255,179,71,${0.1 * pick})`,
              boxShadow: `0 0 ${28 * pick}px rgba(255,154,61,${0.35 * pick})`,
              transform: `scale(${0.98 + pick * 0.02})`,
            }}
          />
        )}
      </AppWindow>
      {findings && (
        <div style={{ marginTop: gap, display: 'flex', flexDirection: 'column', gap: 18 }}>
          <Finding at={fitsAt} good text="Fits the budget." size={textSize} stagger={5} />
          <Finding at={clashAt} good={false} text="Clashes with your trip in March." size={textSize} stagger={6} />
        </div>
      )}
    </div>
  )
}

const Finding: React.FC<{ at: number; good: boolean; text: string; size: number; stagger: number }> = ({ at, good, text, size, stagger }) => {
  const f = useCurrentFrame()
  const a = interpolate(f, [at - 2, at + 10], [0, 1], { ...clamp, easing: rise })
  const tint = good ? color.gold : '#ff8f7a'
  const d = size * 1.05
  return (
    <div style={{ display: 'flex', alignItems: 'center', gap: size * 0.45, minHeight: size * 1.25 }}>
      <div
        style={{
          width: d,
          height: d,
          flex: 'none',
          borderRadius: '50%',
          border: `2px solid ${tint}`,
          background: good ? 'rgba(255,179,71,0.14)' : 'rgba(255,143,122,0.12)',
          display: 'grid',
          placeItems: 'center',
          opacity: a,
          transform: `scale(${0.6 + a * 0.4})`,
        }}
      >
        <svg width={d * 0.5} height={d * 0.5} viewBox="0 0 20 20">
          {good ? (
            <path d="M4 10.5 L8.2 14.5 L16 6" fill="none" stroke={tint} strokeWidth="2.6" strokeLinecap="round" strokeLinejoin="round" />
          ) : (
            <path d="M5.5 5.5 L14.5 14.5 M14.5 5.5 L5.5 14.5" fill="none" stroke={tint} strokeWidth="2.6" strokeLinecap="round" />
          )}
        </svg>
      </div>
      <Caption text={text} at={at} variant="sub" align="left" stagger={stagger} inDur={14} style={{ fontSize: size, whiteSpace: 'nowrap' }} />
    </div>
  )
}
