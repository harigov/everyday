// The getting-to-know-you interview: the questions' chips, and the draft made
// from the answers when no model is there to write one.
//
// Pure on purpose. The writes the draft turns into -- settings, areas, goals,
// habits, people -- are in `components/interview/apply.ts`, which reaches for
// the application's stores; this file reads nothing and calls nothing, so the
// wording rules can be checked on their own (`scripts/interview.test.mjs`).
//
// The draft here is the fallback, not a worse version of the model's: it says
// only what the person said, in their own words where it can, and invents
// nothing. A person on a plane with no model configured still ends the
// interview with a soul that is theirs.

import type { InterviewAnswers, InterviewDraft, Weekday } from './types'

export interface Chip {
  id: string
  label: string
  /** One line saying what choosing it means, where the label alone would not. */
  hint?: string
}

/** How it talks: several may be chosen, and each becomes a sentence of the soul. */
export const TONES: (Chip & { says: string })[] = [
  { id: 'brief', label: 'Brief', says: 'Keep replies short.' },
  { id: 'thorough', label: 'Thorough', says: 'Be thorough: give the reasoning and the detail.' },
  { id: 'warm', label: 'Warm', says: 'Be warm and friendly.' },
  { id: 'direct', label: 'Direct', says: 'Be direct and blunt; do not soften things.' },
  { id: 'gentle', label: 'Gentle', says: 'Be gentle when something is hard to hear.' },
  { id: 'formal', label: 'Formal', says: 'Keep a formal tone.' },
  { id: 'casual', label: 'Casual', says: 'Keep it casual, like a friend.' },
  { id: 'funny', label: 'Funny', says: 'Be light and funny where it fits.' },
  { id: 'serious', label: 'Serious', says: 'Stay serious; no jokes.' },
]

/** How hard it pushes: one choice, and the same three the Assistant's settings offer. */
export const PUSHES: (Chip & { says: string })[] = [
  {
    id: 'gentle',
    label: 'Gently',
    hint: 'Mentions things once and lets them go.',
    says: 'Go gently: mention things once and let them go.',
  },
  {
    id: 'steady',
    label: 'Steadily',
    hint: 'Checks back now and then.',
    says: 'Check back on things now and then.',
  },
  {
    id: 'firm',
    label: 'Firmly',
    hint: 'Keeps at it until it is done.',
    says: 'Push me when I put things off.',
  },
]

export const INTERESTS: Chip[] = [
  { id: 'politics', label: 'Politics' },
  { id: 'world-news', label: 'World news' },
  { id: 'local-news', label: 'Local news' },
  { id: 'sports', label: 'Sports' },
  { id: 'film-tv', label: 'Film & TV' },
  { id: 'music', label: 'Music' },
  { id: 'books', label: 'Books' },
  { id: 'technology', label: 'Technology' },
  { id: 'science', label: 'Science' },
  { id: 'business', label: 'Business & finance' },
  { id: 'health', label: 'Health & fitness' },
  { id: 'food', label: 'Food & cooking' },
  { id: 'travel', label: 'Travel' },
  { id: 'gaming', label: 'Gaming' },
  { id: 'art', label: 'Art & design' },
  { id: 'fashion', label: 'Fashion' },
]

/**
 * What a hobby is called in a sentence ("I enjoy running") and, for the ones
 * that are done on some days rather than owned, the habit it could become.
 */
export const HOBBIES: (Chip & { noun: string; habit?: string })[] = [
  { id: 'running', label: 'Running', noun: 'running', habit: 'Run' },
  { id: 'walking', label: 'Walking', noun: 'walking', habit: 'Walk' },
  { id: 'cycling', label: 'Cycling', noun: 'cycling', habit: 'Cycle' },
  { id: 'gym', label: 'Gym', noun: 'the gym', habit: 'Gym' },
  { id: 'yoga', label: 'Yoga', noun: 'yoga', habit: 'Yoga' },
  { id: 'reading', label: 'Reading', noun: 'reading', habit: 'Read' },
  { id: 'writing', label: 'Writing', noun: 'writing', habit: 'Write' },
  { id: 'cooking', label: 'Cooking', noun: 'cooking' },
  { id: 'gardening', label: 'Gardening', noun: 'gardening' },
  { id: 'music', label: 'Playing music', noun: 'playing music', habit: 'Practise music' },
  { id: 'photography', label: 'Photography', noun: 'photography' },
  { id: 'gaming', label: 'Gaming', noun: 'gaming' },
  { id: 'travel', label: 'Travel', noun: 'travel' },
  { id: 'crafts', label: 'Crafts', noun: 'crafts' },
  { id: 'volunteering', label: 'Volunteering', noun: 'volunteering' },
]

