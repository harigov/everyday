import React from 'react'
import { AbsoluteFill, Sequence, useCurrentFrame } from 'remotion'
import { AppWindow } from '../components/AppWindow'
import { Backdrop } from '../components/Backdrop'
import { Caption } from '../components/Caption'
import type { Seq } from '../components/Frames'
import type { CamKey, Rect } from '../lib/camera'
import { fall, glide, prog, rise } from '../lib/ease'
import { useLayout } from '../lib/layout'
import { XFADE } from '../timeline'
import decide from '../../public/shots/thu-notes/notes-decide/index.json'
import { cursorKeys, DayClock, PanelCard, Sfx, track, warpAt, warpInv, type Knot, type TrackPt } from './Thursday-parts'
import type { SceneProps } from './registry'

// THURSDAY -- three moments of one day, the clock in the day label rolling
// between them: 10:59 the meeting card lands in the corner of Sam's screen,
// lifts forward and pushes in on the Monday point ("It knows what's worth
// raising."); 12:01 the notes card, ticked, ticked, crossed at a human pace,
// and "All sorted" left to read; 16:20 Ana's email, the end of Sam's ask
// typed in the rail, the assistant's turn, and the draft open under the
// thread, held to read. The social cut keeps the two cards (marks.mail = -1).
//
// Captures play at real time or at most 1.5x; where a beat is short, still
// holds are cut (notes) or the head of a capture is trimmed (typing) instead.

const CARD = { still: 'shots/thu-card/meeting-card.png', w: 1200, h: 1626 }
const NOTES = { w: decide.width, h: decide.height }
const DECIDE: Seq = { dir: 'shots/thu-notes/notes-decide', frames: decide.frames, ext: 'png', fps: decide.fps }
const RAISE: Rect = { x: 60, y: 990, w: 1080, h: 200 } // "To raise" label + the Seneca line (card image px)
const RAISE_FOCUS = { x: 600, y: 1090 }

// notes-decide (30 fps; index.json cursor track): presses at 22, 50, 78; the
// pointer rests 24-38 and 52-65; the card turns "All sorted" at 84.
const CLICKS = [22, 50, 78]
const SORTED = 84
const DECIDE_LAST = 116

const FOLDER = 'shots/roll-files/folder.png' // Sam at work on the chapter four drawings, before 11:00
const NOTE = 'shots/thu-notes/meeting-note.png'
const TYPING = 'shots/thu-mail/ask-typing'
const TURN = 'shots/thu-mail/assistant-turn'
const DRAFTED = 'shots/thu-mail/drafted.png'

// ask-typing (20 fps, one character a frame): "D" at 4 ... the whole ask
// ("...a link to the letter.", 79 characters) at 82.
const TYPED_FIRST = 4
const TYPED_LAST = 82
// assistant-turn (15 fps): thinking 0-4, the six steps 5-42, the draft card
// lands in the thread at 43, the reply streams 45-60, the steps fold at 61.
const TURN_FROM = 4
const TURN_CARD = 43
const TURN_LAST = 75
const TURN_RATE = 1.5

const ANA_MSG: Rect = { x: 984, y: 460, w: 1112, h: 370 }

/**
 * Time map for notes-decide: the pointer's approach in real time from
 * `from`, each press `gap` film frames after the last (the rest after a
 * press is cut, 6 frames after it so "Added" lands first), the end real time.
 */
function decideKnots(start: number, gap: number, from: number): Knot[] {
  const k: Knot[] = [[start, from]]
  let t = start + (CLICKS[0] - from)
  k.push([t, CLICKS[0]])
  for (let c = 1; c < CLICKS.length; c++) {
    const span = CLICKS[c] - CLICKS[c - 1]
    const keep = 6
    k.push([t + keep, CLICKS[c - 1] + keep])
    k.push([t + keep, CLICKS[c - 1] + keep + Math.max(0, span - gap)])
    t += Math.min(gap, span)
    k.push([t, CLICKS[c]])
  }
  k.push([t + (DECIDE_LAST - CLICKS[CLICKS.length - 1]), DECIDE_LAST])
  return k
}

