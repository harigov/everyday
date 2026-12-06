import React from 'react'
import { interpolate, Sequence, useCurrentFrame } from 'remotion'
import { AppWindow } from '../components/AppWindow'
import { Backdrop } from '../components/Backdrop'
import { Caption, Eyebrow } from '../components/Caption'
import { ChatApproval, IncomingCall, OnCall, PhoneFrame } from '../components/Phone'
import { camAt, mapPoint, type CamKey } from '../lib/camera'
import { clamp, glide, inOut, rise } from '../lib/ease'
import { useLayout } from '../lib/layout'
import { Banner, callLevel, Findings, fridayTimes, kf, Sfx, Sheen, Touch, WalkGround } from './Friday-parts'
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
  const t = fridayTimes(spec)
  const { J5, S4, J6, walk, desk, accept, chat, tap, sent, caption, inAt, outAt } = t
  const D = spec.duration

  // --- the ring: the phone comes up into its first ring; at most two before the answer
  const riseA = desk ? t.ring - 20 : t.ring - 6
  const riseB = desk ? t.ring + 8 : t.ring + 14
  const ringSfx = desk ? t.ring - 6 : t.ring
  const bursts = [0, 60].map((o) => [ringSfx + o, Math.min(ringSfx + o + 27, accept - 1)] as const)
  const buzz = bursts.some(([a, b]) => f >= a && f <= b) ? Math.sin(f * 2.9) * 1.4 : 0

  // The phone takes its chat place (aside and larger in the film, larger in
  // the tall cut) as the notification arrives, so the approval opens on a
  // phone that is standing still and can be read before the tap.
  const asideA = chat - 20
  const asideB = chat + 6

  // --- where the phone is (centre x, top, scale)
  let cx: number
  let top: number
  let s: number
  if (!tall) {
    // Rises centred and rings; makes room for the findings; back to centre
    // when Sam says yes (the phone alone while Jatayu answers); then aside,
    // larger, as the chat arrives, so the tap, "Sent." and the line all land
    // on a phone that is standing still.
    cx = kf(f, [
      [0, 960],
      [J5 - 4, 960],
      [J5 + 26, 1390],
      [outAt, 1390],
      [outAt + 40, 960],
      [asideA, 960],
      [asideB, 1360],
    ])
    s = kf(f, [
      [0, 1],
      [outAt, 1],
      [outAt + 40, 1.06],
      [asideA, 1.1],
      [asideB, 1.3],
      [D, 1.335],
    ])
    top = kf(f, [
      [0, 106],
      [outAt, 106],
      [outAt + 40, 540 - 434 * 1.06],
      [asideA, 540 - 434 * 1.1],
      [asideB, 66],
      [D, 54],
    ])
  } else {
    cx = 540
    s = kf(f, [
      [0, 1.55],
      [inAt - 2, 1.56],
      [inAt + 24, TALL.phoneS],
      [outAt + 4, TALL.phoneS + 0.02],
      [outAt + 36, 1.6],
      [asideA, 1.66],
      [asideB, 1.95],
      [D, 1.98],
    ])
    top = kf(f, [
      [0, 250],
      [inAt - 2, 244],
      [inAt + 24, TALL.phoneTop],
      [outAt + 4, TALL.phoneTop - 6],
      [outAt + 36, 320],
      [asideA, 318],
      [asideB, 400],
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
  const still = interpolate(f, [asideA, asideB + 16], [1, 0.3], clamp)
  const sway = Math.sin(f / 37) * 0.45 * still
  // a slow turn in depth while it is held (product-shot drift), flat for the chat
  const flat = interpolate(f, [asideA - 2, asideB + 10], [1, 0], { ...clamp, easing: glide })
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
      <div style={{ position: 'absolute', left: tall ? TALL.cardLeft : 300, top: tall ? TALL.cardTop : 236 }}>
        <Findings
          w={tall ? TALL.cardW : 740}
          inAt={inAt}
          outAt={outAt}
          sweepAt={t.sweepAt}
          pickAt={t.pickAt}
          fitsAt={t.fitsAt}
          clashAt={t.clashAt}
          findings
          gap={tall ? 28 : 40}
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
                    tap={tap - chatFrom}
                    sent={sent - chatFrom}
                    time="15:04"
                  />
                </div>
              </Sequence>
            )}
            <Touch x={ACCEPT.x} y={ACCEPT.y} at={accept} />
            <Touch x={YES.x} y={YES.y} at={tap} />
            <Sheen turn={rotY / 6} />
          </PhoneFrame>
        </div>
      )}

      {/* ---- the line, big, held to the end */}
      {tall ? (
        <div style={{ position: 'absolute', left: 0, right: 0, top: 150, display: 'flex', justifyContent: 'center' }}>
          <Caption text={'Nothing is sent\nwithout your yes.'} at={caption} variant="hero" accent={['yes']} stagger={2.2} inDur={18} style={{ fontSize: 86 }} />
        </div>
      ) : (
        <div style={{ position: 'absolute', left: 210, top: 430 }}>
          <Caption text={'Nothing is sent\nwithout your yes.'} at={caption} variant="hero" align="left" accent={['yes']} stagger={2.2} inDur={18} style={{ fontSize: 88 }} />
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
      <Sfx name="ui_tap" at={tap - 1} vol={0.55} dur={10} />
      <Sfx name="sent_swoosh" at={sent - 2} vol={0.42} dur={22} />
    </Backdrop>
  )
}

