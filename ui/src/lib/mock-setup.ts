// The mock backend's setting up: `jatayu_service::domains::setup` and the
// shell's `find_servers`, standing in for the wizard's record, the interview's
// draft, the models a provider lists and what this machine has. The Rust is
// the authority; this is enough to walk the wizard in a browser.
//
// `?fresh` in the address starts the mock with no vault, so the first-run
// screen shows and the wizard follows the vault it makes; `?resume` starts
// with an unfinished record, as a vault left mid-wizard has. Otherwise the
// record is null, as an old vault's is.

import { VaultError } from './types'
import type {
  FoundServer,
  InterviewAnswers,
  InterviewDraft,
  MachineInfo,
  ModelChoice,
  ModelKind,
  SetupProgress,
} from './types'

export const MOCK_SETUP_COMMANDS: ReadonlySet<string> = new Set([
  'setup_progress',
  'save_setup_progress',
  'draft_interview',
  'list_models',
  'machine_info',
])

export const MOCK_SETUP_SHELL_COMMANDS: ReadonlySet<string> = new Set(['find_servers'])

const query = typeof location !== 'undefined' ? new URLSearchParams(location.search) : null
const fresh = query?.has('fresh') ?? false

/** Whether the mock starts with no vault at all. */
export function mockFreshVault(): boolean {
  return fresh
}

let progress: SetupProgress | null = query?.has('resume')
  ? {
      done: [],
      skipped: [],
      finished: false,
      dismissed: false,
      audience: 'justMe',
      devices: true,
      appsOff: [],
    }
  : null

/** The mock's record, for `mock.ts` and tests. */
export function mockSetupProgress(): SetupProgress | null {
  return progress
}

const LISTS: Record<ModelKind, ModelChoice[]> = {
  chat: [
    { id: 'gpt-6.2-astra', name: 'GPT-6.2 Astra' },
    { id: 'gpt-6.2-sol', name: 'GPT-6.2 Sol' },
    { id: 'gpt-6-luna', name: 'GPT-6 Luna' },
    { id: 'claude-opus-5-5', name: 'Claude Opus 5.5' },
    { id: 'claude-sonnet-5-5', name: 'Claude Sonnet 5.5' },
    { id: 'claude-haiku-5-5', name: 'Claude Haiku 5.5' },
    { id: 'gemini-4-hydrogen', name: 'Gemini 4 Hydrogen' },
    { id: 'gemini-4-carbon', name: 'Gemini 4 Carbon' },
    { id: 'gemini-4-neon', name: 'Gemini 4 Neon' },
  ],
  decision: [
    { id: 'gemini-decision-1', name: 'Gemini Decision 1' },
    { id: 'gpt-6-luna', name: 'GPT-6 Luna' },
    { id: 'claude-haiku-5-5', name: 'Claude Haiku 5.5' },
  ],
  transcription: [
    { id: 'gpt-transcribe', name: 'GPT Transcribe' },
    { id: 'gemini-3.5-transcribe', name: 'Gemini 3.5 Transcribe' },
  ],
  speech: [
    {
      id: 'gemini-3.8-flash-tts',
      name: 'Gemini 3.8 Flash TTS',
      voices: ['Kore', 'Puck', 'Zephyr'],
    },
    { id: 'gpt-4o-mini-tts', name: 'GPT-4o mini TTS', voices: ['alloy', 'verse'] },
  ],
  image: [
    { id: 'gemini-nano-banana-2.1', name: 'Nano Banana 2.1' },
    { id: 'gpt-image-2.6-flare', name: 'GPT Image 2.6 Flare' },
  ],
}

/**
 * What the provider at `endpoint` would list: each maker's own ids, so a mock
 * run picks Gemini for Google and Claude for Anthropic as the real lists do.
 */
function listFor(kind: ModelKind, endpoint: string): ModelChoice[] {
  const all = LISTS[kind] ?? []
  const maker = (id: string) =>
    endpoint.includes('googleapis')
      ? id.startsWith('gemini')
      : endpoint.includes('anthropic')
        ? id.startsWith('claude')
        : endpoint.includes('openai.com')
          ? !id.startsWith('gemini') && !id.startsWith('claude')
          : true
  if (endpoint.includes('openrouter')) {
    const vendor = (id: string) =>
      id.startsWith('gemini') ? 'google' : id.startsWith('claude') ? 'anthropic' : 'openai'
    return all.map((m) => ({ ...m, id: `${vendor(m.id)}/${m.id}` }))
  }
  if (endpoint.includes('localhost'))
    return kind === 'chat' ? [{ id: 'qwen3:32b', name: 'qwen3:32b' }] : []
  return all.filter((m) => maker(m.id))
}

function draftOf(answers: InterviewAnswers): InterviewDraft {
  const name = answers.callMe.trim()
  const lines = [
    name ? `Call me ${name}.` : '',
    answers.tone.includes('brief') ? 'Keep it short.' : '',
    answers.tone.includes('warm') ? 'Be warm.' : '',
    answers.dislikes.trim() ? `Never: ${answers.dislikes.trim()}` : '',
  ].filter(Boolean)
  return {
    soul: lines.join(' '),
    about: name ? `I'm ${name}.` : '',
    month: answers.priorities.split('\n')[0]?.trim() ?? '',
    goals: answers.priorities
      .split('\n')
      .map((l) => l.trim())
      .filter(Boolean)
      .slice(0, 3)
      .map((title) => ({ title, area: 'Myself' })),
    habits: answers.hobbies.slice(0, 2).map((h) => ({ name: h, perWeek: 3 })),
  }
}

export function mockSetup(cmd: string, args: Record<string, unknown>): unknown {
  switch (cmd) {
    case 'setup_progress':
      return progress
    case 'save_setup_progress':
      progress = { ...(args.progress as SetupProgress), updatedAt: new Date().toISOString() }
      return progress
    case 'draft_interview':
      return draftOf(args.answers as InterviewAnswers)
    case 'list_models': {
      const key = args.key as string | null
      if (key === 'bad') throw new VaultError('forbidden', 'the key was refused')
      return listFor(args.kind as ModelKind, String(args.endpoint))
    }
    case 'machine_info':
      return {
        memoryBytes: 32 * 1024 ** 3,
        cpus: 16,
        gpus: [{ name: 'Mock GPU', freeBytes: 7 * 1024 ** 3 }],
      } satisfies MachineInfo
    case 'find_servers':
      return [
        {
          name: 'Family server',
          host: '100.64.0.7:7397',
          via: 'tailnet',
          fingerprint: 'ab'.repeat(32),
          multiUser: true,
          locked: true,
        },
        {
          name: 'My Vault',
          host: '192.168.1.20:7397',
          via: 'lan',
          fingerprint: 'cd'.repeat(32),
          multiUser: false,
          locked: false,
        },
      ] satisfies FoundServer[]
  }
  throw new Error(`mock-setup does not answer ${cmd}`)
}
