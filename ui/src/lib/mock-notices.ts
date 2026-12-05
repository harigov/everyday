// The mock backend's notices: `jatayu_service::domains::notices`, standing in
// for the router's log, the person's standing requests and choices, being
// away, and the helpers it follows. The Rust is the authority
// (`jatayu_core::notice`, `crate::notices`); this is enough to drive the
// Notices tab, the "Needs you" row and "Follow its agents" in a browser.
//
// The seed is an afternoon with coding agents on Paseo: one agent asking a
// question with a recommended answer, another that finished, a permission
// answered earlier by voice, a mail and a job's update that today's own paths
// delivered (the router only recorded them), and a standing request to hear
// about the agents by voice until voice mode ends. Nobody is away.
//
// Answering works as the router's first-answer-wins does: the notice is
// marked answered with what came of it, and a second answer is refused.
// Nothing here moves by itself -- there is no router loop and no helper --
// and nothing runs at load: the seed is made the first time it is asked for,
// so its times are minutes before the page opened rather than before the
// module was read.

import { mockConnections } from './mock-connections'
import { mockFollowHelpers, mockListJobs } from './mock-jobs'
import { VaultError } from './types'
import type {
  ConnectionsView,
  HelperView,
  Notice,
  NoticeAnswer,
  NoticeChannel,
  NoticeSettings,
  NoticeSource,
  NoticeUntil,
  NoticeUrgency,
  SourcePref,
  StandingRequest,
} from './types'

export const MOCK_NOTICE_COMMANDS: ReadonlySet<string> = new Set([
  'list_notices',
  'notice_settings',
  'notice_sources',
  'save_notice_prefs',
  'add_standing_request',
  'end_standing_request',
  'set_away',
  'end_away',
  'answer_notice',
  'mark_notices_seen',
  'follow_helpers',
  'list_helpers',
])

/** `jatayu_core::notice::SOURCES`, in its order. */
const SOURCES: readonly NoticeSource[] = [
  {
    key: 'helpers',
    name: 'Agents and helpers',
    urgency: 'normal',
    about:
      'Coding agents and other helpers on your connections: when one finishes, fails or needs you.',
    ownAction: false,
  },
  {
    key: 'questions',
    name: 'Questions for you',
    urgency: 'high',
    about: 'What the assistant needs you to approve or answer before it can go on.',
    ownAction: false,
  },
  {
    key: 'jobs',
    name: 'Background work',
    urgency: 'normal',
    about: 'Watches, projects and research the assistant is doing for you.',
    ownAction: false,
  },
  {
    key: 'routines',
    name: 'Routines and briefs',
    urgency: 'normal',
    about: 'What your routines and briefs found or made.',
    ownAction: false,
  },
  {
    key: 'assistant',
    name: 'The assistant',
    urgency: 'normal',
    about: 'When the assistant reaches out on its own.',
    ownAction: false,
  },
  {
    key: 'mail',
    name: 'Mail',
    urgency: 'normal',
    about: 'New mail worth telling you about.',
    ownAction: false,
  },
  {
    key: 'mail-waiting',
    name: 'Replies you were waiting for',
    urgency: 'high',
    about: 'A reply on a thread you were waiting on.',
    ownAction: false,
  },
  {
    key: 'calendar',
    name: 'Calendar',
    urgency: 'high',
    about: 'Events about to start, and new invitations.',
    ownAction: false,
  },
  {
    key: 'reminders',
    name: 'Reminders',
    urgency: 'high',
    about: 'Reminders you set on tasks, and deadlines coming up.',
    ownAction: false,
  },
  {
    key: 'health',
    name: 'Health',
    urgency: 'critical',
    about: 'Medication and other health reminders.',
    ownAction: false,
  },
  {
    key: 'meetings',
    name: 'Meetings',
    urgency: 'normal',
    about: 'Notes and action items from your meetings.',
    ownAction: false,
  },
  {
    key: 'money',
    name: 'Money',
    urgency: 'low',
    about: 'Bank links and accounts.',
    ownAction: false,
  },
  {
    key: 'feed',
    name: 'Feed',
    urgency: 'low',
    about: 'Your Feed’s sources and episodes.',
    ownAction: false,
  },
  {
    key: 'sync',
    name: 'Sync and connections',
    urgency: 'low',
    about: 'Mail, calendars and chat links that stopped or came back.',
    ownAction: false,
  },
  {
    key: 'backup',
    name: 'Backups',
    urgency: 'low',
    about: 'Backups that failed or work again.',
    ownAction: false,
  },
  {
    key: 'app',
    name: 'What you just did',
    urgency: 'low',
    about: 'Feedback on something you did yourself, like a file imported.',
    ownAction: true,
  },
  {
    key: 'other',
    name: 'Everything else',
    urgency: 'normal',
    about: 'Anything not listed above.',
    ownAction: false,
  },
]

