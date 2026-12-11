// The AI providers the setup wizard offers in one click, and what each one
// fills: every model slot it can serve, from one key. See
// docs/plans/onboarding.md ("AI providers").
//
// Model names are never hard-coded where the provider has a list: the wizard
// reads each provider's own list (`list_models`) and `pick` chooses from it
// with a preference rule -- the names this file knows by heart come first
// when the list has them, a pattern for the size of work comes next, and the
// list's first name last. The known names are only a head start and the
// fallback for a list that could not be read; a name missing from a list is
// never forced into it.
//
// Pure functions throughout: the step (`AiStep.svelte`) does the asking and
// the saving.
//
// OWNED BY AGENT UB. CONTRACT: the exported names and types of the skeleton
// are fixed; what is added below them is UB's own.

import {
  decisionEndpointOf,
  endpointOf,
  imageEndpointOf,
  speechEndpointOf,
  voiceEndpointOf,
} from './accounts'
import { GOOGLE_IMAGE_MODELS, OPENAI_IMAGE_MODELS } from './types'
import type {
  DecisionConfig,
  LLMConfig,
  MachineInfo,
  ModelChoice,
  ModelKind,
  ModelSettings,
} from './types'

/** The presets, in the order the wizard shows them. */
export type ProviderId = 'openai' | 'google' | 'anthropic' | 'openrouter' | 'local' | 'custom'

/** One slot of `ModelSettings` a preset can fill. */
export type SlotId = 'large' | 'medium' | 'small' | 'decision' | 'speech' | 'voice' | 'image'

export interface ProviderPreset {
  id: ProviderId
  label: string
  /** One line under the label. */
  blurb: string
  /** Where its key is made; null when none is needed. */
  keyUrl: string | null
  /** Whether one key is asked for. */
  needsKey: boolean
  /** The slots this provider can fill itself; the rest need another provider or this computer. */
  serves: SlotId[]
}

/** Every slot, in the order the review lists them. */
export const SLOTS: { id: SlotId; label: string }[] = [
  { id: 'large', label: 'Large' },
  { id: 'medium', label: 'Medium' },
  { id: 'small', label: 'Small' },
  { id: 'decision', label: 'Decision' },
  { id: 'speech', label: 'Speech to text' },
  { id: 'voice', label: 'Voice' },
  { id: 'image', label: 'Pictures' },
]

const ALL_SLOTS: SlotId[] = ['large', 'medium', 'small', 'decision', 'speech', 'voice', 'image']

export const PROVIDERS: ProviderPreset[] = [
  {
    id: 'openai',
    label: 'OpenAI',
    blurb: 'One key for everything: chat, mail sorting, listening, a voice and pictures.',
    keyUrl: 'https://platform.openai.com/api-keys',
    needsKey: true,
    serves: ALL_SLOTS,
  },
  {
    id: 'google',
    label: 'Google',
    blurb: 'Gemini for chat, mail sorting, listening, a voice and pictures, from one key.',
    keyUrl: 'https://aistudio.google.com/apikey',
    needsKey: true,
    serves: ALL_SLOTS,
  },
  {
    id: 'anthropic',
    label: 'Anthropic',
    blurb:
      'Claude for chat and mail sorting. It cannot listen, speak or draw: those come from elsewhere.',
    keyUrl: 'https://console.anthropic.com/settings/keys',
    needsKey: true,
    serves: ['large', 'medium', 'small', 'decision'],
  },
  {
    id: 'openrouter',
    label: 'OpenRouter',
    blurb: 'One key for many makers: pick any model, from any of them, for each job.',
    keyUrl: 'https://openrouter.ai/keys',
    needsKey: true,
    serves: ALL_SLOTS,
  },
  {
    id: 'local',
    label: 'Local',
    blurb: 'Everything on this computer, nothing sent anywhere. Chat through Ollama.',
    keyUrl: null,
    needsKey: false,
    serves: ALL_SLOTS,
  },
  {
    id: 'custom',
    label: 'Custom',
    blurb: 'Your own addresses and keys, slot by slot: any server that speaks the OpenAI API.',
    keyUrl: null,
    needsKey: false,
    serves: [],
  },
]

