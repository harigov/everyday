import React from 'react'
import { Img, interpolate, staticFile, useCurrentFrame } from 'remotion'
import { seqSrc } from '../components/Frames'
import { PhoneFrame } from '../components/Phone'
import { clamp, glide, rise } from '../lib/ease'
import { BeatWindow, capAt, filmAt, type Clock, type Shot } from './Roll-kit'

// The roll call's phone: a real phone capture (1170x2532, 390x844 CSS at 3x)
// inside the generic PhoneFrame, placed and scaled in the beat's slot like a
// camera move (the whole phone glides closer), with a soft fingertip on the
// captured touch track instead of a pointer. And the life beat: Health on the
// phone in front, Money and Screen time as desktop windows sliding out from
// behind it, one after the other.

/** Phone capture px per CSS px. */
const DPR = 3
/** PhoneFrame's outer size at scale 1 (390x844 screen + 12 px bezel). */
export const PHONE = { w: 414, h: 868, bezel: 12 }

export type TouchPt = { i: number; x: number; y: number; down: boolean }
export type PhoneScreen = { still: string } | { seq: { dir: string; frames: number; ext: string }; clock: Clock }
/** The phone's centre (slot px) and scale at local frame `at`; glided between keys. */
export type PhoneKey = { at: number; s: number; x: number; y: number }
export type PhoneShot = { screen: PhoneScreen; place: PhoneKey[]; touch?: { track: TouchPt[]; clock: Clock } }

export function placeAt(keys: PhoneKey[], f: number): Omit<PhoneKey, 'at'> {
  const k = [...keys].sort((a, b) => a.at - b.at)
  if (f <= k[0].at) return k[0]
  for (let i = 0; i < k.length - 1; i++) {
    const a = k[i]
    const b = k[i + 1]
    if (f <= b.at) {
      const t = interpolate(f, [a.at, b.at], [0, 1], { ...clamp, easing: glide })
      return { s: Math.exp(Math.log(a.s) + (Math.log(b.s) - Math.log(a.s)) * t), x: a.x + (b.x - a.x) * t, y: a.y + (b.y - a.y) * t }
    }
  }
  return k[k.length - 1]
}

/** Screen y (phone px, bezel included) of a capture y: for anchoring a push-in on a control. */
export const phoneY = (capY: number) => PHONE.bezel + capY / DPR

const Screen: React.FC<{ screen: PhoneScreen }> = ({ screen }) => {
  const f = useCurrentFrame()
  let src: string
  if ('still' in screen) src = staticFile(screen.still)
  else {
    const s = screen.seq
    const i = Math.max(0, Math.min(s.frames - 1, Math.floor(capAt(screen.clock, f) + 1e-6)))
    src = seqSrc({ dir: s.dir, frames: s.frames, ext: s.ext as 'jpg' | 'png' }, i)
  }
  return <Img src={src} style={{ position: 'absolute', left: 0, top: 0, width: 390, height: 844 }} />
}

function touchPos(track: TouchPt[], c: number) {
  if (c <= track[0].i) return track[0]
  const last = track[track.length - 1]
  if (c >= last.i) return last
  for (let k = 0; k < track.length - 1; k++) {
    const a = track[k]
    const b = track[k + 1]
    if (c < b.i) {
      const t = (c - a.i) / (b.i - a.i)
      return { x: a.x + (b.x - a.x) * t, y: a.y + (b.y - a.y) * t }
    }
  }
  return last
}

/** The touch's first down and its lift, in local film frames. */
export function touchFrames(t: { track: TouchPt[]; clock: Clock }) {
  const downs = t.track.filter((p) => p.down)
  const first = downs[0].i
  const lift = t.track.find((p) => !p.down && p.i > first)?.i ?? downs[downs.length - 1].i + 1
  return { press: filmAt(t.clock, first), lift: filmAt(t.clock, lift) }
}

