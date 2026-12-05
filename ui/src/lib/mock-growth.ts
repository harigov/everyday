// The mock backend's feedback: `jatayu_service::domains::growth`, standing in
// for what the person is working on, a few notes and what came of them, the
// week's theme and the month's review. The Rust is the authority
// (`jatayu_core::agent::growth`); this is enough to drive About you, the Home
// card and the hints in a browser. How often and where follow the mock's own
// agent settings, handed in by `mock.ts`, so the two cannot disagree.

import type {
  GrowthFocus,
  GrowthNote,
  GrowthResponse,
  GrowthSettings,
  GrowthView,
  TalkStats,
  WritingReview,
} from './types'

export const MOCK_GROWTH_COMMANDS: ReadonlySet<string> = new Set([
  'growth',
  'respond_growth_note',
  'save_growth_focus',
  'talk_stats',
])

/** The mock meeting note `talk_stats` answers for; any other has no transcript. */
export const MOCK_TALK_NOTE = 'n-meeting-done'

function dayIso(offset = 0): string {
  const d = new Date()
  d.setDate(d.getDate() + offset)
  const p = (n: number) => String(n).padStart(2, '0')
  return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())}`
}

function at(offset: number, hour: number): string {
  const d = new Date()
  d.setDate(d.getDate() + offset)
  d.setHours(hour, 0, 0, 0)
  return d.toISOString()
}

const DEFAULT_SETTINGS: GrowthSettings = {
  cadence: 'daily',
  sources: {
    mail: true,
    meetings: true,
    reading: true,
    people: true,
    habits: true,
    time: true,
    journal: false,
    health: false,
    writing: true,
    planning: true,
    followThrough: true,
    focus: true,
  },
}

let focus: GrowthFocus[] = [
  { id: 'f-1', text: 'Be more concise in mail', setOn: dayIso(-20) },
  { id: 'f-2', text: 'Listen more in one-to-ones', setOn: dayIso(-20) },
]

let notes: GrowthNote[] = [
  {
    id: 'g-3',
    at: at(0, 4),
    day: dayIso(0),
    source: 'meetings',
    theme: 'ask before telling',
    observation:
      'In your last two one-to-ones with Petra you spoke for about 70% of the time and asked two questions in all.',
    suggestion: 'In today’s 2pm with her, ask two open questions before you share your view.',
    about: { type: 'person', email: 'petra@example.com', name: 'Petra Raman' },
    focus: 'f-2',
    checkDays: 7,
    status: 'offered',
  },
  {
    id: 'g-2',
    at: at(-8, 4),
    day: dayIso(-8),
    source: 'mail',
    theme: 'concise replies',
    observation:
      'Your last five replies to Sam ran about three times longer than his messages, most of it background he already had.',
    suggestion: 'Try three lines in your next reply to Sam: the answer, the ask, the date.',
    about: { type: 'person', email: 'sam@example.com', name: 'Sam Lee' },
    focus: 'f-1',
    sendCheck: 'The answer is in the first two lines',
    checkOn: dayIso(-1),
    checkDays: 7,
    status: 'trying',
    answeredAt: at(-8, 9),
  },
  {
    id: 'g-4',
    at: at(-3, 4),
    day: dayIso(-3),
    source: 'meetings',
    theme: 'decisions with owners',
    observation: 'The design sync ended with two decisions and no one named to carry either.',
    suggestion: 'Before the next one ends, say who owns each decision and by when.',
    about: { type: 'meeting', noteId: 'n-meeting-done', title: 'Design sync' },
    checkOn: dayIso(4),
    checkDays: 7,
    status: 'trying',
    answeredAt: at(-3, 9),
  },
  {
    id: 'g-1',
    at: at(-15, 4),
    day: dayIso(-15),
    source: 'reading',
    theme: 'pre-mortems',
    observation:
      'The podcast you finished on Tuesday walked through pre-mortems, and the beta launch is three weeks out.',
    suggestion: 'Spend ten minutes listing how the beta could fail before Thursday’s review.',
    about: { type: 'story', key: 'episode:pre-mortem', title: 'The pre-mortem' },
    checkDays: 7,
    status: 'helped',
    answeredAt: at(-14, 9),
    outcome: 'You ran one with the team on Thursday; two of its risks are now tasks.',
    settledAt: at(-7, 4),
  },
]

// A night's read of how they write: two patterns and the promises found.
const WRITING: WritingReview = {
  day: dayIso(0),
  at: at(0, 4),
  from: dayIso(-7),
  to: dayIso(-1),
  samples: { mail: 23, meetings: 4, chat: 11 },
  patterns: [
    {
      kind: 'structure',
      pattern: 'The ask comes in the last paragraph, after the background.',
      count: 9,
      of: 23,
      channels: ['mail'],
      examples: ['…so given all that, could you sign off by Thursday?'],
      suggestion: 'Lead with the ask, then give the background.',
    },
    {
      kind: 'tone',
      pattern: 'Requests open with an apology.',
      count: 5,
      of: 23,
      channels: ['mail', 'chat'],
      examples: ['Sorry to bother you again, but'],
      suggestion: 'Drop the apology and make the request plainly.',
    },
  ],
  promises: [
    {
      what: 'send Sam the revised deck',
      to: 'Sam Lee',
      due: dayIso(1),
      madeOn: dayIso(-3),
      channel: 'mail',
    },
    {
      what: 'share the hiring scorecard with Petra',
      to: 'Petra Raman',
      madeOn: dayIso(-2),
      channel: 'meetings',
      note: 'n-meeting-done',
    },
  ],
}

let settingsOf: () => { on: boolean; settings: GrowthSettings } = () => ({
  on: true,
  settings: DEFAULT_SETTINGS,
})

/** Hand in how to read the mock's agent settings: whether it is on, and `growth`. */
export function bindGrowthSettings(read: () => { on: boolean; settings?: GrowthSettings }) {
  settingsOf = () => {
    const { on, settings } = read()
    return { on, settings: settings ?? DEFAULT_SETTINGS }
  }
}

function view(): GrowthView {
  const { on, settings } = settingsOf()
  const today = dayIso(0)
  const recentFrom = dayIso(-30)
  const newest = [...notes].sort((a, b) => b.at.localeCompare(a.at))
  return {
    on: on && settings.cadence !== 'off',
    settings,
    focus,
    current: newest.find((n) => n.status === 'offered' && n.day >= dayIso(-7)) ?? null,
    due: notes.filter((n) => n.status === 'trying' && !!n.checkOn && n.checkOn <= today),
    trying: notes.filter((n) => n.status === 'trying'),
    recent: newest.filter((n) => n.day >= recentFrom),
    week: {
      text: 'Listen first',
      why: 'You did most of the talking in four of five meetings last week.',
      weekOf: dayIso(-new Date().getDay() + 1),
      at: at(-new Date().getDay(), 4),
    },
    review: {
      markdown:
        '**November.** Replies got shorter -- most under eight lines by the end of the month. Meetings are still mostly you talking; that is the thread for December.',
      month: `${dayIso(-30).slice(0, 8)}01`,
      at: at(-1, 5),
    },
    dropped: [],
    writing: settings.sources.writing ? WRITING : null,
  }
}

function respond(id: string, response: GrowthResponse): GrowthView {
  const now = new Date().toISOString()
  notes = notes.map((n) => {
    if (n.id !== id) return n
    switch (response) {
      case 'try':
        return n.status === 'trying'
          ? n
          : n.status === 'offered'
            ? {
                ...n,
                status: 'trying',
                checkOn: dayIso(n.checkDays),
                triedOn: n.triedOn ?? dayIso(0),
                answeredAt: now,
              }
            : n
      case 'notForMe':
        return { ...n, status: 'dismissed', answeredAt: now, settledAt: now }
      case 'helped':
        return { ...n, status: 'helped', answeredAt: now, settledAt: now }
      case 'notHelpful':
        return { ...n, status: 'notHelpful', answeredAt: now, settledAt: now }
      case 'stillTrying':
        return { ...n, status: 'trying', checkOn: dayIso(7), answeredAt: now, settledAt: null }
    }
  })
  return view()
}

const TALK: TalkStats = {
  minutes: 34,
  speakers: 3,
  yourShare: 0.64,
  yourWords: 3120,
  theirWords: 1755,
  yourQuestions: 3,
  theirQuestions: 9,
  longestMinutes: 4.2,
}

export function mockGrowth(cmd: string, args: Record<string, unknown>): unknown {
  switch (cmd) {
    case 'growth':
      return view()
    case 'respond_growth_note':
      return respond(String(args.id), args.response as GrowthResponse)
    case 'save_growth_focus': {
      const texts = ((args.focus as string[]) ?? []).map((t) => t.trim()).filter(Boolean)
      if (texts.length > 5) {
        throw new Error('at most 5 things to work on at once; choose the ones that matter most')
      }
      focus = texts.map(
        (text, i) =>
          focus.find((f) => f.text === text) ?? {
            id: `f-new-${Date.now()}-${i}`,
            text,
            setOn: dayIso(0),
          },
      )
      return focus
    }
    case 'talk_stats':
      return args.noteId === MOCK_TALK_NOTE ? TALK : null
    default:
      throw new Error(`mock-growth does not answer ${cmd}`)
  }
}
