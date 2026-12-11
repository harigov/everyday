// What one device hears and speaks with, over the vault's choice -- the
// pure part of the card under Settings → Models → Speech and Voice
// (`DeviceSpeechCard.svelte`): which options the select offers, what a pick
// means, and keeping a choice already saved that the list would not offer.
//
// An option's `value` is a plain string so a <select> can hold it:
// `same`, `builtin`, `local:<id>`, `openAi`, `google`, and for a saved choice
// that is none of those, its own kind (`compatible`).

import { LOCAL_RECOGNISERS } from './meetings-format'
import type {
  DeviceSpeech,
  DeviceSpeechView,
  LocalModel,
  LocalModelInfo,
  LocalVoice,
  SpeechAvailability,
  SpeechConfig,
  SynthesiserConfig,
  TranscriberConfig,
  VoiceConfig,
} from './types'

export type DeviceSpeechKind = 'speech' | 'voice'

export interface DeviceOption {
  value: string
  label: string
  disabled?: boolean
}

export const SAME = 'same'

/** Where a speech card starts for OpenAI and Google: the names the Speech
 *  card offers in its model field. */
export const OPENAI_SPEECH_MODEL = 'gpt-4o-transcribe-diarize'
export const GOOGLE_SPEECH_MODEL = 'gemini-2.5-flash'

/** The voices on this computer and the speaker each starts at -- the same
 *  as `LOCAL_VOICES` in `ModelsPanel.svelte` and `LocalVoice::default_speaker`. */
export const LOCAL_VOICE_STARTS: Record<LocalVoice, { name: string; speaker: number }> = {
  phonon: { name: 'Phonon 31M', speaker: 0 },
  kokoro: { name: 'Kokoro 82M', speaker: 3 },
}

const LOCAL_VOICE_IDS = Object.keys(LOCAL_VOICE_STARTS) as LocalVoice[]

/** The voice card's OpenAI and Google starting points. */
export const OPENAI_VOICE: SynthesiserConfig = {
  type: 'openAi',
  model: 'gpt-4o-mini-tts',
  voice: 'alloy',
}
export const GOOGLE_VOICE: SynthesiserConfig = {
  type: 'google',
  model: 'gemini-3.8-flash-tts',
  voice: 'Kore',
}

/** "needs macOS 26" -> "Needs macOS 26." */
export function reasonHint(a: SpeechAvailability): string | null {
  const text = (a.reason ?? '').trim()
  if (a.available || !text) return null
  const sentence = text.charAt(0).toUpperCase() + text.slice(1)
  return /[.!?]$/.test(sentence) ? sentence : `${sentence}.`
}

/** Whether the card has anything to say on this device: it has speech of its
 *  own, or the vault is on another computer, or a choice is already saved. */
export function worthShowing(view: DeviceSpeechView | null, kind: DeviceSpeechKind): boolean {
  if (!view) return false
  const saved = kind === 'speech' ? view.choice.speech : view.choice.voice
  return view.ownSpeech || view.remote || !!saved
}

function where(remote: boolean): string {
  return remote ? '(on your computer)' : '(on this computer)'
}

// ── What is saved, as a value ─────────────────────────────────────

export function speechValue(saved: SpeechConfig | null | undefined): string {
  const t = saved?.transcriber
  if (!t) return SAME
  return t.type === 'local' ? `local:${t.model}` : t.type
}

export function voiceValue(saved: VoiceConfig | null | undefined): string {
  const s = saved?.synthesiser
  if (!s) return SAME
  return s.type === 'local' ? `local:${s.voice}` : s.type
}

/** A saved recogniser, in a few words, for a choice the list does not offer. */
function transcriberLabel(t: TranscriberConfig, remote: boolean): string {
  switch (t.type) {
    case 'local':
      return `${LOCAL_RECOGNISERS.find((m) => m.id === t.model)?.name ?? t.model} ${where(remote)}`
    case 'builtin':
      return 'Built into this device'
    case 'openAi':
      return 'OpenAI'
    case 'google':
      return 'Google'
    case 'compatible':
      return 'Compatible server'
  }
}

function synthesiserLabel(s: SynthesiserConfig, remote: boolean): string {
  switch (s.type) {
    case 'local':
      return `${LOCAL_VOICE_STARTS[s.voice]?.name ?? s.voice} ${where(remote)}`
    case 'builtin':
      return 'Built into this device'
    case 'openAi':
      return 'OpenAI'
    case 'google':
      return 'Google'
    case 'compatible':
      return 'Compatible server'
  }
}

// ── The options ────────────────────────────────────────────────────

/** The select's options for speech: the downloaded recognisers in
 *  `installed` (what the Speech card lists), and the saved choice if the
 *  list would leave it out. */
