// What Health's panes that look at a day or a stretch of time say to a
// phone's top bar: where they are in time, the way to move, and the way back
// to now. HealthView says it for the panes, and a page opened over one that
// still has the stretch in its header (a measurement) says it again, since a
// page's bar takes the place of the one under it.

import { HEALTH_RANGES, health, type HealthRange } from './health.svelte'
import { dateFormat } from './format'
import { startOfDay, todayIso } from './time'
import type { TopBarAction, TopBarSpec } from './topbar'

export const RANGE_LABELS: Record<HealthRange, string> = {
  week: 'Week',
  month: 'Month',
  quarter: '3 months',
  year: 'Year',
}

const shortDay = dateFormat({ weekday: 'short', month: 'short', day: 'numeric' })

/** A day as the bar names it: "Wed, Nov 25". */
export const dayName = (iso: string) => shortDay.format(startOfDay(iso))

/** The day, or the stretch -- a week, a month -- with the buttons that move
 *  it. `day` is one day at a time (Today); otherwise the window the ranged
 *  panes share, whose size is the title's views. */
export function timeBar(day: boolean): Pick<TopBarSpec, 'detail' | 'views' | 'step'> & {
  today: TopBarAction | false
} {
  return {
    detail: day ? dayName(health.date || todayIso()) : health.rangeLabel,
    views: day
      ? undefined
      : () =>
          HEALTH_RANGES.map((r) => ({
            label: RANGE_LABELS[r],
            checked: health.range === r,
            run: () => health.setRange(r),
          })),
    step: {
      prev: { label: day ? 'The day before' : 'The one before', run: () => health.step(-1) },
      next: {
        label: day ? 'The day after' : 'The one after',
        run: () => health.step(1),
        disabled: health.atPresent,
      },
    },
    today: !health.atPresent && {
      id: 'today',
      label: 'Today',
      run: () => health.goToday(),
    },
  }
}
