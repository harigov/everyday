// The pure rules behind an episode's topics and ads in the player: which
// topic is playing, which ad, where a topic ends, the stretches the scrubber
// draws, and what the store's state is. See `docs/plans/podcast-topics.md`.
//
// Here rather than in `topics.svelte.ts` so they are tested on their own
// (`scripts/topics.test.mjs`): none of them throws when it is wrong, and all
// of them are something somebody sees or hears wrongly -- a topic named a
// second early, an ad drawn over the wrong stretch, a skip that lands in the
// middle of the next one.

import { formatDuration } from './podcast'
import type { AdBreak, EpisodeTopics, Span, Topic, WorkItem } from './types'

/** What is known of the topics of what is playing. */
export type TopicsState =
  /** Nothing playing, or what is playing is no episode. */
  | 'none'
  /** Switched off in Settings → Feed. */
  | 'off'
  /** Not asked for yet: playing for a while asks, and so does Find. */
  | 'waiting'
  /** Its transcript is being made; the topics follow. */
  | 'transcribing'
  /** Being found. */
  | 'finding'
  /** Found: `current` has them. */
  | 'ready'
  /** Could not be found: `error` says why. */
  | 'failed'

/** One stretch of the scrubber: a topic, or an ad inside one. */
export interface Segment {
  startMs: number
  endMs: number
  kind: 'topic' | 'ad'
  /** The topic's place in `list`, or the ad's in `ads`. */
  index: number
}

/**
 * How long an episode must have been heard before the service counts it as
 * being listened to, and so asks for its topics: the service's own
 * `news::topics::LISTENING_MS`, which this must match.
 */
export const LISTENING_MS = 20_000

/**
 * How far the position may move between two ticks and still be playing
 * across an ad's start rather than jumping to it -- somebody seeking to it on
 * purpose, whose ad then plays. A few ticks of the clock at the fastest
 * speed, so a tick that lands late still counts.
 */
export const ENTER_MS = 3_000

/** Within this of a topic's start, "previous" goes to the topic before. */
export const PREVIOUS_MS = 5_000

/**
 * The place of the topic playing at `ms`: the last that began at or before
 * it, as the service's `EpisodeTopics::topic_at`. -1 when there are none, or
 * when `ms` is before the first.
 */
export function topicIndexAt(list: readonly Topic[], ms: number): number {
  let low = 0
  let high = list.length - 1
  let found = -1
  while (low <= high) {
    const mid = (low + high) >> 1
    if (list[mid]!.startMs <= ms) {
      found = mid
      low = mid + 1
    } else {
      high = mid - 1
    }
  }
  return found
}

/** The ad playing at `ms`, from its first moment up to (not including) its end. */
export function adAt(ads: readonly AdBreak[], ms: number): AdBreak | null {
  return ads.find((ad) => ad.startMs <= ms && ms < ad.endMs) ?? null
}

/**
 * Where topic `index` ends, in ms: where the next begins, the last at
 * `durationMs` (or its own start while the length is not known). 0 for a
 * place that is no topic.
 */
export function endOf(list: readonly Topic[], index: number, durationMs: number): number {
  const topic = list[index]
  if (!topic || index < 0) return 0
  const next = list[index + 1]
  if (next) return next.startMs
  return Math.max(durationMs, topic.startMs)
}

/** Where "next topic" goes from `ms`: the start of the one after it, `null` after the last. */
export function nextStart(list: readonly Topic[], ms: number): number | null {
  return list[topicIndexAt(list, ms) + 1]?.startMs ?? null
}

/**
 * Where "previous topic" goes from `ms`: back to the start of the topic
 * playing once it has been going for more than `PREVIOUS_MS`, as a CD
 * player's back button does, else to the start of the one before it (the
 * first's own start when it is the first). Before the first, the very start.
 * `null` when there are no topics.
 */
export function previousStart(list: readonly Topic[], ms: number): number | null {
  if (list.length === 0) return null
  const index = topicIndexAt(list, ms)
  if (index < 0) return 0
  const start = list[index]!.startMs
  if (ms - start > PREVIOUS_MS || index === 0) return start
  return list[index - 1]!.startMs
}

