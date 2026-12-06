import React, { useMemo } from 'react'
import { AbsoluteFill, useCurrentFrame } from 'remotion'
import j03 from '../../public/audio/vo/j03_seneca.json'
import p01 from '../../public/audio/vo/p01_podcast.json'
import j04 from '../../public/audio/vo/j04_added.json'
import s03 from '../../public/audio/vo/s03_bringup.json'
import { AppWindow } from '../components/AppWindow'
import { Backdrop } from '../components/Backdrop'
import { Eyebrow } from '../components/Caption'
import { Cursor, cursorAt, type CursorKey } from '../components/Cursor'
import { mapPoint, type Cam } from '../lib/camera'
import { envelope, fall, glide, lerp, prog, rise } from '../lib/ease'
import { useLayout } from '../lib/layout'
import type { SceneSpec } from '../timeline'
import {
  boxAt,
  camPath,
  frameOf,
  Glow,
  join,
  pl,
  rectToScreen,
  retimed,
  Sfx,
  still,
  Underline,
  wordAt,
  wordsSaid,
  type Box,
  type BoxKey,
  type CK,
  type Frame,
  type Layer,
  type Word,
} from './Monday-kit'
import type { SceneProps } from './registry'

// MONDAY -- a podcast conversation, by voice.
//
// Straight onto the app: Feed, the Lantern episode playing with the player
// panel open, held wide so it reads as a podcast inside Jatayu while Clara
// talks; then in to the episode and the player. Sam clicks the panel's "Ask
// about this" (voice.askAboutPlaying: pauses the episode, the rail opens in
// the panel's place); Listening while Sam asks; the turn lands and the reply
// streams word for word beside the paused episode; the journal entry it found
// rises out of the "Searched" card; then (film only) the second exchange and
// the "Added talking point" card. The episode stays in frame throughout.
//
// Tall cut: the wide app splits into a stack -- the episode on top, the
// player (then the rail) below -- so both are always on screen and legible.

const IMG = { imgW: 2880, imgH: 1800 }
const SHOT = 'shots/monday'
const R = {
  ask: { x: 2224, y: 811 },
  toolCard: { x: 2132, y: 525.2, w: 696, h: 73.7 },
  talkingPoint: { x: 2132, y: 970, w: 696, h: 108.5 },
  // "Seneca on time" in the journal capture (measured from the pixels)
  wSeneca: { x: 1499, w: 163 },
  wTime: { x: 1747, w: 106 },
  titleBase: 394,
  railX: 2096,
}
// Opening the rail squeezes the episode page: its header moves by this much
// between podcast-playing and voice-listening (measured on the title and art).
const REFLOW = { dx: -179, dy: 70 }

// Film windows: one under the day label for the wide opening (the whole app);
// then a larger one so the rail reads beside the episode.
const W0: Box = { x: 192, y: 150, w: 1536, h: 900 }
const WB: Box = { x: 90, y: 30, w: 1740, h: 1020 }
// Tall: the wide app, then the stack (episode on top, player/rail below).
// The episode card starts as the wide window's top strip (the same pixels),
// so the split is seamless; the rail's card is shorter while it only listens.
const TA: Box = { x: 40, y: 330, w: 1000, h: 625 }
const TA_TOP: Box = { ...TA, h: 260 }
const TE: Box = { x: 40, y: 190, w: 1000, h: 400 }
const TM: Box = { x: 40, y: 614, w: 1000, h: 880 }
const TM_LISTEN: Box = { ...TM, h: 540 }

const FPS = 30
const endOf = (words: Word[], at: number) => at + Math.ceil(words[words.length - 1].end * FPS)

