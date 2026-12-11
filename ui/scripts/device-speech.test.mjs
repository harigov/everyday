// Behaviour checks for the card under Settings → Models that lets one device
// hear and speak with its own recogniser and voices -- see
// `src/lib/deviceSpeech.ts`.

import assert from 'node:assert/strict'
import { load } from './harness.mjs'

const { module: d, close } = await load('/src/lib/deviceSpeech.ts')

const view = (over = {}) => ({
  choice: {},
  device: 'Mac',
  ownSpeech: true,
  hearing: { available: true },
  speaking: { available: true },
  voices: [],
  remote: false,
  ...over,
})
const installed = (...ids) => ids.map((id) => ({ id, installed: true }))
const values = (opts) => opts.map((o) => o.value)

// ── The options ───────────────────────────────────────────────────

assert.deepEqual(values(d.speechOptions(view(), [])), ['same', 'builtin', 'openAi', 'google'])
assert.deepEqual(values(d.speechOptions(view({ ownSpeech: false }), [])), [
  'same',
  'openAi',
  'google',
])
const withModels = d.speechOptions(view(), [
  ...installed('whisperTurbo'),
  { id: 'parakeetV3', installed: false },
])
assert.deepEqual(values(withModels), ['same', 'builtin', 'local:whisperTurbo', 'openAi', 'google'])
assert.equal(withModels[2].label, 'Whisper large-v3 turbo (on this computer)')
assert.equal(
  d.speechOptions(view({ remote: true }), installed('whisperTurbo'))[2].label,
  'Whisper large-v3 turbo (on your computer)',
)
assert.equal(d.speechOptions(view(), [])[1].label, 'Built into this Mac')
assert.equal(
  d.speechOptions(view({ hearing: { available: false, reason: 'needs macOS 26' } }), [])[1]
    .disabled,
  true,
  'built-in speech is listed but disabled when it cannot run',
)
assert.equal(d.voiceOptions(view({ speaking: { available: false } }), [])[1].disabled, true)
assert.deepEqual(values(d.voiceOptions(view(), installed('kokoro'))), [
  'same',
  'builtin',
  'local:kokoro',
  'openAi',
  'google',
])

// A saved choice the list would not offer stays in it.
const compatible = {
  speech: {
    transcriber: { type: 'compatible', baseUrl: 'http://x/v1', model: 'm' },
    language: null,
  },
}
const kept = d.speechOptions(view({ choice: compatible }), [])
assert.equal(kept.at(-1).value, 'compatible')
assert.equal(d.speechValue(compatible.speech), 'compatible')
const notDownloaded = {
  speech: { transcriber: { type: 'local', model: 'parakeetV3' }, language: null },
}
assert.equal(
  values(d.speechOptions(view({ choice: notDownloaded }), [])).at(-1),
  'local:parakeetV3',
  'a saved recogniser that is no longer downloaded is still listed',
)
const builtinOnLinux = { voice: { synthesiser: { type: 'builtin', voice: null }, speed: 1 } }
assert.equal(
  values(d.voiceOptions(view({ ownSpeech: false, choice: builtinOnLinux }), [])).at(-1),
  'builtin',
)
assert.equal(
  values(d.voiceOptions(view({ choice: builtinOnLinux }), [])).filter((v) => v === 'builtin')
    .length,
  1,
  'and not listed twice',
)

// ── A pick, as a choice ──────────────────────────────────────────

assert.deepEqual(d.pickSpeech({ speech: compatible.speech }, 'same'), { speech: null, voice: null })
assert.deepEqual(d.pickSpeech({}, 'builtin'), {
  speech: { transcriber: { type: 'builtin' }, language: null },
  voice: null,
})
assert.deepEqual(d.pickSpeech({}, 'local:whisperTurbo').speech, {
  transcriber: { type: 'local', model: 'whisperTurbo' },
  language: null,
})
assert.equal(d.pickSpeech({}, 'openAi').speech.transcriber.type, 'openAi')
assert.equal(d.pickSpeech({}, 'google').speech.transcriber.type, 'google')
const typed = { speech: { transcriber: { type: 'openAi', model: 'mine' }, language: 'fr' } }
assert.deepEqual(
  d.pickSpeech(typed, 'openAi').speech,
  typed.speech,
  'the same pick changes nothing',
)
assert.deepEqual(d.pickSpeech(compatible, 'compatible').speech, compatible.speech)
assert.deepEqual(
  d.pickSpeech({ voice: builtinOnLinux.voice }, 'builtin').voice,
  builtinOnLinux.voice,
  'the other half is left as it was',
)

assert.deepEqual(d.pickVoice({ voice: builtinOnLinux.voice }, 'same'), {
  speech: null,
  voice: null,
})
assert.deepEqual(d.pickVoice({}, 'builtin').voice, {
  synthesiser: { type: 'builtin', voice: null },
  speed: 1,
})
assert.deepEqual(d.pickVoice({}, 'local:kokoro').voice.synthesiser, {
  type: 'local',
  voice: 'kokoro',
  speaker: 3,
})
assert.deepEqual(d.pickVoice({}, 'local:phonon').voice.synthesiser.speaker, 0)
assert.deepEqual(d.pickVoice({}, 'google').voice.synthesiser, {
  type: 'google',
  model: 'gemini-3.8-flash-tts',
  voice: 'Kore',
})
const fast = { voice: { synthesiser: { type: 'builtin', voice: 'ava' }, speed: 1.5 } }
assert.equal(d.pickVoice(fast, 'openAi').voice.speed, 1.5, 'the speed stays')
assert.equal(d.pickVoice(fast, 'builtin').voice.synthesiser.voice, 'ava', 'same pick, same voice')

assert.deepEqual(d.pickBuiltinVoice(fast, 'daniel').voice, {
  synthesiser: { type: 'builtin', voice: 'daniel' },
  speed: 1.5,
})
assert.equal(d.pickBuiltinVoice(fast, null).voice.synthesiser.voice, null)
assert.equal(d.pickSpeed(fast, 0.8).voice.speed, 0.8)
assert.deepEqual(d.pickSpeed({}, 0.8), { speech: null, voice: null })

// ── Smaller parts ────────────────────────────────────────────────

assert.equal(d.reasonHint({ available: false, reason: 'needs macOS 26' }), 'Needs macOS 26.')
assert.equal(d.reasonHint({ available: false, reason: 'Needs macOS 26.' }), 'Needs macOS 26.')
assert.equal(d.reasonHint({ available: true, reason: 'ignored' }), null)
assert.equal(d.reasonHint({ available: false }), null)

assert.equal(d.worthShowing(null, 'speech'), false)
assert.equal(d.worthShowing(view(), 'speech'), true)
assert.equal(d.worthShowing(view({ ownSpeech: false }), 'speech'), false, 'nothing to say')
assert.equal(d.worthShowing(view({ ownSpeech: false, remote: true }), 'voice'), true)
assert.equal(d.worthShowing(view({ ownSpeech: false, choice: compatible }), 'speech'), true)
assert.equal(d.worthShowing(view({ ownSpeech: false, choice: compatible }), 'voice'), false)

assert.deepEqual(
  d
    .voicesByLanguage([
      { id: 'a', language: 'English (US)' },
      { id: 'b', language: 'English (UK)' },
      { id: 'c', language: 'English (US)' },
    ])
    .map((g) => [g.language, g.voices.map((v) => v.id)]),
  [
    ['English (US)', ['a', 'c']],
    ['English (UK)', ['b']],
  ],
)

await close()
console.log('device-speech: all checks passed')
