import React from 'react'
import { interpolate, Sequence, useCurrentFrame } from 'remotion'
import { AppWindow } from '../components/AppWindow'
import { Backdrop } from '../components/Backdrop'
import { Caption, Eyebrow } from '../components/Caption'
import { ChatApproval, IncomingCall, OnCall, PhoneFrame } from '../components/Phone'
import { camAt, camTransform, type CamKey } from '../lib/camera'
import { clamp, glide, inOut, prog, rise } from '../lib/ease'
import { useLayout } from '../lib/layout'
import { Banner, callLevel, Findings, fridayTimes, kf, Sfx, Sheen, Touch, WalkGround } from './Friday-parts'
import type { SceneProps } from './registry'
import { GoldMark } from './Thursday-parts'

/*
 * Friday -- out on a walk.
 * Film: the desk (the request typed in the rail beside the Proposals folder,
 * the three files in view and marked, the routine made, "I'll call you at
 * three.") recedes; the ground warms and lights drift past; the phone rises
 * as it starts to ring and is answered on the second ring; Jatayu reports
 * on the call while the three proposals float beside the phone; the yes;
 * the phone steadies, the approval opens in the chat and is held to read;
 * one tap; Sent. "Nothing is sent without your yes."
 * Social: starts on the phone already ringing.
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

  // --- the ring. Film: once the desk has gone and the walk is up, the phone
  // rises (1 s, eased) as its first ring starts and is answered on the
  // second. Social: the scene comes in on the phone already in hand and
  // ringing (a short settle, no big move under the crossfade).
  const riseA = desk ? t.ring - 8 : 0
  const riseB = desk ? t.ring + 22 : 26
  const ringSfx = desk ? t.ring - 3 : t.ring
  // phone_ring.wav: rings 0-36 and 60-96 (frames)
  const bursts = [0, 60].map((o) => [ringSfx + o, Math.min(ringSfx + o + 27, accept - 1)] as const)
  const buzz = bursts.some(([a, b]) => f >= a && f <= b) ? Math.sin(f * 2.9) * 1.4 : 0

  // The phone takes its chat place (aside and larger in the film, larger in
  // the tall cut) and stops moving before the approval opens, so it is read
  // on a phone standing still before the tap.
  const asideA = chat - 30
  const asideB = chat - 2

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
    [riseA, desk ? H + 80 - top : 90],
    [riseB, 0],
  ], rise)
  const tiltIn = kf(f, [
    [riseA, desk ? 6 : 2],
    [riseB, 0],
  ], rise)
  const still = interpolate(f, [asideA, asideB], [1, 0.15], { ...clamp, easing: glide })
  const sway = Math.sin(f / 37) * 0.45 * still
  // a slow turn in depth while it is held (product-shot drift), flat for the chat
  const flat = interpolate(f, [asideA, asideB], [1, 0], { ...clamp, easing: glide })
  const amp = tall ? 0.75 : 1
  const rotY = Math.sin((f + 40) / 95) * 6 * amp * flat
  const rotX = Math.cos((f + 10) / 130) * 2.4 * amp * flat
  const bob = Math.sin(f / 21) * 3 * still
  const cy = top + 434 * s + lift + bob

  // --- the walk comes up as the desk recedes
  const walkOn = desk ? interpolate(f, [walk - 6, walk + 36], [0, 1], { ...clamp, easing: glide }) : 1
  const phoneVisible = f >= riseA

  const level = (lf: number) => callLevel(lf + accept, { j05: J5, s04: S4, j06: J6 })
  const chatFrom = chat - 2

  return (
    <Backdrop glow={1 - walkOn * 0.4}>
      <WalkGround on={walkOn} W={W} H={H} tall={tall} />

      {desk && <Desk spec={spec} />}
      {desk && <Sfx name="whoosh_slide" at={walk - 6} vol={0.26} dur={40} fadeOut={10} />}

      {/* ---- labels */}
      {desk ? (
        <Eyebrow text="Friday · 15:00" at={walk + 14} until={outAt + 10} style={{ position: 'absolute', left: 300, top: 150 }} />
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
            {f >= accept + 1 && f < chatFrom + 13 && (
              <Sequence from={accept} layout="none">
                <div style={{ position: 'absolute', inset: 0, opacity: interpolate(f, [accept + 1, accept + 7], [0, 1], clamp) }}>
                  <OnCall startSeconds={0} level={level} time="15:00" />
                </div>
              </Sequence>
            )}
            <Banner at={chat - 16} until={chat + 6} text="This reaches someone outside your vault." />
            {f >= chatFrom && (
              <Sequence from={chatFrom} layout="none">
                <div
                  style={{
                    position: 'absolute',
                    inset: 0,
                    opacity: interpolate(f, [chatFrom, chatFrom + 12], [0, 1], { ...clamp, easing: glide }),
                    transform: `scale(${interpolate(f, [chatFrom, chatFrom + 16], [1.04, 1], { ...clamp, easing: rise })})`,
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
      <Sfx name="notification" at={chat - 15} vol={0.32} dur={28} />
      <Sfx name="ui_tap" at={tap - 1} vol={0.55} dur={10} />
      <Sfx name="sent_swoosh" at={sent - 2} vol={0.42} dur={22} />
    </Backdrop>
  )
}

// The tall cut's call layout: the proposals card (with the two findings under
// it) on top, the phone below it.
const TALL = { cardLeft: 140, cardTop: 132, cardW: 800, phoneTop: 846, phoneS: 1.18 }

// ------------------------------------------------------------------ the desk (film)

// The captures (friday.manifest.json): rail-typing types two characters a
// frame and is complete at frame 68; rail-reply is sent at 0, the "Created
// routine" card is done at 30 and "I'll call you at three." finished at 48.
const TYPED = 68
const CARD_DONE = 30
const REPLY_DONE = 48
const TYPE_RATE = 0.25 // two characters every four frames: 15 a second
const REPLY_RATE = 1.25
/** Frames the finished exchange is held, readable beside the files, before the desk recedes. */
const HOLD = 40
/** The three proposals in the list beside the rail (rail-typing image px). */
const FILES = { x: 204, y: 280, w: 1860, h: 320 }

/**
 * Before leaving: the request typed in the rail beside the Proposals folder,
 * then the routine and the reply. The camera stays wide enough to keep the
 * three files and the rail together throughout (the request is about those
 * files), with a gold mark around the files as the request is read.
 */
const Desk: React.FC<SceneProps> = ({ spec }) => {
  const f = useCurrentFrame()
  const walk = spec.marks?.walk ?? 130
  if (f > walk + 28) return null

  // Worked back from the walk: the window recedes from walk - 4, and the
  // finished reply is held HOLD frames before that; the reply plays at
  // 1.25x before it; the typing (15 characters a second) ends a beat before
  // the send, so the scene opens on the request most of the way typed, its
  // last words typed on screen; it is read again in the sent bubble.
  const done = walk - 4 - HOLD
  const send = done - Math.ceil(REPLY_DONE / REPLY_RATE)
  const typed = send - 5
  const typeFrom = Math.max(6, Math.round(TYPED - typed * TYPE_RATE))
  const cardAt = send + Math.round(CARD_DONE / REPLY_RATE)
  const ww = 1500
  const wh = 938
  // One slow push across the whole desk, never closer than 1.07, so the
  // breadcrumb ("Files > Documents > Proposals"), the three files, the rail
  // and its composer all stay in frame while the request is typed, sent and
  // answered; the eye is led by the typing, the bubble and the gold mark.
  const cam: CamKey[] = [
    { at: 0, cx: 1440, cy: 900, zoom: 1 },
    { at: walk - 4, cx: 1530, cy: 925, zoom: 1.07 },
    { at: walk + 24, cx: 1530, cy: 925, zoom: 1.09 },
  ]
  const c = camAt(f, cam, 2880, 1800, ww, wh)
  const ct = camTransform(c, 2880, ww, wh)
  const markT = Math.min(prog(f, 22, 24), 1 - prog(f, walk - 12, 12))

  // Recede: the window drifts back and away as the walk begins.
  const r = interpolate(f, [walk - 4, walk + 24], [0, 1], { ...clamp, easing: inOut })
  const scale = 1 - 0.16 * interpolate(f, [walk - 6, walk + 26], [0, 1], { ...clamp, easing: glide })

  return (
    <>
      <Eyebrow text="Friday" at={4} until={walk + 2} style={{ position: 'absolute', left: 144, top: 58 }} />
      <div
        style={{
          position: 'absolute',
          left: 210,
          top: 112,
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
          {markT > 0 && (
            <div style={{ position: 'absolute', left: ct.tx, top: ct.ty }}>
              <GoldMark rect={FILES} k={ct.scale} t={markT} glow={0.8} />
            </div>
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
