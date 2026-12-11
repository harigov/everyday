// Behaviour checks for driven goals in the mock backend and their wording.
//
// The Rust is `jatayu_core::vault::drive`; the mock stands in for it, so these
// pin what the screens rely on: starting and stopping, that the owner's save
// never rewrites the assistant's reviews or plan, and the numbers a week adds
// up to.

import { load, makeCheck } from './harness.mjs'

const {
  modules: [d, g],
  close,
} = await load(['/src/lib/mock-drive.ts', '/src/lib/goal-drive.ts'])
const { connectMockGoals, mockDriveCommands, mockMeasureDays } = d
const { latestForecast, STAGE_LABELS, FORECAST_LABELS, kickoffMessage } = g
const { check, finish } = makeCheck()

const goals = [
  { id: 'a', title: 'Run a marathon', status: 'active' },
  {
    id: 'b',
    title: 'Read more',
    status: 'active',
    drive: {
      since: '2026-11-01',
      stage: 'underWay',
      why: 'old',
      rhythm: 'daily',
      planNoteId: 'n1',
      reviews: [
        { on: '2026-11-08', forecast: 'onTrack', summary: 'good', next: 'x' },
        { on: '2026-11-15', forecast: 'atRisk', summary: 'slipped', next: 'y' },
      ],
    },
  },
]
const ago = (n) => new Date(Date.now() - n * 864e5).toISOString()
const tasks = [
  { id: 't1', status: 'done', completedAt: ago(0), purpose: { type: 'goal', id: 'b' } },
  { id: 't2', status: 'todo', purpose: { type: 'goal', id: 'b' } },
  { id: 't3', status: 'done', completedAt: ago(40), purpose: { type: 'goal', id: 'b' } },
]
connectMockGoals({
  all: () => goals,
  put: (goal) => void (goals[goals.findIndex((x) => x.id === goal.id)] = goal),
  tasks: (id) => tasks.filter((t) => !id || t.purpose?.id === id),
  blocks: () => [],
  measures: () => [],
  noteText: () => 'Plan text',
})

// ── starting and stopping ──
let a = mockDriveCommands('drive_goal', { id: 'a', on: true })
check('starting a goal with no plan begins a kickoff', a.drive.stage, 'kickoff')
a = mockDriveCommands('drive_goal', { id: 'a', on: false })
check('stopping finishes it', a.drive.stage, 'finished')
a = mockDriveCommands('drive_goal', { id: 'a', on: true })
check('starting again is a fresh kickoff', a.drive.stage, 'kickoff')

// ── the owner's save ──
const b = mockDriveCommands('set_goal_drive', {
  id: 'b',
  drive: { ...goals[1].drive, why: 'new', push: 'firm', reviews: [], planNoteId: 'other' },
})
check('why is saved', b.drive.why, 'new')
check('push is saved', b.drive.push, 'firm')
check("reviews are the assistant's", b.drive.reviews.length, 2)
check("the plan note is the assistant's", b.drive.planNoteId, 'n1')
let refused = false
try {
  mockDriveCommands('set_goal_drive', { id: 'a', drive: { stage: 'paused', why: '', rhythm: '' } })
  mockDriveCommands('set_goal_drive', { id: 'zzz', drive: {} })
} catch {
  refused = true
}
check('a goal that is gone is refused', refused, true)

// ── progress ──
const p = mockDriveCommands('goal_progress', { id: 'b' })
check('this week finished tasks', p.tasksDoneThisWeek, 1)
check('open tasks', p.openTasks, 1)
check('plan text comes with it', p.plan, 'Plan text')
check('last review is the newest', p.lastReview.summary, 'slipped')

// ── measures from tasks ──
const days = mockMeasureDays({
  id: 'm',
  source: { type: 'tasksDone' },
  purpose: { type: 'goal', id: 'b' },
})
check(
  'tasks done count on the day they finished',
  [...days.values()].reduce((x, y) => x + y, 0),
  2,
)
check(
  'a manual tracker counts nothing here',
  mockMeasureDays({ source: { type: 'manual' } }).size,
  0,
)

// ── words ──
check('latest forecast is the last review', latestForecast(goals[1]), 'atRisk')
check('no review, no forecast', latestForecast(goals[0]), null)
check('stage word', STAGE_LABELS.kickoff, 'Planning')
check('forecast word', FORECAST_LABELS.offTrack, 'Off track')
check(
  'the kickoff message names the goal',
  kickoffMessage(goals[0]),
  "Let's plan how you'll drive my goal “Run a marathon”.",
)

await close()
finish('goal-drive')
