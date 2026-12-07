// An episode's topics and ads, for the player: what is being talked about
// now, a list to jump from, the stretches the scrubber draws, and Skip ad.
// See `docs/plans/podcast-topics.md`.
//
// The service finds them (`news::topics`) only for an episode somebody is
// listening to, and keeps them on its story (`Story.topics`); this store reads
// the story of whatever the player has loaded, follows it as it changes (a
// `story` change for it, the work list while its transcript or topics are
// being made), and answers the questions the player's components ask. It asks
// for topics only when somebody presses Find (`find`): playing is what asks
// otherwise, on the service's side.
//
// With "Skip ads by themselves" on (Settings → Feed, `skipAds`), an ad is
// stepped over as it begins -- once: an ad somebody went back into on purpose
// plays -- and `skipped` holds it for a few seconds so the player can offer to
// go back.
//
// CONTRACT (laid by the supervisor; agent D1 implements the bodies, agent E
// codes the components against the public names): keep every public name and
// signature below.

import type { AdBreak, EpisodeTopics, Topic } from './types'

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

class Topics {
  /** The topics and ads of what is playing, when it is an episode that has them. */
  current = $state<EpisodeTopics | null>(null)
  state = $state<TopicsState>('none')
  /** Why they could not be found, in a sentence, while `state` is `failed`. */
  error = $state<string | null>(null)
  /** How far the transcript has got, 0 to 1, while `state` is `transcribing`, when known. */
  transcribing = $state<number | null>(null)
  /** An ad stepped over by itself a moment ago, to offer going back to. */
  skipped = $state<AdBreak | null>(null)

  /** The topics, in order. Empty when there are none. */
  get list(): Topic[] {
    return this.current?.topics ?? []
  }

  /** The ads, in order. */
  get ads(): AdBreak[] {
    return this.current?.ads ?? []
  }

  /** The place in `list` of the topic playing, or -1. */
  get index(): number {
    return -1
  }

  /** The topic playing, or `null`. */
  get topic(): Topic | null {
    return this.list[this.index] ?? null
  }

  /** Where topic `index` ends, in ms: where the next begins, the last at the end. */
  endOf(index: number): number {
    void index
    return 0
  }

  /** The ad playing now, or `null`. */
  get ad(): AdBreak | null {
    return null
  }

  /** How long the ad playing has left, in ms; 0 when none is playing. */
  get adLeftMs(): number {
    return 0
  }

  /** The scrubber's stretches over `durationMs`: every topic, with each ad as its own. */
  segments(durationMs: number): Segment[] {
    void durationMs
    return []
  }

  /** Step over the ad playing, counting it as heard. */
  skipAd(): void {}

  /** Go back to the ad stepped over by itself (`skipped`). */
  undoSkip(): void {}

  /** Jump to topic `index`. */
  play(index: number): void {
    void index
  }

  /** The next topic. Nothing after the last. */
  next(): void {}

  /** The start of the topic playing, or the one before when it has only just begun. */
  previous(): void {}

  /** Whether Find is worth offering: an episode with no topics that can have them. */
  get canFind(): boolean {
    return false
  }

  /** Ask for the topics of what is playing now, or again (`find_topics`). */
  async find(): Promise<void> {}
}

export const topics = new Topics()
