// The mock backend's coach: `jatayu_service::domains::coach`, standing in
// for the coach's settings, the person's priorities and pauses, the picture,
// and a day of contacts. The Rust is the authority; this is enough to drive
// Settings → Coach and the Overview's priorities in a browser.

import type {
  CoachSettings,
  CoachView,
  Contact,
  CurrentPriorities,
  CurrentPriority,
  Pause,
  PriorityHorizon,
  Stated,
  StatedPriorities,
} from './types'

export const MOCK_COACH_COMMANDS: ReadonlySet<string> = new Set([
  'coach_view',
  'save_coach_settings',
  'set_priority',
  'save_pauses',
  'coach_think_now',
])

function todayIso(): string {
  const d = new Date()
  const p = (n: number) => String(n).padStart(2, '0')
  return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())}`
}

function at(hour: number, minute: number): string {
  const d = new Date()
  d.setHours(hour, minute, 0, 0)
  return d.toISOString()
}

export function defaultCoachSettings(): CoachSettings {
  return {
    on: false,
    reachOut: false,
    charter: '',
    push: 'steady',
    calls: false,
    noCalls: { enabled: true, start: '21:30', end: '08:30' },
    maxContacts: 8,
    maxDeep: 3,
    maxChecks: 48,
    effort: 'high',
  }
}

let settings: CoachSettings = {
  ...defaultCoachSettings(),
  on: true,
  charter:
    'Be my chief of staff and coach. Keep me honest about exercise and the AI quality work. ' +
    'Leave me alone on Sunday mornings.',
}

let stated: StatedPriorities = {
  month: { text: 'Ship the AI quality engine beta', setOn: todayIso(), at: at(8, 0) },
  week: { text: 'Hire a BDR; three strength sessions', setOn: todayIso(), at: at(8, 0) },
  day: null,
}

let pauses: Pause[] = []

const contacts: Contact[] = [
  {
    id: 'c-1',
    at: at(9, 12),
    channel: 'desktop',
    text: 'Morning. Meetings until 11:30 today. What is the one thing that has to happen?',
    choices: ['The BDR scorecard', 'Exercise', 'Something else'],
    whyNow: 'First sign of you at the desk, before the 9:30 standup.',
    floor: 'start',
    expectsReply: true,
    outcome: 'answered',
    answer: 'The BDR scorecard',
    settledAt: at(9, 14),
  },
  {
    id: 'c-2',
    at: at(11, 32),
    channel: 'desktop',
    text: 'Four interviews with BDR candidates this week. Want me to draft the scorecard from your notes?',
    choices: ['Yes', 'Later', 'No'],
    whyNow: 'Your last meeting just ended and you have 40 free minutes.',
    about: 'the BDR hire',
    expectsReply: true,
    outcome: 'sent',
  },
]

function current(s: Stated | null | undefined, fresh: boolean): CurrentPriority | null {
  return s ? { text: s.text, setOn: s.setOn, fresh } : null
}

function priorities(): CurrentPriorities {
  const today = todayIso()
  return {
    month: current(stated.month, stated.month?.setOn.slice(0, 7) === today.slice(0, 7)),
    week: current(stated.week, true),
    day: current(stated.day, stated.day?.setOn === today),
  }
}

function view(): CoachView {
  return {
    settings: { ...settings, noCalls: { ...settings.noCalls } },
    stated: structuredClone(stated),
    priorities: priorities(),
    pauses: pauses.map((p) => ({ ...p })),
    picture: {
      noteId: 'n-picture',
      title: 'The picture',
      markdown:
        '## This week\n- Hiring a BDR: four interviews, scorecard not written.\n' +
        '- Strength: 1 of 3 so far.\n\n## Plan for today\n- After the 11:30 ends: offer the scorecard draft.\n' +
        '- Evening: ask how the dinner with A. went.\n\n## Questions I have\n- Is the beta date fixed?',
      updatedAt: at(3, 41),
    },
    contacts: [...contacts].reverse().map((c) => ({ ...c })),
    nextWake: { at: at(15, 0), reason: 'After the 2pm review: check on the scorecard.' },
    days: [{ date: todayIso(), first: at(7, 48), last: new Date().toISOString() }],
    usual: { first: '07:55:00', last: '23:10:00', days: 6 },
    situation: {
      at: new Date().toISOString(),
      local: new Date().toLocaleString(),
      desk: {
        lastActive: new Date().toISOString(),
        activeNow: true,
        idleMinutes: 0,
        windowFocused: true,
        app: 'Jatayu',
        locked: false,
        micInUse: false,
        dnd: false,
      },
      remoteSeen: null,
      chatSeen: at(8, 2),
      voiceOpen: false,
      chatReady: true,
      inEvent: null,
      nextEvent: { title: 'Weekly review', start: at(14, 0), end: at(14, 45), attendees: 4 },
      gaps: [],
      today: { date: todayIso(), first: at(7, 48), last: new Date().toISOString() },
      usual: { first: '07:55:00', last: '23:10:00', days: 6 },
      quietNow: false,
      callsAllowedNow: false,
      floor: { start: true, end: false },
      contactsToday: contacts.length,
      answeredToday: contacts.filter((c) => c.outcome === 'answered').length,
      lastContact: contacts[contacts.length - 1] ?? null,
      rates: [{ channel: 'desktop', sent: 9, answered: 7 }],
      budget: { checksLeft: 40, deepLeft: 2, contactsLeft: 6 },
      paused: false,
    },
    routineId: 'r-coach',
    thread: 'conv-coach-today',
  }
}

export function mockCoach(cmd: string, args: Record<string, unknown>): unknown {
  switch (cmd) {
    case 'coach_view':
      return view()
    case 'save_coach_settings': {
      settings = { ...(args.settings as CoachSettings) }
      return { ...settings }
    }
    case 'set_priority': {
      const horizon = args.horizon as PriorityHorizon
      const text = typeof args.text === 'string' ? args.text.trim() : ''
      stated = {
        ...stated,
        [horizon]: text ? { text, setOn: todayIso(), at: new Date().toISOString() } : null,
      }
      return priorities()
    }
    case 'save_pauses': {
      pauses = (args.pauses as Pause[]).map((p) => ({ ...p }))
      return pauses.map((p) => ({ ...p }))
    }
    case 'coach_think_now':
      return undefined
    default:
      throw new Error(`mock-coach: no answer for ${cmd}`)
  }
}
