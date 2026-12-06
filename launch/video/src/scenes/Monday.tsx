import React, { useMemo } from 'react'
import { AbsoluteFill, Img, staticFile, useCurrentFrame } from 'remotion'
import j03 from '../../public/audio/vo/j03_seneca.json'
import p01 from '../../public/audio/vo/p01_podcast.json'
import j04 from '../../public/audio/vo/j04_added.json'
import s02 from '../../public/audio/vo/s02_stoics.json'
import s03 from '../../public/audio/vo/s03_bringup.json'
import { AppWindow } from '../components/AppWindow'
import { Backdrop } from '../components/Backdrop'
import { Eyebrow } from '../components/Caption'
import { Cursor, cursorAt, type CursorKey } from '../components/Cursor'
import { mapPoint } from '../lib/camera'
import { envelope, fall, glide, lerp, prog, rise } from '../lib/ease'
import { useLayout } from '../lib/layout'
import type { SceneSpec } from '../timeline'
import { camPath, Glow, join, pl, rectToScreen, retimed, Sfx, still, Underline, wordAt, wordsSaid, type CK, type Frame, type Layer, type Word } from './Monday-kit'
import type { SceneProps } from './registry'

// MONDAY -- a podcast conversation, by voice.
//
// Lantern plays (its artwork, large, flies into the player panel); Sam clicks
// the panel's "Ask about this" (voice.askAboutPlaying: pauses the episode and
// puts the panel away for the rail); Listening while Sam asks; the turn lands
// and the reply streams word for word with Jatayu's voice; the journal entry
// it found rises out of the "Searched" card; then (film only) the second
// exchange and the "Added talking point" card.

const IMG = { imgW: 2880, imgH: 1800 }
const SHOT = 'shots/monday'
const R = {
  artwork: { x: 2090, y: 210, w: 168, h: 168 },
  ask: { x: 2224, y: 811 },
  toolCard: { x: 2132, y: 525.2, w: 696, h: 73.7 },
  talkingPoint: { x: 2132, y: 970, w: 696, h: 108.5 },
  // "Seneca on time" in the journal capture (measured from the pixels)
  wSeneca: { x: 1499, w: 163 },
  wTime: { x: 1747, w: 106 },
  titleBase: 394,
}

const FPS = 30
const endOf = (words: Word[], at: number) => at + Math.ceil(words[words.length - 1].end * FPS)

