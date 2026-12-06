import React from 'react'
import { AbsoluteFill, Easing, useCurrentFrame } from 'remotion'
import { AppWindow } from '../components/AppWindow'
import { Backdrop } from '../components/Backdrop'
import { Caption } from '../components/Caption'
import type { CamKey } from '../lib/camera'
import { envelope, glide, inOut, lerp, prog } from '../lib/ease'
import { XFADE } from '../timeline'
import lockIdx from '../../public/shots/private/lock/index.json'
import unlockIdx from '../../public/shots/private/unlock/index.json'
import { Pointer, Sfx, trackKeys, type Track } from './Open-parts'
import type { SceneProps } from './registry'

// 5. Private (film only). Friday evening: the pointer goes to Lock at the foot
// of the app bar and clicks; the lock is instant, and the camera walks into
// the vault -- the window opens out to the whole frame around the frosted
// card, "Sam's vault is locked." The password goes in, Unlock, and as
// "Unlocking…" shows the window steps back, the app coming straight back
// inside it (no boot screen: the real unlock has none).
//
// The three lines stack under the card and stay: each arrives at its mark
// and nothing leaves before it has been read, so the scene ends on all three
// together under the open app.
//
// Paced to be followed (Dec 5 review): the app is seen whole before the
// push to Lock; the lock screen is seen whole as the window opens out, and
// only then does the camera ease in to the card for the password; the step
// back after Unlock takes most of two seconds. Every move eases in and out.

const IMG = { w: 3072, h: 1920 } // every private/* capture is 3072x1920
const back = Easing.bezier(0.6, 0, 0.3, 1) // the window stepping back after the unlock (in and out)
const CARD_VIEW = { cx: 1536, cy: 1093, zoom: 1.44 } // the card a little above centre, room for the words below
const LINE3_MIN = 100 // frames line 3 is on screen before the cut, at least
const ROW = 80 // between the stacked lines

