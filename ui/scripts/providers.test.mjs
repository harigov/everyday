// Behaviour checks for the setup wizard's provider presets -- see
// `src/lib/providers.ts`: which names a preset picks from a provider's list,
// what it fills and leaves, and how this computer is sized.

import assert from 'node:assert/strict'
import { load } from './harness.mjs'

const { module: providers, close } = await load('/src/lib/providers.ts')
const {
  PROVIDERS,
  applyPreset,
  fillSlot,
  blankSettings,
  pick,
  withLocal,
  canRunLocal,
  localDownloads,
  slotEndpoint,
  slotModel,
  withSlotModel,
  withDecisionLlm,
  keyRefused,
} = providers

const ids = (...names) => names.map((id) => ({ id, name: id }))

const base = {
  large: null,
  medium: {
    provider: 'openAi',
    baseUrl: null,
    model: 'old',
    temperature: null,
    maxTokens: null,
    reasoningEffort: null,
  },
  small: null,
  decision: null,
  speech: null,
  voice: null,
  image: null,
}

assert.deepEqual(
  PROVIDERS.map((p) => p.id),
  ['openai', 'google', 'anthropic', 'openrouter', 'local', 'custom'],
  'the presets, in the order shown',
)

// ── pick ──────────────────────────────────────────────────────────────

assert.equal(pick(ids('a', 'b'), ['b']), 'b', 'a known name the list has')
assert.equal(pick(ids('a', 'x-mini'), ['zzz'], /mini/), 'x-mini', 'then the pattern')
assert.equal(pick(ids('a', 'b'), ['zzz'], /nope/), 'a', 'then the first')
assert.equal(pick([], ['known']), 'known', 'no list: the known name')
assert.equal(pick(undefined, []), null, 'nothing to go on')

// ── OpenAI ────────────────────────────────────────────────────────────

const openai = applyPreset(base, 'openai', {
  chat: ids('gpt-6-luna', 'gpt-6.2-sol', 'gpt-6.2-astra'),
  decision: ids('gpt-6-luna'),
  transcription: ids('gpt-4o-transcribe'),
  speech: [{ id: 'gpt-4o-mini-tts', name: 'tts', voices: ['verse', 'alloy'] }],
  image: ids('gpt-image-2.6-sunburst'),
})
assert.equal(openai.large.model, 'gpt-6.2-astra')
assert.equal(openai.medium.model, 'gpt-6.2-sol')
assert.equal(openai.small.model, 'gpt-6-luna')
assert.equal(openai.small.baseUrl, null, "OpenAI's own address")
assert.deepEqual(openai.decision, { api: 'openAi', url: null, model: 'gpt-6-luna' })
assert.deepEqual(openai.speech.transcriber, { type: 'openAi', model: 'gpt-4o-transcribe' })
assert.deepEqual(openai.voice.synthesiser, {
  type: 'openAi',
  model: 'gpt-4o-mini-tts',
  voice: 'alloy',
})
assert.deepEqual(openai.image.generator, { type: 'openAi', model: 'gpt-image-2.6-sunburst' })

// ── Google ────────────────────────────────────────────────────────────

const google = applyPreset(base, 'google', {
  chat: ids('gemini-4-neon', 'gemini-4-hydrogen', 'gemini-4-carbon'),
})
assert.equal(google.large.baseUrl, 'https://generativelanguage.googleapis.com/v1beta/openai')
assert.equal(google.large.model, 'gemini-4-hydrogen')
assert.equal(google.medium.model, 'gemini-4-carbon')
assert.equal(google.small.model, 'gemini-4-neon')
assert.deepEqual(google.decision, { api: 'google', url: null, model: 'gemini-decision-1' })
assert.equal(google.voice.synthesiser.type, 'google')
assert.equal(google.voice.synthesiser.voice, 'Kore')
assert.equal(google.image.generator.type, 'google', 'a missing list falls back to the known model')

// ── Anthropic: no speech, voice or pictures ───────────────────────────

const withVoice = {
  ...base,
  voice: { synthesiser: { type: 'openAi', model: 'm', voice: 'v' }, speed: 1 },
}
const anthropic = applyPreset(withVoice, 'anthropic', {
  chat: ids('claude-opus-5-5', 'claude-sonnet-5-5', 'claude-haiku-5-5'),
})
assert.equal(anthropic.small.model, 'claude-haiku-5-5')
assert.equal(anthropic.small.temperature, null, 'Anthropic refuses a low temperature')
assert.equal(anthropic.medium.reasoningEffort, null)
assert.deepEqual(anthropic.decision, {
  api: 'llm',
  url: 'https://api.anthropic.com/v1',
  model: 'claude-haiku-5-5',
})
assert.deepEqual(anthropic.voice, withVoice.voice, 'slots it does not serve are left as they were')
assert.equal(anthropic.speech, null)