export const WEEKDAYS: { id: Weekday; label: string; long: string }[] = [
  { id: 'mon', label: 'Mon', long: 'Monday' },
  { id: 'tue', label: 'Tue', long: 'Tuesday' },
  { id: 'wed', label: 'Wed', long: 'Wednesday' },
  { id: 'thu', label: 'Thu', long: 'Thursday' },
  { id: 'fri', label: 'Fri', long: 'Friday' },
  { id: 'sat', label: 'Sat', long: 'Saturday' },
  { id: 'sun', label: 'Sun', long: 'Sunday' },
]

/** The service's bounds: a profile's about and the soul. */
export const MAX_ABOUT_BYTES = 4000
export const MAX_SOUL_BYTES = 8000
const MAX_GOALS = 5
const MAX_HABITS = 3
const MAX_PRIORITY_CHARS = 600

/** `text` cut to at most `max` UTF-8 bytes, at a whole character. */
export function fitBytes(text: string, max: number): string {
  const enc = new TextEncoder()
  if (enc.encode(text).length <= max) return text
  let out = ''
  for (const ch of text) {
    if (enc.encode(out + ch).length > max) break
    out += ch
  }
  return out.trimEnd()
}

/** Split on commas and line breaks, dropping blanks and repeats. */
export function splitList(text: string): string[] {
  const seen = new Set<string>()
  const out: string[] = []
  for (const part of text.split(/[\n,;]+/)) {
    const t = part.trim()
    if (t && !seen.has(t.toLowerCase())) {
      seen.add(t.toLowerCase())
      out.push(t)
    }
  }
  return out
}

/** A sentence-final stop added where the person's own words lack one. */
function sentence(text: string): string {
  const t = text.trim()
  if (!t) return ''
  return /[.!?]$/.test(t) ? t : `${t}.`
}

/** "a, b and c". */
export function joinWords(words: string[]): string {
  if (words.length <= 1) return words.join('')
  return `${words.slice(0, -1).join(', ')} and ${words[words.length - 1]}`
}

/** "Monday to Friday", "Monday, Wednesday and Friday": runs of three or more collapse. */
export function describeDays(days: string[]): string {
  const idx = WEEKDAYS.map((d, i) => (days.includes(d.id) ? i : -1)).filter((i) => i >= 0)
  const parts: string[] = []
  let at = 0
  while (at < idx.length) {
    let end = at
    while (end + 1 < idx.length && idx[end + 1] === idx[end]! + 1) end++
    const first = WEEKDAYS[idx[at]!]!.long
    const last = WEEKDAYS[idx[end]!]!.long
    if (end - at >= 2) parts.push(`${first} to ${last}`)
    else for (let i = at; i <= end; i++) parts.push(WEEKDAYS[idx[i]!]!.long)
    at = end + 1
  }
  return joinWords(parts)
}

/** The goals an obvious word points at. Anything else is "Myself". */
const AREA_WORDS: [string, RegExp][] = [
  [
    'Family',
    /\b(family|kids?|child(ren)?|wife|husband|partner|parents?|mother|father|mum|mom|dad|son|daughter|sister|brother)\b/i,
  ],
  [
    'Health',
    /\b(health|fitness|weight|run(ning)?|exercise|sleep|doctor|diet|gym|marathon|drinking|smoking)\b/i,
  ],
  ['Friends', /\b(friends?|social|catch up with)\b/i],
  [
    'Work',
    /\b(work|job|career|client|clients|business|company|boss|promotion|launch|ship|project|team)\b/i,
  ],
]

/** Which area a priority line belongs under, by name. */
export function areaFor(line: string): string {
  for (const [name, words] of AREA_WORDS) if (words.test(line)) return name
  return 'Myself'
}

/** One priority per line, bullets and numbers off, each cut to a sane length. */
export function priorityLines(priorities: string): string[] {
  return priorities
    .split('\n')
    .map((l) => l.replace(/^\s*(?:[-*•]+|\d+[.)])\s*/, '').trim())
    .filter(Boolean)
    .map((l) => (l.length > MAX_PRIORITY_CHARS ? l.slice(0, MAX_PRIORITY_CHARS).trimEnd() : l))
}

/** Interests as the feed's ranking reads them: one phrase each, chips first. */
export function interestPhrases(a: InterviewAnswers): string[] {
  const chips = a.interests.map((id) => INTERESTS.find((c) => c.id === id)?.label).filter(Boolean)
  return [...(chips as string[]), ...splitList(a.interestsMore)]
}

