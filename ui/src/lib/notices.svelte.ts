// What the notices router told the person, what still needs them, what they
// asked for (standing requests, choices per source, being away), and the
// helpers it follows. See `docs/plans/notices.md`; the words a row is made
// of are in `notices.ts`.
//
// # Kept current by polling, while something shows it
//
// The router writes its log from its own loop and raises no change event
// for it -- that is the promise which makes it safe to switch on: with
// nothing asked for, nothing about today's deliveries changes, not even a
// reload in a window. So a list of notices cannot wait to be told. Whatever
// draws one calls `use()` while it is mounted (`$effect(() => notices.use())`
// hands back the release), and while anything does and the window can be
// seen the store reads again every `POLL_MS`. Nothing drawn, nothing read:
// the count in the Assistant's sidebar and the Settings tab are the only
// users, and both let go when they go.
//
// The person's half -- standing requests, choices, away -- does raise a
// `notice` change when another window writes it, and `live.svelte.ts` routes
// that to the `notices` target, which reads the settings again once they
// have been read here (see the constructor). A standing request the router
// ends by itself ("voice mode ended") raises nothing, and the poll is what
// shows it gone.

import { untrack } from 'svelte'
import { api } from './api'
import { errorMessage, quietly } from './errors'
import { jobs } from './jobs.svelte'
import { registerApply } from './live-apply'
import { activeRequests, isAway, needsYou, sortNotices } from './notices'
import { app, handle } from './state.svelte'
import type {
  ConnectionId,
  HelperView,
  JobId,
  Notice,
  NoticeId,
  NoticeSettings,
  NoticeSource,
  SourcePref,
  StandingRequest,
} from './types'

/** How often a list somebody can see is read again. */
export const POLL_MS = 20_000

/** How many notices are read: the most the service answers with. */
const PAGE = 200

/** What a new standing request is made of: `add_standing_request`'s arguments. */
export type NewStandingRequest = Parameters<typeof api.addStandingRequest>[0]

class NoticesState {
  /** The notices the router keeps, newest first, as the service answers. */
  notices = $state<Notice[]>([])
  /** The person's half: standing requests, choices per source, away. `null` until read. */
  settings = $state<NoticeSettings | null>(null)
  /** Every source, in the order to list them. Read once per unlock. */
  sources = $state<NoticeSource[]>([])
  /** The helpers on followed connections, as last read. */
  helpers = $state<HelperView[]>([])
  /**
   * Why the helpers could not be read, if they could not. Kept here rather
   * than put over the window: a Paseo that is not running is a fact about
   * the helpers, said beside them, and the poll would say it every time.
   */
  helpersError = $state<string | null>(null)
  /** Whether the notices have been read since the vault opened. */
  loaded = $state(false)
  /** Whether the helpers have been asked for since the vault opened. */
  helpersLoaded = $state(false)
  loading = $state(false)
  /** Notices whose answer is on its way, so a second press is not a second answer. */
  answering = $state<NoticeId[]>([])

  /** Open notices asking for an answer, the most urgent first, then the newest. */
  needing = $derived(sortNotices(this.notices.filter(needsYou)))
  /** How many of them: the number beside "Needs you". */
  needsYouCount = $derived(this.notices.filter(needsYou).length)

  /**
   * The ones that came while the person was elsewhere: "Needs you" less the
   * questions of turns still waiting, whose cards are on screen right now --
   * what the sidebar's "While you were away" counts.
   */
  awayCount = $derived(
    this.notices.filter((n) => needsYou(n) && n.reply?.type !== 'question').length,
  )

  /**
   * Which read of each half is the newest. A poll and a write's own read
   * can be in the air together, and the older answering last would put back
   * what the newer had moved past -- a standing request reappearing, an
   * answered notice open again. Each read takes a number and lands only if
   * it is still the newest; a write that answers with the settings takes
   * one too, and `reset` moves them all, so nothing read before a lock
   * lands behind the lock screen.
   */
  #listGeneration = 0
  #settingsGeneration = 0
  #helpersGeneration = 0

  #starting: Promise<void> | null = null
  /** How many mounted things are drawing notices now. See `use`. */
  #users = 0
  #timer: ReturnType<typeof setInterval> | null = null

  constructor() {
    app.onLock(() => this.reset())
    // A `notice` change: another window made or ended a standing request,
    // changed a choice, or said they were away. Only the settings move; the
    // list is the poll's. Nothing to read if nothing has read them yet.
    registerApply('notices', () => {
      void this.liveRefresh()
      return true
    })
  }

  /** Whether this vault has the assistant, whose scope every notices command is. */
  get enabled(): boolean {
    return app.supportsAssistant
  }

