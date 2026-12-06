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
import briefTall from '../../public/shots/sunday/brief-tall.json'
import calBefore from '../../public/shots/sunday/keep-free-before.json'
import voiceSeq from '../../public/shots/sunday/keep-free-voice/index.json'
import type { SceneProps } from './registry'
import { Bloom, Frame, Halo, Shot, Spotlight, toViewport, viewWithArcs, type Arc, type Hole } from './Sunday-parts'

// Sunday -- the weekly brief, then "Keep Wednesday evening for Vera."
//
// The brief page is read along with Jatayu's voice: the camera lands on each
// item a beat before it is said and holds while it is spoken, and a feathered
// spotlight lifts the very line on screen:
//   "Four meetings this week -- Thursday's the big one"  the headline, with
//       Thursday tinted in the week strip below it;
//   "with Ana at eleven"  the Thursday line ("Studio plans with Ana at 11"),
//       met on the way down;
//   "Wednesday evening is free: a good time for bike practice with Vera"  the
//       bold Vera sentence, with "Vera rides without stabilisers" (Goals this
//       week) lifted on "Vera";
//   "And your car insurance is due on Thursday"  the insurance line.
// After the last word a slow dissolve to the calendar week, wide, with the
// rail in voice mode. While Sam speaks the camera settles on a frame holding
// Wednesday's empty evening, the "Bike practice with Vera" task in Not
// scheduled and the rail's top, with those three lit; Sam's turn and the
// create_time_block card arrive, the block lands on Wednesday (pop + gold ring)
// as the task leaves the list, and the camera goes to the block and holds.
//
// Everything is derived from spec.vo, spec.marks and spec.duration, the clips'
// word timings and the captures' sidecars, so a re-paced timeline or a fresh
// capture moves the scene with it.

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
const grow = (r: Rect, px: number, py = px): Rect => ({ x: r.x - px, y: r.y - py, w: r.w + 2 * px, h: r.h + 2 * py })
/** Ping-pong over lo..hi so that frame `end` shows `hi`. */
const pingPong = (f: number, end: number, lo: number, hi: number) => {
  const n = hi - lo
  const k = (((end - f) % (2 * n)) + 2 * n) % (2 * n)
  return hi - (k <= n ? k : 2 * n - k)
}

// ---------------------------------------------------------------- captures
const BRIEF = 'shots/sunday/brief.png' // 2880x1800, top of the page
const BRIEF_TALL = 'shots/sunday/brief-tall.png' // same render, whole page
const BW = briefTall.width
const BH = 1800
const BTH = briefTall.height
const VOICE = 'shots/sunday/keep-free-voice' // 90 frames, 3840x2160 (2048x1152 at 1.875x)
const CW = voiceSeq.width
const CH = voiceSeq.height
const CAP = { quiet: 5, speak: [6, 21], work: 22, turn: 26, card: 40, block: 52, last: voiceSeq.frames - 1, listen: 80 }

// Text on the brief page (image px, brief-tall). From the sidecar where it has
// the rect; the Thursday bullet and the goal's first line measured on the
// Dec 5 brief-tall.png.
const B = briefTall.rects
const R = {
  headline: { ...grow(B.headline, 12, 4), w: 1056 }, // the text ends ~1890
  thursday: B.thursday,
  thuLine: { x: 872, y: 1872, w: 1266, h: 52 }, // "Thursday is the full day: Studio plans with Ana at 11, ..."
  veraLine: grow(B.veraLine, 14, 4),
  goalVera: { x: 872, y: 2373, w: 1266, h: 52 }, // "Vera rides without stabilisers: no practice for nine days, ..."
  insurance: { ...grow(B.insurance, 14, 2), w: 1004 }, // the line's text ends ~1836
}

// The calendar with the rail open (keep-free-voice). The block fills
// Wednesday 17:30-19:00 exactly, so its rect is also the empty evening's. The
// Not scheduled list sits left of the rail here: keep-free-before (no rail)
// has the task's row further right by the width the grid gave up.
const V = voiceSeq.rects
const BLOCK: Rect = V.block
const shiftL = calBefore.rects.grid.w - V.grid.w
const ROW: Rect = { ...calBefore.rects.unscheduled!, x: calBefore.rects.unscheduled!.x - shiftL }
const RAIL: Rect = V.rail