// ── Addresses ────────────────────────────────────────────────────────────

/** Where Google's language models are: its OpenAI-compatible chat address. */
export const GOOGLE_CHAT_URL = 'https://generativelanguage.googleapis.com/v1beta/openai'
/** Where every other Google slot is -- `speech::GOOGLE_ENDPOINT`. */
export const GOOGLE_API_URL = 'https://generativelanguage.googleapis.com/v1beta'
export const ANTHROPIC_URL = 'https://api.anthropic.com/v1'
export const OPENROUTER_URL = 'https://openrouter.ai/api/v1'
export const OPENROUTER_DECISIONS_URL = 'https://openrouter.ai/api/alpha/decisions'
export const OLLAMA_URL = 'http://localhost:11434/v1'

/** The language models' address for a preset: `null` is OpenAI's own. */
export function chatUrlOf(preset: ProviderId): string | null {
  switch (preset) {
    case 'google':
      return GOOGLE_CHAT_URL
    case 'anthropic':
      return ANTHROPIC_URL
    case 'openrouter':
      return OPENROUTER_URL
    case 'local':
      return OLLAMA_URL
    default:
      return null
  }
}

/** The address a key is checked against, and the kind of list read there,
 *  for each slot a preset serves -- what `list_models` is asked. */
export function listEndpointOf(preset: ProviderId, kind: ModelKind): string | null {
  switch (preset) {
    case 'openai':
      return 'https://api.openai.com/v1'
    case 'google':
      return kind === 'chat' ? GOOGLE_CHAT_URL : GOOGLE_API_URL
    case 'anthropic':
      return ANTHROPIC_URL
    case 'openrouter':
      return kind === 'decision' ? OPENROUTER_DECISIONS_URL : OPENROUTER_URL
    case 'local':
      return kind === 'chat' ? OLLAMA_URL : null
    case 'custom':
      return null
  }
}

/** The kind of list each slot is chosen from. Decision at Anthropic is a
 *  language model, so its list is the chat one. */
export function kindOfSlot(slot: SlotId): ModelKind {
  switch (slot) {
    case 'decision':
      return 'decision'
    case 'speech':
      return 'transcription'
    case 'voice':
      return 'speech'
    case 'image':
      return 'image'
    default:
      return 'chat'
  }
}

/** The kinds of list a preset's slots are chosen from, each once. */
export function kindsServed(preset: ProviderId, slots?: SlotId[]): ModelKind[] {
  const serves = slots ?? PROVIDERS.find((p) => p.id === preset)?.serves ?? []
  const kinds = serves.map((s) =>
    preset === 'anthropic' && s === 'decision' ? 'chat' : kindOfSlot(s),
  )
  return [...new Set(kinds)]
}

// ── Choosing from a list ─────────────────────────────────────────────────

/** What each tier's name looks like when no known name is in the list. */
const TIER_PATTERN: Record<'large' | 'medium' | 'small', RegExp> = {
  large: /opus|astra|hydrogen|\bpro\b|large|max|ultra/i,
  medium: /sonnet|sol\b|carbon|medium|plus/i,
  small: /haiku|luna|neon|nano|mini|flash|small|lite/i,
}

/** The names known to suit each tier at each provider, best first. */
const KNOWN_CHAT: Partial<Record<ProviderId, Record<'large' | 'medium' | 'small', string[]>>> = {
  openai: {
    large: ['gpt-6.2-astra'],
    medium: ['gpt-6.2-sol'],
    small: ['gpt-6-luna'],
  },
  google: {
    large: ['gemini-4-hydrogen'],
    medium: ['gemini-4-carbon'],
    small: ['gemini-4-neon'],
  },
  anthropic: {
    large: ['claude-opus-5-5'],
    medium: ['claude-sonnet-5-5'],
    small: ['claude-haiku-5-5'],
  },
  openrouter: {
    large: ['anthropic/claude-opus-5.5', 'openai/gpt-6.2-astra'],
    medium: ['anthropic/claude-sonnet-5.5', 'openai/gpt-6.2-sol'],
    small: ['anthropic/claude-haiku-5.5', 'openai/gpt-6-luna'],
  },
}

