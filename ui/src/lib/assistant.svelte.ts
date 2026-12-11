// The assistant's standing work: what it has done, what it is standing by to
// do, what it remembers, and what it left waiting for an answer.
//
// These were the Assistant app's four panes, and are four tabs of Settings
// now. The app is the conversation -- `agent.svelte.ts` -- and the things
// here are what you set up and look over now and then rather than what you
// sit down to do, which is what Settings is for. Nothing about the lists
// themselves changed in the move; `AssistantPanes.svelte` draws them, in
// whichever tab is open.
//
// The one rule worth knowing is about the count on the app bar. A run is
// unseen until somebody looks at "What it did", and *looking* is what clears
// it: showing the tab marks what is on screen as seen -- see `show`. A button
// that had to be pressed would leave a number that nobody could get rid of
// by reading.

import { api } from './api'
import { jobs } from './jobs.svelte'
import { fewIds, registerApply, type ChangeWithIds } from './live-apply'
import { panels } from './panels.svelte'
import { proposals } from './proposals.svelte'
import { app, handle, isLocked } from './state.svelte'
import { optimisticRemove } from './store/optimistic-remove'
import { VaultError } from './types'
import type {
  Account,
  AssistantChange,
  ChangeArea,
  ChangeId,
  ChatLinkView,
  Memory,
  MemoryId,
  MemoryTopic,
  MemoryTopicId,
  RoutineId,
  RoutineInfo,
  RoutineRun,
  RoutineRunId,
  RoutineTemplate,
} from './types'

/** How many runs the log shows. A log, not a database. */
const PAGE = 200

export const PANES = ['runs', 'routines', 'memory', 'proposals'] as const
export type Pane = (typeof PANES)[number]

export const PANE_LABELS: Record<Pane, string> = {
  runs: 'What it did',
  routines: 'Routines',
  memory: 'What it remembers',
  proposals: 'Waiting for you',
}

class AssistantState {
  routines = $state<RoutineInfo[]>([])
  runs = $state<RoutineRun[]>([])
  memories = $state<Memory[]>([])
  templates = $state<RoutineTemplate[]>([])
  /** The topics memories are filed under, read when the Memory view opens. */
  topics = $state<MemoryTopic[]>([])
  /** What it changed on its own, newest first, the put-back ones included. */
  changes = $state<AssistantChange[]>([])
  /** "What it did" shows the runs, or the changes beside them. */
  didView = $state<'runs' | 'changes'>('runs')
  /** The change log's filter: one area, or all of them when `null`. */
  changeArea = $state<ChangeArea | null>(null)
  /** Runs nobody has looked at. Drawn on the app bar. */
  unseen = $state(0)
  loading = $state(false)

  /**
   * The tab shown inside the Assistant app, or `null` for the conversation.
   * Set only while the Assistant app is the one open (see `setPane`); from
   * anywhere else the same tabs open in Settings.
   */
  pane = $state<Pane | null>(null)
  /** The routine open in the editor, or `null`. A draft, saved explicitly. */
  editing = $state<RoutineInfo | null>(null)
  /** The run whose transcript is open in the rail. */
  openRun = $state<RoutineRunId | null>(null)
  /** One routine's log, when a row is expanded. */
  expanded = $state<RoutineId | null>(null)
  /**
   * Where the editor can send a result: the chat links and the mail accounts.
   * Read when the editor opens, so a link set up a minute ago is offered.
   */
  chatLinks = $state<ChatLinkView[]>([])
  mailAccounts = $state<Account[]>([])

  /** Whether the tabs' lists have been read since the vault opened. */
  #loaded = false
  /** Whether the topics have been read, so a change to one is worth reading. */
  #topicsLoaded = false
  #changesLoaded = false
  /** The newest whole reload of them while it is in the air, for a one-run
   *  patch to wait on. */
  #standing: Promise<void> | null = null
  /** Bumped by `reset`, so a patch read before a lock does not land after it. */
  #epoch = 0
  /** The newest read asked for of each run being patched: a run moves more
   *  than once while it goes, and an older answer must not land last. */
  #runReads = new Map<RoutineRunId, number>()
  #runReadCount = 0