/** The most notices one list answers with, as `MAX_LISTED`. */
const MAX_LISTED = 200
/** As `jatayu_core::notice::MAX_STANDING`. */
const MAX_STANDING = 50
/** As the command's own bound. */
const MAX_LIMIT_PER_HOUR = 120

interface MockNotices {
  /** Oldest first, as the router's log keeps them. */
  log: Notice[]
  settings: NoticeSettings
  /** The next standing request's number. */
  next: number
}

let mock: MockNotices | null = null

function current(): MockNotices {
  mock ??= seed()
  return mock
}

/** Forget everything and start from the seed again; for tests. */
export function resetMockNotices(): void {
  mock = null
}

function minutesAgo(n: number, from = Date.now()): string {
  return new Date(from - n * 60_000).toISOString()
}

/** The helpers a Paseo daemon here would be running, by the minutes since each did something. */
function paseoHelpers(connection: string, from: number): HelperView[] {
  return [
    {
      connection,
      id: 'agent-7f3a',
      name: 'brave chipmunk',
      title: 'Store the hourly tide heights',
      status: 'running',
      needs: 'question',
      project: 'tide-tables',
      activeAt: minutesAgo(2, from),
    },
    {
      connection,
      id: 'agent-2c41',
      name: 'quiet otter',
      title: 'Fix the CSV export',
      status: 'idle',
      needs: 'finished',
      project: 'tide-tables',
      activeAt: minutesAgo(6, from),
    },
    {
      connection,
      id: 'agent-9e07',
      name: 'swift heron',
      title: 'Write the station import',
      status: 'running',
      project: 'harbour-notes',
      activeAt: minutesAgo(1, from),
    },
  ]
}

/** When the seed was made, so the helpers' times agree with the notices'. */
let seededAt = Date.now()

