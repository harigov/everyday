// Behaviour checks for the consistency rules in `habits.ts`: the tiny
// version, pauses, shields, returns, and the headline "X of the last 14".
//
// The Rust mirror is `jatayu_core::habit`; these are the cases it is written
// against. Every one is a number that would be quietly wrong, not an
// exception: a tiny day that breaks a chain, a pause that costs a streak, a
// shield that is spent twice.

import { load, makeCheck } from './harness.mjs'

const {
  modules: [h],
  close,
} = await load(['/src/lib/habits.ts'])
const { consistency, keptBy, summarise, MAX_SHIELDS } = h
const { check, finish } = makeCheck()

const tracker = { kind: 'amount', source: { type: 'manual' } }
const walk = { min: 30, per: 'day', tally: 'value', tiny: 5 }
const plain = { min: 30, per: 'day', tally: 'value' }
const ymd = (n) => {
  // Day n counted from 2026-11-01, local.
  const d = new Date(2026, 10, 1 + n)
  const p = (x) => String(x).padStart(2, '0')
  return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())}`
}
const at = (n, sum = 30) => ({ trackerId: 't', date: ymd(n), count: 1, sum, max: sum })
/** Days 0..n-1 all kept, except the ones listed. */
const run = (n, skip = [], sum = 30) =>
  Array.from({ length: n }, (_, i) => i)
    .filter((i) => !skip.includes(i))
    .map((i) => at(i, sum))
const opts = (today, extra = {}) => ({ today: ymd(today), weekStart: 1, ...extra })

// ── keptBy ──
check('within bounds keeps', keptBy(plain, 30), true)
check('short of the minimum does not', keptBy(plain, 29), false)
check('the tiny version keeps', keptBy(walk, 5), true)
check('between tiny and min keeps', keptBy(walk, 12), true)
check('below tiny does not', keptBy(walk, 4), false)
check('nought is never a tiny keep', keptBy({ ...walk, tiny: 0 }, 0), false)
check('over the maximum is not kept, tiny or not', keptBy({ ...walk, max: 60 }, 61), false)
check('a limit is kept at zero', keptBy({ max: 60, per: 'day', tally: 'value' }, 0), true)
check('a limit is inclusive', keptBy({ max: 60, per: 'day', tally: 'value' }, 60), true)
check('a tiny without a minimum is nothing', keptBy({ max: 60, tiny: 5, per: 'day' }, 70), false)

// ── tiny in summarise ──
const window = (from, to, today) => ({ from: ymd(from), to: ymd(to), today: ymd(today) })
{
  const s = summarise([at(0, 5)], tracker, walk, window(0, 0, 1), 1)
  check('a tiny day is met', s.periods[0].state, 'met')
  check('a tiny day still reads short', s.periods[0].standing, 'short')
  const plainS = summarise([at(0, 5)], tracker, plain, window(0, 0, 1), 1)
  check('with no tiny it is missed', plainS.periods[0].state, 'missed')
  const open = summarise([at(1, 5)], tracker, walk, window(1, 1, 1), 1)
  check('today kept small is met, not open', open.periods[0].state, 'met')
}

// ── a pause inside a streak ──
{
  // Kept days 0-2, a four-day pause 3-6, kept 7-8; today is day 8.
  const days = [...run(3), at(7), at(8)]
  const paused = (iso) => iso >= ymd(3) && iso <= ymd(6)
  const s = summarise(days, tracker, plain, window(0, 8, 8), 1, paused)
  check('a pause does not break a streak', s.streak, 5)
  check('paused days are flagged', s.periods.filter((p) => p.paused).length, 4)
  const noPause = summarise(days, tracker, plain, window(0, 8, 8), 1)
  check('without it the gap breaks the streak', noPause.streak, 2)
  const c = consistency(days, tracker, plain, opts(8, { paused }))
  check('paused days are not in "of"', [c.kept, c.of], [5, 5])
}

// ── shields ──
{
  // Seven kept days earn a shield; day 7 is missed and covered; 8 kept.
  const days = run(9, [7])
  const c = consistency(days, tracker, plain, opts(8))
  check('a shield covers one miss', [c.streak, c.shields, c.best], [8, 0, 8])
  check('a covered miss is still not a kept day', [c.kept, c.of], [8, 9])
}
{
  const days = run(10, [7, 8])
  const c = consistency(days, tracker, plain, opts(9))
  check('two misses break it with one shield', c.streak, 1)
  check('and the best is kept', c.best, 7)
}
{
  const c = consistency(run(14), tracker, plain, opts(13))
  check('fourteen in a row earn two shields', c.shields, MAX_SHIELDS)
  const long = consistency(run(30), tracker, plain, opts(29))
  check('never more than the most', long.shields, MAX_SHIELDS)
}
{
  const c = consistency(run(6, []), tracker, plain, opts(5))
  check('six is not enough for a shield', c.shields, 0)
  const missed = consistency(run(4, [1]), tracker, plain, opts(3))
  check('a miss with no shield resets', missed.streak, 2)
}

// ── returns ──
{
  // Kept 0-2, missed 3-4, kept 5-6.
  const days = run(7, [3, 4])
  const c = consistency(days, tracker, plain, opts(6))
  check('two missed then kept is a return', c.returns, 1)
  const one = consistency(run(7, [3]), tracker, plain, opts(6))
  check('one miss is not a return', one.returns, 0)
  const two = consistency(run(12, [3, 4, 8, 9, 10]), tracker, plain, opts(11))
  check('each comeback counts', two.returns, 2)
  const paused = (iso) => iso === ymd(3)
  const withPause = consistency(run(7, [3, 4]), tracker, plain, opts(6, { paused }))
  check('a paused day does not make a miss', withPause.returns, 0)
}

// ── consistency window and the open period ──
{
  const c = consistency(run(20, [2, 15]), tracker, plain, opts(19))
  // The last 14 days are days 6..19; one miss, on day 15.
  check('X of the last 14', [c.kept, c.of], [13, 14])
  check('total counts all', c.total, 18)
  check('lastKept is the last kept day', c.lastKept, ymd(19))
  check('keptNow when today is kept', c.keptNow, true)
}
{
  // Today has nothing yet: not a miss, and not counted.
  const c = consistency(run(10), tracker, plain, opts(10))
  check('the open day is left out until kept', [c.kept, c.of], [10, 10])
  check('not kept yet', c.keptNow, false)
  check('streak carries over an open day', c.streak, 10)
  check('last kept is yesterday', c.lastKept, ymd(9))
}
{
  const c = consistency([], tracker, plain, opts(5))
  check('nothing recorded', [c.kept, c.of, c.streak, c.lastKept, c.keptNow], [0, 0, 0, null, false])
  check('unit', c.unit, 'days')
}

// ── weekly ──
{
  // 2026-11-02 is a Monday (day 1 from Nov 1). Three runs a week, tiny 1.
  const weekly = { min: 3, per: 'week', tally: 'days', tiny: 1 }
  const week = (n, count) => Array.from({ length: count }, (_, i) => at(1 + 7 * n + i))
  // Weeks 0,1 kept (3 days), week 2 one day (tiny keeps), week 3 none, week 4 kept.
  const days = [...week(0, 3), ...week(1, 3), ...week(2, 1), ...week(4, 3)]
  const today = 1 + 7 * 4 + 6
  const c = consistency(days, tracker, weekly, opts(today))
  check('weekly unit', c.unit, 'weeks')
  check('weeks kept of weeks counted', [c.kept, c.of], [4, 5])
  check('a missed week breaks it without a shield', c.streak, 1)
  check('best over the weeks', c.best, 3)
  check('total weeks kept', c.total, 4)
  // The week in progress: a tiny day already keeps it, a strict target waits.
  const strict = { min: 3, per: 'week', tally: 'days' }
  check(
    'a tiny day keeps the open week',
    consistency(days, tracker, weekly, opts(30)).keptNow,
    true,
  )
  const early = consistency(days, tracker, strict, opts(30))
  check('strict: two of three is open, not missed', [early.keptNow, early.of], [false, 4])
  const early3 = consistency(days, tracker, strict, opts(31))
  check('and counts once kept', [early3.keptNow, early3.of], [true, 5])
  const s = consistency(days, tracker, strict, opts(today))
  check('without tiny a one-day week is missed', [s.kept, s.of], [3, 5])
  // Sunday weeks put the Sunday (day 0 = Nov 1) with the Mon-Sat after it.
  const sun = consistency(week(0, 3), tracker, weekly, { today: ymd(8), weekStart: 0 })
  check('weekStart is honoured', sun.of >= 1, true)
}

await close()
finish('habits')
