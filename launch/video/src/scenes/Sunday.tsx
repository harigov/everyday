import React from 'react'
import { AbsoluteFill, Audio, Easing, interpolate, Sequence, staticFile, useCurrentFrame } from 'remotion'
import { Backdrop } from '../components/Backdrop'
import { Eyebrow } from '../components/Caption'
import type { CamKey, Rect } from '../lib/camera'
import { clamp, fall, rise } from '../lib/ease'
import { useLayout } from '../lib/layout'
import { FPS } from '../theme'
import type { SceneSpec } from '../timeline'
import weekly from '../../public/audio/vo/j02_weekly.json'
import keepfree from '../../public/audio/vo/s01_keepfree.json'
import type { SceneProps } from './registry'
import { Bloom, Frame, Shot, Spotlight, toViewport, viewWithArcs, type Arc, type Hole } from './Sunday-parts'

// Sunday -- the weekly brief, then "Keep Wednesday evening free."
//
// The brief page is read along with Jatayu's voice: the camera lands on each
// item a beat before it is said and holds while it is spoken, and a feathered
// spotlight lifts the very line on screen (headline -> Thursday in the week
// strip -> "One thing to try" -> the insurance line). Every move is a glide of
// at least MOVE frames. After the last word a breath, then the window
// dissolves to the calendar with the rail in voice mode: the camera settles on
// the rail's top while Sam speaks, their turn appears as they finish and the
// create_time_block card follows, then one arc carries the eye down to
// Wednesday evening as the block lands, and the scene holds there, pushing in
// a little, to the end.
//
// Everything is derived from spec.vo, spec.marks and spec.duration plus the
// clips' word timings, so a re-paced timeline moves the scene with it.

