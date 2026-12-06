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
// Paced for reading (Dec 5 review: "moves too fast"): voice lines keep their
// natural speed, the breaths between them, the holds on finished states and
// the roll call's beats are about a fifth longer than the first cut.
export const FILM: SceneSpec[] = [
  { id: 'open', duration: 270, vo: [{ id: 'j01_morning', at: 16 }], marks: { homeIn: 46, titleIn: 212 } },
  // 7 apps x 66 frames (2.2 s), 12 lead, 18 tail. Beat i starts at 12 + i*66.
  { id: 'roll', duration: 492, vo: [], marks: { lead: 12, beat: 66 } },
  { id: 'turn', duration: 215, vo: [], marks: { line1: 26, line2: 92 } },
  {
    id: 'sunday',
    duration: 590,
    vo: [
      { id: 'j02_weekly', at: 20 },
      { id: 's01_keepfree', at: 445 },
    ],
    marks: { blockLands: 520 },
  },
  {
    id: 'monday',
    duration: 920,
    vo: [
      { id: 'p01_podcast', at: 10, speaker: true },
      { id: 's02_stoics', at: 300 },
      { id: 'j03_seneca', at: 438 },
      { id: 's03_bringup', at: 692 },
      { id: 'j04_added', at: 790 },
    ],
    // voice mode starts (episode pauses) just after the podcast's cut
    marks: { voiceStart: 263, journalFlashIn: 580, journalFlashOut: 676, cardAdded: 792 },
  },
  { id: 'tuesday', duration: 255, vo: [], marks: { typeStart: 24, replyStart: 104 } },
  { id: 'thursday', duration: 650, vo: [], marks: { card: 0, notes: 165, mail: 335 } },
  {
    id: 'friday',
    duration: 850,
    vo: [
      { id: 'j05_call', at: 228, phone: true },
      { id: 's04_yes', at: 522 },
      { id: 'j06_approve', at: 580, phone: true },
    ],
    marks: { walk: 130, ring: 155, accept: 215, chat: 690, tap: 745, sent: 765, caption: 760 },
  },
  { id: 'private', duration: 285, vo: [], marks: { lockClick: 28, line1: 48, line2: 132, line3: 200 } },
  // The end card also says "Private and encrypted. On your computer."
  { id: 'close', duration: 300, vo: [], marks: { tagIn: 16, cardIn: 140 } },
]

// ------------------------------------------------------- social cut (9:16)
export const SOCIAL: SceneSpec[] = [
  { id: 'open', duration: 230, vo: [{ id: 'j01_morning', at: 8 }], marks: { homeIn: 22, titleIn: 175 } },
  { id: 'roll', duration: 246, vo: [], marks: { lead: 6, beat: 33 } },
  { id: 'turn', duration: 120, vo: [], marks: { line1: 12, line2: 50 } },
  {
    id: 'monday',
    duration: 530,
    vo: [
      // "...and people love to say the Stoics were all about control—" (cut after 'control', 3.3 s)
      { id: 'p01_podcast', at: 4, speaker: true, trim: 102 },
      { id: 's02_stoics', at: 122 },
      { id: 'j03_seneca', at: 258 },
    ],
    marks: { voiceStart: 110, journalFlashIn: 384, journalFlashOut: 476 },
  },
  { id: 'tuesday', duration: 185, vo: [], marks: { typeStart: 10, replyStart: 66 } },
  { id: 'thursday', duration: 215, vo: [], marks: { card: 0, notes: 105, mail: -1 } },
  {
    id: 'friday',
    duration: 600,
    vo: [
      { id: 'j05_call', at: 46, phone: true },
      { id: 's04_yes', at: 340 },
      { id: 'j06_approve', at: 398, phone: true },
    ],
    marks: { walk: -1, ring: 0, accept: 34, chat: 505, tap: 535, sent: 550, caption: 530 },
  },
  { id: 'close', duration: 225, vo: [], marks: { tagIn: 10, cardIn: 105 } },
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