// Paced for reading (Dec 5 reviews: "moves too fast", "unclear what's
// happening"). Everything is derived from the cues and marks: the voice lines
// play at their own speed, the rail follows them word for word, captured
// sequences run at 1x (the search and talking-point cards at most 1.5x), every
// camera move takes at least 0.6 s with `glide`, the wide view is established
// before any push, and each reply is held, finished, before anything moves on.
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

  // wide on the app while Clara starts, then in to the episode and player
  const wide1 = P01.at + (tall ? 26 : 56)
  const curIn = click - (tall ? 34 : 44)
  const curAt = click - (tall ? 8 : 10)
  const in1 = Math.min(wide1 + (tall ? 48 : 84), curIn - (tall ? 0 : 30))

  // turn 1: the bar works it out as Sam finishes (the search card at 1.44x),
  // and the reply follows the voice word for word
  const t42 = J3 + 2
  const t34 = t42 - 3
  const t8 = t34 - 18
  const t0 = t8 - 6
  const j3End = endOf(j03.words, J3)
  const hear1 = S2 - 3

  // camera beats: out as the rail opens (the episode pauses beside it), a
  // slow push while Sam asks, in to the conversation as the turn lands
  const rev0 = click + 6
  const rev1 = click + (tall ? 48 : 56)
  const up1 = J3 + (tall ? 8 : 12)
  const up0 = Math.max(rev1 + 30, up1 - (tall ? 40 : 44))

  const turn1 = (f: number) => {
    if (f >= j3End) return Math.min(99, 88 + (f - j3End))
    if (f < t42) return pl(f, [[t0, 0], [t8, 8], [t34, 34], [t42, 42]])
    const n = wordsSaid(j03.words, f, J3)
    return n === 0 ? 42 : 44 + 2 * (Math.min(j03.words.length, n) - 1)
  }
  // the clock runs on until the click (half speed in the film, where the
  // player is on screen for eight seconds and the sequence holds 2.5)
  const podcast = (f: number) => Math.min(74, Math.max(0, tall ? f - (click - 70) : (f - (click - 148)) * 0.5))

  const groups: Layer[][] = [
    // the click swaps the panel for the rail at once, as the app does
    retimed(`${SHOT}/podcast-playing`, podcast, 0, vs),
    still(`${SHOT}/voice-listening.png`, vs, hear1),
    retimed(`${SHOT}/hearing-1`, (f) => (f - hear1) % 33, hear1, t0),
  ]

  let u = { u0: 0, u6: 0, u16: 0, u30: 0, u38: 0, j4End: 0, dn0: 0, dn1: 0 }
  if (S3 !== undefined && J4 !== undefined) {
    const s3End = endOf(s03.words, S3)
    const cardAdded = m.cardAdded ?? J4 + 2
    const u30 = cardAdded - 1
    const u16 = u30 - 12
    const u6 = Math.min(u16 - 7, s3End - 1)
    // the full first reply stays on screen for over a second once the
    // journal card has gone; then down a little, landing as Sam's second
    // line and the talking-point card do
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

  // The tall cut's episode card: the player screen until the click, then the
  // paused episode (the same in every rail capture), cut with the click.
  const eLayers = join(retimed(`${SHOT}/podcast-playing`, podcast, 0, vs), still(`${SHOT}/voice-listening.png`, vs, D + 1))

  // ---- windows (frame px)
  const boxes: BoxKey[] = tall
    ? [
        { at: 0, ...TA },
        { at: wide1, ...TA },
        { at: in1, ...TM },
        { at: rev0, ...TM },
        { at: rev1, ...TM_LISTEN },
        { at: up0, ...TM_LISTEN },
        { at: up1, ...TM },
      ]
    : [
        { at: 0, ...W0 },
        { at: wide1, ...W0 },
        { at: in1, ...WB },
      ]
  const eBoxes: BoxKey[] = [
    { at: 0, ...TA_TOP },
    { at: wide1, ...TA_TOP },
    { at: in1, ...TE },
  ]

  // ---- cameras (image px). Film keys zoom relative to the window's width;
  // tall keys give the pixel scale `s` (the tall windows are 1000 wide).
  const full = { cx: 1440, cy: 900 }
  const cam: CK[] = tall
    ? [
        { at: 0, ...full, s: 1000 / 2880 },
        { at: wide1, ...full, s: 1000 / 2880 },
        // the player panel (nothing of the page beside it): the art, title,
        // clock, Pause, speeds, "Ask about this"
        { at: in1, cx: 2470, cy: 550, s: 1.22 },
        { at: click - 4, cx: 2477, cy: 545, s: 1.24 },
        { at: rev0, cx: 2477, cy: 545, s: 1.24 },
        // the rail in the panel's place, down to its foot: the context chip
        // (Feed > the episode) and Listening
        { at: rev1, cx: 2482, cy: 1600, s: 1.3 },
        { at: up0, cx: 2482, cy: 1600, s: 1.32 },
        // up to the conversation as Sam finishes, so the turn lands in frame
        // (the eaglet on top, the reply's last line near the foot)
        { at: up1, cx: 2484, cy: 432, s: 1.28 },
        { at: fi, cx: 2484, cy: 435, s: 1.29 },
        { at: D, cx: 2484, cy: 438, s: 1.3 },
      ]
    : [
        // the whole app: Feed, the episode, the player playing
        { at: 0, ...full, zoom: 1 },
        { at: wide1, ...full, zoom: 1.015 },
        // in to the episode and the player beside it
        { at: in1, cx: 1950, cy: 680, zoom: 1.55 },
        { at: click - 20, cx: 1990, cy: 660, zoom: 1.62 },
        { at: rev0, cx: 1992, cy: 660, zoom: 1.625 },
        // out: the rail has opened, the episode paused beside it, Listening
        { at: rev1, cx: 1571, cy: 1034, zoom: 1.1 },
        // a slow push while Sam asks (the voice bar kept in frame)
        { at: up0, cx: 1640, cy: 1080, zoom: 1.17 },
        // in to the conversation as it lands: the whole episode header (art,
        // title, Resume) on the left, the rail from the mascot down on the right
        { at: up1, cx: 1920, cy: 665, zoom: 1.5 },
        { at: fi - 4, cx: 1920, cy: 666, zoom: 1.51 },
        { at: fo + 4, cx: 1918, cy: 668, zoom: 1.52 },
        ...(S3 !== undefined
          ? [
              { at: u.dn0, cx: 1917, cy: 668, zoom: 1.52 },
              // Sam's second line, the talking point and the answer all fit below
              { at: u.dn1, cx: 1914, cy: 670, zoom: 1.53 },
              { at: D, cx: 1910, cy: 672, zoom: 1.54 },
            ]
          : [{ at: D, cx: 1910, cy: 670, zoom: 1.54 }]),
      ]

  // tall: the episode card (art, title, Pause -> Resume), steady across the
  // click: the camera moves with the reflow so the title doesn't jump
  const ePre = { cx: 1590, cy: 425 }
  const ePost = { cx: ePre.cx + REFLOW.dx, cy: ePre.cy + REFLOW.dy }
  const top = { cx: 1440, cy: TA_TOP.h / 2 / (1000 / 2880) }
  const ecam: CK[] = [
    { at: 0, ...top, s: 1000 / 2880 },
    { at: wide1, ...top, s: 1000 / 2880 },
    { at: in1, ...ePre, s: 1.04 },
    { at: vs - 1, ...ePre, s: 1.06 },
    { at: vs, ...ePost, s: 1.06, ease: (t) => t },
    { at: D, cx: ePost.cx, cy: ePost.cy + 3, s: 1.075 },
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
    D, vs, click, curIn, fi, fo, wide1, in1, up0, layers, eLayers, boxes, eBoxes, cam, ecam, cursor, jcam,
    cardAdded: m.cardAdded,
    // the words "Seneca" and "time" in "...about Seneca and time..."
    sayS: wordAt(j03.words, 12, J3),
    sayT: wordAt(j03.words, 14, J3),
  }
}