/**
 * The best name in `list`: the first of `known` the list has; else, for a
 * list that exists, the first whose id fits `pattern`; else the list's first.
 * With no list at all (it could not be read) the first of `known`, so a
 * preset still fills in something the person can see and change. `null` when
 * there is nothing to go on.
 */
export function pick(
  list: ModelChoice[] | undefined,
  known: string[],
  pattern?: RegExp,
): string | null {
  const ids = (list ?? []).map((m) => m.id)
  if (ids.length === 0) return known[0] ?? null
  for (const name of known) if (ids.includes(name)) return name
  if (pattern) {
    const fit = ids.find((id) => pattern.test(id))
    if (fit) return fit
  }
  return ids[0] ?? null
}

/** The best chat name for `tier` at `preset`, from the chat list. */
export function bestChat(
  preset: ProviderId,
  tier: 'large' | 'medium' | 'small',
  list: ModelChoice[] | undefined,
): string | null {
  return pick(list, KNOWN_CHAT[preset]?.[tier] ?? [], TIER_PATTERN[tier])
}

// ── Building the settings ────────────────────────────────────────────────

/** A language model at `baseUrl`, with the defaults a card switched on starts as. */
function chatConfig(
  tier: 'large' | 'medium' | 'small',
  baseUrl: string | null,
  model: string,
  preset: ProviderId,
): LLMConfig {
  return {
    provider: 'openAi',
    baseUrl,
    model,
    // Anthropic refuses a temperature below 1 on its newer models, so Small
    // sends none there; elsewhere it is the quick-ask card's own default.
    temperature: tier === 'small' && preset !== 'anthropic' ? 0 : null,
    maxTokens: tier === 'small' ? 1024 : null,
    reasoningEffort: null,
  }
}

/** The voice and its speed -- 1 is the voice's own pace. */
function voiceOf(
  synthesiser: NonNullable<ModelSettings['voice']>['synthesiser'],
): ModelSettings['voice'] {
  return { synthesiser, speed: 1 }
}

/** The first of `wanted` that `voices` offers, else the first it offers, else `wanted[0]`. */
function pickVoice(voices: string[] | undefined, wanted: string[]): string {
  const have = voices ?? []
  return wanted.find((w) => have.includes(w)) ?? have[0] ?? wanted[0] ?? ''
}

/**
 * What `slot` is at `preset`, from `lists`; `undefined` when the preset
 * cannot serve it, `null` when it can in principle but there is nothing to
 * name (a list that came back empty with no known name to fall back on).
 * `settings` supplies the Small model for an Anthropic decision.
 */
