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
// The rules themselves -- which topic, which ad, the scrubber's stretches,
// the state -- are pure and live in `topics.ts`, where they are tested.
//
// CONTRACT (laid by the supervisor; agent D1 implements the bodies, agent E
// codes the components against the public names): keep every public name and
// signature below.

import { untrack } from 'svelte'
import { api } from './api'
import { registerApply, type ChangeWithIds } from './live-apply'
import { notify } from './notify.svelte'
import { player } from './player.svelte'
import { findWork } from './podcast'
import { app, errorMessage, isLocked, quietly } from './state.svelte'
import { latest } from './store/latest'
import {
  ENTER_MS,
  LISTENING_MS,
  adAt,
  endOf as endOfTopic,
  heardMs,
  nextStart,
  previousStart,
  segmentsOf,
  topicIndexAt,
  topicsState,
  type Segment,
  type StateInputs,
  type TopicsState,
} from './topics'
import type { AdBreak, Consumption, EpisodeTopics, Story, StoryId, Topic } from './types'
import { upnext } from './upnext.svelte'

export type { Segment, TopicsState } from './topics'

/** How long `skipped` offers the way back to an ad stepped over by itself. */
const SKIPPED_SHOWN_MS = 8_000

/**
 * How many of a waiting episode's first progress records are each followed by
 * a read of the work list: the one the player looks up as it begins, and the
 * first report's answer -- which is when a show that transcribes what is
 * played asks for the transcript. See `#reported`.
 */
const EARLY_READS = 2

/** What an ad is known by within one episode: where it is. */
function adKey(ad: AdBreak): string {
  return `${ad.startMs}-${ad.endMs}`
}