/**
 * The mail beat, fitted between `mailIn` and the scene's end: the draft
 * gets its reveal and a 2.5 s hold first; of what is left, the turn takes
 * ~40% (at 1.5x: the steps and the card landing, then the reply and the
 * fold as room allows) and the typing the rest, at 14-15 characters a
 * second -- when there is not room for the whole ask, its first words are
 * already in the box (typed while Ana's email is read).
 */
function mailPlan(mailIn: number, D: number) {
  const focus = mailIn + 12
  const reveal = 16
  const hold = 75
  const openAt = D - XFADE - hold - reveal
  const turnLen = Math.round(Math.min(86, Math.max(56, (openAt - focus) * 0.4)))
  const send = openAt - turnLen
  const typeFrom = focus + 16
  const room = send - 6 - typeFrom // a breath with the ask complete before it is sent
  const whole = TYPED_LAST - TYPED_FIRST
  const cps = room >= (whole * 30) / 14 ? 14 : 15
  const k0 = Math.max(TYPED_FIRST, Math.round(TYPED_LAST - (room * cps) / 30))
  const typeLen = Math.round(((TYPED_LAST - k0) * 30) / cps)
  const typeStart = send - 6 - typeLen
  const anaEnd = Math.max(focus + 28, Math.min(focus + 45, send - 58))
  const perFilm = (15 * TURN_RATE) / 30
  const cardLands = send + (TURN_CARD - TURN_FROM) / perFilm
  return { focus, openAt, reveal, send, cps, k0, typeLen, typeStart, anaEnd, cardLands }
}

