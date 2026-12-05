import React from 'react'
import { AbsoluteFill, Easing, useCurrentFrame } from 'remotion'
import { AppWindow } from '../components/AppWindow'
import { Backdrop } from '../components/Backdrop'
import { Caption } from '../components/Caption'
import type { CamKey } from '../lib/camera'
import { envelope, glide, lerp, prog } from '../lib/ease'
import lockIdx from '../../public/shots/private/lock/index.json'
import unlockIdx from '../../public/shots/private/unlock/index.json'
import { Pointer, Sfx, trackKeys, type Track } from './Open-parts'
import type { SceneProps } from './registry'

// 5. Private (film only). Friday evening: the pointer goes to Lock at the foot
// of the app bar and clicks; the lock is instant, and the camera walks into
// the vault -- the window opens out to the whole frame around the frosted
// card, "Sam's vault is locked." The password goes in, Unlock, "Unlocking…",
// and the app comes straight back (no boot screen: the real unlock has
// none), stepping back into its window.

const IMG = { w: 3072, h: 1920 } // every private/* capture is 3072x1920
const back = Easing.bezier(0.33, 0, 0.2, 1) // the window stepping back after the unlock
const CARD_VIEW = { cx: 1536, cy: 1093, zoom: 1.44 } // the card a little above centre, room for the words below

export const Private: React.FC<SceneProps> = ({ spec }) => {
  const f = useCurrentFrame()
  const D = spec.duration
  const m = spec.marks ?? {}
  const lockClick = m.lockClick ?? 24
  const line1 = m.line1 ?? 40
  const line2 = m.line2 ?? 112
  const line3 = m.line3 ?? 168

  // lock: captured 4..34 (pointer travel, press at 34) over film 0..lockClick
  const lockRate = 30 / lockClick
  const locked = lockClick + 1
  // unlock: the dots (captured 0..22; typed 4..21) at real speed as line2
  // lands, then from captured 24 (the pointer's start) to Unlock, the click,
  // "Unlocking…" and the app at 1.6x
  const typeAt = line2 - 8 // captured 0 here
  const moveAt = typeAt + 22 // captured 24 here
  const uRate = 1.6
  const uFilm = (i: number) => (i <= 22 ? typeAt + i : i <= 24 ? moveAt : moveAt + (i - 24) / uRate)
  const unlockClick = uFilm(48)
  const appBack = Math.round(uFilm(60))
  const seqEnd = Math.ceil(uFilm(83))

  // the window: floating -> the whole frame (locked) -> floating again
  const e1 = prog(f, locked, 34, glide)
  // snappy on the way back, so the window clears the words before line3
  const e2 = prog(f, appBack, 26, back)
  const w = lerp(lerp(1560, 1920, e1), 1056, e2)
  const h = lerp(lerp(975, 1080, e1), 660, e2)
  const cy = lerp(540, 406, e2)
  const radius = lerp(lerp(22, 0, e1), 18, e2)
  const dim = 1 - 0.1 * e1 * (1 - e2)

  const cam: CamKey[] = [
    { at: 0, full: true },
    { at: lockClick - 2, cx: 1000, cy: 1320, zoom: 1.6 },
    { at: locked, cx: 1000, cy: 1320, zoom: 1.6 },
    { at: locked + 36, ...CARD_VIEW },
    { at: appBack, cx: 1536, cy: 1080, zoom: 1.52, ease: (t) => t },
    { at: appBack + 26, cx: 1536, cy: 960, zoom: 1, ease: back },
    { at: D, cx: 1536, cy: 960, zoom: 1.04, ease: (t) => t },
  ]

  const keys = [
    ...trackKeys(lockIdx.cursor as Track, (i) => (i - 4) / lockRate, 4, 34),
    ...trackKeys(unlockIdx.cursor as Track, uFilm, 24, 60),
  ]
  // the pointer only while a hand is on it
  const pointerOn = Math.max(envelope(f, -10, locked + 30, 1, 14), envelope(f, moveAt - 2, appBack + 14, 4, 12))

  const capY = 812
  const capStyle: React.CSSProperties = { position: 'absolute', textShadow: '0 2px 30px rgba(5,6,26,0.55)' }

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
              { source: { seq: { dir: 'shots/private/unlock', frames: 84, from: 24, rate: uRate } }, from: moveAt, to: seqEnd },
              { source: { still: 'shots/private/overview.png' }, from: seqEnd },
            ]}
          >
            <Pointer keys={keys} cam={cam} imgW={IMG.w} imgH={IMG.h} w={w} h={h} opacity={pointerOn} />
          </AppWindow>
        </div>

        <AbsoluteFill style={{ alignItems: 'center', top: capY, height: 'auto', bottom: 'auto' }}>
          <Caption text="Your vault lives on your computer, sealed with your key." variant="line" at={line1} until={line2 - 6} maxWidth={1700} style={capStyle} />
          <Caption text="No account. No telemetry. No Jatayu cloud." variant="line" at={line2} until={appBack} outDur={10} stagger={3.4} maxWidth={1700} style={capStyle} />
          <Caption text="Bring your own AI — or run every model on your own machine." variant="line" at={line3} until={D + 20} stagger={2} maxWidth={1700} style={capStyle} />
        </AbsoluteFill>
      </AbsoluteFill>
      <Sfx name="ui_click" at={lockClick - 7} volume={0.3} />
      <Sfx name="lock_click" at={lockClick} volume={0.5} />
      <Sfx name="key_typing" at={typeAt + 4} volume={0.28} dur={20} fadeOut={5} />
      <Sfx name="ui_click" at={unlockClick - 6} volume={0.34} />
      <Sfx name="whoosh_soft" at={appBack} volume={0.16} />
    </Backdrop>
  )
}
