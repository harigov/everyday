// Listen in a browser on web access: a reading aloud played by the media
// player as an audio file the server is still making, rather than through
// the desktop's speakers (`listen.svelte.ts`). A phone keeps a media element
// playing with its screen locked, with the lock screen's controls and the
// sleep timer, as it does a podcast.
//
// A place in a reading is a sentence: the same text always gives the same
// sentences, so going back or forward one, or picking a reading up after
// its connection was dropped, is a new stream from that sentence. The
// server keeps where each sentence of a stream began (`Timeline`), which is
// how the page knows which one is playing.
//
// See `jatayu_server::listen_stream`.

import { listenTimelineUrl } from './api'
import type { Consumption } from './types'

/** Where each sentence of a stream begins -- `listen_stream::Timeline`. */
export interface Timeline {
  title: string
  /** The sentence the stream began at. */
  from: number
  sentences: { index: number; atMs: number }[]
  notice: string | null
  error: string | null
  done: boolean
}

/** A name for a new stream: what its timeline is asked for by. */
export function newStreamName(): string {
  return `s${Date.now().toString(36)}${Math.random().toString(36).slice(2, 8)}`
}

/** The stream's timeline, or `null` when there is none or it cannot be had. */
export async function fetchTimeline(stream: string): Promise<Timeline | null> {
  try {
    const res = await fetch(listenTimelineUrl(stream), { cache: 'no-store' })
    return res.ok ? ((await res.json()) as Timeline) : null
  } catch {
    return null
  }
}

/** The sentence playing `ms` into a stream: the last to have begun by then,
 *  or the one it began at. */
export function sentenceAt(timeline: Timeline, ms: number): number {
  let at = timeline.from
  for (const mark of timeline.sentences) {
    if (mark.atMs <= ms) at = mark.index
    else break
  }
  return at
}

/**
 * The sentence to begin reading an article aloud at, from its record: where
 * it was left, or the top for one never read aloud. One heard to the end has
 * no place -- the service forgets it when a reading says it finished -- and is
 * heard from the start again; but an article finished some other way (read on
 * screen to the end) and then listened to part way picks up where the
 * listening stopped, so `finished` alone is no reason to start over. On the
 * desktop's speakers and in a browser alike, since a sentence's number is the
 * same in both.
 */
export function resumeSentence(
  stored: Pick<Consumption, 'finished' | 'sentence'> | null | undefined,
): number {
  if (!stored) return 0
  const at = stored.sentence ?? 0
  return Number.isFinite(at) && at > 0 ? Math.floor(at) : 0
}