export const Thursday: React.FC<SceneProps> = ({ spec }) => {
  const { tall } = useLayout()
  const f = useCurrentFrame()
  const m = spec.marks ?? {}
  const C = m.card ?? 0
  const N = m.notes ?? Math.round(spec.duration * 0.45)
  const M = m.mail ?? -1
  const hasMail = M >= 0
  const D = spec.duration

  // ---------------------------------------------------------------- timing
  // 1. the meeting card: lands, sits a moment in the corner, lifts to read,
  //    then pushes in on "To raise" and settles there.
  const cardIn = C + (tall ? 8 : 10)
  const cardLift = [C + (tall ? 18 : 28), C + (tall ? 44 : 58)] as const
  const cardPush = [C + (tall ? 50 : 72), C + (tall ? 74 : 108)] as const
  const markAt = C + (tall ? 58 : 94)
  const cap1 = [C + (tall ? 30 : 62), N - (tall ? 4 : 10)] as const
  const cardOut = N - (tall ? 12 : 16)
  // 2. the notes card: ticked, ticked, crossed, then "All sorted" to read.
  const mailIn = M - 30
  const plateSwap = N - (tall ? 8 : 10)
  const clock2 = N - (tall ? 6 : 8)
  const notesIn = N + (tall ? 0 : 4)
  const notesLift = [N + (tall ? 4 : 12), N + (tall ? 20 : 34)] as const
  const seqStart = N + (tall ? 18 : 32)
  const knots = decideKnots(seqStart, tall ? 18 : 22, tall ? 10 : 8)
  const notesOut = hasMail ? mailIn - 8 : 1e6
  const cap2 = [N + (tall ? 20 : 34), hasMail ? notesOut + 6 : D - 6] as const
  const clickAt = CLICKS.map((i) => warpInv(i, knots))
  const sortedAt = warpInv(SORTED, knots)
  // 3. the mail.
  const mp = hasMail ? mailPlan(mailIn, D) : null

  // ---------------------------------------------------------------- layout
  // The desktop window: an app window the panel cards land on.
  const win = tall ? { w: 960, h: 1500, cx: 540, cy: 1010 } : { w: 1560, h: 975, cx: 960, cy: 572 }
  const mailT = mailIn + 16
  // the window comes forward and into focus for the mail (no mail: held)
  const toMail = (pts: Array<[number, number]>): Array<[number, number]> => (hasMail ? pts : [])
  const wScale = tall
    ? track(f, [[0, 1], [cardLift[0], 1], [cardLift[1], 0.95], [cardOut, 0.95], [notesIn, 0.97], [notesLift[1], 0.95]])
    : track(f, [
        [0, 0.86], [cardLift[0], 0.86], [cardLift[1], 0.8], [cardOut, 0.79], [notesIn - 2, 0.83], [notesLift[0], 0.83], [notesLift[1], 0.8],
        ...toMail([[notesOut, 0.79], [mailT, 0.92]]),
      ])
  const wDx = tall
    ? 0
    : track(f, [[0, 0], [cardLift[0], 0], [cardLift[1], -80], [cardOut, -80], [notesIn - 2, -30], [notesLift[0], -30], [notesLift[1], -80], ...toMail([[notesOut, -80], [mailT, 0]])])
  const wBlur = track(f, [
    [0, 0], [cardLift[0] - 4, 0], [cardLift[1], tall ? 10 : 9], [cardOut, tall ? 10 : 9], [notesIn - 2, 4], [notesLift[0], 4], [notesLift[1], tall ? 10 : 9],
    ...toMail([[mailIn, 9], [mailIn + 14, 0]]),
  ])
  const wBright = track(f, [
    [0, 0.92], [cardLift[0] - 4, 0.92], [cardLift[1], 0.48], [cardOut, 0.48], [notesIn - 2, 0.62], [notesLift[0], 0.62], [notesLift[1], 0.48],
    ...toMail([[mailIn, 0.48], [mailIn + 14, 1]]),
  ])

  // Cards: the corner they land in, the place they lift to for reading, and
  // where they push in to.
  const wRight = win.cx + (win.w / 2) * wScale + wDx
  const wTop = win.cy - (win.h / 2) * wScale
  const cornerK = tall ? 0.42 : (win.w * 0.86 * (400 / 1440)) / 1200 // real proportion on a 1440 px screen
  const corner = (k: number) => ({ x: wRight - 1200 * k - (tall ? 10 : 12), y: wTop + (tall ? 30 : 26) })
  const readCard = tall ? { x: 84, y: 420, k: 0.76 } : { x: 1072, y: 59, k: 0.6 }
  const pushCard = tall ? { x: 70, y: 385, k: 0.785 } : { x: 950, y: -100, k: 0.705 }
  const readNotes = tall ? { x: 72, y: 470, k: 0.78 } : { x: 1052, y: 128, k: 0.615 }
  const pushNotes = tall ? { x: 54, y: 424, k: 0.81 } : { x: 1025, y: 120, k: 0.64 }

  const cardPose = pose(f, corner(cornerK), cornerK, readCard, pushCard, cardLift, cardPush, glide, { until: cardOut, by: 0.015, at: RAISE_FOCUS })
  const cardInP = prog(f, cardIn, 14, rise)
  const cardOutP = prog(f, cardOut, 14, fall)
  const notesPose = pose(f, corner(cornerK), cornerK, readNotes, pushNotes, notesLift, [notesLift[1], hasMail ? notesOut + 10 : D], easeOutSoft)
  const notesInP = prog(f, notesIn, 14, rise)
  const notesOutP = prog(f, notesOut, 14, fall)

  const pick = [knots[0][1], 21, 22, 37, 49, 50, 65, 77, 78, 104]
  const keys = cursorKeys(decide.cursor as TrackPt[], pick, knots)
  const curOpacity = Math.min(prog(f, seqStart - 2, 6), 1 - prog(f, clickAt[2] + 26, 10))

  // ---------------------------------------------------------------- the window's screens + camera
  const fullTall = { zoom: 2.5, cy: 900 }
  // Window A: Sam's screen under the cards (Files before 11:00, the meeting
  // note after it). Window B: Mail at 16:20. A focus-pull dissolve joins them.
  const deskLayers = [
    { source: { still: FOLDER }, from: 0, to: plateSwap + 14 },
    { source: { still: NOTE }, from: plateSwap, fade: 14 },
  ]
  const deskCam: CamKey[] = tall
    ? [
        { at: 0, cx: 1190, ...fullTall },
        { at: plateSwap, cx: 1220, ...fullTall },
        { at: plateSwap + 16, cx: 1640, ...fullTall },
        { at: D, cx: 1700, ...fullTall },
      ]
    : [
        { at: 0, cx: 1440, cy: 900, zoom: 1 },
        { at: cardOut, cx: 1440, cy: 900, zoom: 1.04 },
        { at: D, cx: 1440, cy: 900, zoom: 1.08 },
      ]
  const xf = hasMail ? prog(f, mailIn, 14, (u) => u) : 0 // A -> B
  const xfE = track(xf, [[0, 0], [1, 1]])

  // Mail runs inside <Sequence from={mailIn}>: its layer and camera frames are local.
  const L = (n: number) => n - mailIn
  const mailLayers = mp
    ? [
        {
          source: { seq: { dir: TYPING, frames: 93, fps: 20, rate: mp.cps / 20, from: mp.k0, to: TYPED_LAST, start: L(mp.typeStart) } },
          from: 0,
          to: L(mp.send) + 2,
        },
        { source: { seq: { dir: TURN, frames: 76, fps: 15, rate: TURN_RATE, from: TURN_FROM, to: TURN_LAST } }, from: L(mp.send), fade: 2 },
      ]
    : []
  const mailCam: CamKey[] = mp
    ? (
        [
          // Ana's email, close enough to read
          { at: mailIn, rect: ANA_MSG, pad: 1.42 },
          { at: mp.anaEnd, rect: ANA_MSG, pad: 1.32 },
          // back to hold her email and the rail's composer, where Sam is typing
          { at: mp.anaEnd + 22, cx: 1821, cy: 1138, zoom: 1.36 },
          { at: mp.send, cx: 1821, cy: 1150, zoom: 1.4 },
          // up the rail: the ask at its top, the steps running, the draft card landing beside them
          { at: mp.send + 20, cx: 2160, cy: 780, zoom: 2.0 },
          { at: mp.openAt, cx: 2152, cy: 790, zoom: 2.05 },
          // the draft, open under Ana's email
          { at: mp.openAt + 24, cx: 1540, cy: 1262, zoom: 2.05 },
          { at: D, cx: 1544, cy: 1276, zoom: 2.14 },
        ] as CamKey[]
      ).map((k) => ({ ...k, at: L(k.at) }))
    : []

  // ---------------------------------------------------------------- frame
  const capStyle: React.CSSProperties = tall
    ? { position: 'absolute', left: 84, top: 214 }
    : { position: 'absolute', left: 150, top: 604 }

  const typingSfx: number[] = []
  if (mp) for (let s = 0; s < mp.typeLen; s += 80) typingSfx.push(s)

  return (
    <Backdrop>
      {/* the desktop */}
      <div
        style={{
          position: 'absolute',
          left: win.cx - win.w / 2,
          top: win.cy - win.h / 2,
          width: win.w,
          height: win.h,
          transform: `translateX(${wDx}px) scale(${wScale})`,
          transformOrigin: '50% 50%',
          filter: wBlur > 0.05 || wBright < 0.995 ? `blur(${wBlur.toFixed(2)}px) brightness(${wBright.toFixed(3)})` : undefined,
        }}
      >
        {xf < 1 && (
          <AppWindow
            layers={deskLayers}
            w={win.w}
            h={win.h}
            cam={deskCam}
            style={xf > 0 ? { opacity: 1 - xfE, filter: `blur(${(xfE * 12).toFixed(2)}px)`, transform: `scale(${1 + 0.03 * xfE})` } : undefined}
          />
        )}
        {mp && xf > 0 && (
          <Sequence from={mailIn} layout="none" name="mail">
            <Mail layers={mailLayers} cam={mailCam} w={win.w} h={win.h} xf={xfE} openAt={L(mp.openAt)} openDur={mp.reveal} />
          </Sequence>
        )}
      </div>

      {/* 10:59 -- the meeting card */}
      <PanelCard
        still={CARD.still}
        imgW={CARD.w}
        imgH={CARD.h}
        x={cardPose.x + (1 - cardInP) * 70 + cardOutP * 90}
        y={cardPose.y - cardOutP * 24}
        k={cardPose.k * (0.96 + 0.04 * cardInP)}
        opacity={cardInP * (1 - cardOutP)}
        blur={(1 - cardInP) * 8 + cardOutP * 8}
        lift={cardPose.lift}
        cardH={1530}
        mark={{ rect: RAISE, t: prog(f, markAt, 22) * (1 - cardOutP) }}
      />

      {/* 12:01 -- the notes card, decided with the pointer */}
      <PanelCard
        seq={DECIDE}
        frame={warpAt(f, knots)}
        imgW={NOTES.w}
        imgH={NOTES.h}
        x={notesPose.x + (1 - notesInP) * 70 + notesOutP * 90}
        y={notesPose.y - notesOutP * 24}
        k={notesPose.k * (0.96 + 0.04 * notesInP)}
        opacity={notesInP * (1 - notesOutP)}
        blur={(1 - notesInP) * 8 + notesOutP * 8}
        lift={notesPose.lift}
        cardH={f < sortedAt ? 1243 : 1278}
        cursor={keys}
        cursorOpacity={curOpacity}
        cursorScale={tall ? 1.15 : 1}
      />

      <AbsoluteFill>
        <DayClock
          day="Thursday"
          at={C + 4}
          times={[
            { at: -999, t: '10:59' },
            { at: clock2, t: '12:01' },
            ...(hasMail ? [{ at: mailIn, t: '16:20' }] : []),
          ]}
          style={{ position: 'absolute', left: tall ? 84 - 66 : 150 - 66, top: tall ? 150 : 72 }}
        />
        <div style={capStyle}>
          <Caption text={'It knows what’s\nworth raising.'} at={cap1[0]} until={cap1[1]} variant="line" align="left" accent={['raising']} maxWidth={tall ? 900 : 820} />
        </div>
        <div style={capStyle}>
          <Caption text={'Notes, written.\nYou decide what’s next.'} at={cap2[0]} until={cap2[1]} variant="line" align="left" maxWidth={tall ? 900 : 820} />
        </div>
      </AbsoluteFill>

      {/* sound */}
      <Sfx id="notification" at={cardIn - 1} volume={0.38} />
      <Sfx id="card_pop" at={cardIn + 2} volume={0.3} dur={10} />
      <Sfx id="whoosh_soft" at={cardLift[0] - 2} volume={0.16} dur={22} />
      <Sfx id="whoosh_soft" at={cardOut - 2} volume={0.14} dur={22} />
      <Sfx id="notification" at={notesIn - 1} volume={0.32} />
      <Sfx id="card_pop" at={notesIn + 2} volume={0.26} dur={10} />
      {clickAt.map((a, i) => (
        // ui_click.wav carries 0.22 s of silence before the click: start it early so the click lands on the press
        <Sfx key={i} id="ui_click" at={a - 6.6} volume={0.42} dur={16} />
      ))}
      <Sfx id="ui_tap" at={sortedAt} volume={0.2} dur={8} />
      {mp && (
        <>
          <Sfx id="whoosh_soft" at={notesOut} volume={0.14} dur={22} />
          {typingSfx.map((s) => (
            <Sfx key={s} id="key_typing" at={mp.typeStart + s} volume={0.3} dur={Math.min(84, mp.typeLen - s + 2)} fadeOut={6} />
          ))}
          <Sfx id="ui_tap" at={mp.send - 1} volume={0.3} dur={8} />
          {mp.cardLands < mp.openAt && <Sfx id="card_pop" at={mp.cardLands} volume={0.2} dur={10} />}
          <Sfx id="whoosh_soft" at={mp.openAt} volume={0.12} dur={22} />
        </>
      )}
    </Backdrop>
  )
}

