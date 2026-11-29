// Karma, as the interface needs it: what a tracker is worth when it does not
// say, how a day's net is drawn on the heatmap, and -- for the mock backend
// only -- the scoring rules themselves.
//
// The rules belong to `jatayu_core::karma`, and the real backend never
// asks this file for a score. They are mirrored here for two readers: the
// tracker editor, which says what "Default" means for the tracker in front
// of it, and `mock.ts`, which has to answer `karma` from its own records the
// way it answers every other command. Keep the two in step;
// `scripts/karma.test.mjs` pins the same cases the Rust tests do.

import { keptBy } from './habits'
import { addDays, startOfWeek } from './time'
import { RANKS } from './types'
import type { Deed, DeedKind, KarmaDay, Rank, Siddhi, Tracker, TrackerDay } from './types'

/** The most a day can earn, after every source's own cap. */
export const DAY_CEILING = 100

export const TASK_POINTS = 5
export const TASK_PURPOSE_BONUS = 5
export const HABIT_DEFAULT = 5
/** The most one tracker can be set to earn or cost in a day, either way. */
export const HABIT_LIMIT = 50
export const JOURNAL_POINTS = 10
export const TIME_POINTS_PER_HOUR = 5
export const FINISHED_POINTS = 10

/** How much of each kind a day can earn. Losses are held to `LOSS_FLOOR` as a
 *  whole, not per kind. */
export const DEED_CAPS: Record<DeedKind, number> = {
  task: 40,
  habit: 40,
  journal: JOURNAL_POINTS,
  time: 20,
  finished: 20,
  return: 10,
}

/** A short name for each kind, for a day's breakdown. */
export const DEED_LABELS: Record<DeedKind, string> = {
  task: 'Tasks',
  habit: 'Habits',
  journal: 'Journal',
  time: 'Time on goals',
  finished: 'Finished',
  return: 'Coming back',
}

function dailyTarget(tracker: Tracker) {
  return (tracker.targets ?? []).find((t) => t.per === 'day' && (t.tally ?? 'value') === 'value')
}

/** A maximum on some target and a minimum on none, whatever the period --
 *  a habit being kept down: `karma::limit_shaped`. */
function limitShaped(tracker: Tracker): boolean {
  const targets = tracker.targets ?? []
  return targets.some((t) => t.max != null) && targets.every((t) => t.min == null)
}

/** What a tracker earns (positive) or costs (negative) when its own
 *  `karma` is not set -- `karma::default_points`. */
export function defaultKarma(tracker: Tracker): number {
  const limit = limitShaped(tracker)
  const hasMin = (tracker.targets ?? []).some((t) => t.min != null)
  const source = tracker.source?.type ?? 'manual'
  if (source === 'manual') {
    if (tracker.kind === 'check' || tracker.kind === 'amount') {
      return limit ? -HABIT_DEFAULT : HABIT_DEFAULT
    }
    return 0
  }
  if (source === 'screenTime' || source === 'health') {
    if (limit) return -HABIT_DEFAULT
    if (hasMin) return HABIT_DEFAULT
  }
  return 0
}

/** The tracker's own setting, or its default, held to the limit. */
export function karmaOf(tracker: Tracker): number {
  const k = tracker.karma ?? defaultKarma(tracker)
  return Math.max(-HABIT_LIMIT, Math.min(HABIT_LIMIT, Math.trunc(k)))
}

/** What a finished task is worth: more when it was filed under a goal or an
 *  area. */
export function taskPoints(purposed: boolean): number {
  return TASK_POINTS + (purposed ? TASK_PURPOSE_BONUS : 0)
}

/** What one tracker's day is worth -- `karma::habit_points`. */
export function habitPoints(tracker: Tracker, day: TrackerDay | undefined): number {
  const points = karmaOf(tracker)
  if (!day || day.count === 0 || points === 0) return 0
  const value =
    tracker.kind === 'check' ? day.count : tracker.kind === 'scale' ? day.sum / day.count : day.sum
  // A deliberate nought -- not done, no drinks, no minutes -- is a day it
  // did not happen, for every kind.
  if (day.sum <= 0) return 0
  const target = dailyTarget(tracker)
  // Gains: kept, which includes the tiny version -- a hard day done small is
  // still a day done. Losses: only a value over the maximum is a slip.
  if (points > 0) return !target || keptBy(target, value) ? points : 0
  return !target || (target.max != null && value > target.max) ? points : 0
}

/** Score a day from its deeds -- `KarmaDay::score`. */
export function scoreDay(date: string, deeds: Deed[]): KarmaDay {
  const gains = new Map<DeedKind, number>()
  let lost = 0
  for (const d of deeds) {
    // `return` is a gain like any other, held to its own cap below.
    if (d.points >= 0) gains.set(d.kind, (gains.get(d.kind) ?? 0) + d.points)
    else lost += d.points
  }
  // One bad day should not undo weeks. The deeds still list every slip.
  lost = Math.max(lost, LOSS_FLOOR)
  let earned = 0
  for (const [kind, sum] of gains) earned += Math.min(sum, DEED_CAPS[kind])
  earned = Math.min(earned, DAY_CEILING)
  const sorted = [...deeds].sort(
    (a, b) => Number(b.points >= 0) - Number(a.points >= 0) || b.points - a.points,
  )
  return { date, earned, lost, net: earned + lost, deeds: sorted }
}