// Paced for reading (Dec 5 review: "moves too fast"). Everything below is
// derived from the cues and marks in the timeline: the voice lines play at
// their own speed, the text in the rail follows them word for word, captured
// sequences run at 1x (the search and talking-point cards at most 1.5x), each
// camera move takes at least 1.2 s with `glide`, one per idea, and each reply
// is held, finished, for over a second before anything moves on.
function plan(spec: SceneSpec, tall: boolean) {
  const cue = (id: string) => spec.vo.find((c) => c.id === id)
  const m = spec.marks ?? {}
  const D = spec.duration
  const P01 = cue('p01_podcast')!
  const S2 = cue('s02_stoics')!.at
  const J3 = cue('j03_seneca')!.at
  const S3 = cue('s03_bringup')?.at
  const J4 = cue('j04_added')?.at
  const fi = m.journalFlashIn
  const fo = m.journalFlashOut

  // Clara is cut off mid-sentence: that cut is Sam's click on "Ask about
  // this" (it pauses the episode), so the click lands on it, never after.
  const cut = P01.at + (P01.trim ?? Math.round(p01.words[p01.words.length - 1].end * FPS))
  const click = Math.min(cut - 2, (m.voiceStart ?? cut) - 2)
  const vs = click + 1

  // the artwork alone while Clara starts, then it flies into the panel
  const flyA = P01.at + (tall ? 24 : 62)
  const flyB = flyA + (tall ? 36 : 42)
  const curIn = click - (tall ? 38 : 44)
  const curAt = click - (tall ? 8 : 10)

  // turn 1: the bar works it out as Sam finishes (the search card at 1.44x),
  // and the reply follows the voice word for word
  const t42 = J3 + 2
  const t34 = t42 - 3
  const t8 = t34 - 18
  const t0 = t8 - 6
  const j3End = endOf(j03.words, J3)
  const hear1 = S2 - 3

  // camera beats: the rail opens (out), Sam asks (a slow push to the bar),
  // the turn lands (up to the conversation)
  const rev0 = click + 4
  const rev1 = click + 48
  const up1 = J3 + 12
  const up0 = Math.max(rev1 + 30, up1 - 42)

  const turn1 = (f: number) => {
    if (f >= j3End) return Math.min(99, 88 + (f - j3End))
    if (f < t42) return pl(f, [[t0, 0], [t8, 8], [t34, 34], [t42, 42]])
    const n = wordsSaid(j03.words, f, J3)
    return n === 0 ? 42 : 44 + 2 * (Math.min(j03.words.length, n) - 1)
  }
  // the clock runs on until the click (half speed in the film, where the
  // panel is on screen for five seconds and the sequence holds 2.5)
  const podcast = (f: number) => Math.min(74, Math.max(0, tall ? f - (click - 70) : (f - (click - 148)) * 0.5))

  const groups: Layer[][] = [
    retimed(`${SHOT}/podcast-playing`, podcast, 0, vs + 6),
    still(`${SHOT}/voice-listening.png`, vs, hear1, 6),
    retimed(`${SHOT}/hearing-1`, (f) => (f - hear1) % 33, hear1, t0),
  ]

  let u = { u0: 0, u6: 0, u16: 0, u30: 0, u38: 0, j4End: 0, dn0: 0, dn1: 0 }
  if (S3 !== undefined && J4 !== undefined) {
    const s3End = endOf(s03.words, S3)
    const cardAdded = m.cardAdded ?? J4 + 2
    const u30 = cardAdded - 1
    const u16 = u30 - 12
    const u6 = Math.min(u16 - 7, s3End - 1)
    // the full first reply stays on screen (drifting) for over a second once
    // the journal card has gone; then down, landing as Sam's second line and
    // the talking-point card do
    const dn1 = Math.max(fo + 40 + 48, u16 + 3)
    const dn0 = Math.max(fo + 40, dn1 - 52)
    u = { u0: u6 - 5, u6, u16, u30, u38: cardAdded + 1, j4End: endOf(j04.words, J4), dn0, dn1 }
    const turn2 = (f: number) => {
      if (f >= u.j4End) return Math.min(73, 60 + (f - u.j4End))
      if (f < u.u38) return pl(f, [[u.u0, 0], [u.u6, 6], [u.u16, 16], [u.u30, 30], [u.u38, 38]])
      const n = wordsSaid(j04.words, f, J4)
      return n === 0 ? 38 : 40 + 2 * (Math.min(j04.words.length, n) - 1)
    }
    groups.push(
      retimed(`${SHOT}/turn-1`, turn1, t0, j3End + 4),
      still(`${SHOT}/voice-listening-2.png`, j3End + 4, S3),
      retimed(`${SHOT}/hearing-2`, (f) => (f - S3) % 33, S3, u.u0),
      retimed(`${SHOT}/turn-2`, turn2, u.u0, D + 1),
    )
  } else {
    groups.push(retimed(`${SHOT}/turn-1`, turn1, t0, D + 1))
  }
  const layers = join(...groups)

  // ---- camera (image px; `s` = image px -> window px)
  const cam: CK[] = tall
    ? [
        { at: flyA, cx: 2470, cy: 640, s: 1.2 },
        { at: click - 6, cx: 2470, cy: 560, s: 1.22 },
        { at: rev0, cx: 2470, cy: 560, s: 1.22 },
        // the rail in the panel's place, listening
        { at: rev1, cx: 2400, cy: 936, s: 0.66 },
        { at: up0, cx: 2400, cy: 950, s: 0.7 },
        // in to the top as Sam finishes, so the turn lands in frame
        { at: up1, cx: 2460, cy: 560, s: 1.12 },
        { at: fi, cx: 2460, cy: 548, s: 1.18 },
        { at: D, cx: 2460, cy: 540, s: 1.24 },
      ]
    : [
        { at: flyA, cx: 1980, cy: 640, zoom: 1.6 },
        { at: click - 24, cx: 2110, cy: 560, zoom: 1.85 },
        { at: rev0, cx: 2110, cy: 560, zoom: 1.86 },
        // out: the rail has opened beside the episode
        { at: rev1, cx: 1640, cy: 980, zoom: 1.18 },
        // a slow push toward the Listening bar while Sam asks
        { at: up0, cx: 1960, cy: 1200, zoom: 1.5 },
        // up to the conversation as it lands (mascot, question, reply)
        { at: up1, cx: 2270, cy: 478, zoom: 2.3, dip: 0.14 },
        { at: fi - 4, cx: 2270, cy: 488, zoom: 2.36 },
        { at: fo + 4, cx: 2270, cy: 500, zoom: 2.4 },
        ...(S3 !== undefined
          ? [
              { at: u.dn0, cx: 2270, cy: 540, zoom: 2.38 },
              // down to Sam's second line, the talking point and the answer
              { at: u.dn1, cx: 2262, cy: 930, zoom: 2.3 },
              { at: D, cx: 2267, cy: 960, zoom: 2.4 },
            ]
          : [{ at: D, cx: 2270, cy: 505, zoom: 2.4 }]),
      ]

  const cursor: CursorKey[] = [
    { at: curIn, x: 2470, y: 1080 },
    { at: curAt, x: R.ask.x, y: R.ask.y },
    { at: click, x: R.ask.x, y: R.ask.y, click: true },
  ]

  // journal card camera (image px of journal-flash.png; `s` relative to the card)
  const jcam: CK[] = tall
    ? [
        { at: fi - 6, cx: 2148, cy: 512, s: 0.758 },
        { at: fo, cx: 2148, cy: 500, s: 0.776 },
      ]
    : [
        { at: fi - 6, cx: 2150, cy: 556, s: 0.92 },
        { at: fo, cx: 2140, cy: 530, s: 1.0 },
      ]

  return {
    D, S3, J3, J4, vs, click, curIn, fi, fo, t0, t42, j3End, flyA, flyB, up0, layers, cam, cursor, jcam,
    cardAdded: m.cardAdded,
    // the words "Seneca" and "time" in "...about Seneca and time..."
    sayS: wordAt(j03.words, 12, J3),
    sayT: wordAt(j03.words, 14, J3),
  }
}

