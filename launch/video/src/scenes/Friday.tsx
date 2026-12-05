import React from 'react'
import { interpolate, Sequence, useCurrentFrame } from 'remotion'
import { AppWindow } from '../components/AppWindow'
import { Backdrop } from '../components/Backdrop'
import { Caption, Eyebrow } from '../components/Caption'
import { ChatApproval, IncomingCall, OnCall, PhoneFrame } from '../components/Phone'
import { camAt, mapPoint, type CamKey } from '../lib/camera'
import { clamp, glide, inOut, rise } from '../lib/ease'
import { useLayout } from '../lib/layout'
import { Banner, callLevel, Findings, kf, Sfx, Sheen, Touch, vo, WalkGround, wordAt } from './Friday-parts'
import type { SceneProps } from './registry'

/*
 * Friday -- out on a walk.
 * Film: the desk (the request typed in the rail beside the Proposals folder,
 * the routine made, "I'll call you at three.") recedes; the ground warms and
 * lights drift past; the phone rises and rings; Jatayu reports on the call
 * while the three proposals float beside the phone; the yes; the approval in
 * the chat; one tap; Sent. "Nothing is sent without your yes."
 * Social: starts at the ring.
 */

// The approval as the chat shows it (relay/say.rs "outward"): the reply's
// own words, from friday/sent-mail.
const QUOTE = 'Hi Inês, thank you for the proposal. It fits our budget, but the timeline starts in March, when I’m away. Could we start in April instead?'

// Phone screen px (390x844) of the controls that are touched.
const ACCEPT = { x: 272, y: 688 }
const YES = { x: 42, y: 412 }

