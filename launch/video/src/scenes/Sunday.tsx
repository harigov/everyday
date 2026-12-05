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
import { Bloom, Frame, Shot, Spotlight, toViewport, viewAt, type Hole } from './Sunday-parts'

// Sunday -- the weekly brief, then "Keep Wednesday evening free."
//
// The brief page is read along with Jatayu's voice: the camera lands on each
// item as it is said and a feathered spotlight lifts the very line on screen
// (headline -> Thursday in the week strip -> "One thing to try" -> the
// insurance line). Then the window dissolves to the calendar with the rail in
// voice mode: Sam's turn appears as they finish the line, the camera pulls
// back so the create_time_block card and the block landing on Wednesday are
// seen together, and pushes in toward the new "Screen-free evening".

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
  const j02 = cueAt(spec, 'j02_weekly', 12)
  const s01 = cueAt(spec, 's01_keepfree', D - 105)
  const land = spec.marks?.blockLands ?? s01 + 62
  const w = (word: string, nth = 0, edge: 'start' | 'end' = 'start') => j02 + wordAt(weekly, word, nth, edge)
  const T = {
    four: w('Four'),
    thu: w("Thursday's"),
    ana: w('Ana'),
    screen: w('Screen'),
    wed: w('Wednesday'),
    sfree: w('screen-free', 0, 'end'),
    and: w('And'),
    car: w('car'),
    end: w('Thursday', 0, 'end'),
  }
  // Sam's turn shows as they finish the line ("free." is said).
  const turn = s01 + wordAt(keepfree, 'free') + 2
  // The window dissolves from the brief to the calendar after "...Thursday."
  const cut = T.end - 6
  const XF = 12

  // ------------------------------------------------------------ window
  const ww = tall ? FW - 80 : 1560
  const wh = Math.round((ww * 9) / 16)
  const wx = (FW - ww) / 2
  const wy = tall ? Math.round(FH * 0.3) : 136
  // a breath of scale on the whole window across the scene
  const breathe = interpolate(f, [0, D], [0.992, 1.008], clamp)

  // ------------------------------------------------------------ brief camera (brief-tall image px)
  const briefKeys: CamKey[] = [
    { at: 0, cx: 1440, cy: 810, zoom: 1.0 },
    // "Four meetings this week" -- the headline, big
    { at: T.four + 30, cx: 1405, cy: 650, zoom: 1.85 },
    { at: T.thu - 2, cx: 1412, cy: 658, zoom: 1.9, ease: linear },
    // "Thursday's the big one, with Ana at eleven" -- the week strip, Thursday centred
    { at: T.thu + 32, cx: 1522, cy: 1480, zoom: 1.5 },
    { at: T.screen - 8, cx: 1514, cy: 1470, zoom: 1.58, ease: linear },
    // "Screen time ran high last week; Wednesday evening is free..." -- One thing to try
    { at: T.screen + 24, cx: 1488, cy: 2168, zoom: 1.84 },
    // "...Wednesday evening is free, if you want it screen-free" -- closer on the offer
    { at: T.wed + 26, cx: 1450, cy: 2196, zoom: 1.98 },
    { at: T.and - 4, cx: 1454, cy: 2194, zoom: 2.02, ease: linear },
    // "And your car insurance is due on Thursday."
    { at: T.car + 4, cx: 1488, cy: 2066, zoom: 1.95 },
    { at: cut + XF + 4, cx: 1480, cy: 2058, zoom: 2.06, ease: linear },
  ]
  const vBrief = viewAt(f, briefKeys, BW, BH, ww, wh)
  const vBriefTall = viewAt(f, briefKeys, BW, BTH, ww, wh)
  // brief.png (the true top-of-page screen) hands over to the tall render once
  // the push has left the sidebar and the corner button behind
  const tallIn = interpolate(f, [22, 30], [0, 1], clamp)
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
    [R.wedA, T.wed - 3, T.car - 6],
    [R.wedB, T.wed - 3, T.car - 6],
    [R.keepFree, T.sfree - 10, T.car - 6],
    [R.insurance, T.car - 6, D],
  ]
  const holes: Hole[] = lit.map(([r, a, b]) => {
    const o = Math.min(
      interpolate(f, [a, a + 10], [0, 1], { ...clamp, easing: rise }),
      interpolate(f, [b, b + 12], [1, 0], { ...clamp, easing: fall }),
    )
    return { ...toViewport(r, vBriefTall), a: o }
  })
  const dim = 0.46 * interpolate(f, [T.four - 2, T.four + 12], [0, 1], { ...clamp, easing: rise })

  // ------------------------------------------------------------ calendar
  // Capture frames: Listening 0-21 while Sam speaks, "Working it out" 22,
  // the turn 26, block + "Created time block" 52, "Speaking" 56, reply done 72.
  const capT = [cut - 4, turn - 10, turn - 4, turn, land, land + 6, D]
  const capI = [0, 16, 22, 26, 52, 56, 89]
  const cap = Math.floor(interpolate(f, capT, capI, clamp))
  const calKeys: CamKey[] = [
    { at: cut - 4, cx: 1920, cy: 1080, zoom: 1.0 },
    { at: s01 + 4, cx: 1990, cy: 1050, zoom: 1.07, ease: linear },
    // the rail's top, where Sam's words appear
    { at: turn - 2, cx: 3005, cy: 470, zoom: 2.3, ease: Easing.bezier(0.5, 0, 0.4, 1) },
    { at: turn + 5, cx: 3010, cy: 477, zoom: 2.33, ease: linear },
    // pull back: the card and the block landing, seen together
    { at: land + 8, cx: 2011, cy: 1110, zoom: 1.05 },
    { at: land + 13, cx: 1990, cy: 1116, zoom: 1.065, ease: linear },
    // and in toward the new block
    { at: D - 12, cx: 1185, cy: 1606, zoom: 1.95 },
    { at: D, cx: 1180, cy: 1606, zoom: 2.0, ease: linear },
  ]
  const vCal = viewAt(f, calKeys, CW, CH, ww, wh)
  const bloomT = interpolate(f, [land, land + 30], [0, 1], clamp)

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