/** "+5", "−20", "0": a signed number the way a person reads one, with a
 *  real minus sign rather than a hyphen. */
export function signed(n: number): string {
  if (n > 0) return `+${n.toLocaleString()}`
  if (n < 0) return `−${Math.abs(n).toLocaleString()}`
  return '0'
}

/**
 * Which step of the heatmap a day's net falls on: `1..4` above zero,
 * `-1..-4` below, `0` for a day that came to nothing either way.
 *
 * Fixed bands rather than a scale fitted to the busiest day, so a square
 * means the same thing in March as in June, and a quiet fortnight does not
 * make an ordinary day look like a great one. The bands follow the day's
 * ceiling: a quarter of a well-lived day is a step.
 */
export function karmaLevel(net: number): number {
  if (net === 0) return 0
  const step = Math.min(4, Math.ceil(Math.abs(net) / (DAY_CEILING / 4)))
  return net > 0 ? step : -step
}

/** What the Karma card says beside its squares. */
export interface KarmaSummary {
  /** This week's net so far: from the week's first day, as the locale has
   *  it and the heatmap's columns start, through today. */
  week: number
  /** The best day's net, or `null` before any day has come out above zero. */
  best: number | null
  /** Days in a row that came out above zero, up to today -- or up to
   *  yesterday while today has not yet, so a run is not broken at breakfast. */
  streak: number
}

/** `days` are a report's days, oldest first, holding only days with anything
 *  in them; `weekStart` is 0 for Sunday, as `localeWeekStart` gives it. */
export function karmaSummary(days: KarmaDay[], today: string, weekStart: number): KarmaSummary {
  const net = new Map(days.map((d) => [d.date, d.net]))
  const weekFrom = startOfWeek(today, weekStart)
  let week = 0
  let best: number | null = null
  for (const d of days) {
    if (d.date >= weekFrom && d.date <= today) week += d.net
    if (d.net > 0 && (best === null || d.net > best)) best = d.net
  }
  let at = (net.get(today) ?? 0) > 0 ? today : addDays(today, -1)
  let streak = 0
  while ((net.get(at) ?? 0) > 0) {
    streak++
    at = addDays(at, -1)
  }
  return { week, best, streak }
}

// ── Ranks, Siddhis, returns, the loss floor ─────────────────────────────
// Mirrors `jatayu_core::karma` (rules version 2). Contract laid first.

/** What coming back to a habit after a real miss earns. */
export const RETURN_POINTS = 5
/** The most a day can lose. */
export const LOSS_FLOOR = -40

/** The lifetime Karma each rank is reached at. */
export const RANK_THRESHOLDS: Record<Rank, number> = {
  shishya: 0,
  abhyasi: 300,
  sadhaka: 1000,
  tapasvi: 2500,
  yogi: 5000,
  muni: 9000,
  siddha: 15000,
}

/** The ranks as written. */
export const RANK_NAMES: Record<Rank, string> = {
  shishya: 'Shishya',
  abhyasi: 'Abhyasi',
  sadhaka: 'Sadhaka',
  tapasvi: 'Tapasvi',
  yogi: 'Yogi',
  muni: 'Muni',
  siddha: 'Siddha',
}

/** The rank `total` lifetime Karma reaches. */
export function rankFor(total: number): Rank {
  let out: Rank = RANKS[0]
  for (const r of RANKS) if (total >= RANK_THRESHOLDS[r]) out = r
  return out
}

/** A rank, what comes after it, and the Karma still to go. */
export interface Standing {
  rank: Rank
  next: Rank | null
  /** Lifetime Karma still to go to `next`; `null` at the top. */
  toNext: number | null
}

/**
 * Where `total` stands. A rank is never lost, so `reached` -- the highest
 * rank already earned, when the caller knows it -- holds the rank up if
 * `total` has since dipped below its threshold.
 */
export function standingFor(total: number, reached?: Rank | null): Standing {
  const earned = rankFor(total)
  const rank = reached && RANKS.indexOf(reached) > RANKS.indexOf(earned) ? reached : earned
  const next = RANKS[RANKS.indexOf(rank) + 1] ?? null
  return {
    rank,
    next,
    toNext: next ? Math.max(0, RANK_THRESHOLDS[next] - total) : null,
  }
}

/** Each Siddhi's title. */
export const SIDDHI_TITLES: Record<Siddhi, string> = {
  firstGoodDay: 'A good day',
  threeReturns: 'Came back, three times',
  fourWeeks: 'Four weeks kept',
  thirtyEntries: 'Thirty pages',
  fiftyGoodDays: 'Fifty good days',
  goalDone: 'A goal reached',
  fullWeek: 'A full week',
  hundredTasks: 'A hundred things done',
}

/** What earns each Siddhi. */
export const SIDDHI_EARNED_BY: Record<Siddhi, string> = {
  firstGoodDay: 'A day that came to 50 Karma or more.',
  threeReturns: 'Coming back to a habit after missing it, three times.',
  fourWeeks: 'Keeping one habit on 24 of 28 days.',
  thirtyEntries: 'Writing in the journal on 30 days.',
  fiftyGoodDays: 'Fifty days that earned something.',
  goalDone: 'Marking a goal done.',
  fullWeek: 'Seven days in a row that each earned something.',
  hundredTasks: 'Finishing a hundred tasks.',
}
