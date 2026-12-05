import React from 'react'
import { AbsoluteFill, Sequence, useCurrentFrame } from 'remotion'
import { AppWindow } from '../components/AppWindow'
import { Backdrop } from '../components/Backdrop'
import { Caption } from '../components/Caption'
import type { Seq } from '../components/Frames'
import { camAt, mapPoint, type CamKey, type Rect } from '../lib/camera'
import { fall, glide, prog, rise } from '../lib/ease'
import { useLayout } from '../lib/layout'
import decide from '../../public/shots/thu-notes/notes-decide/index.json'
import { cursorKeys, DayClock, PanelCard, Sfx, track, type TrackPt } from './Thursday-parts'
import type { SceneProps } from './registry'

// THURSDAY -- three moments of one day, the clock in the day label rolling
// between them: 10:59 the meeting card lands in the corner of Sam's screen
// and lifts forward ("It knows what's worth raising.", the Monday point
// marked); 12:01 the notes card, ticked, ticked, crossed ("All sorted"), a
// glance at the note itself; 16:20 Ana's email, Sam's ask typed in the rail,
// the assistant's turn, and the draft under the thread, pushed in to read.
// The social cut keeps the two cards only (marks.mail = -1).

const CARD = { still: 'shots/thu-card/meeting-card.png', w: 1200, h: 1626 }
const NOTES = { w: decide.width, h: decide.height }
const DECIDE: Seq = { dir: 'shots/thu-notes/notes-decide', frames: decide.frames, ext: 'png', fps: decide.fps }
const RAISE: Rect = { x: 60, y: 990, w: 1080, h: 200 } // "To raise" label + the Seneca line (card image px)

// Captured click frames in notes-decide (index.json cursor track: down at 22, 50, 78).
const CLICKS = [22, 50, 78]
const SORTED = 84 // the card turns "All sorted"

