// The mock backend's driven goals: `jatayu_core::vault::drive`, standing in.
//
// The goals are in `mock.ts`; this holds nothing of its own, and changes a
// goal through the reader and writer `connectMockGoals` is given. It answers
// `goal_progress` from the tasks and blocks filed under the goal, and
// `mockMeasureDays` from the same tasks and from the mock's workouts.

import { mockHealth } from './mock-health'
import type {
  Drive,
  Goal,
  GoalId,
  GoalProgress,
  MeasureLine,
  Task,
  TimeBlock,
  Tracker,
  Workout,
} from './types'
import { VaultError } from './types'

export const MOCK_DRIVE_COMMANDS: ReadonlySet<string> = new Set([
  'drive_goal',
  'set_goal_drive',
  'goal_progress',
])

interface GoalStore {
  all(): Goal[]
  put(goal: Goal): void
  /** Tasks filed under a goal, or (with no id) every task. */
  tasks?(goalId: GoalId | null): Task[]
  /** Blocks filed under a goal: its sessions. */
  blocks?(goalId: GoalId): TimeBlock[]
  /** The trackers that measure a goal. */
  measures?(goalId: GoalId): Tracker[]
  /** The plan note's text, if the note is there. */
  noteText?(id: string): string | null
}

let store: GoalStore = { all: () => [], put: () => {} }

/** Called once by `mock.ts`, which owns the goals. */
export function connectMockGoals(goals: GoalStore): void {
  store = goals
}

function goalOf(id: GoalId): Goal {
  const goal = store.all().find((g) => g.id === id)
  if (!goal) throw new VaultError('not_found', 'That goal is gone.')
  return goal
}