function slotAt(
  preset: ProviderId,
  slot: SlotId,
  lists: Partial<Record<ModelKind, ModelChoice[]>>,
  _settings: ModelSettings,
): ModelSettings[SlotId] | undefined {
  const chatUrl = chatUrlOf(preset)
  switch (slot) {
    case 'large':
    case 'medium':
    case 'small': {
      if (preset === 'custom') return undefined
      const model = bestChat(preset, slot, lists.chat)
      return model ? chatConfig(slot, chatUrl, model, preset) : null
    }
    case 'decision': {
      switch (preset) {
        case 'openai': {
          const model = pick(lists.decision, ['gpt-6-luna']) ?? 'gpt-6-luna'
          return { api: 'openAi', url: null, model } satisfies DecisionConfig
        }
        case 'google': {
          const model = pick(lists.decision, ['gemini-decision-1']) ?? 'gemini-decision-1'
          return { api: 'google', url: null, model } satisfies DecisionConfig
        }
        case 'anthropic': {
          // No decision API of its own: its cheapest language model answers.
          const model = bestChat('anthropic', 'small', lists.chat)
          return model ? ({ api: 'llm', url: ANTHROPIC_URL, model } satisfies DecisionConfig) : null
        }
        case 'openrouter': {
          const model = pick(lists.decision, ['~typesafe/jev-latest']) ?? '~typesafe/jev-latest'
          return { api: 'typeSafe', url: OPENROUTER_DECISIONS_URL, model } satisfies DecisionConfig
        }
        default:
          return undefined
      }
    }
    case 'speech': {
      switch (preset) {
        case 'openai': {
          const model = pick(
            lists.transcription,
            ['gpt-4o-transcribe-diarize', 'gpt-4o-transcribe'],
            /transcribe|whisper/i,
          )
          return model ? { transcriber: { type: 'openAi', model }, language: null } : null
        }
        case 'google': {
          const model = pick(lists.transcription, ['gemini-2.5-flash'], /transcribe|flash/i)
          return model ? { transcriber: { type: 'google', model }, language: null } : null
        }
        case 'openrouter': {
          const model = pick(lists.transcription, [], /transcribe|whisper/i)
          return model
            ? {
                transcriber: { type: 'compatible', baseUrl: OPENROUTER_URL, model },
                language: null,
              }
            : null
        }
        default:
          return undefined
      }
    }
    case 'voice': {
      switch (preset) {
        case 'openai': {
          const model = pick(lists.speech, ['gpt-4o-mini-tts'], /tts|speech/i)
          if (!model) return null
          const voices = lists.speech?.find((m) => m.id === model)?.voices
          return voiceOf({ type: 'openAi', model, voice: pickVoice(voices, ['alloy']) })
        }
        case 'google': {
          const model = pick(lists.speech, ['gemini-3.8-flash-tts'], /tts/i)
          if (!model) return null
          const voices = lists.speech?.find((m) => m.id === model)?.voices
          return voiceOf({ type: 'google', model, voice: pickVoice(voices, ['Kore']) })
        }
        case 'openrouter': {
          const model = pick(lists.speech, [], /tts|speech/i)
          if (!model) return null
          const voices = lists.speech?.find((m) => m.id === model)?.voices
          return voiceOf({
            type: 'compatible',
            baseUrl: OPENROUTER_URL,
            model,
            voice: pickVoice(voices, ['alloy']),
          })
        }
        default:
          return undefined
      }
    }
    case 'image': {
      switch (preset) {
        case 'openai': {
          const model = pick(lists.image, [OPENAI_IMAGE_MODELS[0]], /image/i)
          return model ? { generator: { type: 'openAi', model } } : null
        }
        case 'google': {
          const model = pick(lists.image, [GOOGLE_IMAGE_MODELS[0]], /image|banana/i)
          return model ? { generator: { type: 'google', model } } : null
        }
        case 'openrouter': {
          const model = pick(lists.image, [])
          return model
            ? { generator: { type: 'compatible', baseUrl: OPENROUTER_URL, model } }
            : null
        }
        default:
          return undefined
      }
    }
  }
}

/** `base` with `slot` set to `value`. Medium is never null: it keeps what it had. */
function withSlot(base: ModelSettings, slot: SlotId, value: ModelSettings[SlotId]): ModelSettings {
  if (slot === 'medium') {
    return value ? { ...base, medium: value as LLMConfig } : base
  }
  return { ...base, [slot]: value ?? null }
}

/**
 * The settings `preset` makes of `base`: every slot it serves filled with the
 * best of `lists` (each slot's provider list, read with `listModels`),
 * falling back to the preset's own defaults when a list is missing. Slots it
 * does not serve are left as they are in `base`.
 *
 * `local` fills only the language models here (Ollama's own list): what runs
 * on this computer depends on what the machine has, which `withLocal` asks.
 */
export function applyPreset(
  base: ModelSettings,
  preset: ProviderId,
  lists: Partial<Record<ModelKind, ModelChoice[]>>,
): ModelSettings {
  const serves = PROVIDERS.find((p) => p.id === preset)?.serves ?? []
  let next = base
  for (const slot of serves) {
    if (preset === 'local' && !['large', 'medium', 'small'].includes(slot)) continue
    const value =
      preset === 'local' ? localChat(slot, lists.chat) : slotAt(preset, slot, lists, next)
    if (value === undefined) continue
    next = withSlot(next, slot, value)
  }
  return next
}

/** Ollama's models are the person's own: the first one answers every tier,
 *  Large left to share it (none is better than a guess at which is big). */