/**
 * The scrubber's stretches over `durationMs`, in time order: every topic from
 * its start to the next's (the first from the very start, the last to the
 * end), with each ad cut out of the topic it falls in as a stretch of its own
 * -- which can leave a topic as two stretches with the same `index`, either
 * side of an ad. Together they cover the whole length once; nothing past the
 * end is drawn, and an ad that overlaps the one before begins where it ends.
 * Empty while the length is not known, or when there are no topics.
 */
export function segmentsOf(
  topics: readonly Topic[],
  ads: readonly AdBreak[],
  durationMs: number,
): Segment[] {
  if (!(durationMs > 0) || topics.length === 0) return []
  const within = (ms: number) => Math.min(Math.max(ms, 0), durationMs)

  const breaks: Segment[] = []
  let after = 0
  const order = ads.map((ad, index) => ({ ad, index })).sort((a, b) => a.ad.startMs - b.ad.startMs)
  for (const { ad, index } of order) {
    const startMs = Math.max(within(ad.startMs), after)
    const endMs = within(ad.endMs)
    if (endMs <= startMs) continue
    breaks.push({ startMs, endMs, kind: 'ad', index })
    after = endMs
  }

  const pieces: Segment[] = []
  topics.forEach((topic, index) => {
    const from = index === 0 ? 0 : within(topic.startMs)
    const to = index + 1 < topics.length ? within(topics[index + 1]!.startMs) : durationMs
    let at = from
    for (const ad of breaks) {
      if (ad.endMs <= at || ad.startMs >= to) continue
      if (ad.startMs > at) pieces.push({ startMs: at, endMs: ad.startMs, kind: 'topic', index })
      at = Math.max(at, ad.endMs)
    }
    if (at < to) pieces.push({ startMs: at, endMs: to, kind: 'topic', index })
  })

  return [...pieces, ...breaks].sort((a, b) => a.startMs - b.startMs)
}

/** How much of a recording `heard` covers, in ms. The spans are the service's, merged. */
export function heardMs(heard: readonly Span[] | null | undefined): number {
  return (heard ?? []).reduce((sum, span) => sum + Math.max(0, span.endMs - span.startMs), 0)
}

/** What decides the store's state, gathered so the rule can be tried alone. */
export interface StateInputs {
  /** An episode's story is what the player has loaded, and has been read. */
  episode: boolean
  topics: EpisodeTopics | null
  /** Settings → Feed's "Find topics and ads": off only when it says so. */
  on: boolean
  /** The work list's transcript of the episode, if it has one. */
  transcript?: WorkItem | null
  /** The work list's finding of its topics, if it has one. */
  finding?: WorkItem | null
  /** Find was pressed, and the work list has not been read since. */
  asking?: boolean
}

function active(item: WorkItem | null | undefined): boolean {
  return item?.state === 'waiting' || item?.state === 'working'
}

/**
 * The store's state. Found topics are shown whatever the setting says. Off
 * means off unless somebody asked anyway -- a Find, or a finding still on the
 * list -- and then what the list says wins: the transcript while it is being
 * made (the topics follow it), the finding, its failure, the transcript's
 * failure. Otherwise they are waiting for somebody to listen for long enough,
 * or to press Find.
 */
export function topicsState(inputs: StateInputs): TopicsState {
  if (!inputs.episode) return 'none'
  if (inputs.topics) return 'ready'
  const asked = !!inputs.asking || !!inputs.finding
  if (!inputs.on && !asked) return 'off'
  if (active(inputs.transcript)) return 'transcribing'
  if (inputs.asking || active(inputs.finding)) return 'finding'
  if (inputs.finding?.state === 'failed') return 'failed'
  // The topics wait on a transcript that could not be made: say so, and let
  // Find ask for both again.
  if (inputs.transcript?.state === 'failed') return 'failed'
  return 'waiting'
}

/** "Ad · 0:42 left": rounded up, so it never says 0:00 while the ad still plays. */
export function adLeftLabel(leftMs: number): string {
  const whole = Math.ceil(Math.max(0, leftMs) / 1000) * 1000
  return `Ad · ${formatDuration(whole)} left`
}

/** What the player says after stepping over an ad by itself. */
export function skippedLabel(ad: Pick<AdBreak, 'sponsor'>): string {
  const sponsor = ad.sponsor?.replace(/\s+/g, ' ').trim()
  return sponsor ? `Skipped an ad for ${sponsor}` : 'Skipped an ad'
}