const FOLDER = 'shots/roll-files/folder.png' // Sam at work on the chapter four drawings, before 11:00
const NOTE = 'shots/thu-notes/meeting-note.png'
const TYPING = 'shots/thu-mail/ask-typing'
const TURN = 'shots/thu-mail/assistant-turn'
const DRAFTED = 'shots/thu-mail/drafted.png'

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
  const t = {
    clockIn: C + 4,
    cardIn: C + (tall ? 8 : 10),
    cardLift: [C + (tall ? 18 : 22), C + (tall ? 44 : 50)] as const,
    cap1: [C + (tall ? 38 : 44), N - (tall ? 4 : 10)] as const,
    mark: C + (tall ? 50 : 60),
    cardOut: N - (tall ? 10 : 16),
    plateSwap: N - (tall ? 8 : 10),
    clock2: N - (tall ? 6 : 8),
    notesIn: N + (tall ? 6 : 4),
    notesLift: [N + (tall ? 12 : 10), N + (tall ? 30 : 30)] as const,
    seq: N + (tall ? 26 : 24),
    rate: 1.8,
    cap2: [N + (tall ? 32 : 30), hasMail ? N + 96 : D - 6] as const,
    notesOut: hasMail ? M - 48 : 1e6,
    glance: hasMail ? M - 46 : 1e6,
    mailIn: M - 8,
    typeStart: M + 26,
    typeRate: 3,
    turnStart: M + 72,
    turnRate: 3,
    draftIn: M + 118,
  }
  const perFilm = (r: number, capFps: number) => (capFps * r) / 30
  const clickAt = CLICKS.map((i) => t.seq + i / perFilm(t.rate, decide.fps))
  const sortedAt = t.seq + SORTED / perFilm(t.rate, decide.fps)

  // ---------------------------------------------------------------- layout
  // The desktop window: an app window the panel cards land on.
  const win = tall ? { w: 960, h: 1500, cx: 540, cy: 1010 } : { w: 1560, h: 975, cx: 960, cy: 572 }
  const wScale = tall
    ? track(f, [[0, 1], [t.cardLift[0], 1], [t.cardLift[1], 0.95], [t.cardOut, 0.95], [t.notesIn, 0.97], [t.notesLift[1], 0.95]])
    : track(f, [
        [0, 0.86], [t.cardLift[0], 0.86], [t.cardLift[1], 0.8], [t.cardOut, 0.79], [t.notesIn - 2, 0.83], [t.notesLift[0], 0.83], [t.notesLift[1], 0.8],
        [t.glance, 0.79], [t.glance + 30, 0.9],
      ])
  const wDx = tall
    ? 0
    : track(f, [[0, 0], [t.cardLift[0], 0], [t.cardLift[1], -80], [t.cardOut, -80], [t.notesIn - 2, -30], [t.notesLift[0], -30], [t.notesLift[1], -80], [t.glance, -80], [t.glance + 30, 0]])
  const wBlur = track(f, [
    [0, 0], [t.cardLift[0] - 4, 0], [t.cardLift[1], tall ? 10 : 9], [t.cardOut, tall ? 10 : 9], [t.notesIn - 2, 4], [t.notesLift[0], 4], [t.notesLift[1], tall ? 10 : 9],
    [t.glance, 9], [t.glance + 26, 0],
  ])
  const wBright = track(f, [
    [0, 0.92], [t.cardLift[0] - 4, 0.92], [t.cardLift[1], 0.48], [t.cardOut, 0.48], [t.notesIn - 2, 0.62], [t.notesLift[0], 0.62], [t.notesLift[1], 0.48],
    [t.glance, 0.48], [t.glance + 26, 1],
  ])

  // Cards: the corner they land in, and the place they lift to for reading.
  const wRight = win.cx + (win.w / 2) * wScale + wDx
  const wTop = win.cy - (win.h / 2) * wScale
  const cornerK = tall ? 0.42 : (win.w * 0.86 * (400 / 1440)) / 1200 // real proportion on a 1440 px screen
  const corner = (k: number) => ({ x: wRight - 1200 * k - (tall ? 10 : 12), y: wTop + (tall ? 30 : 26) })
  const readCard = tall ? { x: 84, y: 420, k: 0.76 } : { x: 1072, y: 59, k: 0.6 }
  const pushCard = tall ? { x: 70, y: 385, k: 0.785 } : { x: 955, y: -96, k: 0.7 }
  const readNotes = tall ? { x: 72, y: 470, k: 0.78 } : { x: 1052, y: 128, k: 0.615 }
  const pushNotes = tall ? { x: 54, y: 424, k: 0.81 } : { x: 1025, y: 120, k: 0.64 }

  const cardPose = pose(f, corner(cornerK), cornerK, readCard, pushCard, t.cardLift, t.cap1[1])
  const cardIn = prog(f, t.cardIn, 14, rise)
  const cardOut = prog(f, t.cardOut, 14, fall)
  const notesPose = pose(f, corner(cornerK), cornerK, readNotes, pushNotes, t.notesLift, hasMail ? t.notesOut + 10 : D)
  const notesIn = prog(f, t.notesIn, 14, rise)
  const notesOut = prog(f, t.notesOut, 14, fall)

  const keys = cursorKeys(decide.cursor as TrackPt[], [0, 6, 21, 22, 37, 49, 50, 65, 77, 78, 104], t.seq, t.rate, 30, decide.fps)
  const curOpacity = Math.min(prog(f, t.seq + 2, 5), 1 - prog(f, clickAt[2] + 26, 10))

  // ---------------------------------------------------------------- the window's screens + camera
  const fullTall = { zoom: 2.5, cy: 900 }
  // Window A: Sam's screen under the cards (Files before 11:00, the meeting
  // note after it). Window B: Mail at 16:20. A focus-pull dissolve joins them.
  const deskLayers = [
    { source: { still: FOLDER }, from: 0, to: t.plateSwap + 14 },
    { source: { still: NOTE }, from: t.plateSwap, fade: 14 },
  ]
  // Mail runs inside <Sequence from={mailIn}>: its layer and camera frames are local.
  const L = (n: number) => n - t.mailIn
  const mailLayers = [
    { source: { seq: { dir: TYPING, frames: 93, fps: 20, rate: t.typeRate, from: 3, start: L(t.typeStart) } }, from: 0, to: L(t.turnStart) + 3 },
    { source: { seq: { dir: TURN, frames: 76, fps: 15, rate: t.turnRate, to: 66 } }, from: L(t.turnStart), fade: 3 },
  ]
  const xf = hasMail ? prog(f, t.mailIn, 12, (u) => u) : 0 // A -> B
  const xfE = track(xf, [[0, 0], [1, 1]])

  const anaMsg: Rect = { x: 984, y: 460, w: 1112, h: 370 }
  const seneca: Rect = { x: 960, y: 890, w: 1120, h: 220 }
  const deskCam: CamKey[] = tall
    ? [
        { at: 0, cx: 1190, ...fullTall },
        { at: t.plateSwap, cx: 1220, ...fullTall },
        { at: t.plateSwap + 16, cx: 1640, ...fullTall },
        { at: D, cx: 1700, ...fullTall },
      ]
    : [
        { at: 0, cx: 1440, cy: 900, zoom: 1 },
        { at: t.cardOut, cx: 1440, cy: 900, zoom: 1.04 },
        ...(hasMail
          ? ([
              { at: t.glance + 2, cx: 1440, cy: 900, zoom: 1.04 },
              { at: t.glance + 32, rect: seneca, pad: 1.2 },
              { at: t.mailIn + 12, rect: seneca, pad: 1.1 },
            ] as CamKey[])
          : [{ at: D, cx: 1440, cy: 900, zoom: 1.08 } as CamKey]),
      ]
  const mailCam: CamKey[] = (
    [
      { at: t.mailIn, rect: anaMsg, pad: 1.42 },
      { at: M + 12, rect: anaMsg, pad: 1.3 },
      { at: t.typeStart, rect: anaMsg, pad: 1.26 },
      // Sam types in the rail: pull back to Ana's email and the rail together, the composer bottom right
      { at: t.typeStart + 16, cx: 1830, cy: 1100, zoom: 1.3 },
      { at: t.turnStart, cx: 1850, cy: 1100, zoom: 1.36 },
      // the ask at the top of the rail, the steps running, the draft card landing beside them
      { at: t.turnStart + 18, cx: 2160, cy: 790, zoom: 2.0 },
      { at: t.draftIn - 2, cx: 2140, cy: 800, zoom: 1.96 },
      // the draft, opened under Ana's email
      { at: t.draftIn + 22, cx: 1540, cy: 1240, zoom: 2.0 },
      { at: D, cx: 1548, cy: 1290, zoom: 2.2 },
    ] as CamKey[]
  ).map((k) => ({ ...k, at: L(k.at) }))

  // ---------------------------------------------------------------- frame
  const capStyle: React.CSSProperties = tall
    ? { position: 'absolute', left: 84, top: 214 }
    : { position: 'absolute', left: 150, top: 604 }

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
        {xf > 0 && (
          <Sequence from={t.mailIn} layout="none" name="mail">
            <Mail layers={mailLayers} cam={mailCam} w={win.w} h={win.h} xf={xfE} openAt={L(t.draftIn)} />
          </Sequence>
        )}
      </div>

      {/* 10:59 -- the meeting card */}
      <PanelCard
        still={CARD.still}
        imgW={CARD.w}
        imgH={CARD.h}
        x={cardPose.x + (1 - cardIn) * 70 + cardOut * 90}
        y={cardPose.y - cardOut * 24}
        k={cardPose.k * (0.96 + 0.04 * cardIn)}
        opacity={cardIn * (1 - cardOut)}
        blur={(1 - cardIn) * 8 + cardOut * 8}
        lift={cardPose.lift}
        cardH={1530}
        mark={{ rect: RAISE, t: prog(f, t.mark, 20) * (1 - cardOut) }}
      />

      {/* 12:01 -- the notes card, decided with the pointer */}
      <PanelCard
        seq={{ ...DECIDE, start: t.seq, rate: t.rate }}
        imgW={NOTES.w}
        imgH={NOTES.h}
        x={notesPose.x + (1 - notesIn) * 70 + notesOut * 90}
        y={notesPose.y - notesOut * 24}
        k={notesPose.k * (0.96 + 0.04 * notesIn)}
        opacity={notesIn * (1 - notesOut)}
        blur={(1 - notesIn) * 8 + notesOut * 8}
        lift={notesPose.lift}
        cardH={f < sortedAt ? 1243 : 1278}
        cursor={keys}
        cursorOpacity={curOpacity}
        cursorScale={tall ? 1.15 : 1}
      />

      <AbsoluteFill>
        <DayClock
          day="Thursday"
          at={t.clockIn}
          times={[
            { at: -999, t: '10:59' },
            { at: t.clock2, t: '12:01' },
            ...(hasMail ? [{ at: t.mailIn, t: '16:20' }] : []),
          ]}
          style={{ position: 'absolute', left: tall ? 84 - 66 : 150 - 66, top: tall ? 150 : 72 }}
        />
        <div style={capStyle}>
          <Caption text={'It knows what’s\nworth raising.'} at={t.cap1[0]} until={t.cap1[1]} variant="line" align="left" accent={['raising']} maxWidth={tall ? 900 : 820} />
        </div>
        <div style={capStyle}>
          <Caption text={'Notes, written.\nYou decide what’s next.'} at={t.cap2[0]} until={t.cap2[1]} variant="line" align="left" maxWidth={tall ? 900 : 820} />
        </div>
      </AbsoluteFill>

      {/* sound */}
      <Sfx id="notification" at={t.cardIn - 1} volume={0.38} />
      <Sfx id="card_pop" at={t.cardIn + 2} volume={0.3} dur={10} />
      <Sfx id="whoosh_soft" at={t.cardLift[0] - 2} volume={0.16} dur={22} />
      <Sfx id="whoosh_soft" at={t.cardOut - 2} volume={0.14} dur={22} />
      <Sfx id="notification" at={t.notesIn - 1} volume={0.32} />
      <Sfx id="card_pop" at={t.notesIn + 2} volume={0.26} dur={10} />
      {clickAt.map((a, i) => (
        // ui_click.wav carries 0.22 s of silence before the click: start it early so the click lands on the press
        <Sfx key={i} id="ui_click" at={a - 6.6} volume={0.42} dur={16} />
      ))}
      <Sfx id="ui_tap" at={sortedAt} volume={0.2} dur={8} />
      {hasMail && (
        <>
          <Sfx id="whoosh_soft" at={t.glance} volume={0.14} dur={22} />
          <Sfx id="key_typing" at={t.typeStart} volume={0.34} dur={Math.round(89 / perFilm(t.typeRate, 20)) + 2} fadeOut={6} />
          <Sfx id="ui_tap" at={t.turnStart - 1} volume={0.3} dur={8} />
          <Sfx id="card_pop" at={t.draftIn + 2} volume={0.24} dur={10} />
        </>
      )}
    </Backdrop>
  )
}