export const Monday: React.FC<SceneProps> = ({ spec }) => {
  const f = useCurrentFrame()
  const { tall } = useLayout()
  const P = useMemo(() => plan(spec, tall), [spec, tall])

  // window placement
  const W = tall ? { x: 40, y: 220, w: 1000, h: 1100 } : { x: 180, y: 52, w: 1560, h: 975 }
  const FR: Frame = { ...IMG, vw: W.w, vh: W.h }
  const winIn = prog(f, P.flyA - 6, 28, rise)
  const flash = envelope(f, P.fi - 4, P.fo + 2, 14, 14)
  const wsc = (1.04 - 0.04 * winIn) * (1 - 0.03 * flash)
  const place = { x: W.x, y: W.y, sc: wsc, ox: W.x + W.w / 2, oy: W.y + W.h / 2 }
  const cam = camPath(f, P.cam, FR)

  // the Lantern artwork, large, then flying into the panel
  const big = tall ? { cx: 540, cy: 780, size: 640 } : { cx: 960, cy: 548, size: 500 }
  const artIn = prog(f, 0, 18, rise)
  const fly = prog(f, P.flyA, P.flyB - P.flyA, glide)
  const target = rectToScreen(R.artwork, cam, FR, place)
  const push = 1 + 0.035 * prog(f, 0, P.flyA + 10, (t) => t)
  const bigSize = big.size * push * (0.965 + 0.035 * artIn)
  const size = Math.exp(lerp(Math.log(bigSize), Math.log(target.w), fly))
  const acx = lerp(big.cx, target.x + target.w / 2, fly)
  const acy = lerp(big.cy, target.y + target.h / 2, fly)
  const artO = artIn * (1 - prog(f, P.flyB, 6, (t) => t))
  const imgScale = (W.w / IMG.imgW) * cam.zoom * wsc
  const radius = lerp(30, 16 * imgScale, fly)
  const flick = 0.55 + 0.22 * Math.sin(f * 0.37) + 0.14 * Math.sin(f * 0.91 + 1.3) + 0.09 * Math.sin(f * 1.73 + 0.4)

  // cursor (drawn by us so it can fade in and out)
  const cur = cursorAt(f, P.cursor)
  const curO = prog(f, P.curIn, 8, rise) * (1 - prog(f, P.click + 12, 10, fall))
  const curP = cur ? mapPoint(cur, cam, IMG.imgW, W.w, W.h) : null

  // journal card
  const J = tall ? { x: 20, y: 530, w: 1040, h: 480 } : { x: 300, y: 225, w: 1320, h: 560 }
  const JFR: Frame = { ...IMG, vw: J.w, vh: J.h }
  const jc = camPath(f, P.jcam, JFR)
  const tool = rectToScreen(R.toolCard, cam, FR, place)
  // up from the search card on "You wrote...", gone by the flash's end
  const jin = prog(f, P.fi - 4, 18, rise)
  const jout = prog(f, P.fo - 14, 14, fall)
  const jp = jin * (1 - jout)
  const j0 = { cx: tool.x + tool.w / 2, cy: tool.y + tool.h / 2, sc: tool.w / J.w }
  const jsc = lerp(j0.sc, 1, jp)
  const jtx = lerp(j0.cx - (J.x + J.w / 2), 0, jp)
  const jty = lerp(j0.cy - (J.y + J.h / 2), 0, jp)
  const jo = Math.min(1, jp * 2.2)
  const ul = (x: number, w: number, at: number) => {
    const a = mapPoint({ x, y: R.titleBase }, jc, IMG.imgW, J.w, J.h)
    const b = mapPoint({ x: x + w, y: R.titleBase }, jc, IMG.imgW, J.w, J.h)
    return <Underline x={a.x} y={a.y} w={b.x - a.x} p={prog(f, at - 2, 9, rise)} thick={tall ? 4 : 5} />
  }

  // the talking point card landing (film)
  const tpO = P.cardAdded !== undefined ? envelope(f, P.cardAdded, P.cardAdded + 60, 5, 24) * 0.85 : 0
  const tpA = mapPoint({ x: R.talkingPoint.x, y: R.talkingPoint.y }, cam, IMG.imgW, W.w, W.h)
  const tpB = mapPoint({ x: R.talkingPoint.x + R.talkingPoint.w, y: R.talkingPoint.y + R.talkingPoint.h }, cam, IMG.imgW, W.w, W.h)

  // while the conversation is on, the episode page beside the rail steps back
  const spot = prog(f, P.up0, 36, glide)
  const railL = mapPoint({ x: 2096, y: 0 }, cam, IMG.imgW, W.w, W.h).x

  return (
    <Backdrop>
      {/* the app */}
      <div
        style={{
          position: 'absolute',
          left: W.x,
          top: W.y,
          width: W.w,
          height: W.h,
          opacity: winIn,
          transform: `scale(${wsc})`,
          transformOrigin: '50% 50%',
          filter: flash > 0.001 ? `brightness(${1 - 0.55 * flash})` : undefined,
        }}
      >
        <AppWindow layers={P.layers} w={W.w} h={W.h} cam={[{ at: 0, ...cam }]}>
          {spot > 0 && railL > 0 && (
            <div
              style={{
                position: 'absolute',
                left: 0,
                top: 0,
                bottom: 0,
                width: railL,
                background: `linear-gradient(90deg, rgba(5,6,26,${0.55 * spot}) 0%, rgba(5,6,26,${0.5 * spot}) 70%, rgba(5,6,26,${0.32 * spot}) 100%)`,
              }}
            />
          )}
          {tpO > 0 && <Glow r={{ x: tpA.x, y: tpA.y, w: tpB.x - tpA.x, h: tpB.y - tpA.y }} o={tpO} radius={14 * (W.w / IMG.imgW) * cam.zoom} spread={7} />}
          {curP && cur && curO > 0 && (
            <Cursor x={curP.x} y={curP.y} press={cur.press} ring={cur.ring} opacity={curO} scale={Math.min(1.5, Math.max(1, cam.zoom * (W.w / 1560) * 0.85))} />
          )}
        </AppWindow>
      </div>

      {/* Lantern artwork: glow, then the cover itself */}
      {artO > 0 && (
        <>
          <div
            style={{
              position: 'absolute',
              left: acx - size * 1.1,
              top: acy - size * 1.1,
              width: size * 2.2,
              height: size * 2.2,
              borderRadius: '50%',
              background: 'radial-gradient(closest-side, rgba(255,154,61,0.30), rgba(255,120,40,0.10) 55%, transparent 100%)',
              opacity: artO * (1 - fly) * (0.85 + 0.15 * flick),
            }}
          />
          <div
            style={{
              position: 'absolute',
              left: acx - size / 2,
              top: acy - size / 2,
              width: size,
              height: size,
              borderRadius: radius,
              overflow: 'hidden',
              opacity: artO,
              boxShadow: `0 ${30 * (1 - fly)}px ${80 * (1 - fly) + 6}px rgba(0,0,0,${0.55 * (1 - fly) + 0.1}), 0 0 0 1px rgba(255,255,255,${0.1 * (1 - fly)})`,
            }}
          >
            <Img src={staticFile(`${SHOT}/lantern-artwork.png`)} style={{ width: '100%', height: '100%', display: 'block' }} />
            {/* the flame breathes */}
            <div
              style={{
                position: 'absolute',
                inset: 0,
                background: 'radial-gradient(22% 20% at 50% 47%, rgba(255,214,140,0.55), rgba(255,160,70,0.18) 55%, transparent 100%)',
                mixBlendMode: 'screen',
                opacity: (0.35 + 0.4 * flick) * (1 - fly),
              }}
            />
          </div>
        </>
      )}

      {/* the journal entry it found */}
      {jo > 0 && (
        <div
          style={{
            position: 'absolute',
            left: J.x,
            top: J.y,
            width: J.w,
            height: J.h,
            opacity: jo,
            transform: `translate(${jtx}px, ${jty}px) scale(${jsc})`,
            transformOrigin: '50% 50%',
          }}
        >
          <AppWindow layers={[{ source: { still: `${SHOT}/journal-flash.png` } }]} w={J.w} h={J.h} cam={[{ at: 0, ...jc }]} radius={20}>
            {ul(R.wSeneca.x, R.wSeneca.w, P.sayS)}
            {ul(R.wTime.x, R.wTime.w, P.sayT)}
          </AppWindow>
        </div>
      )}

      <AbsoluteFill style={{ pointerEvents: 'none' }}>
        <Eyebrow text="Monday" at={6} until={tall ? P.flyA + 50 : P.flyA - 6} style={{ position: 'absolute', left: tall ? 70 : 150, top: tall ? 150 : 104 }} />
      </AbsoluteFill>

      <Sfx name="whoosh_soft" at={P.flyA - 2} volume={0.18} />
      <Sfx name="ui_tap" at={P.click - 1} volume={0.5} />
      <Sfx name="whoosh_soft" at={P.fi - 6} volume={0.22} />
      {P.cardAdded !== undefined && <Sfx name="card_pop" at={P.cardAdded} volume={0.45} />}
    </Backdrop>
  )
}