  /** The standing requests that still hold, newest first. */
  get standing(): StandingRequest[] {
    return activeRequests(this.settings)
  }

  /** Whether the person said they are away, and is still. */
  get away(): boolean {
    return isAway(this.settings)
  }

  /** One notice by id, from what is loaded. */
  byId(id: NoticeId): Notice | undefined {
    return this.notices.find((n) => n.id === id)
  }

  /**
   * Draw notices from here while mounted: reads now, and every `POLL_MS`
   * while anything is using it and the window can be seen. Answers the
   * release, so `$effect(() => notices.use())` lets go when it unmounts.
   * Releasing twice is releasing once.
   *
   * Untracked: what it reads to decide (whether the list is loaded, the
   * vault's capabilities) must not become the calling effect's, or the
   * first read landing would release and use again -- a second read for
   * nothing.
   */
  use(): () => void {
    untrack(() => {
      this.#users += 1
      if (this.loaded) void this.#read(true)
      else void this.start()
      if (!this.#timer && this.enabled) {
        this.#timer = setInterval(() => void this.#tick(), POLL_MS)
      }
    })
    let released = false
    return () => {
      if (released) return
      released = true
      this.#users = Math.max(0, this.#users - 1)
      if (this.#users === 0) this.#stop()
    }
  }

  /** Read everything once: the notices, the settings and the sources. Asked twice, the first. */
  start(): Promise<void> {
    if (!this.enabled) return Promise.resolve()
    this.#starting ??= this.#load().finally(() => (this.#starting = null))
    return this.#starting
  }

  async #load() {
    this.loading = true
    try {
      await this.#read(false)
    } finally {
      this.loading = false
    }
  }

  /** Read the notices and the settings again, and the sources if not yet read. */
  refresh(): Promise<void> {
    if (!this.enabled) return Promise.resolve()
    return this.#read(false)
  }

  /**
   * One read of both halves. `quiet` for the poll: a list that could not be
   * read is left as it was rather than put in a banner every 20 seconds.
   */
  async #read(quiet: boolean): Promise<void> {
    const list = ++this.#listGeneration
    const settings = ++this.#settingsGeneration
    try {
      const [notices, current, sources] = await Promise.all([
        api.listNotices(false, PAGE),
        api.noticeSettings(),
        this.sources.length > 0 ? Promise.resolve(null) : api.noticeSources(),
      ])
      if (list === this.#listGeneration) {
        this.notices = notices
        this.loaded = true
      }
      if (settings === this.#settingsGeneration) this.settings = current
      if (sources) this.sources = sources
    } catch (e) {
      if (quiet) await quietly(e)
      else await handle(e)
    }
  }