function seed(): MockNotices {
  const now = Date.now()
  seededAt = now
  const ago = (n: number) => minutesAgo(n, now)
  const allowDeny: NoticeAnswer[] = [
    { label: 'Allow', value: 'allow' },
    { label: 'Deny', value: 'deny' },
  ]
  const log: Notice[] = [
    {
      id: 'notice-1',
      source: 'helpers',
      about: 'brave chipmunk',
      title: 'brave chipmunk · Paseo',
      text: 'brave chipmunk wants to run the test suite for the tide crate.',
      detail: 'Run: cargo test -p tide',
      urgency: 'high',
      answers: allowDeny,
      recommended: 0,
      reply: {
        type: 'helper',
        connection: 'Paseo',
        helper: 'agent-7f3a',
        ask: 'permission',
        request: 'req-12',
      },
      key: 'helpers:Paseo:agent-7f3a:req-12',
      state: 'answered',
      createdAt: ago(47),
      updatedAt: ago(46),
      deliveries: [{ channel: 'voice', at: ago(47), ok: true }],
      answer: { value: 'allow', by: 'voice', at: ago(46), outcome: 'Allowed. It went ahead.' },
      seen: true,
    },
    {
      id: 'notice-2',
      source: 'mail',
      about: 'Petra Raman',
      title: 'Petra Raman',
      text: 'Re: Lisbon dates. She can do the 14th to the 18th.',
      urgency: 'normal',
      key: 'mail:acct-1:msg-881',
      domain: 'mail',
      state: 'open',
      createdAt: ago(31),
      updatedAt: ago(31),
      deliveries: [{ channel: 'desktop', at: ago(31), ok: true }],
      legacy: true,
      seen: true,
    },
    {
      id: 'notice-3',
      source: 'jobs',
      about: 'CI on PR 412',
      title: 'CI on PR 412',
      text: 'The re-run passed: build, lint and tests are all green on PR 412.',
      urgency: 'normal',
      reply: { type: 'job', job: 'job-4' },
      key: 'update:job-4',
      domain: 'agent',
      state: 'open',
      createdAt: ago(18),
      updatedAt: ago(18),
      deliveries: [
        { channel: 'thread', at: ago(18), ok: true },
        { channel: 'chat', at: ago(18), ok: true },
        { channel: 'voice', at: ago(18), ok: true },
      ],
      job: 'job-4',
      legacy: true,
      seen: true,
    },
    {
      id: 'notice-4',
      source: 'helpers',
      about: 'quiet otter',
      title: 'quiet otter · Paseo',
      text:
        'quiet otter finished the CSV export fix. It says the tests pass, but no run shows it, ' +
        'so that is only its word. Nothing needs you.',
      detail:
        'Its last message: Fixed the off-by-one in export_rows and updated the snapshot. ' +
        'All tests pass.',
      urgency: 'normal',
      reply: { type: 'helper', connection: 'Paseo', helper: 'agent-2c41', ask: 'words' },
      key: 'helpers:Paseo:agent-2c41:finished',
      state: 'open',
      createdAt: ago(6),
      updatedAt: ago(6),
      deliveries: [{ channel: 'voice', at: ago(6), ok: true }],
      seen: false,
    },
    {
      id: 'notice-5',
      source: 'helpers',
      about: 'brave chipmunk',
      title: 'brave chipmunk · Paseo',
      text:
        'brave chipmunk asks where the hourly tide heights should live: a new table, or a ' +
        'column on the old one. It recommends a new table, so nothing old has to move.',
      detail:
        'Storage: Where should the hourly tide heights live? A new table: heights, keyed by ' +
        'station and hour. A column on the old one: readings, a list per day.',
      urgency: 'high',
      answers: [
        { label: 'A new table', value: 'A new table' },
        { label: 'A column on the old one', value: 'A column on the old one' },
      ],
      recommended: 0,
      reply: {
        type: 'helper',
        connection: 'Paseo',
        helper: 'agent-7f3a',
        ask: 'question',
        request: 'req-19',
      },
      key: 'helpers:Paseo:agent-7f3a:req-19',
      state: 'open',
      createdAt: ago(2),
      updatedAt: ago(2),
      deliveries: [{ channel: 'voice', at: ago(2), ok: true }],
      seen: false,
    },
  ]
  const standing: StandingRequest[] = [
    {
      id: 'standing-1',
      source: 'helpers',
      channel: 'voice',
      until: { type: 'voiceEnds' },
      said: 'Keep me posted on the Paseo agents by voice',
      createdAt: ago(25),
    },
  ]
  return { log, settings: { standing, prefs: [], away: null, limitPerHour: 8 }, next: 2 }
}

/**
 * A copy of plain data. Not `structuredClone`: what the interface sends is
 * read out of reactive state, and a proxy is something that refuses.
 */
function plain<T>(value: T): T {
  return value === undefined ? value : (JSON.parse(JSON.stringify(value)) as T)
}

function str(value: unknown): string {
  return typeof value === 'string' ? value : ''
}

function invalid(message: string): VaultError {
  return new VaultError('invalid', message)
}

function noSuchSource(key: string): VaultError {
  return invalid(`there is no source called “${key}”`)
}

function isSource(key: string): boolean {
  return SOURCES.some((s) => s.key === key)
}

/** Lower-case words, punctuation out, spaces squeezed: `normalize_words`. */
function normalize(s: string): string {
  return s
    .toLowerCase()
    .replace(/[^\p{L}\p{N}]+/gu, ' ')
    .trim()
}

function checkLength(what: string, text: string, max: number): void {
  if ([...text.trim()].length > max) throw invalid(`${what} can be at most ${max} characters`)
}

function checkFuture(iso: string | undefined | null): void {
  if (!iso) return
  const at = Date.parse(iso)
  if (Number.isNaN(at)) throw invalid(`“${iso}” is not a time`)
  if (at <= Date.now()) throw invalid('that time has already passed')
}