/** The soul, from the chips and the person's words. */
export function composeSoul(a: InterviewAnswers): string {
  const lines: string[] = []
  const name = a.callMe.trim()
  if (name) lines.push(`Call me ${name}.`)
  for (const id of a.tone) {
    const says = TONES.find((t) => t.id === id)?.says
    if (says) lines.push(says)
  }
  const push = PUSHES.find((p) => p.id === a.push)
  if (push && push.id !== 'steady') lines.push(push.says)
  const dislikes = a.dislikes.trim()
  if (dislikes) lines.push(`Never do what annoys me: ${sentence(dislikes)}`)
  const language = a.language.trim()
  if (language) lines.push(`Reply in ${language}.`)
  const more = a.soulMore.trim()
  if (more) lines.push(more)
  return fitBytes(lines.join(' '), MAX_SOUL_BYTES)
}

/** About you, as sentences the assistant reads in the person's voice. */
export function composeAbout(a: InterviewAnswers): string {
  const out: string[] = []
  const city = a.city.trim()
  if (city) out.push(`I live in ${city}.`)
  if (a.wake && a.sleep)
    out.push(`I usually wake around ${a.wake} and go to bed around ${a.sleep}.`)
  else if (a.wake) out.push(`I usually wake around ${a.wake}.`)
  else if (a.sleep) out.push(`I usually go to bed around ${a.sleep}.`)
  const days = describeDays(a.workDays)
  if (days) {
    out.push(
      a.workStart && a.workEnd
        ? `I work ${days}, ${a.workStart} to ${a.workEnd}.`
        : `I work ${days}.`,
    )
  } else if (a.workStart && a.workEnd) {
    out.push(`My working hours are ${a.workStart} to ${a.workEnd}.`)
  }
  if (a.scheduleMore.trim()) out.push(sentence(a.scheduleMore))
  const family = a.family
    .filter((f) => f.name.trim())
    .map((f) =>
      f.relationship.trim() ? `${f.name.trim()} (${f.relationship.trim()})` : f.name.trim(),
    )
  if (family.length) out.push(`My family: ${joinWords(family)}.`)
  if (a.familyMore.trim()) out.push(sentence(a.familyMore))
  const interests = a.interests
    .map((id) => INTERESTS.find((c) => c.id === id)?.label.toLowerCase())
    .filter(Boolean) as string[]
  if (interests.length) out.push(`I follow ${joinWords(interests)}.`)
  if (a.interestsMore.trim()) out.push(`I especially follow ${sentence(a.interestsMore)}`)
  const hobbies = a.hobbies
    .map((id) => HOBBIES.find((c) => c.id === id)?.noun)
    .filter(Boolean) as string[]
  if (hobbies.length) out.push(`I enjoy ${joinWords(hobbies)}.`)
  if (a.hobbiesMore.trim()) out.push(sentence(a.hobbiesMore))
  return fitBytes(out.join(' '), MAX_ABOUT_BYTES)
}

/**
 * A draft made without a model: the soul and the about-you from the words
 * above, the first priority line as this month's, the lines as goals, and the
 * hobbies that are done on some days as habits.
 */
export function composeDraft(a: InterviewAnswers): InterviewDraft {
  const lines = priorityLines(a.priorities)
  const habits = a.hobbies
    .map((id) => HOBBIES.find((h) => h.id === id)?.habit)
    .filter((h): h is string => !!h)
    .slice(0, MAX_HABITS)
    .map((name) => ({ name, perWeek: 3 }))
  return {
    soul: composeSoul(a),
    about: composeAbout(a),
    month: lines[0] ?? '',
    goals: lines.slice(0, MAX_GOALS).map((title) => ({ title, area: areaFor(title) })),
    habits,
  }
}

/** `HH:MM` plus `minutes`, wrapping past midnight; empty when `at` is not a time. */
export function addMinutes(at: string, minutes: number): string {
  const m = /^(\d{1,2}):(\d{2})$/.exec(at)
  if (!m) return ''
  const total = (Number(m[1]) * 60 + Number(m[2]) + minutes + 1440 * 2) % 1440
  const p = (n: number) => String(n).padStart(2, '0')
  return `${p(Math.floor(total / 60))}:${p(total % 60)}`
}

/** `text` added to `existing` after a blank line, unless it is already there. */
export function appendUnique(existing: string, text: string): string {
  const have = existing.trim()
  const add = text.trim()
  if (!add) return existing
  if (!have) return add
  if (have.includes(add)) return existing
  return `${have}\n\n${add}`
}

/** A birthday the Contacts shelf can hold: `YYYY-MM-DD` only, else nothing. */
export function shelfBirthday(birthday: string): string {
  return /^\d{4}-\d{2}-\d{2}$/.test(birthday.trim()) ? birthday.trim() : ''
}