// ── OpenRouter ────────────────────────────────────────────────────────

const router = applyPreset(base, 'openrouter', {
  chat: ids('anthropic/claude-sonnet-5.5', 'other/model'),
  transcription: ids('openai/whisper-3'),
  speech: [{ id: 'x/tts', name: 'tts', voices: ['aria'] }],
  image: ids('x/image'),
})
assert.equal(router.medium.model, 'anthropic/claude-sonnet-5.5')
assert.equal(router.medium.baseUrl, 'https://openrouter.ai/api/v1')
assert.deepEqual(router.decision, {
  api: 'typeSafe',
  url: 'https://openrouter.ai/api/alpha/decisions',
  model: '~typesafe/jev-latest',
})
assert.deepEqual(router.speech.transcriber, {
  type: 'compatible',
  baseUrl: 'https://openrouter.ai/api/v1',
  model: 'openai/whisper-3',
})
assert.equal(router.voice.synthesiser.voice, 'aria')
assert.equal(router.image.generator.type, 'compatible')
assert.equal(applyPreset(base, 'openrouter', {}).image, null, 'no list, no name: off')

// ── Local ─────────────────────────────────────────────────────────────

const local = applyPreset(base, 'local', { chat: ids('qwen3:32b', 'llama4') })
assert.equal(local.medium.baseUrl, 'http://localhost:11434/v1')
assert.equal(local.medium.model, 'qwen3:32b')
assert.equal(local.large, null, 'Large shares Medium')
assert.equal(local.decision, null, 'the rest is the machine, not the list')

const caps = { decisions: true, speech: true, voice: true }
const big = {
  memoryBytes: 32 * 1024 ** 3,
  cpus: 8,
  gpus: [{ name: 'g', freeBytes: 7 * 1024 ** 3 }],
}
const small = {
  memoryBytes: 4 * 1024 ** 3,
  cpus: 4,
  gpus: [{ name: 'g', freeBytes: 2 * 1024 ** 3 }],
}
assert.equal(withLocal(base, 'decision', caps, big).decision.model, 'd3Nano')
assert.equal(withLocal(base, 'decision', caps, small).decision.model, 'd3Lite', 'under 8 GB')
assert.equal(withLocal(base, 'image', caps, big).image.generator.model, 'flux2KleinQ4')
assert.equal(withLocal(base, 'image', caps, small).image, null, 'a small card: pictures stay off')
assert.equal(canRunLocal('speech', { ...caps, speech: false }, big), false)
const everything = ['decision', 'speech', 'voice', 'image'].reduce(
  (s, slot) => withLocal(s, slot, caps, big),
  base,
)
assert.deepEqual(
  localDownloads(everything).map((d) => d.id),
  ['d3Nano', 'speechKit', 'parakeetV3', 'kokoro', 'sdCli', 'flux2KleinQ4'],
)

// ── Filling a gap from another provider ───────────────────────────────

const filled = fillSlot(anthropic, 'speech', 'google', {})
assert.deepEqual(filled.speech.transcriber, { type: 'google', model: 'gemini-2.5-flash' })
assert.equal(filled.medium.model, 'claude-sonnet-5-5', 'only the one slot')
assert.equal(
  fillSlot(anthropic, 'speech', 'anthropic', {}),
  anthropic,
  'a provider that cannot serve it',
)

// ── The review ────────────────────────────────────────────────────────

assert.equal(
  slotEndpoint(google, 'medium'),
  'https://generativelanguage.googleapis.com/v1beta/openai',
)
assert.equal(slotEndpoint(google, 'voice'), 'https://generativelanguage.googleapis.com/v1beta')
assert.equal(slotEndpoint(everything, 'speech'), null, 'on this computer: no key')
assert.equal(slotModel(openai, 'voice'), 'gpt-4o-mini-tts')
assert.equal(withSlotModel(openai, 'small', 'x').small.model, 'x')
assert.equal(openai.small.model, 'gpt-6-luna', 'the original is untouched')
assert.equal(withSlotModel(base, 'image', 'x').image, null, 'a slot that is off stays off')

const viaLlm = withDecisionLlm(openai, true, openai.decision)
assert.deepEqual(viaLlm.decision, {
  api: 'llm',
  url: 'https://api.openai.com/v1',
  model: 'gpt-6-luna',
})
assert.deepEqual(withDecisionLlm(viaLlm, false, openai.decision).decision, openai.decision)
assert.equal(blankSettings(openai).small, null)
assert.equal(blankSettings(openai).medium, openai.medium)

assert.equal(keyRefused('forbidden: the key was refused'), true)
assert.equal(keyRefused('error 401 from the provider'), true)
assert.equal(keyRefused('connection refused'), false, 'unreachable is not a refused key')

await close()
console.log('providers: all checks passed')