/** The window shadow (AppWindow's), at strength k -- the tall episode strip
 * starts as part of the wide window, so its shadow only grows as they split. */
const shadow = (k: number) =>
  `0 50px 120px rgba(0,0,0,${0.55 * k}), 0 18px 40px rgba(0,0,0,${0.35 * k}), 0 0 0 1px rgba(255,255,255,${0.1 * k}), inset 0 1px 0 rgba(255,255,255,${0.1 * k})`

/** Scale (about the box centre) + brightness for the journal flash. */
const flashStyle = (b: Box, flash: number, settle: number): React.CSSProperties => ({
  position: 'absolute',
  left: b.x,
  top: b.y,
  width: b.w,
  height: b.h,
  transform: `scale(${(1 - 0.015 * (1 - settle)) * (1 - 0.03 * flash)})`,
  transformOrigin: '50% 50%',
  filter: flash > 0.001 ? `brightness(${1 - 0.55 * flash})` : undefined,
})

export const Monday: React.FC<SceneProps> = ({ spec }) => {
  const f = useCurrentFrame()
  const { tall } = useLayout()
  const P = useMemo(() => plan(spec, tall), [spec, tall])

  // the main window: the app (film) / the player then the rail (tall)
  const W = boxAt(f, P.boxes)
  const FR: Frame = frameOf(W)
  const cam = camPath(f, P.cam, FR)
  const settle = prog(f, 0, 20, rise)
  const flash = envelope(f, P.fi - 4, P.fo + 2, 18, 18)
  const wsc = (1 - 0.015 * (1 - settle)) * (1 - 0.03 * flash)
  const place = { x: W.x, y: W.y, sc: wsc, ox: W.x + W.w / 2, oy: W.y + W.h / 2 }
  const pxs = (c: Cam, b: Box) => (b.w / IMG.imgW) * c.zoom

  // tall: the episode card above it
  const E = boxAt(f, P.eBoxes)
  const EFR: Frame = frameOf(E)
  const ecam = camPath(f, P.ecam, EFR)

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
  // (each way in about two thirds of a second)
  const jin = prog(f, P.fi - 4, 20, rise)
  const jout = prog(f, P.fo - 18, 18, fall)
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

  // film: while the conversation is on, the episode beside the rail steps
  // back a touch -- still readable, so it's always clear what's discussed
  const spot = tall ? 0 : prog(f, P.up0, 36, glide)
  const railL = mapPoint({ x: R.railX, y: 0 }, cam, IMG.imgW, W.w, W.h).x

  return (
    <Backdrop>
      {/* the app (film) / the player, then the rail (tall) */}
      <div style={flashStyle(W, flash, settle)}>
        <AppWindow layers={P.layers} w={W.w} h={W.h} cam={[{ at: 0, ...cam }]}>
          {spot > 0 && railL > 0 && (
            <div
              style={{
                position: 'absolute',
                left: 0,
                top: 0,
                bottom: 0,
                width: railL,
                background: `linear-gradient(90deg, rgba(5,6,26,${0.26 * spot}) 0%, rgba(5,6,26,${0.2 * spot}) 70%, rgba(5,6,26,${0.12 * spot}) 100%)`,
              }}
            />
          )}
          {tpO > 0 && <Glow r={{ x: tpA.x, y: tpA.y, w: tpB.x - tpA.x, h: tpB.y - tpA.y }} o={tpO} radius={14 * pxs(cam, W)} spread={7} />}
          {curP && cur && curO > 0 && (
            <Cursor x={curP.x} y={curP.y} press={cur.press} ring={cur.ring} opacity={curO} scale={Math.min(1.5, Math.max(1, pxs(cam, W) * 1.6))} />
          )}
        </AppWindow>
      </div>

      {/* tall: the episode, on top (drawn over the main window while they split) */}
      {tall && (
        <div style={flashStyle(E, flash, settle)}>
          <AppWindow layers={P.eLayers} w={E.w} h={E.h} cam={[{ at: 0, ...ecam }]} style={{ boxShadow: shadow(prog(f, P.wide1, 16, rise)) }} />
        </div>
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
        <Eyebrow
          text="Monday"
          at={6}
          until={P.wide1 + (tall ? 8 : 14)}
          style={{ position: 'absolute', left: tall ? 70 : 150, top: tall ? TA.y - 80 : 104 }}
        />
      </AbsoluteFill>

      <Sfx name="whoosh_soft" at={P.wide1} volume={0.12} />
      <Sfx name="ui_tap" at={P.click - 1} volume={0.5} />
      <Sfx name="whoosh_soft" at={P.fi - 6} volume={0.22} />
      {P.cardAdded !== undefined && <Sfx name="card_pop" at={P.cardAdded} volume={0.45} />}
    </Backdrop>
  )
}