function localDay(d: Date): string {
  const p = (n: number) => String(n).padStart(2, '0')
  return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())}`
}

/** Monday of this week, local. */
function weekStart(): Date {
  const d = new Date()
  d.setHours(0, 0, 0, 0)
  d.setDate(d.getDate() - ((d.getDay() + 6) % 7))
  return d
}

const minutesOf = (b: TimeBlock) =>
  Math.max(0, Math.round((Date.parse(b.end) - Date.parse(b.start)) / 60_000))

function measureLine(tracker: Tracker, days: Map<string, number>, weekFrom: string): MeasureLine {
  let sum = 0
  for (const [date, value] of days) if (date >= weekFrom) sum += value
  const unit = tracker.unit ? ` ${tracker.unit}` : ''
  const min = tracker.targets?.find((t) => t.per === 'week')?.min
  const line = min != null ? `${sum} of ${min}${unit} this week` : `${sum}${unit} this week`
  return {
    trackerId: tracker.id,
    name: tracker.name,
    line,
    standing: min != null ? (sum >= min ? 'Done for the week' : 'Still to come') : null,
    question: tracker.question ?? null,
  }
}

function progressOf(goal: Goal): GoalProgress {
  const from = localDay(weekStart())
  const now = Date.now()
  const blocks = store.blocks?.(goal.id) ?? []
  const week = blocks.filter(
    (b) => b.localDate >= from && b.localDate <= localDay(new Date(now + 6 * 864e5)),
  )
  const planned = week
  const done = week.filter((b) => b.kind === 'actual' || Date.parse(b.end) < now)
  const tasks = store.tasks?.(goal.id) ?? []
  const open = tasks.filter((t) => t.status !== 'done' && t.status !== 'cancelled').length
  const finished = tasks.filter((t) => t.completedAt && t.completedAt.slice(0, 10) >= from).length
  const horizon = goal.horizon ? Date.parse(goal.horizon) : null
  const reviews = goal.drive?.reviews ?? []
  const noteId = goal.drive?.planNoteId
  return {
    goalId: goal.id,
    plan: noteId ? (store.noteText?.(noteId) ?? null) : null,
    measures: (store.measures?.(goal.id) ?? []).map((t) =>
      measureLine(t, mockMeasureDays(t), from),
    ),
    sessionsPlanned: planned.length,
    sessionsDone: done.length,
    minutesPlanned: planned.reduce((n, b) => n + minutesOf(b), 0),
    minutesDone: done.reduce((n, b) => n + minutesOf(b), 0),
    openTasks: open,
    tasksDoneThisWeek: finished,
    weeksLeft: horizon == null ? null : Math.round((horizon - now) / (7 * 864e5)),
    lastReview: reviews.length ? reviews[reviews.length - 1] : null,
  }
}

export function mockDriveCommands(cmd: string, args: Record<string, unknown>): unknown {
  const goal = goalOf(args.id as GoalId)
  switch (cmd) {
    case 'drive_goal': {
      const today = localDay(new Date())
      const old = goal.drive
      let drive: Drive
      if (!args.on) {
        // Stopping keeps the story: the reviews stay, the stage is finished.
        drive = old
          ? { ...old, stage: 'finished' }
          : { since: today, stage: 'finished', why: '', rhythm: '' }
      } else if (old && old.stage !== 'finished') {
        drive = old
      } else {
        // Starting again begins a fresh kickoff; what they said before stays.
        drive = {
          since: today,
          stage: old?.planNoteId ? 'underWay' : 'kickoff',
          why: old?.why ?? '',
          rhythm: old?.rhythm ?? '',
          ...(old?.planNoteId ? { planNoteId: old.planNoteId } : {}),
          ...(old?.push ? { push: old.push } : {}),
          reviews: old?.reviews ?? [],
        }
      }
      const next: Goal = { ...goal, drive, updatedAt: new Date().toISOString() }
      store.put(next)
      return next
    }
    case 'set_goal_drive': {
      const incoming = args.drive as Drive
      if (!goal.drive) throw new VaultError('invalid', 'The assistant is not driving this goal.')
      // The reviews and the plan note belong to the assistant, as in the core:
      // a whole-drive save from the screen never rewrites them.
      const next: Goal = {
        ...goal,
        drive: {
          ...goal.drive,
          stage: incoming.stage,
          why: incoming.why,
          rhythm: incoming.rhythm,
          push: incoming.push ?? null,
          skillId: incoming.skillId ?? goal.drive.skillId ?? null,
        },
        updatedAt: new Date().toISOString(),
      }
      store.put(next)
      return next
    }
    case 'goal_progress':
      return progressOf(goal)
    default:
      throw new Error(`mock-drive cannot answer ${cmd}`)
  }
}

/** The days of the last year, for the workouts the mock's Health holds. */
function workoutsOf(): Workout[] {
  const from = new Date()
  from.setFullYear(from.getFullYear() - 1)
  const to = new Date(Date.now() + 864e5)
  const list = mockHealth('list_workouts', { from: from.toISOString(), to: to.toISOString() })
  return Array.isArray(list) ? (list as Workout[]) : []
}

/** What a `workouts` or `tasksDone` tracker counts on each day. */
export function mockMeasureDays(tracker: Tracker): Map<string, number> {
  const out = new Map<string, number>()
  const add = (date: string, n: number) => out.set(date, (out.get(date) ?? 0) + n)
  const source = tracker.source
  if (source?.type === 'tasksDone') {
    const goalId = tracker.purpose?.type === 'goal' ? tracker.purpose.id : null
    for (const t of tracker.purpose ? (store.tasks?.(goalId) ?? []) : (store.tasks?.(null) ?? [])) {
      if (t.status === 'done' && t.completedAt) add(localDay(new Date(t.completedAt)), 1)
    }
  } else if (source?.type === 'workouts') {
    const measure = source.measure ?? 'sessions'
    for (const w of workoutsOf()) {
      if (w.hidden || (source.activity && w.activity !== source.activity)) continue
      const minutes = Math.round((Date.parse(w.end) - Date.parse(w.start)) / 60_000)
      add(
        localDay(new Date(w.start)),
        measure === 'sessions'
          ? 1
          : measure === 'minutes'
            ? minutes
            : Math.round((w.distanceM ?? 0) / 100) / 10,
      )
    }
  }
  return out
}