/** A soft fingertip (screen CSS px): lands, presses, follows the drag, lifts away. */
const Fingertip: React.FC<{ track: TouchPt[]; clock: Clock }> = ({ track, clock }) => {
  const f = useCurrentFrame()
  const { press: fs, lift: fe } = touchFrames({ track, clock })
  const tin = interpolate(f, [fs - 7, fs], [0, 1], { ...clamp, easing: rise })
  const tout = interpolate(f, [fe, fe + 9], [0, 1], { ...clamp, easing: rise })
  const o = tin * (1 - tout)
  if (o <= 0.001) return null
  const p = touchPos(track, capAt(clock, f))
  const x = p.x / DPR
  const y = p.y / DPR
  const down = Math.min(interpolate(f, [fs - 2, fs], [0, 1], clamp), interpolate(f, [fe, fe + 2], [1, 0], clamp))
  const scale = (1.3 - 0.3 * tin) * (1 + 0.15 * tout) * (1 - 0.08 * down)
  const D = 54
  const ring = f >= fs && f <= fs + 16 ? (f - fs) / 16 : 0
  return (
    <>
      {ring > 0 && (
        <div
          style={{
            position: 'absolute',
            left: x - D / 2,
            top: y - D / 2,
            width: D,
            height: D,
            borderRadius: '50%',
            border: '2px solid rgba(255,255,255,0.7)',
            transform: `scale(${1 + ring * 0.8})`,
            opacity: (1 - ring) * 0.8,
            zIndex: 6,
          }}
        />
      )}
      <div
        style={{
          position: 'absolute',
          left: x - D / 2,
          top: y - D / 2,
          width: D,
          height: D,
          borderRadius: '50%',
          opacity: o,
          transform: `scale(${scale})`,
          background: `radial-gradient(circle, rgba(255,255,255,${0.5 + 0.15 * down}) 0%, rgba(255,255,255,${0.36 + 0.12 * down}) 46%, rgba(255,255,255,0.14) 62%, rgba(255,255,255,0) 71%)`,
          boxShadow: '0 0 0 1.5px rgba(255,255,255,0.28), 0 6px 18px rgba(0,0,0,0.28)',
          zIndex: 6,
        }}
      />
    </>
  )
}

/** The phone in the slot (slot px), its screen and fingertip. */
export const PhoneView: React.FC<{ shot: PhoneShot; style?: React.CSSProperties }> = ({ shot, style }) => {
  const f = useCurrentFrame()
  const p = placeAt(shot.place, f)
  const w = PHONE.w * p.s
  const h = PHONE.h * p.s
  return (
    <div style={{ position: 'absolute', left: p.x - w / 2, top: p.y - h / 2, ...style }}>
      <PhoneFrame scale={p.s}>
        <Screen screen={shot.screen} />
        {shot.touch && <Fingertip track={shot.touch.track} clock={shot.touch.clock} />}
      </PhoneFrame>
    </div>
  )
}

// ------------------------------------------------------------------- life
/** A desktop window that slides out from behind the phone: `from` -> `to` (centres, slot px) over [at, at+dur). */
export type LifeCard = { shot: Shot; w: number; h: number; at: number; dur: number; from: { x: number; y: number; s: number }; to: { x: number; y: number } }
/** A gentle push over the whole group: scale 1 at frame 0 to `grow` at local frame `end`. */
export type Life = { phone: PhoneShot; cards: LifeCard[]; end: number; grow: number }

export const LifeView: React.FC<{ life: Life; w: number; h: number }> = ({ life, w, h }) => {
  const f = useCurrentFrame()
  const push = interpolate(f, [0, life.end], [1, life.grow], clamp)
  return (
    <div style={{ position: 'absolute', left: 0, top: 0, width: w, height: h, transform: `scale(${push})`, transformOrigin: '50% 50%' }}>
      {life.cards.map((c, i) => {
        const t = interpolate(f, [c.at, c.at + c.dur], [0, 1], { ...clamp, easing: rise })
        const o = interpolate(f, [c.at, c.at + c.dur * 0.4], [0, 1], clamp)
        if (o <= 0) return null
        const x = c.from.x + (c.to.x - c.from.x) * t
        const y = c.from.y + (c.to.y - c.from.y) * t
        const s = c.from.s + (1 - c.from.s) * t
        return (
          <div key={i} style={{ position: 'absolute', left: x - c.w / 2, top: y - c.h / 2, width: c.w, height: c.h, opacity: o, transform: `scale(${s})` }}>
            <BeatWindow shots={[c.shot]} w={c.w} h={c.h} />
          </div>
        )
      })}
      <PhoneView shot={life.phone} />
    </div>
  )
}
