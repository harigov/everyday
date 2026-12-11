// The mock backend's driven goals: `jatayu_core::vault::drive`, standing in.
//
// The goals are in `mock.ts`; this holds nothing of its own, and changes a
// goal through the reader and writer `connectMockGoals` is given.

import type { Drive, Goal, GoalId, GoalProgress, Tracker } from './types'

export const MOCK_DRIVE_COMMANDS: ReadonlySet<string> = new Set([
  'drive_goal',
  'set_goal_drive',
  'goal_progress',
])

interface GoalStore {
  all(): Goal[]
  put(goal: Goal): void
}

let store: GoalStore = { all: () => [], put: () => {} }

/** Called once by `mock.ts`, which owns the goals. */
export function connectMockGoals(goals: GoalStore): void {
  store = goals
}

function goalOf(id: GoalId): Goal {
  const goal = store.all().find((g) => g.id === id)
  if (!goal) throw { code: 'not_found', message: 'That goal is gone.' }
  return goal
}

export function mockDriveCommands(cmd: string, args: Record<string, unknown>): unknown {
  const goal = goalOf(args.id as GoalId)
  switch (cmd) {
    case 'drive_goal': {
      const today = new Date().toISOString().slice(0, 10)
      const drive: Drive = goal.drive ?? { since: today, stage: 'kickoff', why: '', rhythm: '' }
      const next: Goal = {
        ...goal,
        drive: { ...drive, stage: args.on ? 'kickoff' : 'finished' },
      }
      store.put(next)
      return next
    }
    case 'set_goal_drive': {
      const incoming = args.drive as Drive
      const next: Goal = { ...goal, drive: { ...goal.drive, ...incoming } }
      store.put(next)
      return next
    }
    case 'goal_progress':
      return {
        goalId: goal.id,
        plan: null,
        measures: [],
        sessionsPlanned: 0,
        sessionsDone: 0,
        minutesPlanned: 0,
        minutesDone: 0,
        openTasks: 0,
        tasksDoneThisWeek: 0,
        weeksLeft: null,
        lastReview: null,
      } satisfies GoalProgress
    default:
      throw new Error(`mock-drive cannot answer ${cmd}`)
  }
}

/** What a `workouts` or `tasksDone` tracker counts on each day. */
export function mockMeasureDays(_tracker: Tracker): Map<string, number> {
  return new Map()
}