/** Ease-out that starts moving (for a slow push straight after a lift). */
const easeOutSoft = (u: number) => u * (2 - u) * 0.85 + u * 0.15

/**
 * Where a card is: landing in the corner, lifting to the reading place,
 * pushing in over `push` (eased), then -- if `drift` -- creeping closer
 * around a focal point (card image px) until `drift.until`.
 */
function pose(
  f: number,
  corner: { x: number; y: number },
  cornerK: number,
  read: { x: number; y: number; k: number },
  to: { x: number; y: number; k: number },
  lift: readonly [number, number],
  push: readonly [number, number],
  ease: (u: number) => number,
  drift?: { until: number; by: number; at: { x: number; y: number } },
) {
  const e = prog(f, lift[0], lift[1] - lift[0], glide)
  // k in log space so the growth feels even
  const k0 = Math.exp(Math.log(cornerK) + (Math.log(read.k) - Math.log(cornerK)) * e)
  let x = corner.x + (read.x - corner.x) * e
  let y = corner.y + (read.y - corner.y) * e
  let k = k0
  if (f > lift[1]) {
    const p = track(f, [[push[0], 0], [push[1], 1]], ease)
    x = read.x + (to.x - read.x) * p
    y = read.y + (to.y - read.y) * p
    k = read.k + (to.k - read.k) * p
  }
  if (drift && f > push[1]) {
    const d = 1 + drift.by * track(f, [[push[1], 0], [drift.until, 1]], (u) => u)
    x -= drift.at.x * k * (d - 1)
    y -= drift.at.y * k * (d - 1)
    k *= d
  }
  return { x, y, k, lift: e }
}

