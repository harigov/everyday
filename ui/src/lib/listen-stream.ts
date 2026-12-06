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