export const Friday: React.FC<SceneProps> = ({ spec }) => {
  const { tall, W, H } = useLayout()
  const f = useCurrentFrame()
  const m = spec.marks ?? {}
  const D = spec.duration
  const cue = (id: string) => spec.vo.find((c) => c.id === id)?.at ?? 0
  const J5 = cue('j05_call')
  const S4 = cue('s04_yes')
  const J6 = cue('j06_approve')
  const desk = (m.walk ?? -1) >= 0
  const walk = desk ? m.walk : 0
  const accept = m.accept
  const chat = m.chat

  // --- what the call says, in frames
  const sweepAt = wordAt(vo.j05, J5, 1) // "read"
  const pickAt = wordAt(vo.j05, J5, 5) // "second"
  const fitsAt = wordAt(vo.j05, J5, 6) // "fits"
  const clashAt = wordAt(vo.j05, J5, 12) // "clashes"
  // Film: the findings stay up through the question and leave on Sam's "Yes,
  // do that." Tall: the subtitles carry the words, so the card leaves as the
  // question starts and the phone takes the frame.
  const outAt = tall ? wordAt(vo.j05, J5, 18) - 6 : wordAt(vo.s04, S4, 2) + 4
  const inAt = J5 + 2

  // --- the ring
  const riseA = desk ? walk + 6 : -6
  const riseB = desk ? walk + 34 : 14
  const ringSfx = desk ? m.ring - 6 : 0
  const bursts = [0, 60].map((o) => [ringSfx + o, Math.min(ringSfx + o + 27, accept - 1)] as const)
  const buzz = bursts.some(([a, b]) => f >= a && f <= b) ? Math.sin(f * 2.9) * 1.4 : 0

  // --- where the phone is (centre x, top, scale)
  let cx: number
  let top: number
  let s: number
  if (!tall) {
    // Rises centred and rings; makes room for the findings; back to centre
    // when Sam says yes (the phone alone while Jatayu answers); then aside,
    // larger, as the chat opens, so the tap, "Sent." and the line all land on
    // a phone that is standing still.
    cx = kf(f, [
      [0, 960],
      [J5 - 4, 960],
      [J5 + 26, 1390],
      [outAt, 1390],
      [outAt + 40, 960],
      [chat - 4, 960],
      [chat + 24, 1360],
    ])
    s = kf(f, [
      [0, 1],
      [outAt, 1],
      [outAt + 40, 1.06],
      [chat - 4, 1.1],
      [chat + 24, 1.3],
      [D, 1.335],
    ])
    top = kf(f, [
      [0, 106],
      [outAt, 106],
      [outAt + 40, 540 - 434 * 1.06],
      [chat - 4, 540 - 434 * 1.1],
      [chat + 24, 66],
      [D, 54],
    ])
  } else {
    const cardTop = 740
    cx = 540
    s = kf(f, [
      [0, 1.55],
      [inAt - 2, 1.56],
      [inAt + 24, 1.3],
      [outAt + 4, 1.32],
      [outAt + 36, 1.6],
      [chat - 2, 1.66],
      [chat + 18, 1.95],
      [D, 1.98],
    ])
    top = kf(f, [
      [0, 250],
      [inAt - 2, 244],
      [inAt + 24, cardTop],
      [outAt + 4, cardTop - 6],
      [outAt + 36, 320],
      [chat - 2, 318],
      [chat + 18, 400],
      [D, 392],
    ])
  }
  const lift = kf(f, [
    [riseA, H + 80 - top],
    [riseB, 0],
  ], rise)
  const tiltIn = kf(f, [
    [riseA, 6],
    [riseB, 0],
  ], rise)
  const still = interpolate(f, [chat - 4, chat + 20], [1, 0.3], clamp)
  const sway = Math.sin(f / 37) * 0.45 * still
  // a slow turn in depth while it is held (product-shot drift), flat for the chat
  const flat = interpolate(f, [chat - 6, chat + 18], [1, 0], { ...clamp, easing: glide })
  const amp = tall ? 0.75 : 1
  const rotY = Math.sin((f + 40) / 95) * 6 * amp * flat
  const rotX = Math.cos((f + 10) / 130) * 2.4 * amp * flat
  const bob = Math.sin(f / 21) * 3 * still
  const cy = top + 434 * s + lift + bob

  // --- the walk comes up
  const walkOn = desk ? interpolate(f, [walk - 4, walk + 34], [0, 1], { ...clamp, easing: glide }) : 1
  const phoneVisible = f >= riseA

  const level = (lf: number) => callLevel(lf + accept, { j05: J5, s04: S4, j06: J6 })
  const chatFrom = chat - 2

  return (
    <Backdrop glow={1 - walkOn * 0.4}>
      <WalkGround on={walkOn} W={W} H={H} tall={tall} />

      {desk && <Desk spec={spec} />}
      {desk && <Sfx name="whoosh_slide" at={walk - 4} vol={0.3} dur={36} fadeOut={8} />}

      {/* ---- labels */}
      {desk ? (
        <Eyebrow text="Friday · 15:00" at={walk + 16} until={outAt + 10} style={{ position: 'absolute', left: 300, top: 150 }} />
      ) : (
        <Eyebrow text="Friday · 15:00" at={2} until={inAt + 8} style={{ position: 'absolute', left: 90, top: 118 }} />
      )}

      {/* ---- what Jatayu found */}
      <div style={{ position: 'absolute', left: tall ? 110 : 300, top: tall ? 170 : 236 }}>
        <Findings
          w={tall ? 860 : 740}
          inAt={inAt}
          outAt={outAt}
          sweepAt={sweepAt}
          pickAt={pickAt}
          fitsAt={fitsAt}
          clashAt={clashAt}
          findings={!tall}
        />
      </div>

      {/* ---- the phone */}
      {phoneVisible && (
        <div
          style={{
            position: 'absolute',
            left: 0,
            top: 0,
            width: 414,
            height: 868,
            transformOrigin: '50% 50%',
            transform: `translate(${cx - 207 + buzz}px, ${cy - 434}px) perspective(2200px) rotateX(${rotX}deg) rotateY(${rotY}deg) rotate(${tiltIn + sway}deg) scale(${s})`,
          }}
        >
          <PhoneFrame
            style={{
              boxShadow:
                '0 60px 120px rgba(0,0,0,0.6), 0 0 0 1.5px rgba(255,255,255,0.12), inset 0 0 0 2px rgba(255,255,255,0.06), 24px 30px 90px rgba(255,150,70,0.10)',
            }}
          >
            {f < accept + 8 && (
              <Sequence from={riseA} layout="none">
                <IncomingCall accept={accept - riseA} time="15:00" />
              </Sequence>
            )}
            {f >= accept + 1 && f < chatFrom + 10 && (
              <Sequence from={accept} layout="none">
                <div style={{ position: 'absolute', inset: 0, opacity: interpolate(f, [accept + 1, accept + 7], [0, 1], clamp) }}>
                  <OnCall startSeconds={0} level={level} time="15:00" />
                </div>
              </Sequence>
            )}
            <Banner at={chat - 14} until={chat + 6} text="This reaches someone outside your vault." />
            {f >= chatFrom && (
              <Sequence from={chatFrom} layout="none">
                <div
                  style={{
                    position: 'absolute',
                    inset: 0,
                    opacity: interpolate(f, [chatFrom, chatFrom + 8], [0, 1], clamp),
                    transform: `scale(${interpolate(f, [chatFrom, chatFrom + 12], [1.05, 1], { ...clamp, easing: rise })})`,
                  }}
                >
                  <ChatApproval
                    to="Casa Verde Studio"
                    cc="Ana Ferreira"
                    subject="Re: Your proposal — an April start?"
                    quote={QUOTE}
                    tap={m.tap - chatFrom}
                    sent={m.sent - chatFrom}
                    time="15:04"
                  />
                </div>
              </Sequence>
            )}
            <Touch x={ACCEPT.x} y={ACCEPT.y} at={accept} />
            <Touch x={YES.x} y={YES.y} at={m.tap} />
            <Sheen turn={rotY / 6} />
          </PhoneFrame>
        </div>
      )}

      {/* ---- the line */}
      {tall ? (
        <div style={{ position: 'absolute', left: 0, right: 0, top: 150, display: 'flex', justifyContent: 'center' }}>
          <Caption text={'Nothing is sent\nwithout your yes.'} at={m.caption} variant="hero" accent={['yes']} stagger={1.8} style={{ fontSize: 86 }} />
        </div>
      ) : (
        <div style={{ position: 'absolute', left: 210, top: 430 }}>
          <Caption text={'Nothing is sent\nwithout your yes.'} at={m.caption} variant="hero" align="left" accent={['yes']} stagger={1.8} style={{ fontSize: 88 }} />
        </div>
      )}

      {/* ---- sound */}
      <Sfx name="street_ambience" at={desk ? walk - 6 : 0} vol={0.3} loop dur={D - (desk ? walk - 6 : 0)} fadeOut={14}
        volume={(g) =>
          interpolate(g, desk ? [walk - 6, walk + 36] : [0, 8], [0, 1], clamp) *
          interpolate(g, [J5 - 14, J5], [0.46, 0.2], clamp)
        }
      />
      <Sfx name="phone_ring" at={ringSfx} vol={0.5} dur={accept + 1 - ringSfx} fadeOut={3} />
      <Sfx name="ui_tap" at={accept - 1} vol={0.5} dur={10} />
      <Sfx name="notification" at={chat - 13} vol={0.32} dur={28} />
      <Sfx name="ui_tap" at={m.tap - 1} vol={0.55} dur={10} />
      <Sfx name="sent_swoosh" at={m.sent - 2} vol={0.42} dur={22} />
    </Backdrop>
  )
}