/** Where a card is: landing in the corner, lifting to the reading place, then a slow push. */
function pose(
  f: number,
  corner: { x: number; y: number },
  cornerK: number,
  read: { x: number; y: number; k: number },
  push: { x: number; y: number; k: number },
  lift: readonly [number, number],
  pushEnd: number,
) {
  const e = prog(f, lift[0], lift[1] - lift[0], glide)
  // k in log space so the growth feels even
  const k0 = Math.exp(Math.log(cornerK) + (Math.log(read.k) - Math.log(cornerK)) * e)
  let x = corner.x + (read.x - corner.x) * e
  let y = corner.y + (read.y - corner.y) * e
  let k = k0
  if (f > lift[1]) {
    const p = track(f, [[lift[1], 0], [pushEnd, 1]], (u) => u * (2 - u) * 0.85 + u * 0.15)
    x = read.x + (push.x - read.x) * p
    y = read.y + (push.y - read.y) * p
    k = read.k + (push.k - read.k) * p
  }
  return { x, y, k, lift: e }
}

/**
 * The Mail window, fading and focusing in over the desk. At `openAt` the
 * draft opens under Ana's email: the drafted capture unrolls downwards over
 * the turn's last frame from just under her message, as the editor does.
 */
const Mail: React.FC<{
  layers: Array<{ source: { still: string } | { seq: Seq }; from?: number; to?: number; fade?: number }>
  cam: CamKey[]
  w: number
  h: number
  xf: number
  openAt: number
}> = ({ layers, cam, w, h, xf, openAt }) => {
  const f = useCurrentFrame()
  const o = prog(f, openAt, 14, glide)
  const c = camAt(f, cam, 2880, 1800, w, h)
  const edgeImg = 830 + o * (1800 - 830 + 260) // image y of the unroll edge
  const edge = mapPoint({ x: 0, y: edgeImg }, c, 2880, w, h).y
  const soft = 140 * ((w / 2880) * c.zoom)
  const mask = `linear-gradient(to bottom, #000 0px, #000 ${edge.toFixed(1)}px, transparent ${(edge + soft).toFixed(1)}px)`
  return (
    <div
      style={{
        position: 'absolute',
        inset: 0,
        opacity: xf,
        filter: xf < 1 ? `blur(${((1 - xf) * 10).toFixed(2)}px)` : undefined,
        transform: xf < 1 ? `scale(${0.975 + 0.025 * xf})` : undefined,
      }}
    >
      {o < 1 && <AppWindow layers={layers} w={w} h={h} cam={cam} />}
      {f >= openAt && (
        <div style={{ position: 'absolute', inset: 0, WebkitMaskImage: o < 1 ? mask : undefined, maskImage: o < 1 ? mask : undefined }}>
          <AppWindow layers={[{ source: { still: DRAFTED } }]} w={w} h={h} cam={cam} chrome={o >= 1} />
        </div>
      )}
    </div>
  )
}