function isActive(r: StandingRequest): boolean {
  return !r.endedAt
}

/** Keep at most `MAX_STANDING`, ended ones dropped first: `NoticeSettings::add`. */
function addRequest(settings: NoticeSettings, request: StandingRequest): void {
  settings.standing.push(request)
  while (settings.standing.length > MAX_STANDING) {
    const ended = settings.standing.findIndex((r) => !isActive(r))
    settings.standing.splice(ended >= 0 ? ended : 0, 1)
  }
}

function isAway(settings: NoticeSettings, now: number): boolean {
  const away = settings.away
  return !!away && (!away.until || now < Date.parse(away.until))
}

/**
 * What came of an answer, in words, as the reply action would say it. The
 * mock passes nothing on; this is the sentence the row shows after.
 */
function outcomeFor(n: Notice, value: string): string {
  const who = n.about || n.title
  const reply = n.reply
  if (reply?.type === 'helper') {
    if (reply.ask === 'permission') {
      return value === 'deny' ? `Told ${who} no.` : `Allowed. ${who} went ahead.`
    }
    if (reply.ask === 'question') return `Told ${who}: “${value}”.`
    return `Passed on to ${who}: “${value}”.`
  }
  if (reply?.type === 'recover') return `${value}: done.`
  if (reply?.type === 'job') return 'Sent as a message about the job.'
  if (reply?.type === 'conversation') return 'Sent in the conversation.'
  return 'Noted.'
}

/** Run a notice's reply with `said`, first answer winning. Answers the outcome. */
function answer(m: MockNotices, id: unknown, said: string): string {
  const n = m.log.find((x) => x.id === id)
  if (!n) throw new VaultError('not_found', `notice ${String(id)} not found`)
  const text = said.trim()
  if (!text) throw invalid('say what your answer is')
  if (n.state !== 'open') {
    if (n.state === 'answered') {
      const given = n.answers?.find((a) => a.value === n.answer?.value)?.label ?? n.answer?.value
      throw invalid(`that was answered already${given ? `: “${given}”` : ''}`)
    }
    throw invalid('that is over already; nothing is waiting for an answer')
  }
  let value: string
  if (n.answers && n.answers.length > 0) {
    const wanted = normalize(text)
    const picked = n.answers.find(
      (a) => normalize(a.label) === wanted || normalize(a.value) === wanted,
    )
    if (!picked) {
      const labels = n.answers.map((a) => `“${a.label}”`).join(', ')
      throw invalid(`“${text}” is not one of its answers: ${labels}`)
    }
    value = picked.value
  } else if (
    (n.reply?.type === 'helper' && n.reply.ask === 'words') ||
    n.reply?.type === 'job' ||
    n.reply?.type === 'conversation'
  ) {
    value = text
  } else if (n.reply?.type === 'question') {
    throw invalid('that question is answered where it was asked')
  } else {
    throw invalid('nothing is waiting for an answer there')
  }
  const at = new Date().toISOString()
  const outcome = outcomeFor(n, value)
  n.state = 'answered'
  n.answer = { value, by: 'desktop', at, outcome }
  n.updatedAt = at
  n.seen = true
  return outcome
}

/** The connections whose helpers are followed now: the live follow jobs'. */
function followed(): string[] {
  return mockListJobs({ statuses: ['queued', 'running', 'waiting'] }).flatMap((j) =>
    j.kind.type === 'follow' ? [j.kind.connection] : [],
  )
}