/**
 * The Mail window, fading and focusing in over the desk. At `openAt` the
 * draft opens under Ana's email by a focus pull: the window goes soft, the
 * finished turn gives way to the drafted capture only while both are out of
 * focus (no ghosted text over text), then it sharpens on the open draft.
 */
const Mail: React.FC<{
  layers: Array<{ source: { still: string } | { seq: Seq }; from?: number; to?: number; fade?: number }>
  cam: CamKey[]
  w: number
  h: number
  xf: number
  openAt: number
  openDur: number
}> = ({ layers, cam, w, h, xf, openAt, openDur }) => {
  const f = useCurrentFrame()
  const half = Math.round(openDur * 0.45)
  const soft = f < openAt + half ? prog(f, openAt, half, glide) : 1 - prog(f, openAt + half, openDur - half, glide)
  const cross = prog(f, openAt + half - 1, 3, (u) => u)
  const blur = (1 - xf) * 10 + soft * 12
  return (
    <div
      style={{
        position: 'absolute',
        inset: 0,
        opacity: xf,
        filter: blur > 0.05 ? `blur(${blur.toFixed(2)}px)` : undefined,
        transform: xf < 1 ? `scale(${0.975 + 0.025 * xf})` : undefined,
      }}
    >
      {cross < 1 && <AppWindow layers={layers} w={w} h={h} cam={cam} />}
      {cross > 0 && (
        <AppWindow
          layers={[{ source: { still: DRAFTED } }]}
          w={w}
          h={h}
          cam={cam}
          chrome={cross >= 1}
          style={{ position: 'absolute', left: 0, top: 0, opacity: cross }}
        />
      )}
    </div>
  )
}
