// What a driven goal looks like in words. Shared by the goals pane and the
// card on a goal.

import { activityName } from './health'
import type { Activity, DriveStage, Forecast, Goal, WorkoutMeasure } from './types'

export const STAGE_LABELS: Record<DriveStage, string> = {
  kickoff: 'Planning',
  underWay: 'Under way',
  paused: 'Paused',
  finished: 'Finished',
}

export const FORECAST_LABELS: Record<Forecast, string> = {
  onTrack: 'On track',
  atRisk: 'At risk',
  offTrack: 'Off track',
}

/** The latest forecast a driven goal has been given, if it has had a review. */
export function latestForecast(goal: Goal): Forecast | null {
  const reviews = goal.drive?.reviews ?? []
  return reviews.length ? reviews[reviews.length - 1]!.forecast : null
}

// Both say "goal" on purpose: the word is what brings the assistant's goal
// tools into the conversation from its first step.
export function kickoffMessage(goal: Goal): string {
  return `Let's plan how you'll drive my goal “${goal.title}”.`
}

export function talkMessage(goal: Goal): string {
  return `Let's talk about my goal “${goal.title}”: how it is going, and whether the plan still fits.`
}

/** The activities a workouts measure can be narrowed to, running first. */
export const WORKOUT_ACTIVITIES: Activity[] = [
  'running',
  'walking',
  'hiking',
  'cycling',
  'swimming',
  'rowing',
  'strength_training',
  'yoga',
  'pilates',
  'hiit',
  'dance',
  'martial_arts',
  'tennis',
  'soccer',
  'basketball',
  'golf',
]

export const WORKOUT_MEASURES: { id: WorkoutMeasure; label: string; unit: string }[] = [
  { id: 'sessions', label: 'Sessions', unit: '' },
  { id: 'minutes', label: 'Minutes', unit: 'min' },
  { id: 'kilometres', label: 'Kilometres', unit: 'km' },
]

/** "Running from Health", "Workouts from Health": a name for what is counted. */
export function workoutsName(activity: Activity | null | undefined): string {
  return activity ? `${activityName(activity)} from Health` : 'Workouts from Health'
}