export function mockNotices(cmd: string, args: Record<string, unknown>): unknown {
  const m = current()
  switch (cmd) {
    case 'list_notices': {
      const limit = Math.min(Math.max(Number(args.limit) || MAX_LISTED, 1), MAX_LISTED)
      return [...m.log]
        .reverse()
        .filter((n) => !args.open || n.state === 'open')
        .sort((a, b) => b.createdAt.localeCompare(a.createdAt))
        .slice(0, limit)
        .map((n) => structuredClone(n))
    }

    case 'notice_settings':
      return structuredClone(m.settings)

    case 'notice_sources':
      return structuredClone(SOURCES)

    case 'save_notice_prefs': {
      const prefs = plain((args.prefs as SourcePref[] | undefined) ?? [])
      const limit = Number(args.limitPerHour)
      if (!Number.isInteger(limit) || limit < 0 || limit > MAX_LIMIT_PER_HOUR) {
        throw invalid(`at most ${MAX_LIMIT_PER_HOUR} interruptions an hour (0 for no limit)`)
      }
      const seen = new Set<string>()
      for (const pref of prefs) {
        if (!isSource(pref.source)) throw noSuchSource(pref.source)
        if (seen.has(pref.source)) {
          throw invalid(`there are two choices for “${pref.source}”; keep one`)
        }
        seen.add(pref.source)
      }
      m.settings.prefs = prefs
      m.settings.limitPerHour = limit
      return structuredClone(m.settings)
    }

    case 'add_standing_request': {
      const source = str(args.source).trim()
      if (source !== '*' && !isSource(source)) throw noSuchSource(source)
      const about = str(args.about).trim()
      const said = str(args.said).trim()
      checkLength('What it is about', about, 200)
      checkLength('What you said', said, 500)
      const until = plain(args.until as NoticeUntil)
      if (!until || typeof until !== 'object') throw invalid('say until when it holds')
      if (until.type === 'at') checkFuture(until.at)
      const request: StandingRequest = {
        id: `standing-${m.next++}`,
        source,
        ...(about ? { about } : {}),
        ...(args.channel ? { channel: args.channel as NoticeChannel } : {}),
        ...(args.urgency ? { urgency: args.urgency as NoticeUrgency } : {}),
        until,
        ...(said ? { said } : {}),
        createdAt: new Date().toISOString(),
      }
      addRequest(m.settings, request)
      return structuredClone(request)
    }

    case 'end_standing_request': {
      const found = m.settings.standing.find((r) => r.id === args.id && isActive(r))
      if (!found) throw new VaultError('not_found', `standing request ${str(args.id)} not found`)
      found.endedAt = new Date().toISOString()
      found.endedWhy = 'you asked me to stop'
      return structuredClone(m.settings)
    }

    case 'set_away': {
      const said = str(args.said).trim()
      checkLength('What you said', said, 500)
      const until = str(args.until) || null
      checkFuture(until)
      const now = Date.now()
      // Already away and saying so again moves the return, not the leaving.
      const since =
        m.settings.away && isAway(m.settings, now)
          ? m.settings.away.since
          : new Date(now).toISOString()
      m.settings.away = { ...(said ? { said } : {}), since, until }
      return structuredClone(m.settings)
    }

    case 'end_away':
      m.settings.away = null
      return structuredClone(m.settings)

    case 'answer_notice':
      return answer(m, args.id, str(args.answer))

    case 'mark_notices_seen': {
      const ids = new Set((args.ids as string[] | undefined) ?? [])
      for (const n of m.log) if (ids.has(n.id)) n.seen = true
      return undefined
    }

    case 'follow_helpers': {
      const view = mockConnections('connections', {}) as ConnectionsView
      const found = view.connections.find((c) => c.connection.id === args.connection)
      if (!found) {
        throw new VaultError('not_found', `connection ${String(args.connection)} not found`)
      }
      const name = found.connection.name
      // As the service decides: the server calls itself Paseo's agent daemon
      // and offers the two tools following needs, whatever preset made it.
      const tools = new Set(found.state.tools.map((t) => t.name))
      const helpers =
        found.state.server?.name === 'agent-mcp' &&
        tools.has('list_agents') &&
        tools.has('send_agent_prompt')
      if (!helpers) {
        throw invalid(
          `“${name}” has no helpers I know how to follow. If it should, check the ` +
            'connection, so its server can say what it is',
        )
      }
      return mockFollowHelpers(name).id
    }

    case 'list_helpers':
      // Only Paseo has helpers here, and only once somebody follows it.
      return followed()
        .filter((name) => name === 'Paseo')
        .flatMap((name) => paseoHelpers(name, seededAt))

    default:
      throw new VaultError('unsupported', `${cmd} is not a notices command`)
  }
}