export function speechOptions(view: DeviceSpeechView, installed: LocalModelInfo[]): DeviceOption[] {
  const { device, remote } = view
  const out: DeviceOption[] = [{ value: SAME, label: 'The same as everywhere' }]
  if (view.ownSpeech) {
    out.push({
      value: 'builtin',
      label: `Built into this ${device}`,
      disabled: !view.hearing.available,
    })
  }
  for (const m of LOCAL_RECOGNISERS) {
    if (!installed.some((i) => i.id === m.id && i.installed)) continue
    out.push({ value: `local:${m.id}`, label: `${m.name} ${where(remote)}` })
  }
  out.push({ value: 'openAi', label: 'OpenAI' }, { value: 'google', label: 'Google' })
  const saved = view.choice.speech
  const value = speechValue(saved)
  if (saved && !out.some((o) => o.value === value)) {
    out.push({ value, label: transcriberLabel(saved.transcriber, remote) })
  }
  return out
}

export function voiceOptions(view: DeviceSpeechView, installed: LocalModelInfo[]): DeviceOption[] {
  const { device, remote } = view
  const out: DeviceOption[] = [{ value: SAME, label: 'The same as everywhere' }]
  if (view.ownSpeech) {
    out.push({
      value: 'builtin',
      label: `Built into this ${device}`,
      disabled: !view.speaking.available,
    })
  }
  for (const id of LOCAL_VOICE_IDS) {
    if (!installed.some((i) => i.id === id && i.installed)) continue
    out.push({ value: `local:${id}`, label: `${LOCAL_VOICE_STARTS[id].name} ${where(remote)}` })
  }
  out.push({ value: 'openAi', label: 'OpenAI' }, { value: 'google', label: 'Google' })
  const saved = view.choice.voice
  const value = voiceValue(saved)
  if (saved && !out.some((o) => o.value === value)) {
    out.push({ value, label: synthesiserLabel(saved.synthesiser, remote) })
  }
  return out
}

// ── A pick, as a choice ────────────────────────────────────────────

/** `choice` after picking `value` for speech. Picking what is already saved
 *  keeps it as it is. The language is left `null`: the vault's is used. */
export function pickSpeech(choice: DeviceSpeech, value: string): DeviceSpeech {
  const voice = choice.voice ?? null
  if (value === SAME) return { speech: null, voice }
  if (value === speechValue(choice.speech)) return { ...choice, voice }
  let transcriber: TranscriberConfig
  if (value === 'builtin') transcriber = { type: 'builtin' }
  else if (value === 'openAi') transcriber = { type: 'openAi', model: OPENAI_SPEECH_MODEL }
  else if (value === 'google') transcriber = { type: 'google', model: GOOGLE_SPEECH_MODEL }
  else if (value.startsWith('local:')) {
    transcriber = { type: 'local', model: value.slice(6) as LocalModel }
  } else return { ...choice, voice }
  const speech: SpeechConfig = { transcriber, language: null }
  return { speech, voice }
}

/** `choice` after picking `value` for the voice, keeping the speed that was
 *  set. */
export function pickVoice(choice: DeviceSpeech, value: string): DeviceSpeech {
  const speech = choice.speech ?? null
  if (value === SAME) return { speech, voice: null }
  if (value === voiceValue(choice.voice)) return { ...choice, speech }
  const speed = choice.voice?.speed ?? 1
  let synthesiser: SynthesiserConfig
  if (value === 'builtin') synthesiser = { type: 'builtin', voice: null }
  else if (value === 'openAi') synthesiser = { ...OPENAI_VOICE }
  else if (value === 'google') synthesiser = { ...GOOGLE_VOICE }
  else if (value.startsWith('local:')) {
    const voice = value.slice(6) as LocalVoice
    synthesiser = { type: 'local', voice, speaker: LOCAL_VOICE_STARTS[voice]?.speaker ?? 0 }
  } else return { ...choice, speech }
  return { speech, voice: { synthesiser, speed } }
}

/** `choice` with the built-in voice (or the usual one, `null`) picked. */
export function pickBuiltinVoice(choice: DeviceSpeech, id: string | null): DeviceSpeech {
  const speech = choice.speech ?? null
  const speed = choice.voice?.speed ?? 1
  return { speech, voice: { synthesiser: { type: 'builtin', voice: id }, speed } }
}

/** `choice` with the voice's speed changed; no voice chosen stays none. */
export function pickSpeed(choice: DeviceSpeech, speed: number): DeviceSpeech {
  const speech = choice.speech ?? null
  if (!choice.voice) return { speech, voice: null }
  return { speech, voice: { ...choice.voice, speed } }
}

/** The built-in voices grouped by language, in the order the device lists
 *  them. */
export function voicesByLanguage<T extends { language: string }>(
  voices: T[],
): { language: string; voices: T[] }[] {
  const groups: { language: string; voices: T[] }[] = []
  for (const v of voices) {
    let g = groups.find((x) => x.language === v.language)
    if (!g) groups.push((g = { language: v.language, voices: [] }))
    g.voices.push(v)
  }
  return groups
}
