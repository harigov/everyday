// Words for feedback: the line about a meeting's talk time and the name of
// what a note is about. Pure, so they can be checked without a window.

import type { GrowthAbout, TalkStats } from './types'

function count(n: number, one: string, many = `${one}s`): string {
  return `${n} ${n === 1 ? one : many}`
}

/** A stretch of minutes in a few words: "under a minute", "4 min". */
function stretch(minutes: number): string {
  if (minutes < 1) return 'under a minute'
  return `${Math.round(minutes)} min`
}

/**
 * "You spoke 64% of the words · asked 3 questions (others 9) · longest
 * stretch 4 min". A call with no words of yours says so rather than a 0%.
 */
export function talkLine(stats: TalkStats): string {
  const parts: string[] = []
  if (stats.yourWords + stats.theirWords === 0) {
    parts.push('No words were spoken')
  } else if (stats.yourWords === 0) {
    parts.push('You did not speak')
  } else {
    parts.push(`You spoke ${Math.round(stats.yourShare * 100)}% of the words`)
  }
  parts.push(`asked ${count(stats.yourQuestions, 'question')} (others ${stats.theirQuestions})`)
  if (stats.longestMinutes > 0) parts.push(`longest stretch ${stretch(stats.longestMinutes)}`)
  return parts.join(' · ')
}

/** What a note is about, in a few words. */
export function aboutLabel(about: GrowthAbout): string {
  switch (about.type) {
    case 'person':
      return about.name?.trim() || about.email
    case 'meeting':
      return `the meeting “${about.title}”`
    case 'story':
      return `“${about.title}”`
  }
}