// The tall cut's call layout: the proposals card (with the two findings under
// it) on top, the phone below it.
const TALL = { cardLeft: 140, cardTop: 132, cardW: 800, phoneTop: 846, phoneS: 1.18 }

// ------------------------------------------------------------------ the desk (film)

const RAIL_X = 2092 // left edge of the rail (image px)

// The captures (friday.manifest.json): rail-typing types two characters a
// frame and is complete at frame 68; rail-reply is sent at 0, the "Created
// routine" card is done at 30 and "I'll call you at three." finished at 48.
const TYPED = 68
const CARD_DONE = 30
const REPLY_DONE = 48
const TYPE_RATE = 0.25 // two characters every four frames: 15 a second
const REPLY_RATE = 1.25
/** Frames the finished exchange is held, readable, before the desk recedes. */
const HOLD = 48

/** Before leaving: the request typed in the rail beside the Proposals folder, then the routine and the reply. */
const Desk: React.FC<SceneProps> = ({ spec }) => {
  const f = useCurrentFrame()
  const walk = spec.marks?.walk ?? 130
  if (f > walk + 26) return null

  // Worked back from the walk: the window recedes from walk - 2 (opacity) and
  // the finished reply is held HOLD frames before that; the reply plays at
  // 1.25x before it; the typing (15 characters a second) ends a beat before
  // the send, so the scene opens on the request most of the way typed and
  // the camera arrives on the composer for its last words. The request is
  // read again in the sent bubble through the hold.
  const done = walk - 2 - HOLD
  const send = done - Math.ceil(REPLY_DONE / REPLY_RATE)
  const typed = send - 5
  const typeFrom = Math.max(6, Math.round(TYPED - typed * TYPE_RATE))
  const cardAt = send + Math.round(CARD_DONE / REPLY_RATE)
  const ww = 1440
  const wh = 900
  const cam: CamKey[] = [
    { at: 0, cx: 1440, cy: 900, zoom: 1 },
    { at: 8, cx: 1480, cy: 920, zoom: 1.03 },
    { at: 26, cx: 2200, cy: 1400, zoom: 1.95 },
    { at: send - 1, cx: 2200, cy: 1400, zoom: 2.0 },
    // up to the exchange as it is sent (quick, so the empty rail between barely shows)
    { at: send + 11, cx: 2200, cy: 590, zoom: 2.0 },
    { at: walk - 6, cx: 2220, cy: 600, zoom: 2.1 },
    { at: walk + 24, cx: 1900, cy: 760, zoom: 1.5 },
  ]
  const c = camAt(f, cam, 2880, 1800, ww, wh)
  const edge = mapPoint({ x: RAIL_X, y: 0 }, c, 2880, ww, wh).x
  const spot = Math.min(
    interpolate(f, [10, 26], [0, 1], { ...clamp, easing: glide }),
    interpolate(f, [walk - 24, walk - 2], [1, 0], { ...clamp, easing: glide }),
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
            { source: { seq: { dir: 'shots/friday/rail-typing', frames: 79, from: typeFrom, to: TYPED, rate: TYPE_RATE } }, to: send + 2 },
            { source: { seq: { dir: 'shots/friday/rail-reply', frames: 66, rate: REPLY_RATE, to: REPLY_DONE } }, from: send, to: done + 6 },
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
      <Sfx name="key_typing" at={0} vol={0.3} dur={typed} fadeOut={6} />
      <Sfx name="ui_tap" at={send - 1} vol={0.3} dur={8} />
      <Sfx name="card_pop" at={cardAt} vol={0.35} dur={8} />
    </>
  )
}