  /** The settings alone, read again. */
  async refreshSettings(): Promise<void> {
    if (!this.enabled) return
    const token = ++this.#settingsGeneration
    try {
      const current = await api.noticeSettings()
      if (token === this.#settingsGeneration) this.settings = current
    } catch (e) {
      await quietly(e)
    }
  }

  /** What a `notice` change does: read the settings again, once something has. */
  liveRefresh(): Promise<void> {
    return this.settings ? this.refreshSettings() : Promise.resolve()
  }

  /**
   * The helpers on every followed connection, read again. Each is a call to
   * the service that runs them, so only when asked -- the poll keeps them
   * current once something has.
   */
  async refreshHelpers(): Promise<void> {
    if (!this.enabled) return
    const token = ++this.#helpersGeneration
    try {
      const helpers = await api.listHelpers()
      if (token !== this.#helpersGeneration) return
      this.helpers = helpers
      this.helpersError = null
      this.helpersLoaded = true
    } catch (e) {
      await quietly(e)
      // Not if the vault locked meanwhile, or a newer read was asked for.
      if (token !== this.#helpersGeneration) return
      this.helpersError = errorMessage(e)
      this.helpersLoaded = true
    }
  }

  async #tick(): Promise<void> {
    if (app.screen !== 'main' || document.visibilityState === 'hidden') return
    await Promise.all([this.#read(true), this.helpersLoaded ? this.refreshHelpers() : undefined])
  }

  #stop() {
    if (this.#timer) clearInterval(this.#timer)
    this.#timer = null
  }

  /** Take the settings a write answered with, over any read still in the air. */
  #putSettings(settings: NoticeSettings) {
    this.#settingsGeneration++
    this.settings = settings
  }

  /**
   * Answer a notice with one of its answers (a label or a value), or the
   * words for one that takes words. Answers what came of it, in words, or
   * `null` when it could not be given -- somebody answered first, or it is
   * over -- which is said over the window as any failed write is. The list
   * is read again either way, so the row shows where it stands now.
   */
  async answer(id: NoticeId, answer: string): Promise<string | null> {
    const text = answer.trim()
    if (!text || this.answering.includes(id)) return null
    this.answering = [...this.answering, id]
    try {
      const outcome = await api.answerNotice(id, text)
      this.#markAnswered(id, text, outcome)
      return outcome
    } catch (e) {
      await handle(e)
      return null
    } finally {
      this.answering = this.answering.filter((a) => a !== id)
      // Not behind a lock the failure may have caused.
      if (app.screen === 'main') void this.#read(true)
    }
  }

  /** The row answered at once, before the read that confirms it lands. */
  #markAnswered(id: NoticeId, said: string, outcome: string) {
    const n = this.byId(id)
    if (!n) return
    const lower = said.toLowerCase()
    const picked = n.answers?.find(
      (a) => a.label.toLowerCase() === lower || a.value.toLowerCase() === lower,
    )
    this.#listGeneration++
    n.state = 'answered'
    n.answer = {
      value: picked?.value ?? said,
      by: 'desktop',
      at: new Date().toISOString(),
      outcome,
    }
    n.seen = true
  }

  /**
   * Mark notices looked at. No ids: every unseen one that is loaded.
   *
   * Never an empty list to the service: nothing to mark is no call at all,
   * the guard `jobs.markSeen` keeps for the same reason.
   */
  async markSeen(ids?: NoticeId[]): Promise<void> {
    const asked = ids && ids.length > 0 ? new Set(ids) : null
    const wanted = this.notices
      .filter((n) => !n.seen && (!asked || asked.has(n.id)))
      .map((n) => n.id)
    if (wanted.length === 0) return
    try {
      await api.markNoticesSeen(wanted)
      const marked = new Set(wanted)
      for (const n of this.notices) if (marked.has(n.id)) n.seen = true
    } catch (e) {
      await handle(e)
    }
  }

  /**
   * Make a standing request: "keep me informed about the agents by voice
   * until voice mode ends". Answers it as kept, or `null`.
   */
  async addRequest(request: NewStandingRequest): Promise<StandingRequest | null> {
    try {
      const made = await api.addStandingRequest(request)
      // Read back whole: the service may have dropped an old ended one to
      // make room, and the list should match it.
      await this.refreshSettings()
      return made
    } catch (e) {
      await handle(e)
      return null
    }
  }

  /** End a standing request now, as if they had said stop. */
  async endRequest(id: string): Promise<boolean> {
    try {
      this.#putSettings(await api.endStandingRequest(id))
      return true
    } catch (e) {
      await handle(e, () => this.refreshSettings())
      return false
    }
  }

  /** Save the choices per source and the hourly limit, together, as one page does. */
  async savePrefs(prefs: SourcePref[], limitPerHour: number): Promise<boolean> {
    try {
      this.#putSettings(await api.saveNoticePrefs($state.snapshot(prefs), limitPerHour))
      return true
    } catch (e) {
      await handle(e)
      return false
    }
  }

  /**
   * Say they are away, until a time if they gave one (an ISO instant), in
   * the words they used. Saying it again while away moves the return only.
   */
  async setAway(untilIso?: string, said = ''): Promise<boolean> {
    try {
      this.#putSettings(await api.setAway(untilIso, said))
      return true
    } catch (e) {
      await handle(e)
      return false
    }
  }

  /** They are back. */
  async endAway(): Promise<boolean> {
    try {
      this.#putSettings(await api.endAway())
      return true
    } catch (e) {
      await handle(e)
      return false
    }
  }

  /**
   * Follow the helpers on a connection: the job that watches them, made
   * once (the one already following it otherwise). Answers its id, after
   * putting it in the jobs list so its card shows at once -- a window is
   * never told of its own write -- or `null`.
   */
  async follow(connection: ConnectionId): Promise<JobId | null> {
    try {
      const id = await api.followHelpers(connection)
      if (jobs.enabled) await jobs.load(id)
      if (this.helpersLoaded) void this.refreshHelpers()
      return id
    } catch (e) {
      await handle(e)
      return null
    }
  }

  reset() {
    this.#listGeneration++
    this.#settingsGeneration++
    this.#helpersGeneration++
    this.#starting = null
    this.#stop()
    this.notices = []
    this.settings = null
    this.sources = []
    this.helpers = []
    this.helpersError = null
    this.loaded = false
    this.helpersLoaded = false
    this.loading = false
    this.answering = []
  }
}

export const notices = new NoticesState()
