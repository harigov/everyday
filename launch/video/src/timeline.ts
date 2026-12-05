// The film's timeline: scene lengths and the frames (relative to each scene's
// start) where voice lines begin, for the 16:9 film and the 9:16 social cut.
// Single source of truth for the scenes, the music ducking and subtitles.
//
// Scenes are joined with TransitionSeries crossfades of XFADE frames, so the
// absolute start of scene n is sum(durations before n) - n * XFADE.

import manifest from '../public/audio/manifest.json'
import { FPS } from './theme'

export const XFADE = 10

type VoId = keyof typeof manifest.vo
/** `trim`: play only the first N frames of the clip (fade the last 4). */
export type VoCue = { id: VoId; at: number; phone?: boolean; speaker?: boolean; trim?: number }

export const voFrames = (id: VoId, phone = false, speaker = false) => {
  const v = manifest.vo[id] as { duration: number }
  const p = manifest.podcast as { speaker_duration: number }
  const d = speaker && id === 'p01_podcast' ? p.speaker_duration : v.duration
  void phone
  return Math.ceil(d * FPS)
}
export const voFile = (id: VoId, phone = false, speaker = false) => {
  const v = manifest.vo[id] as { file: string; phone_file?: string }
  if (speaker && id === 'p01_podcast') return `audio/${(manifest.podcast as { speaker_file: string }).speaker_file}`
  return `audio/${phone && v.phone_file ? v.phone_file : v.file}`
}

export type SceneId =
  | 'open'
  | 'roll'
  | 'turn'
  | 'sunday'
  | 'monday'
  | 'tuesday'
  | 'thursday'
  | 'friday'
  | 'private'
  | 'close'

export type SceneSpec = { id: SceneId; duration: number; vo: VoCue[]; marks?: Record<string, number> }

// ---------------------------------------------------------------- film (16:9)
export const FILM: SceneSpec[] = [
  { id: 'open', duration: 240, vo: [{ id: 'j01_morning', at: 14 }], marks: { homeIn: 40, titleIn: 186 } },
  // 7 apps x 54 frames, 12 lead, 12 tail. Beat i starts at 12 + i*54.
  { id: 'roll', duration: 402, vo: [], marks: { lead: 12, beat: 54 } },
  { id: 'turn', duration: 132, vo: [], marks: { line1: 22, line2: 62 } },
  {
    id: 'sunday',
    duration: 525,
    vo: [
      { id: 'j02_weekly', at: 12 },
      { id: 's01_keepfree', at: 420 },
    ],
    marks: { blockLands: 482 },
  },
  {
    id: 'monday',
    duration: 830,
    vo: [
      { id: 'p01_podcast', at: 8, speaker: true },
      { id: 's02_stoics', at: 272 },
      { id: 'j03_seneca', at: 401 },
      { id: 's03_bringup', at: 644 },
      { id: 'j04_added', at: 734 },
    ],
    // voice mode starts (episode pauses) just after the podcast's cut
    marks: { voiceStart: 262, journalFlashIn: 540, journalFlashOut: 630, cardAdded: 736 },
  },
  { id: 'tuesday', duration: 210, vo: [], marks: { typeStart: 18, replyStart: 82 } },
  { id: 'thursday', duration: 450, vo: [], marks: { card: 0, notes: 130, mail: 270 } },
  {
    id: 'friday',
    duration: 705,
    vo: [
      { id: 'j05_call', at: 190, phone: true },
      { id: 's04_yes', at: 478 },
      { id: 'j06_approve', at: 530, phone: true },
    ],
    marks: { walk: 96, ring: 118, accept: 178, chat: 592, tap: 640, sent: 658, caption: 650 },
  },
  { id: 'private', duration: 243, vo: [], marks: { lockClick: 24, line1: 40, line2: 112, line3: 168 } },
  { id: 'close', duration: 180, vo: [], marks: { tagIn: 14, cardIn: 84 } },
]

// ------------------------------------------------------- social cut (9:16)
export const SOCIAL: SceneSpec[] = [
  { id: 'open', duration: 215, vo: [{ id: 'j01_morning', at: 6 }], marks: { homeIn: 20, titleIn: 165 } },
  { id: 'roll', duration: 198, vo: [], marks: { lead: 6, beat: 27 } },
  { id: 'turn', duration: 86, vo: [], marks: { line1: 10, line2: 38 } },
  {
    id: 'monday',
    duration: 490,
    vo: [
      // "...and people love to say the Stoics were all about control—" (cut after 'control', 3.3 s)
      { id: 'p01_podcast', at: 4, speaker: true, trim: 102 },
      { id: 's02_stoics', at: 116 },
      { id: 'j03_seneca', at: 245 },
    ],
    marks: { voiceStart: 106, journalFlashIn: 370, journalFlashOut: 468 },
  },
  { id: 'tuesday', duration: 160, vo: [], marks: { typeStart: 8, replyStart: 52 } },
  { id: 'thursday', duration: 180, vo: [], marks: { card: 0, notes: 86, mail: -1 } },
  {
    id: 'friday',
    duration: 500,
    vo: [
      { id: 'j05_call', at: 40, phone: true },
      { id: 's04_yes', at: 326 },
      { id: 'j06_approve', at: 376, phone: true },
    ],
    marks: { walk: -1, ring: 0, accept: 30, chat: 420, tap: 444, sent: 456, caption: 440 },
  },
  { id: 'close', duration: 150, vo: [], marks: { tagIn: 8, cardIn: 70 } },
]

export const total = (specs: SceneSpec[]) => specs.reduce((a, s) => a + s.duration, 0) - (specs.length - 1) * XFADE

/** Absolute start frame of each scene. */
export const starts = (specs: SceneSpec[]) => {
  const out: Record<string, number> = {}
  let t = 0
  for (const s of specs) {
    out[s.id] = t
    t += s.duration - XFADE
  }
  return out
}

/** All voice cues in absolute frames (for ducking and subtitles). */
export const absoluteVo = (specs: SceneSpec[]) => {
  const st = starts(specs)
  return specs.flatMap((s) =>
    s.vo.map((c) => ({ ...c, scene: s.id, start: st[s.id] + c.at, end: st[s.id] + c.at + (c.trim ?? voFrames(c.id, c.phone, c.speaker)) })),
  )
}