function localChat(
  slot: SlotId,
  list: ModelChoice[] | undefined,
): ModelSettings[SlotId] | undefined {
  if (slot !== 'large' && slot !== 'medium' && slot !== 'small') return undefined
  const model = (list ?? [])[0]?.id
  if (!model) return null
  // Large shares Medium's model rather than being a separate one.
  if (slot === 'large') return null
  return chatConfig(slot, OLLAMA_URL, model, 'local')
}

/** `base` with `slot` filled from another provider: the wizard's "another key". */
export function fillSlot(
  base: ModelSettings,
  slot: SlotId,
  preset: ProviderId,
  lists: Partial<Record<ModelKind, ModelChoice[]>>,
): ModelSettings {
  const value = slotAt(preset, slot, lists, base)
  return value === undefined ? base : withSlot(base, slot, value)
}

/** `base` with every slot but Medium emptied: what a preset starts from, so
 *  nothing is left pointing at a provider that was not chosen. */
export function blankSettings(base: ModelSettings): ModelSettings {
  return {
    ...base,
    large: null,
    small: null,
    decision: null,
    speech: null,
    voice: null,
    image: null,
  }
}

// ── This computer ────────────────────────────────────────────────────────

const GIB = 1024 ** 3
/** Under this much memory the smaller decision model is the one that fits. */
export const LITE_BELOW_BYTES = 8 * GIB
/** The picture model wants this much free on a graphics card. */
export const IMAGE_GPU_BYTES = 6 * GIB

/** What this copy of Jatayu can run itself -- `ModelSettingsView.local*`. */
export interface LocalCaps {
  decisions: boolean
  speech: boolean
  voice: boolean
}

/** Whether `slot` can be filled by a model on this computer. */
export function canRunLocal(slot: SlotId, caps: LocalCaps, machine: MachineInfo | null): boolean {
  switch (slot) {
    case 'decision':
      return caps.decisions
    case 'speech':
      return caps.speech
    case 'voice':
      return caps.voice
    case 'image':
      return (machine?.gpus ?? []).some((g) => g.freeBytes >= IMAGE_GPU_BYTES)
    default:
      return false
  }
}

/** `base` with `slot` run on this computer; unchanged when it cannot be. */
export function withLocal(
  base: ModelSettings,
  slot: SlotId,
  caps: LocalCaps,
  machine: MachineInfo | null,
): ModelSettings {
  if (!canRunLocal(slot, caps, machine)) return base
  switch (slot) {
    case 'decision': {
      const small = machine?.memoryBytes != null && machine.memoryBytes < LITE_BELOW_BYTES
      return { ...base, decision: { api: 'local', url: null, model: small ? 'd3Lite' : 'd3Nano' } }
    }
    case 'speech':
      return {
        ...base,
        speech: { transcriber: { type: 'local', model: 'parakeetV3' }, language: null },
      }
    case 'voice':
      // Kokoro's default speaker is 3: `LOCAL_VOICES` in ModelsPanel.
      return { ...base, voice: voiceOf({ type: 'local', voice: 'kokoro', speaker: 3 }) }
    case 'image':
      return { ...base, image: { generator: { type: 'local', model: 'flux2KleinQ4' } } }
    default:
      return base
  }
}

/** Which downloads the local models in `settings` need, as the models store
 *  names them. The speech kit and the picture engine come with theirs. */
export function localDownloads(
  settings: ModelSettings,
): { kind: 'decision' | 'speech' | 'voice' | 'image'; id: string }[] {
  const out: { kind: 'decision' | 'speech' | 'voice' | 'image'; id: string }[] = []
  if (settings.decision?.api === 'local')
    out.push({ kind: 'decision', id: settings.decision.model })
  const t = settings.speech?.transcriber
  if (t?.type === 'local') {
    out.push({ kind: 'speech', id: 'speechKit' }, { kind: 'speech', id: t.model })
  }
  const v = settings.voice?.synthesiser
  if (v?.type === 'local') out.push({ kind: 'voice', id: v.voice })
  const g = settings.image?.generator
  if (g?.type === 'local') {
    out.push({ kind: 'image', id: 'sdCli' }, { kind: 'image', id: g.model })
  }
  return out
}

// ── Reading and editing one slot (the review) ────────────────────────────

