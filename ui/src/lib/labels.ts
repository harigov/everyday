// The words a status or a priority is shown with, wherever a task appears.
//
// `menus.ts`, the task list, the task board and the task detail panel each
// had their own copy of this, and one of the four had already drifted:
// `none` read as "None" everywhere the priority appeared in a menu or a
// select, and as "Unprioritised" in the list's own grouping headings. "None"
// is what the detail panel shows -- the place somebody actually reads a
// task's priority off, rather than a heading above a group of them -- so
// that is the spelling kept here.

import { formatClock } from './format'
import { addDays, todayIso } from './time'
import type { GoalStatus, Priority, Task, TaskStatus } from './types'

/** How a task's status reads, wherever one is shown. */
export const STATUS_LABELS: Record<TaskStatus, string> = {
  backlog: 'Backlog',
  todo: 'To do',
  doing: 'Doing',
  blocked: 'Blocked',
  done: 'Done',
  cancelled: 'Cancelled',
}

/** How a goal's status reads, wherever one is shown. */
export const GOAL_STATUS_LABELS: Record<GoalStatus, string> = {
  active: 'Active',
  paused: 'Paused',
  done: 'Done',
  dropped: 'Dropped',
}

/** How a task's priority reads, wherever one is shown. */
export const PRIORITY_LABELS: Record<Priority, string> = {
  none: 'None',
  low: 'Low',
  medium: 'Medium',
  high: 'High',
  urgent: 'Urgent',
}

/** What the Time-sensitive switch says, in the panel and in the task menu. */
export const TIME_SENSITIVE = {
  label: 'Time-sensitive',
  hint: 'A deadline nobody can move — taxes, a renewal, a payment. Reminded more often as it comes; never offered for rescheduling.',
  needsDate: 'Set a due date first',
} as const

/** Days ahead from which a time-sensitive deadline reads as close. */
export const DEADLINE_NEAR_DAYS = 3

/**
 * How pressing a time-sensitive deadline looks: `danger` on the day and once
 * past, `warning` within three days, nothing before that. For open tasks only.
 */
export function deadlineTone(
  task: Pick<Task, 'dueDate' | 'timeSensitive' | 'status'>,
  today = todayIso(),
): 'danger' | 'warning' | null {
  if (!task.timeSensitive || !task.dueDate) return null
  if (task.status === 'done' || task.status === 'cancelled') return null
  if (task.dueDate <= today) return 'danger'
  if (task.dueDate <= addDays(today, DEADLINE_NEAR_DAYS)) return 'warning'
  return null
}

/** "Fri 5 Dec" -- the date in a title or a menu line, where "Tomorrow" would go stale. */
export function shortDate(iso: string): string {
  const [y, m, d] = iso.split('-').map(Number)
  return new Date(y!, m! - 1, d).toLocaleDateString(undefined, {
    weekday: 'short',
    day: 'numeric',
    month: 'short',
  })
}

/** "Time-sensitive · due Fri 5 Dec at 5:00 pm", the hover text of a deadline's mark. */
export function deadlineTitle(task: Pick<Task, 'dueDate' | 'dueTime'>): string {
  if (!task.dueDate) return 'Time-sensitive'
  const at = task.dueTime ? ` at ${formatClock(task.dueTime)}` : ''
  return `Time-sensitive · due ${shortDate(task.dueDate)}${at}`
}