// ------------------------------------------------------------------ the desk (film)

const RAIL_X = 2092 // left edge of the rail (image px)

/** Before leaving: the request typed in the rail beside the Proposals folder, then the routine and the reply. */
const Desk: React.FC<SceneProps> = ({ spec }) => {
  const f = useCurrentFrame()
  const walk = spec.marks?.walk ?? 96
  if (f > walk + 26) return null

  // Typing (captured 6-68) at 2x from film 12; sent at 45; the reply
  // (captured 0-48) at 2.2x; then the clean finished still. A last look at
  // the whole desk (the Proposals folder beside the exchange), then it recedes.
  const send = 45
  const done = send + 22
  const ww = 1440
  const wh = 900
  const cam: CamKey[] = [
    { at: 0, cx: 1440, cy: 900, zoom: 1 },
    { at: 12, cx: 1500, cy: 900, zoom: 1.04 },
    { at: 36, cx: 2200, cy: 1400, zoom: 1.95 },
    { at: send - 3, cx: 2200, cy: 1400, zoom: 2.0 },
    { at: send + 12, cx: 2200, cy: 590, zoom: 2.0 },
    { at: walk - 18, cx: 2240, cy: 590, zoom: 2.1 },
    { at: walk + 4, full: true },
  ]
  const c = camAt(f, cam, 2880, 1800, ww, wh)
  const edge = mapPoint({ x: RAIL_X, y: 0 }, c, 2880, ww, wh).x
  const spot = Math.min(
    interpolate(f, [14, 34], [0, 1], { ...clamp, easing: glide }),
    interpolate(f, [walk - 20, walk - 2], [1, 0], { ...clamp, easing: glide }),
  )

  // Recede: the window drifts back and away as the walk begins.
  const r = interpolate(f, [walk - 2, walk + 22], [0, 1], { ...clamp, easing: inOut })
  const scale = 1 - 0.16 * interpolate(f, [walk - 6, walk + 26], [0, 1], { ...clamp, easing: glide })

  return (
    <>
      <Eyebrow text="Friday" at={4} until={walk + 2} style={{ position: 'absolute', left: 240, top: 76 }} />
      <div
        style={{
          position: 'absolute',
          left: 240,
          top: 140,
          transformOrigin: '50% 45%',
          transform: `translateY(${-r * 30}px) scale(${scale})`,
          opacity: 1 - r,
          filter: r > 0.01 ? `blur(${r * 10}px)` : undefined,
        }}
      >
        <AppWindow
          w={ww}
          h={wh}
          cam={cam}
          layers={[
            { source: { seq: { dir: 'shots/friday/rail-typing', frames: 79, start: 9, rate: 2 } }, to: send + 2 },
            { source: { seq: { dir: 'shots/friday/rail-reply', frames: 66, rate: 2.2, to: 48 } }, from: send, to: done + 6 },
            { source: { still: 'shots/friday/rail-done.png' }, from: done + 2, fade: 4 },
          ]}
        >
          {spot > 0 && (
            <div
              style={{
                position: 'absolute',
                inset: 0,
                opacity: spot,
                background: `linear-gradient(90deg, rgba(6,7,28,0.62) 0px, rgba(6,7,28,0.62) ${Math.max(0, edge - 90)}px, rgba(6,7,28,0) ${Math.max(1, edge - 4)}px)`,
              }}
            />
          )}
        </AppWindow>
      </div>
      <Sfx name="room_tone" at={0} vol={0.4} dur={walk + 20} fadeOut={20} loop />
      <Sfx name="key_typing" at={12} vol={0.4} dur={33} fadeOut={5} />
      <Sfx name="ui_tap" at={send - 1} vol={0.3} dur={8} />
      <Sfx name="card_pop" at={send + 14} vol={0.35} dur={8} />
    </>
  )
}