class Topics {
  /** The topics and ads of what is playing, when it is an episode that has them. */
  current = $state<EpisodeTopics | null>(null)
  /**
   * Where they are: worked out, never set -- from the story, Settings → Feed
   * and the work list, so it cannot fall behind any of them (`topicsState`).
   */
  state = $derived.by<TopicsState>(() => topicsState(this.#inputs()))
  /** Why they could not be found, in a sentence, while `state` is `failed`. */
  error = $derived.by<string | null>(() => {
    const story = this.#story
    if (this.state !== 'failed' || story === null) return null
    const finding = findWork(upnext.work, { story }, 'topics')
    if (finding?.state === 'failed') return finding.error || 'The topics could not be found.'
    const transcript = findWork(upnext.work, { story }, 'transcript')
    if (transcript?.state === 'failed') {
      const why = transcript.error ? ` ${transcript.error}` : ''
      return `The topics need a transcript, and it could not be made.${why}`
    }
    return 'The topics could not be found.'
  })
  /** How far the transcript has got, 0 to 1, while `state` is `transcribing`, when known. */
  transcribing = $derived.by<number | null>(() => {
    const story = this.#story
    if (this.state !== 'transcribing' || story === null) return null
    const progress = findWork(upnext.work, { story }, 'transcript')?.progress
    return typeof progress === 'number' ? progress : null
  })
  /** An ad stepped over by itself a moment ago, to offer going back to. */
  skipped = $state<AdBreak | null>(null)

  /** The story the player has loaded, when it is one (not a reading) and the vault is open. */
  #story = $state<StoryId | null>(null)
  /** Whether that story is an episode; `null` until it has been read. */
  #episode = $state<boolean | null>(null)
  /** Whether it has something to find topics in: the downloaded recording, or a transcript. */
  #findable = $state(false)
  /** Find was pressed, and the work list has not been read since. */
  #asking = $state(false)
  /** Which read of the story is the newest; following another story retires them all. */
  #loads = latest()
  /**
   * The ads of this episode that are not to be stepped over by themselves
   * again, by `adKey`: each one already was, once, and one somebody went back
   * to plays.
   */
  #done = new Set<string>()
  /** The position the last time an ad could have begun, to tell playing into one from a jump. */
  #lastAt: number | null = null
  #skippedTimer: ReturnType<typeof setTimeout> | null = null
  /** Whether the lock screen's Skip ad is this store's now. */
  #skipAction = false
  /** The last progress record seen while the episode waited, and the reads it asked for. */
  #lastRecord: Consumption | undefined = undefined
  #reads = 0
  #readListening = false

  constructor() {
    // An episode's topics say what somebody listens to: they go with the key.
    app.onLock(() => this.#reset())
    // A transcript or a finding of this episode is over: what it made is on
    // the story now -- the topics, or a transcript to find them in. A
    // transcript of an episode being listened to is followed by the finding
    // of its topics, so the list is read once more in case that came after.
    upnext.onWorkDone((item) => {
      const story = this.#story
      if (story === null || item.storyId !== story) return
      if (item.kind !== 'topics' && item.kind !== 'transcript') return
      void this.#load(story)
      if (item.kind === 'transcript') void upnext.refreshWork()
    })
    // The story changed: its topics were found (by the service's own asking,
    // or on another device), or went with its last file. Declined, so the
    // Feed still reloads as it always has.
    registerApply(
      'feed',
      (changes) => {
        this.#heard(changes)
        return false
      },
      'topics',
    )
    $effect.root(() => {
      // What the player has loaded, while the vault is open.
      $effect(() => {
        const open = app.screen === 'main'
        const loaded = player.current
        const story =
          open && loaded && !loaded.reading && loaded.what.type === 'story' ? loaded.what.id : null
        untrack(() => this.#follow(story))
      })
      // While the topics wait, what each progress report may have started.
      $effect(() => {
        const story = this.#story
        if (story === null || this.state !== 'waiting') return
        const record = upnext.progressOf({ type: 'story', id: story })
        untrack(() => this.#reported(record))
      })
      // An ad beginning, with "Skip ads by themselves" on.
      $effect(() => {
        const ad = this.ad
        const playing = player.playing
        const settings = upnext.settings
        const on = settings?.skipAds === true && settings.topics !== false
        const at = player.positionMs
        untrack(() => this.#adMoment(ad, playing, on, at))
      })
      // The lock screen's Skip ad, where the browser has one, while an ad plays.
      $effect(() => {
        const inAd = this.ad !== null
        untrack(() => this.#offerSkipAction(inAd))
      })
    })
  }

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
    return topicIndexAt(this.list, player.positionMs)
  }

  /** The topic playing, or `null`. */
  get topic(): Topic | null {
    return this.list[this.index] ?? null
  }

  /** Where topic `index` ends, in ms: where the next begins, the last at the end. */
  endOf(index: number): number {
    return endOfTopic(this.list, index, this.#lengthMs())
  }

  /** The ad playing now, or `null`. */
  get ad(): AdBreak | null {
    return adAt(this.ads, player.positionMs)
  }

  /** How long the ad playing has left, in ms; 0 when none is playing. */
  get adLeftMs(): number {
    const ad = this.ad
    return ad ? Math.max(0, ad.endMs - player.positionMs) : 0
  }

  /** The scrubber's stretches over `durationMs`: every topic, with each ad as its own. */
  segments(durationMs: number): Segment[] {
    return segmentsOf(this.list, this.ads, durationMs)
  }

  /** Step over the ad playing, counting it as heard. */
  skipAd(): void {
    const ad = this.ad
    if (!ad) return
    player.jumpOver({ startMs: ad.startMs, endMs: ad.endMs })
  }

  /** Go back to the ad stepped over by itself (`skipped`). */
  undoSkip(): void {
    const ad = this.skipped
    if (!ad) return
    // Gone back to on purpose: it plays, now and if it is reached again.
    this.#done.add(adKey(ad))
    this.#unskip()
    player.seek(ad.startMs)
  }

  /** Jump to topic `index`. */
  play(index: number): void {
    // A seek within what is loaded, never `playFileAt`: that would load the
    // recording again as a file, and its progress would go to the file.
    const topic = this.list[index]
    if (topic) player.seek(topic.startMs)
  }

  /** The next topic. Nothing after the last. */
  next(): void {
    const to = nextStart(this.list, player.positionMs)
    if (to !== null) player.seek(to)
  }

  /** The start of the topic playing, or the one before when it has only just begun. */
  previous(): void {
    const to = previousStart(this.list, player.positionMs)
    if (to !== null) player.seek(to)
  }

  /** Whether Find is worth offering: an episode with no topics that can have them. */
  get canFind(): boolean {
    if (this.#story === null || this.#episode !== true || !this.#findable) return false
    const state = this.state
    return state !== 'ready' && state !== 'finding' && state !== 'transcribing'
  }

  /** Ask for the topics of what is playing now, or again (`find_topics`). */
  async find(): Promise<void> {
    const story = this.#story
    if (story === null || this.#episode !== true) return
    try {
      await api.findTopics(story)
    } catch (e) {
      if (isLocked(e)) {
        await quietly(e)
        return
      }
      // The service's refusal is a sentence: not an episode, nothing to find
      // them in yet.
      notify.warn(errorMessage(e), { key: 'topics-find' })
      return
    }
    if (this.#story !== story) return
    // Finding until the work list says otherwise: it is read at once, and
    // polled from then on while the finding is on it.
    this.#asking = true
    try {
      await upnext.refreshWork()
    } finally {
      if (this.#story === story) this.#asking = false
    }
    // Over before the list was read -- chapters take a moment -- so the story
    // has whatever it found.
    if (this.#story === story && !upnext.workFor({ story }, 'topics')) void this.#load(story)
  }

  // ── following what is played ─────────────────────────────────────────

  #inputs(): StateInputs {
    const story = this.#story
    return {
      episode: story !== null && this.#episode === true,
      topics: this.current,
      on: upnext.settings?.topics !== false,
      transcript: story === null ? null : findWork(upnext.work, { story }, 'transcript'),
      finding: story === null ? null : findWork(upnext.work, { story }, 'topics'),
      asking: this.#asking,
    }
  }

  /** How long what is playing is: the element's own length once it knows it, else what was said. */
  #lengthMs(): number {
    return player.durationMs > 0 ? player.durationMs : (player.current?.durationMs ?? 0)
  }

  /** The player loaded `story` (or nothing, or something that is no story). */
  #follow(story: StoryId | null): void {
    if (story === this.#story) return
    this.#clear()
    this.#story = story
    if (story === null) return
    void this.#load(story)
    // Whether its transcript or its topics are being made already -- asked
    // for by a first play elsewhere, or by the show's own settings. Read now
    // rather than whenever the list was last read, and polled while they are.
    void upnext.refreshWork()
  }

  /** Read the story again, for its topics and what it has to find them in. */
  async #load(id: StoryId): Promise<void> {
    const token = this.#loads.next()
    let story: Story
    try {
      story = await api.story(id)
    } catch (e) {
      await quietly(e)
      // Gone, or never readable: no episode to show topics for. A story read
      // before keeps what it had over a read that failed on the way.
      if (this.#loads.isCurrent(token) && this.#story === id && this.#episode === null) {
        this.#episode = false
      }
      return
    }
    if (!this.#loads.isCurrent(token) || this.#story !== id) return
    this.#episode = !!story.media
    this.#findable = !!(story.files?.media || story.files?.transcript)
    const found = story.topics
    this.current = found && found.topics.length > 0 ? found : null
  }

  /** A batch of `story` changes: read the story again if it names the one playing. */
  #heard(changes: ChangeWithIds[]): void {
    const story = this.#story
    if (story === null) return
    const named = changes.some(
      (c) => c.kind === 'story' && (c.id === story || (c.ids ?? []).includes(story)),
    )
    if (named) void this.#load(story)
  }

  /**
   * A progress record of the waiting episode: the one the player looks up as
   * it begins, then each report's answer. The service asks for the topics
   * from a report -- and for a transcript from the first, when the show
   * transcribes what is played -- and raises no change until the work is
   * done, so the work list is read after the first records and once more
   * after the first that says the episode is being listened to: a handful of
   * reads an episode, rather than a poll for the whole of it.
   */
  #reported(record: Consumption | undefined): void {
    if (!record || record === this.#lastRecord) return
    this.#lastRecord = record
    const listening = !record.finished && heardMs(record.heard) >= LISTENING_MS
    const early = this.#reads < EARLY_READS
    const crossed = listening && !this.#readListening
    if (!early && !crossed) return
    this.#reads += 1
    if (listening) this.#readListening = true
    void upnext.refreshWork()
  }

  // ── ads ──────────────────────────────────────────────────────────────

  /**
   * The position moved, or playing started or stopped. An ad is stepped over
   * by itself only when it was played into -- the last position seen was
   * before it began, and the clock ticked across its start rather than
   * jumping (`ENTER_MS`) -- and only once. An ad somebody went to on purpose
   * plays: a tap on the scrubber at its start, a place left inside it, one
   * gone back to (`undoSkip`).
   */
  #adMoment(ad: AdBreak | null, playing: boolean, on: boolean, at: number): void {
    const before = this.#lastAt
    this.#lastAt = at
    if (!ad || !playing || !on) return
    const key = adKey(ad)
    if (this.#done.has(key)) return
    if (before === null || before >= ad.startMs || at - before > ENTER_MS) return
    this.#done.add(key)
    player.jumpOver({ startMs: ad.startMs, endMs: ad.endMs })
    this.#unskip()
    this.skipped = ad
    this.#skippedTimer = setTimeout(() => {
      this.#skippedTimer = null
      this.skipped = null
    }, SKIPPED_SHOWN_MS)
  }

  #unskip(): void {
    if (this.#skippedTimer) clearTimeout(this.#skippedTimer)
    this.#skippedTimer = null
    this.skipped = null
  }

  /** Offer the lock screen's Skip ad while an ad plays, and take it back after. */
  #offerSkipAction(on: boolean): void {
    if (on === this.#skipAction) return
    this.#skipAction = on
    if (typeof navigator === 'undefined' || !('mediaSession' in navigator)) return
    try {
      navigator.mediaSession.setActionHandler('skipad', on ? () => this.skipAd() : null)
    } catch {
      // A lock screen with no Skip ad: the player's own button is still there.
    }
  }

  // ── forgetting ───────────────────────────────────────────────────────

  /** Everything about the episode that was followed, gone. */
  #clear(): void {
    this.#loads.next()
    this.current = null
    this.#episode = null
    this.#findable = false
    this.#asking = false
    this.#done.clear()
    this.#lastAt = null
    this.#lastRecord = undefined
    this.#reads = 0
    this.#readListening = false
    this.#unskip()
    this.#offerSkipAction(false)
  }

  /** The vault locked: what was being listened to goes with the key. */
  #reset(): void {
    this.#clear()
    this.#story = null
  }
}

export const topics = new Topics()