export const Private: React.FC<SceneProps> = ({ spec }) => {
  const f = useCurrentFrame()
  const D = spec.duration
  const m = spec.marks ?? {}
  const lockClick = m.lockClick ?? 28
  const line1 = m.line1 ?? 48
  const line2 = m.line2 ?? 132
  const line3 = Math.min(m.line3 ?? 200, D - XFADE / 2 - LINE3_MIN)

  // lock: captured 4..34 (pointer travel, press at 34) over film 0..lockClick,
  // at about real speed
  const lockRate = Math.min(1.5, 30 / lockClick)
  const locked = lockClick + 1
  // unlock, all at real speed: the dots (captured 0..22; typed 4..21) as line2
  // lands, then from captured 25 (the pointer's start) to Unlock (pressed at
  // 48), "Unlocking…" and the app (60)
  const typeAt = line2 - 16 // captured 0 here
  const moveAt = typeAt + 23 // captured 25 here
  const uFilm = (i: number) => (i <= 22 ? typeAt + i : i <= 25 ? moveAt - (25 - i) / 3 : moveAt + (i - 25))
  const unlockClick = uFilm(48)
  const appBack = Math.round(uFilm(60))
  const seqEnd = Math.ceil(uFilm(83))
  // the window steps back as the pointer reaches Unlock, so that it has
  // mostly cleared the lines' rows as line 3 arrives; the camera has been
  // easing out since the pointer set off, so the app comes back already
  // seen nearly whole rather than as a close crop
  const stepAt = Math.min(Math.round(unlockClick) - 4, line3 - 18)
  const STEP = 54

  // the window: floating -> the whole frame (locked) -> floating again
  const OPEN = 40 // the window opening out to the frame around the lock screen
  const e1 = prog(f, locked, OPEN, glide)
  const e2 = prog(f, stepAt, STEP, back)
  // the lock screen is held whole, then the camera eases in to the card,
  // arriving as the password starts
  const pushAt = locked + OPEN + 14
  const pushEnd = Math.max(pushAt + 24, typeAt + 2)
  const w = lerp(lerp(1560, 1920, e1), 1056, e2)
  const h = lerp(lerp(975, 1080, e1), 660, e2)
  const cy = lerp(540, 406, e2)
  const radius = lerp(lerp(22, 0, e1), 18, e2)
  // the frosted lock screen sits a touch dim; the app wakes from dim to full
  // as it steps back, so the lines over it stay legible
  const wake = prog(f, appBack, 30, inOut)
  const dim = f < appBack ? 1 - 0.1 * e1 : lerp(0.64, 1, wake)

  const cam: CamKey[] = [
    { at: 0, cx: 1536, cy: 960, zoom: 1 },
    { at: 4, cx: 1536, cy: 960, zoom: 1 },
    { at: locked, cx: 1200, cy: 1220, zoom: 1.2, ease: inOut },
    { at: locked + OPEN, cx: 1536, cy: 1000, zoom: 1.04, ease: inOut },
    { at: pushAt, cx: 1536, cy: 1010, zoom: 1.06, ease: (t) => t },
    { at: pushEnd, ...CARD_VIEW, ease: inOut },
    { at: moveAt, cx: 1536, cy: 1086, zoom: 1.47, ease: (t) => t },
    { at: stepAt + STEP, cx: 1536, cy: 960, zoom: 1, ease: inOut },
    { at: D, cx: 1536, cy: 960, zoom: 1.04, ease: (t) => t },
  ]

  const keys = [
    ...trackKeys(lockIdx.cursor as Track, (i) => (i - 4) / lockRate, 4, 34),
    ...trackKeys(unlockIdx.cursor as Track, uFilm, 25, 60),
  ]
  // the pointer only while a hand is on it
  const pointerOn = Math.max(envelope(f, -10, locked + 26, 1, 14), envelope(f, moveAt - 2, appBack + 10, 4, 12))

  const capY = 772
  const capStyle: React.CSSProperties = { position: 'absolute', textShadow: '0 2px 30px rgba(5,6,26,0.6)' }

  return (
    <Backdrop>
      <AbsoluteFill>
        <div style={{ position: 'absolute', left: 960 - w / 2, top: cy - h / 2, filter: dim < 1 ? `brightness(${dim})` : undefined }}>
          <AppWindow
            imgW={IMG.w}
            imgH={IMG.h}
            w={w}
            h={h}
            radius={radius}
            cam={cam}
            layers={[
              { source: { seq: { dir: 'shots/private/lock', frames: 58, from: 4, rate: lockRate } }, from: 0, to: locked },
              { source: { still: 'shots/private/lock-screen.png' }, from: locked, to: typeAt },
              { source: { seq: { dir: 'shots/private/unlock', frames: 84, from: 0, to: 22 } }, from: typeAt, to: moveAt },
              { source: { seq: { dir: 'shots/private/unlock', frames: 84, from: 25 } }, from: moveAt, to: seqEnd },
              { source: { still: 'shots/private/overview.png' }, from: seqEnd },
            ]}
          >
            <Pointer keys={keys} cam={cam} imgW={IMG.w} imgH={IMG.h} w={w} h={h} opacity={pointerOn} />
          </AppWindow>
        </div>

        <AbsoluteFill style={{ alignItems: 'center', top: capY, height: 'auto', bottom: 'auto' }}>
          <Caption text="Your vault lives on your computer, sealed with your key." variant="line" at={line1} stagger={2.8} inDur={20} maxWidth={1700} style={capStyle} />
          <Caption text="No account. No telemetry. No Jatayu cloud." variant="line" at={line2} stagger={3.6} inDur={20} maxWidth={1700} style={{ ...capStyle, top: ROW }} />
          <Caption text="Bring your own AI — or run every model on your own machine." variant="line" at={line3} stagger={2.4} inDur={20} maxWidth={1700} style={{ ...capStyle, top: 2 * ROW }} />
        </AbsoluteFill>
      </AbsoluteFill>
      <Sfx name="ui_click" at={lockClick - 7} volume={0.3} />
      <Sfx name="lock_click" at={lockClick} volume={0.5} />
      <Sfx name="key_typing" at={typeAt + 4} volume={0.28} dur={20} fadeOut={5} />
      <Sfx name="ui_click" at={unlockClick - 6} volume={0.34} />
      <Sfx name="whoosh_soft" at={stepAt + 2} volume={0.16} />
    </Backdrop>
  )
}