export const Sunday: React.FC<SceneProps> = ({ spec }) => {
  const f = useCurrentFrame()
  const { tall, W: FW, H: FH } = useLayout()
  const D = spec.duration

  // ------------------------------------------------------------ timing
  // Camera moves are glides of at least MOVE frames (1.2 s) that arrive a
  // little before the words they show, then drift while those are said.
  const MOVE = 36
  const j02 = cueAt(spec, 'j02_weekly', 20)
  const s01 = cueAt(spec, 's01_keepfree', D - 160)
  const land = spec.marks?.blockLands ?? s01 + 78
  const w = (word: string, nth = 0, edge: 'start' | 'end' = 'start') => j02 + wordAt(weekly, word, nth, edge)
  const T = {
    four: w('Four'),
    thu: w("Thursday's"),
    one: w('one', 0, 'end'),
    with: w('with'),
    wed: w('Wednesday'),
    vera: w('Vera'),
    veraEnd: w('Vera', 0, 'end'),
    and: w('And'),
    end: w('Thursday', 0, 'end'),
  }
  const sam = (word: string, edge: 'start' | 'end' = 'start') => s01 + wordAt(keepfree, word, 0, edge)
  const S = { keep: sam('Keep'), wed: sam('Wednesday'), vera: sam('Vera'), end: sam('Vera', 'end') }

  // After "...due on Thursday." a slow dissolve (XF frames) to the calendar,
  // wide, settled a breath before Sam's first word.
  const XF = 26
  const cut = Math.min(T.end - 6, S.keep - XF - 10)
  // Sam's turn shows as their last word ends; "Working it out" just before.
  const turn = Math.min(S.end + 1, land - 16)
  const tWork = turn - 4

  // ------------------------------------------------------------ window
  const ww = tall ? FW - 80 : 1560
  const wh = Math.round((ww * 9) / 16)
  const wx = (FW - ww) / 2
  const wy = tall ? Math.round(FH * 0.3) : 136
  // a breath of scale on the whole window across the scene
  const breathe = interpolate(f, [0, D], [0.992, 1.008], clamp)

  // ------------------------------------------------------------ brief camera (brief-tall image px)
  // 1. the top of the page -> the headline with the week strip under it, for
  //    "Four meetings this week -- Thursday's the big one"
  const aHead = 40
  // 2. after "the big one," an arc down to the week in lines, passing the
  //    Thursday line for "with Ana at eleven", settled on the Vera sentence
  //    (the Goals line in view) before "Wednesday evening is free..."
  const down: Arc = { from: Math.max(aHead + 30, T.one - 8), to: 0, dip: 0.12 }
  down.to = Math.max(down.from + MOVE + 10, Math.min(T.wed - 12, down.from + 60))
  // 3. a gentle push onto the insurance line, there just before "And your car
  //    insurance is due on Thursday", held through the dissolve
  const aIns = Math.max(down.to + 40 + MOVE, T.and - 2)
  const briefKeys: CamKey[] = [
    { at: 0, cx: 1440, cy: 900, zoom: 1.0 },
    { at: aHead, cx: 1440, cy: 1104, zoom: 1.33 },
    { at: down.from, cx: 1450, cy: 1128, zoom: 1.39, ease: linear },
    { at: down.to, cx: 1500, cy: 2150, zoom: 1.78 },
    { at: aIns - MOVE - 2, cx: 1490, cy: 2160, zoom: 1.85, ease: linear },
    { at: aIns, cx: 1460, cy: 2176, zoom: 1.92 },
    { at: cut + XF, cx: 1456, cy: 2178, zoom: 1.97, ease: linear },
  ]
  const briefArcs: Arc[] = [down]
  const vBrief = viewWithArcs(f, briefKeys, briefArcs, BW, BH, ww, wh)
  const vBriefTall = viewWithArcs(f, briefKeys, briefArcs, BW, BTH, ww, wh)
  // brief.png (the true top-of-page screen) hands over to the tall render once
  // the push has left the sidebar and the corner button behind
  const hand = Math.round(aHead * 0.55)
  const tallIn = interpolate(f, [hand, hand + 8], [0, 1], clamp)
  const xT = interpolate(f, [cut, cut + XF], [0, 1], { ...clamp, easing: Easing.inOut(Easing.quad) })

  // read-along spotlight on the brief: [rect, in, out]
  const lit: Array<[Rect, number, number]> = [
    [R.headline, T.four - 2, down.from + 8],
    [R.thursday, T.thu - 3, down.from + 12],
    [R.thuLine, T.with - 4, T.wed - 4],
    [R.veraLine, T.wed - 4, T.and - 6],
    [R.goalVera, T.vera - 4, T.and - 6],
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
  // Capture frames: Listening 0-5, Sam speaking 6-21 (the dot pulses), "Working
  // it out" 22, the turn 26, the create_time_block card 40, the block and
  // "Created time block" 52 (the task leaves Not scheduled in the same frame),
  // "Speaking" 56, reply done 72, Listening 80-89. 1x except turn -> block
  // (about 1.4x).
  const capIndex = (fr: number) => {
    if (fr < S.keep) return pingPong(fr, S.keep - 1, 0, CAP.quiet)
    if (fr < tWork) return pingPong(fr, tWork - 1, CAP.speak[0], CAP.speak[1])
    if (fr < turn) return CAP.work + (fr - tWork)
    if (fr < land) return Math.floor(interpolate(fr, [turn, land], [CAP.turn, CAP.block], clamp))
    const k = CAP.block + (fr - land)
    return k <= CAP.last ? k : pingPong(fr, land + CAP.last - CAP.block, CAP.listen, CAP.last)
  }
  const cap = capIndex(f)

  // wide first (the whole week, Not scheduled and the rail), then while Sam
  // speaks a push to the frame that holds all three things in play (the rail's
  // top, the task in Not scheduled, Wednesday's evening), there a beat before
  // the turn appears; it holds still as the block lands, then glides into the
  // block and holds there (>= 1.5 s), pushing in a little, to the end
  const aPlay = turn - 6
  const toBlock = { from: land - 2, to: land - 2 + MOVE + 2 }
  // (the rail sits at the window's right edge, so the frame is anchored there
  // and the push while it holds keeps it there)
  const zPlay = 1.22
  const zHold = zPlay + 0.015
  const rightCx = (z: number) => CW - CW / z / 2
  const play = {
    cx: Math.min(rightCx(zPlay), (BLOCK.x + RAIL.x + RAIL.w) / 2),
    cy: (V.ask.y + BLOCK.y + BLOCK.h) / 2,
  }
  const calKeys: CamKey[] = [
    { at: cut, cx: CW / 2, cy: CH / 2, zoom: 1.0 },
    // (a slight push that keeps the voice bar and the rail's edge in)
    { at: aPlay - MOVE - 6, cx: rightCx(1.02), cy: CH - CH / 1.02 / 2, zoom: 1.02, ease: linear },
    { at: aPlay, cx: play.cx, cy: play.cy, zoom: zPlay },
    { at: toBlock.from, cx: Math.min(rightCx(zHold), play.cx), cy: play.cy + 6, zoom: zHold, ease: linear },
    // the block a little left of centre, the hours column just in at the left
    { at: toBlock.to, cx: BLOCK.x + 330, cy: BLOCK.y - 104, zoom: 1.9 },
    { at: D, cx: BLOCK.x + 300, cy: BLOCK.y - 76, zoom: 1.98, ease: linear },
  ]
  const vCal = viewWithArcs(f, calKeys, [], CW, CH, ww, wh)
  const bloomT = interpolate(f, [land, land + 36], [0, 1], clamp)

  // markers: Wednesday's empty evening as Sam names it (the block lands in
  // it and the bloom takes over), the task's row on "Vera" (it goes with the
  // row, so the gap it leaves reads)
  const halo = (a: number, b: number, out = 12) =>
    Math.min(
      interpolate(f, [a, a + 12], [0, 1], { ...clamp, easing: rise }),
      interpolate(f, [b, b + out], [1, 0], { ...clamp, easing: fall }),
    )
  const haloWed = halo(S.wed - 2, land - 2, 8)
  const haloRow = halo(S.vera - 4, land + 4, 8)

  const showCal = f >= cut
  const showBrief = f < cut + XF

  return (
    <Backdrop>
      <AbsoluteFill>
        <Eyebrow text="Sunday" at={4} style={{ position: 'absolute', left: wx, top: tall ? wy - 80 : 72 }} />
        <Frame w={ww} h={wh} style={{ left: wx, top: wy, transform: `scale(${breathe})` }}>
          {showCal && (
            <>
              <div style={{ position: 'absolute', inset: 0, filter: xT < 1 ? `blur(${(1 - xT) * 6}px)` : undefined }}>
                <Shot src={`${VOICE}/${String(cap).padStart(4, '0')}.jpg`} view={vCal} />
              </div>
              <Halo r={toViewport(grow(BLOCK, 4), vCal)} o={haloWed} />
              <Halo r={toViewport(grow(ROW, 4), vCal)} o={haloRow} />
              <Bloom r={toViewport(BLOCK, vCal)} t={bloomT} />
            </>
          )}
          {showBrief && (
            <div style={{ position: 'absolute', inset: 0, opacity: 1 - xT, filter: xT > 0 ? `blur(${xT * 10}px)` : undefined }}>
              {tallIn < 1 && <Shot src={BRIEF} view={vBrief} />}
              <Shot src={BRIEF_TALL} view={vBriefTall} opacity={tallIn} />
              <Spotlight id="sun-spot" w={ww} h={wh} holes={holes} dim={dim} />
            </div>
          )}
        </Frame>
      </AbsoluteFill>

      {/* sound: a soft move into the calendar, a tap as the turn lands, the block's pop */}
      <Sequence from={cut - 2} durationInFrames={30} layout="none" name="sfx:whoosh">
        <Audio src={staticFile('audio/sfx/whoosh_soft.wav')} volume={0.22} />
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