  constructor() {
    app.onLock(() => this.reset())
    // `live.svelte.ts`'s opt-in for `routine` and `routineRun` changes. See
    // `#applyChanges`.
    registerApply('assistant', (changes) => this.#applyChanges(changes))
  }

  reset() {
    this.#loaded = false
    this.#standing = null
    this.#epoch++
    this.#runReads.clear()
    this.routines = []
    this.runs = []
    this.memories = []
    this.topics = []
    this.changes = []
    this.#topicsLoaded = false
    this.#changesLoaded = false
    this.didView = 'runs'
    this.changeArea = null
    this.templates = []
    this.unseen = 0
    this.editing = null
    this.pane = null
    this.openRun = null
    this.expanded = null
    this.chatLinks = []
    this.mailAccounts = []
    this.loading = false
  }

  get enabled(): boolean {
    return app.supportsAssistant
  }

  /** The load in flight, so `show` can wait for it rather than race it. */
  #loading: Promise<void> | null = null

  /**
   * Load everything the tabs draw. Coming back refreshes, and asking twice
   * while a load is running waits for that one rather than starting another.
   */
  start(): Promise<void> {
    if (!this.enabled) return Promise.resolve()
    this.#loading ??= this.#load().finally(() => (this.#loading = null))
    return this.#loading
  }

  async #load() {
    this.loading = true
    try {
      // Jobs are their own store, loaded alongside rather than through
      // `refresh`, so that `jobs.start` is the load a caller asking twice
      // waits for and `jobs.loading` is true while it runs.
      // The proposals beside the rest rather than after them: the "Waiting
      // for you" tab draws them, and nothing here needs them first.
      await Promise.all([this.#refreshStanding(), jobs.start(), proposals.refresh()])
      this.templates = app.supportsRoutines ? await api.routineTemplates() : []
    } finally {
      this.loading = false
    }
  }

  /**
   * A tab has been put on screen: mark what it shows as looked at.
   *
   * *After* any load that is running, because what it marks is what was
   * loaded -- marking before the runs arrive marks nothing, and leaves a
   * badge that no amount of reading could clear. Called for every way a tab
   * can appear (the settings nav, a link from the conversation page, a
   * shortcut), which is why it is keyed on the tab being shown rather than
   * on how anybody got there.
   *
   * "What it did" lists background jobs beside the routine runs, so looking
   * at it clears both counts.
   */
  async show(pane: Pane) {
    if (this.#loading) await this.#loading
    if (pane === 'runs') await Promise.all([this.markSeen(), jobs.markSeen()])
    else if (pane === 'proposals') await proposals.markSeen(proposals.pending)
  }

  async refresh() {
    if (!this.enabled) return
    await Promise.all([this.#refreshStanding(), jobs.refresh()])
  }

  /** Everything `refresh` reloads but the jobs, which report their own errors. */
  #refreshStanding(): Promise<void> {
    // Asked after any one-run read still in the air, so its answer is newer.
    this.#runReads.clear()
    const run = this.#loadStanding()
    this.#standing = run
    void run.finally(() => {
      if (this.#standing === run) this.#standing = null
    })
    return run
  }

  async #loadStanding() {
    if (!this.enabled) return
    try {
      this.memories = await api.memories()
      if (app.supportsRoutines) {
        this.routines = await api.routines()
        // Without the briefs: no row here draws one, and they are most of
        // what a fortnight of runs weighs. The Brief page reads its own.
        this.runs = await api.runs({ limit: PAGE }, true)
        this.unseen = await api.unseenRuns()
      }
      if (app.screen === 'main') this.#loaded = true
    } catch (e) {
      if (isLocked(e)) return
      await handle(e)
    }
  }

  /**
   * Whether anything drawing these lists is on screen: one of the tabs, in
   * Settings or beside the conversations, or the Assistant app, which names a
   * routine's transcript from the runs.
   */
  #onScreen(): boolean {
    return (
      (PANES as readonly string[]).includes(panels.settings ?? '') || app.section === 'assistant'
    )
  }

  /**
   * What a batch of `routine` and `routineRun` changes does here.
   *
   * Off screen only the count on the bar is drawn, so that is all that is
   * read -- and what it remembers, on the Overview, where "Needs attention"
   * draws what a dream noticed. A tab reads everything again when it opens
   * (`start`). On screen, before the lists have been read, they are read
   * whole. After, the small lists are read again -- a run moves its
   * routine's next time, and a dream's adds to what it remembers -- and of
   * the runs, only the few the batch names; a wider batch, or one that names
   * none, asks for the whole log.
   */
  #applyChanges(changes: ChangeWithIds[]): boolean {
    if (!this.enabled) return true
    // A topic renamed, moved or rewritten elsewhere -- a dream's, mostly.
    if (this.#topicsLoaded && changes.some((c) => c.kind === 'memoryTopic')) {
      void this.refreshTopics()
    }
    // Something moved while the log is being read: the new line, and its Undo.
    if (this.#changesLoaded && changes.some((c) => c.kind === 'change')) {
      void this.refreshChanges()
    }
    if (!this.#onScreen()) {
      void this.refreshCount()
      if (app.section === 'overview') void this.refreshMemories()
      return true
    }
    if (!this.#loaded) return false
    const runChanges = changes.filter((c) => c.kind === 'routineRun')
    const named =
      runChanges.length > 0 ? fewIds(runChanges) : new Map<string, ChangeWithIds['op']>()
    if (!named) return false
    void this.#refreshNamed(named)
    return true
  }

  /** The memories, the routines and the count again, and the runs `named` one by one. */
  async #refreshNamed(named: Map<RoutineRunId, ChangeWithIds['op']>) {
    // After any whole reload in the air, whose older copy would land on top.
    await this.#standing
    const epoch = this.#epoch
    // Nothing read before a lock may land after it.
    const current = () => epoch === this.#epoch
    try {
      // Each lands as it arrives: none of them needs another.
      const reads: Promise<unknown>[] = [
        api.memories().then((m) => {
          if (current()) this.memories = m
        }),
      ]
      if (app.supportsRoutines) {
        reads.push(
          api.routines().then((r) => {
            if (current()) this.routines = r
          }),
        )
        reads.push(
          api.unseenRuns().then((n) => {
            if (current()) this.unseen = n
          }),
        )
        for (const [id, op] of named) {
          if (op !== 'deleted') {
            reads.push(this.#patchRun(id))
            continue
          }
          // A read of it still in the air must not put it back.
          this.#runReads.delete(id)
          this.runs = this.runs.filter((r) => r.id !== id)
        }
      }
      await Promise.all(reads)
    } catch (e) {
      if (isLocked(e)) return
      await handle(e)
    }
  }

  /** One run read again and put where its start puts it, newest first. */
  async #patchRun(id: RoutineRunId) {
    const read = ++this.#runReadCount
    this.#runReads.set(id, read)
    try {
      const run = await api.run(id)
      // A newer read of it has been asked for since, or it was deleted, or
      // the vault locked: this answer is not the one to draw.
      if (this.#runReads.get(id) !== read) return
      // The same shape as the slim log's rows: nothing here draws a brief.
      const row: RoutineRun = { ...run, brief: null }
      const at = this.runs.findIndex((r) => r.id === id)
      if (at >= 0) {
        this.runs[at] = row
        return
      }
      const next = this.runs.findIndex((r) => r.startedAt < row.startedAt)
      if (next < 0) this.runs.push(row)
      else this.runs.splice(next, 0, row)
      // Still the newest `PAGE`, as the log read whole would be.
      if (this.runs.length > PAGE) this.runs.pop()
    } catch (e) {
      // Deleted from another window before it could be read.
      if (e instanceof VaultError && e.code === 'not_found') {
        if (this.#runReads.get(id) === read) this.runs = this.runs.filter((r) => r.id !== id)
        return
      }
      throw e
    } finally {
      if (this.#runReads.get(id) === read) this.#runReads.delete(id)
    }
  }

  /**
   * Only the count, for the app bar.
   *
   * Its own call because the bar is drawn in every app and must not pay for
   * three lists it is not showing.
   */
  async refreshCount() {
    if (!this.enabled) return
    // The jobs' count is added to the bar's. A vault can have jobs without
    // routines, so this is not behind the check below.
    void jobs.refreshCount()
    if (!app.supportsRoutines) return
    try {
      this.unseen = await api.unseenRuns()
    } catch {
      /* a number that could not be read is not worth reporting */
    }
  }

  /**
   * Open one of the tabs. What it shows is marked seen by `show`.
   *
   * From inside the Assistant app it opens beside the conversations, so the
   * sidebar row stays selected and the app is not left; from another app, or
   * from Settings itself, it is the Settings tab, as it always was.
   */
  setPane(pane: Pane) {
    if (app.section === 'assistant' && panels.settings === null) {
      this.pane = pane
      return
    }
    panels.openSettings(pane)
  }

  /** A routine's run log, shown or hidden under its card. */
  toggleExpanded(id: RoutineId) {
    this.expanded = this.expanded === id ? null : id
  }

  /**
   * Mark what is on screen as looked at.
   *
   * Reading is what clears the count. The alternative -- a button -- leaves a
   * number nobody can get rid of by doing the thing the number is asking for.
   */
  async markSeen() {
    if (this.unseen === 0) return
    const ids = this.runs.filter((r) => !r.seen).map((r) => r.id)
    if (ids.length === 0) return
    try {
      await api.markRunsSeen(ids)
      for (const run of this.runs) run.seen = true
      this.unseen = await api.unseenRuns()
    } catch (e) {
      await handle(e)
    }
  }

  // ── routines ──────────────────────────────────────────────────────────

  /**
   * Start a new routine from a template, or from nothing.
   *
   * The blank comes from the service, because the id and the timestamps are
   * the core's to allocate. `crypto.randomUUID` would want a secure context
   * the packaged webview does not always have, and would mint a v4 where
   * everything else in the vault is v7.
   */
  async draft(template?: RoutineTemplate) {
    if (!app.supportsRoutines) return
    try {
      const blank = await api.newRoutine()
      this.editing = {
        ...blank,
        name: template?.name ?? blank.name,
        instructions: template?.instructions ?? blank.instructions,
        trigger: template?.trigger ?? blank.trigger,
        delivery: blank.delivery ?? { ask: false, call: false },
        when: '',
      }
      this.setPane('routines')
      await this.#destinations()
    } catch (e) {
      await handle(e)
    }
  }

  edit(routine: RoutineInfo) {
    this.editing = { ...routine, delivery: { ask: false, call: false, ...routine.delivery } }
    this.setPane('routines')
    void this.#destinations()
  }

  /**
   * The chat links and mail accounts a result could go to. A vault without
   * either simply has nothing to offer, which the editor says.
   */
  async #destinations() {
    try {
      this.chatLinks = await api.chatLinks()
    } catch {
      this.chatLinks = []
    }
    try {
      this.mailAccounts = (await api.accounts()).filter((a) => a.services.mail)
    } catch {
      this.mailAccounts = []
    }
  }

  cancelEdit() {
    this.editing = null
  }

  async save() {
    const draft = this.editing
    if (!draft) return
    try {
      // `when` and `nextDue` are derived, so they are dropped rather than
      // sent back: the service works them out from the trigger.
      const { when: _when, nextDue: _next, ...routine } = $state.snapshot(draft)
      await api.saveRoutine(routine)
      this.editing = null
      await this.refresh()
    } catch (e) {
      await handle(e)
    }
  }

  /**
   * Switch a routine on or off. The card flips at once and flips back if the
   * save is refused; only `enabled` is touched, because the rows here carry
   * derived `when`/`nextDue` that a replaced list would briefly lose.
   */
  async toggle(routine: RoutineInfo) {
    const row = this.routines.find((r) => r.id === routine.id)
    const was = routine.enabled
    if (row) row.enabled = !was
    try {
      const { when: _when, nextDue: _next, ...rest } = $state.snapshot(routine)
      await api.saveRoutine({ ...rest, enabled: !was })
      void this.refresh()
    } catch (e) {
      if (row) row.enabled = was
      await handle(e)
    }
  }

  async remove(id: RoutineId) {
    await optimisticRemove({
      optimistic: () => {
        this.routines = this.routines.filter((r) => r.id !== id)
        if (this.editing?.id === id) this.editing = null
        if (this.expanded === id) this.expanded = null
      },
      call: () => api.deleteRoutine(id),
      onSuccess: () => void this.refresh(),
      rollback: () => this.refresh(),
    })
  }

  /** Ask for a run now. Queued; the scheduler carries it out. */
  /**
   * Drop one run from the log.
   *
   * Here rather than in the view, like every other action these tabs offer.
   * The view called `api.deleteRun` directly and awaited it from a
   * `void` context, so a failure -- a read-only vault, one another window had
   * locked -- left the row on screen, said nothing, and became an unhandled
   * rejection nobody sees.
   */
  async removeRun(id: RoutineRunId) {
    try {
      await api.deleteRun(id)
      await this.refresh()
    } catch (e) {
      await handle(e)
    }
  }

  async runNow(id: RoutineId) {
    try {
      await api.runRoutine(id)
      await this.refresh()
    } catch (e) {
      await handle(e)
    }
  }

  /** One routine's log, or all of them. */
  logFor(id: RoutineId): RoutineRun[] {
    return this.runs.filter((r) => r.routineId === id)
  }

  // ── memory ────────────────────────────────────────────────────────────

  /**
   * Add a fact by hand, under `topicId` when one is open.
   *
   * Pinned, because a fact somebody typed is not one the assistant's own
   * housekeeping may evict when it runs out of room. The pin can be cleared
   * again from the same list, which is why the service no longer forces it.
   */
  async remember(text: string, topicId: MemoryTopicId | null = null) {
    const trimmed = text.trim()
    if (!trimmed) return
    try {
      // Minted by the service, as every other record here is.
      const blank = await api.newMemory()
      this.memories = await api.saveMemory({ ...blank, text: trimmed })
      // Under the topic that was open, so it is where it was typed.
      if (topicId) {
        await api.fileMemory(blank.id, topicId)
        await this.refreshMemories()
      }
    } catch (e) {
      await handle(e)
    }
  }

  async rewrite(memory: Memory, text: string) {
    const trimmed = text.trim()
    if (!trimmed || trimmed === memory.text) return
    try {
      this.memories = await api.saveMemory({
        ...$state.snapshot(memory),
        text: trimmed,
        updatedAt: new Date().toISOString(),
      })
    } catch (e) {
      await handle(e)
    }
  }

  /** The pin shows at once; the saved list replaces it, or the old state returns if the save fails. */
  async togglePinned(memory: Memory) {
    const row = this.memories.find((m) => m.id === memory.id)
    const was = memory.pinned
    if (row) row.pinned = !was
    try {
      this.memories = await api.saveMemory({
        ...$state.snapshot(memory),
        pinned: !was,
        updatedAt: new Date().toISOString(),
      })
    } catch (e) {
      if (row) row.pinned = was
      await handle(e)
    }
  }

  async forget(id: string) {
    await optimisticRemove({
      optimistic: () => {
        this.memories = this.memories.filter((m) => m.id !== id)
      },
      call: () => api.deleteMemory(id),
      rollback: () => this.refreshMemories(),
    })
  }

  /**
   * The memories alone -- for a surface that draws only those, such as the
   * Overview's "Needs attention", which must not pay for the run log and the
   * job list to show what the assistant has noticed.
   */
  async refreshMemories() {
    if (!this.enabled) return
    try {
      this.memories = await api.memories()
    } catch (e) {
      if (isLocked(e)) return
      await handle(e)
    }
  }

  /**
   * Answer something it noticed: `confirmed` makes it a standing instruction,
   * `rejected` strikes it out and keeps it, so a later dream cannot learn it
   * again. The memory list and the Overview's "Needs attention" both ask.
   */
  async answerNoticed(id: MemoryId, origin: 'confirmed' | 'rejected') {
    try {
      await api.setMemoryOrigin(id, origin)
      this.memories = await api.memories()
    } catch (e) {
      await handle(e)
    }
  }

  // ── topics and the change log ─────────────────────────────────────────

  /** The topics, read when the Memory view opens and after a change to one. */
  async refreshTopics() {
    if (!this.enabled) return
    const epoch = this.#epoch
    try {
      const topics = await api.memoryTopics()
      if (epoch !== this.#epoch) return
      this.topics = topics
      this.#topicsLoaded = true
    } catch (e) {
      if (isLocked(e)) return
      await handle(e)
    }
  }

  /**
   * Save a topic -- a rename, a new summary, a move -- and say why not when
   * it is refused (a name already used beside it, too deep), so the view can
   * put the sentence where the person is typing. `null` is success.
   */
  async saveTopic(topic: MemoryTopic): Promise<string | null> {
    try {
      const saved = await api.saveMemoryTopic($state.snapshot(topic))
      this.topics = [...this.topics.filter((t) => t.id !== saved.id), saved]
      return null
    } catch (e) {
      if (e instanceof VaultError && e.code !== 'locked') return e.message
      await handle(e)
      return 'It could not be saved.'
    }
  }

  /** A topic made from nothing, under `parentId` (the top when `null`). */
  async addTopic(name: string, parentId: MemoryTopicId | null): Promise<string | null> {
    try {
      const blank = await api.newMemoryTopic()
      return await this.saveTopic({ ...blank, name: name.trim(), parentId })
    } catch (e) {
      await handle(e)
      return 'It could not be saved.'
    }
  }

  /** Hand a topic's gist back to the assistant to keep up to date. */
  unpinTopic(topic: MemoryTopic): Promise<string | null> {
    return this.saveTopic({ ...$state.snapshot(topic), pinned: false })
  }

  /** Delete a topic; its memories and subtopics go to `into` (its parent when `null`). */
  async removeTopic(id: MemoryTopicId, into: MemoryTopicId | null): Promise<string | null> {
    try {
      await api.deleteMemoryTopic(id, into)
      await Promise.all([this.refreshTopics(), this.refreshMemories()])
      return null
    } catch (e) {
      if (e instanceof VaultError && e.code !== 'locked') return e.message
      await handle(e)
      return 'It could not be deleted.'
    }
  }

  /** File a memory under a topic, or back in the inbox with `null`. */
  async file(id: MemoryId, topicId: MemoryTopicId | null) {
    const row = this.memories.find((m) => m.id === id)
    const was = row?.topicId ?? null
    if (row) row.topicId = topicId
    try {
      await api.fileMemory(id, topicId)
    } catch (e) {
      if (row) row.topicId = was
      await handle(e)
    }
  }

  /** Put a struck-out memory back as one the person stands behind. */
  async restore(id: MemoryId) {
    await this.answerNoticed(id, 'confirmed')
  }

  /** What the assistant changed on its own, the put-back ones too. */
  async refreshChanges() {
    if (!this.enabled) return
    const epoch = this.#epoch
    try {
      const changes = await api.assistantChanges({ includeUndone: true, limit: 200 })
      if (epoch !== this.#epoch) return
      this.changes = changes
      this.#changesLoaded = true
    } catch (e) {
      if (isLocked(e)) return
      await handle(e)
    }
  }

  /**
   * Put one change back. A refusal ("“Draft the Q1 plan” has changed
   * since…") comes back as words for the row to show; `null` is success.
   */
  async undoChange(id: ChangeId): Promise<string | null> {
    try {
      await api.undoChange(id)
    } catch (e) {
      if (e instanceof VaultError && e.code !== 'locked') return e.message
      await handle(e)
      return 'It could not be put back.'
    }
    // What it put back may be a memory or a topic as well as a task.
    await Promise.all([
      this.refreshChanges(),
      this.refreshMemories(),
      this.#topicsLoaded ? this.refreshTopics() : Promise.resolve(),
    ])
    return null
  }

  /** Open "What it did" on the change log, filtered to one area. */
  showChanges(area: ChangeArea | null) {
    this.changeArea = area
    this.didView = 'changes'
    this.setPane('runs')
  }
}

export const assistant = new AssistantState()