/** Where a slot's requests go -- what its key is filed under; `null` for a
 *  slot that is off or on this computer. */
export function slotEndpoint(settings: ModelSettings, slot: SlotId): string | null {
  switch (slot) {
    case 'large':
    case 'medium':
    case 'small': {
      const c = settings[slot]
      return c ? endpointOf(c.baseUrl) : null
    }
    case 'decision':
      return settings.decision ? decisionEndpointOf(settings.decision) : null
    case 'speech':
      return settings.speech ? speechEndpointOf(settings.speech.transcriber) : null
    case 'voice':
      return settings.voice ? voiceEndpointOf(settings.voice.synthesiser) : null
    case 'image':
      return settings.image ? imageEndpointOf(settings.image.generator) : null
  }
}

/** The model a slot names, or `null` when it is off. */
export function slotModel(settings: ModelSettings, slot: SlotId): string | null {
  switch (slot) {
    case 'large':
    case 'medium':
    case 'small':
      return settings[slot]?.model ?? null
    case 'decision':
      return settings.decision?.model ?? null
    case 'speech':
      return settings.speech?.transcriber.type === 'builtin'
        ? null
        : (settings.speech?.transcriber.model ?? null)
    case 'voice': {
      const s = settings.voice?.synthesiser
      if (!s) return null
      if (s.type === 'builtin') return null
      return s.type === 'local' ? s.voice : s.model
    }
    case 'image':
      return settings.image?.generator.model ?? null
  }
}

/** `settings` with the model `slot` names changed; a slot that is off stays off. */
export function withSlotModel(settings: ModelSettings, slot: SlotId, model: string): ModelSettings {
  const next = structuredClone(settings)
  switch (slot) {
    case 'large':
    case 'medium':
    case 'small': {
      const c = next[slot]
      if (c) c.model = model
      break
    }
    case 'decision':
      if (next.decision) next.decision.model = model
      break
    case 'speech':
      if (next.speech && next.speech.transcriber.type !== 'builtin')
        next.speech.transcriber.model = model
      break
    case 'voice': {
      const s = next.voice?.synthesiser
      if (s && s.type !== 'local' && s.type !== 'builtin') {
        s.model = model
      }
      break
    }
    case 'image':
      if (next.image) next.image.generator.model = model
      break
  }
  return next
}

/** Whether decisions are answered by a language model rather than a decision API. */
export function decisionIsLlm(settings: ModelSettings): boolean {
  return settings.decision?.api === 'llm'
}

/**
 * `settings` with the decision slot answered by the Small language model
 * (`on`), or by `fallback` -- the preset's own decision API -- when switched
 * back. The Small tier's address and model are used, or Medium's when Small
 * is off, so the key already there serves it.
 */
export function withDecisionLlm(
  settings: ModelSettings,
  on: boolean,
  fallback: DecisionConfig | null,
): ModelSettings {
  if (!on) return { ...settings, decision: fallback }
  const tier = settings.small ?? settings.medium
  return {
    ...settings,
    decision: { api: 'llm', url: endpointOf(tier.baseUrl), model: tier.model },
  }
}

/** What to call where a slot is, in the review: the provider by address. */
export function providerOfEndpoint(endpoint: string | null): string {
  if (endpoint == null) return 'This computer'
  if (endpoint.startsWith('https://api.openai.com')) return 'OpenAI'
  if (endpoint.startsWith('https://generativelanguage.googleapis.com')) return 'Google'
  if (endpoint.startsWith('https://api.anthropic.com')) return 'Anthropic'
  if (endpoint.startsWith('https://openrouter.ai')) return 'OpenRouter'
  if (endpoint.includes('typesafe.ai')) return 'TypeSafe'
  if (endpoint.includes('localhost:11434')) return 'Ollama'
  try {
    return new URL(endpoint).hostname
  } catch {
    return endpoint
  }
}

/** Whether a failure from `list_models` means the key was refused, rather
 *  than the provider being unreachable. */
export function keyRefused(message: string): boolean {
  return /forbidden|unauthori[sz]ed|\b40[13]\b|invalid[^.]*key|key[^.]*(refused|rejected|invalid|incorrect)/i.test(
    message,
  )
}