type Words = { words: { word: string; start: number; end: number }[] }
const norm = (s: string) => s.toLowerCase().replace(/[^\w'-]/g, '')
/** Frame offset (from the clip start) of the nth occurrence of a word. */
function wordAt(w: Words, word: string, nth = 0, edge: 'start' | 'end' = 'start') {
  let n = 0
  for (const x of w.words) if (norm(x.word) === norm(word) && n++ === nth) return Math.round(x[edge] * FPS)
  throw new Error(`no word ${word}`)
}
const cueAt = (spec: SceneSpec, id: string, fallback: number) => spec.vo.find((c) => c.id === id)?.at ?? fallback

const linear = (t: number) => t

// ---------------------------------------------------------------- captures
const BRIEF = 'shots/sunday/brief.png' // 2880x1800, top of the page
const BRIEF_TALL = 'shots/sunday/brief-tall.png' // 2880x4638, same render, whole page
const BW = 2880
const BH = 1800
const BTH = 4638
const VOICE = 'shots/sunday/keep-free-voice' // 90 frames, 3840x2160
const CW = 3840
const CH = 2160

// Text boxes on the brief page (image px, measured on brief-tall.png).
const R = {
  headline: { x: 846, y: 566, w: 1062, h: 158 },
  thuColumn: { x: 1394, y: 1152, w: 256, h: 486 },
  thuLine: { x: 892, y: 1872, w: 1246, h: 50 },
  tryHead: { x: 846, y: 2154, w: 346, h: 52 },
  tryLine1: { x: 846, y: 2240, w: 1084, h: 50 },
  wedA: { x: 1910, y: 2240, w: 200, h: 50 },
  wedB: { x: 848, y: 2294, w: 512, h: 50 },
  keepFree: { x: 1348, y: 2294, w: 366, h: 50 },
  insurance: { x: 846, y: 2017, w: 1006, h: 50 },
}
// The block on Wednesday 18:00-22:00 in the voice capture (index.json rects.block).
const BLOCK: Rect = { x: 870, y: 1587.9, w: 286, h: 368 }

export const Sunday: React.FC<SceneProps> = ({ spec }) => {
  const f = useCurrentFrame()
  const { tall, W: FW, H: FH } = useLayout()
  const D = spec.duration

  // ------------------------------------------------------------ timing
  // Every camera move is a glide of at least MOVE frames (1.33 s) that arrives
  // LEAD frames before the words it shows, then holds (drifting) while they
  // are said; the long pans are arcs that ease back a little mid-way.
  const MOVE = 40
  const LEAD = 4
  const j02 = cueAt(spec, 'j02_weekly', 20)
  const s01 = cueAt(spec, 's01_keepfree', D - 145)
  const land = spec.marks?.blockLands ?? s01 + 75
  const w = (word: string, nth = 0, edge: 'start' | 'end' = 'start') => j02 + wordAt(weekly, word, nth, edge)
  const T = {
    four: w('Four'),
    weekEnd: w('week', 0, 'end'),
    thu: w("Thursday's"),
    ana: w('Ana'),
    screen: w('Screen'),
    wed: w('Wednesday'),
    sfree: w('screen-free', 0, 'end'),
    and: w('And'),
    end: w('Thursday', 0, 'end'),
  }
  const sam = (word: string, edge: 'start' | 'end' = 'start') => s01 + wordAt(keepfree, word, 0, edge)
  // After "...due on Thursday." a breath: the dissolve to the calendar sits in
  // the middle of the gap and is done a beat before Sam's first word.
  const XF = 14
  const cut = Math.max(T.end + 4, Math.min(Math.round((T.end + sam('Keep')) / 2 - XF / 2), sam('Keep') - XF - 3))
  // Sam's turn shows as they finish the line ("free." is being said); the
  // create_time_block card follows before the block lands.
  const turn = Math.min(sam('free') + 2, land - 18)
  const cardAt = Math.min(turn + 10, land - 8)

  // ------------------------------------------------------------ window
  const ww = tall ? FW - 80 : 1560
  const wh = Math.round((ww * 9) / 16)
  const wx = (FW - ww) / 2
  const wy = tall ? Math.round(FH * 0.3) : 136
  // a breath of scale on the whole window across the scene
  const breathe = interpolate(f, [0, D], [0.992, 1.008], clamp)

  // ------------------------------------------------------------ brief camera (brief-tall image px)
  // 1. the page -> the headline, for "Four meetings this week"
  const aHead = MOVE - 2
  // 2. as the phrase ends, down to the week strip (Thursday tinted) with
  //    "Studio plans with Ana at 11" below it, for "...the big one, with Ana at eleven"
  const week = { from: Math.max(aHead + 18, T.weekEnd - 4), to: 0, dip: 0.12 }
  week.to = week.from + MOVE + 2
  // 3. "One thing to try", for "Screen time ran high last week" (the Ana line
  //    is in the top of this frame too, so the move never loses it)
  const tryIt = { from: 0, to: Math.max(week.to + 20 + MOVE, T.screen - LEAD), dip: 0.1 }
  tryIt.from = Math.max(week.to + 20, tryIt.to - MOVE)
  // 4. a slow push onto "Wednesday evening is free: try it screen-free"
  const aWed = Math.max(tryIt.to + MOVE, T.wed + 6)
  // 5. up a line to the insurance, for "And your car insurance is due on
  //    Thursday", held through the breath after it
  const aIns = Math.max(aWed + 20 + MOVE, T.and - LEAD)
  const briefKeys: CamKey[] = [
    { at: 0, cx: 1440, cy: 810, zoom: 1.0 },
    { at: aHead, cx: 1420, cy: 646, zoom: 1.72 },
    { at: week.from, cx: 1424, cy: 650, zoom: 1.77, ease: linear },
    { at: week.to, cx: 1515, cy: 1470, zoom: 1.56 },
    { at: tryIt.from, cx: 1513, cy: 1478, zoom: 1.6, ease: linear },
    { at: tryIt.to, cx: 1488, cy: 2186, zoom: 1.85 },
    { at: aWed, cx: 1462, cy: 2222, zoom: 2.0 },
    { at: aIns - MOVE - 2, cx: 1460, cy: 2226, zoom: 2.03, ease: linear },
    { at: aIns, cx: 1480, cy: 2062, zoom: 1.98 },
    { at: cut + XF, cx: 1476, cy: 2056, zoom: 2.08, ease: linear },
  ]
  const briefArcs: Arc[] = [week, tryIt]
  const vBrief = viewWithArcs(f, briefKeys, briefArcs, BW, BH, ww, wh)
  const vBriefTall = viewWithArcs(f, briefKeys, briefArcs, BW, BTH, ww, wh)
  // brief.png (the true top-of-page screen) hands over to the tall render once
  // the push has left the sidebar and the corner button behind
  const hand = Math.round(aHead * 0.55)
  const tallIn = interpolate(f, [hand, hand + 8], [0, 1], clamp)
  const briefOut = interpolate(f, [cut, cut + XF], [1, 0], { ...clamp, easing: Easing.inOut(Easing.quad) })
  // the dissolve to the calendar softens through a little blur both ways
  const xBlur = interpolate(f, [cut, cut + XF], [0, 1], clamp)

  // read-along spotlight: [rect, in, out]
  const lit: Array<[Rect, number, number]> = [
    [R.headline, T.four - 1, T.screen - 4],
    [R.thuColumn, T.thu + 2, T.screen - 4],
    [R.thuLine, T.ana - 4, T.screen - 4],
    [R.tryHead, T.screen - 2, T.wed + 2],
    [R.tryLine1, T.screen - 2, T.wed + 2],
    [R.wedA, T.wed - 3, T.and - 6],
    [R.wedB, T.wed - 3, T.and - 6],
    [R.keepFree, T.sfree - 10, T.and - 6],
    [R.insurance, T.and - 4, D],
  ]
  const holes: Hole[] = lit.map(([r, a, b]) => {
    const o = Math.min(
      interpolate(f, [a, a + 12], [0, 1], { ...clamp, easing: rise }),
      interpolate(f, [b, b + 14], [1, 0], { ...clamp, easing: fall }),
    )
    return { ...toViewport(r, vBriefTall), a: o }
  })
  const dim = 0.46 * interpolate(f, [T.four - 2, T.four + 14], [0, 1], { ...clamp, easing: rise })

  // ------------------------------------------------------------ calendar
  // Capture frames: Listening 0-21 (the dot pulses with the voice), "Working
  // it out" 22, the turn 26, the create_time_block card 40, the block and
  // "Created time block" 52, "Speaking" 56, reply done 72, Listening ~80.
  // Played at 1x except turn -> card (1.4x) and card -> block (slower).
  const tWork = turn - 4
  const capIndex = (fr: number) => {
    if (fr < tWork) {
      // the listening dot at its own speed: ping-pong over 0-21, ending on 21
      const k = (tWork - 1 - fr) % 42
      return 21 - (k <= 21 ? k : 42 - k)
    }
    if (fr < turn) return 22 + (fr - tWork)
    if (fr < cardAt) return Math.floor(interpolate(fr, [turn, cardAt], [26, 40], clamp))
    if (fr < land) return Math.floor(interpolate(fr, [cardAt, land], [40, 52], clamp))
    return Math.min(89, 52 + (fr - land))
  }
  const cap = capIndex(f)
  // the rail's top, where Sam's words will appear: settled before the turn
  const railAt = turn - 6
  const railFrom = Math.max(cut + XF, railAt - MOVE - 2)
  // then one arc down to Wednesday evening, leaving as the card comes up: the
  // block lands as it settles, and the view holds there (>= 1.5 s), pushing in
  // a little, to the end
  const flyTo = Math.min(turn + 6 + MOVE + 7, D - 46)
  const fly: Arc = { from: Math.min(turn + 6, flyTo - MOVE), to: flyTo, dip: 0.22 }
  const calKeys: CamKey[] = [
    { at: cut - 4, cx: 1920, cy: 1080, zoom: 1.0 },
    { at: railFrom, cx: 1950, cy: 1066, zoom: 1.04, ease: linear },
    { at: railAt, cx: 2900, cy: 560, zoom: 1.6 },
    { at: fly.from, cx: 2905, cy: 566, zoom: 1.63, ease: linear },
    { at: fly.to, cx: 1310, cy: 1580, zoom: 1.7 },
    { at: D, cx: 1285, cy: 1592, zoom: 1.8, ease: linear },
  ]
  const vCal = viewWithArcs(f, calKeys, [fly], CW, CH, ww, wh)
  const bloomT = interpolate(f, [land, land + 36], [0, 1], clamp)

  const showCal = f >= cut - 4
  const showBrief = f < cut + XF

  return (
    <Backdrop>
      <AbsoluteFill>
        <Eyebrow text="Sunday" at={4} style={{ position: 'absolute', left: wx, top: tall ? wy - 80 : 72 }} />
        <Frame w={ww} h={wh} style={{ left: wx, top: wy, transform: `scale(${breathe})` }}>
          {showCal && (
            <>
              <div style={{ position: 'absolute', inset: 0, filter: f < cut + XF ? `blur(${(1 - xBlur) * 6}px)` : undefined }}>
                <Shot src={`${VOICE}/${String(cap).padStart(4, '0')}.jpg`} view={vCal} />
              </div>
              <Bloom r={toViewport(BLOCK, vCal)} t={bloomT} />
            </>
          )}
          {showBrief && (
            <div style={{ position: 'absolute', inset: 0, opacity: briefOut, filter: xBlur > 0 ? `blur(${xBlur * 10}px)` : undefined }}>
              {tallIn < 1 && <Shot src={BRIEF} view={vBrief} />}
              <Shot src={BRIEF_TALL} view={vBriefTall} opacity={tallIn} />
              <Spotlight id="sun-spot" w={ww} h={wh} holes={holes} dim={dim} />
            </div>
          )}
        </Frame>
      </AbsoluteFill>

      {/* sound: a soft move into the calendar, a tap as the turn lands, the block's pop */}
      <Sequence from={cut - 3} durationInFrames={24} layout="none" name="sfx:whoosh">
        <Audio src={staticFile('audio/sfx/whoosh_soft.wav')} volume={0.25} />
      </Sequence>
      <Sequence from={turn} durationInFrames={10} layout="none" name="sfx:tap">
        <Audio src={staticFile('audio/sfx/ui_tap.wav')} volume={0.22} />
      </Sequence>
      <Sequence from={land} durationInFrames={10} layout="none" name="sfx:card_pop">
        <Audio src={staticFile('audio/sfx/card_pop.wav')} volume={0.5} />
      </Sequence>
    </Backdrop>
  )
}
