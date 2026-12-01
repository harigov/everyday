// The conversation with the assistant: the Assistant app's whole page, and the
// rail that works in every other app.
//
// One store for both, and one thread on screen in both, on purpose. The app
// is where somebody sits down to talk; the rail is the same conversation
// carried into whichever app they went to next, so "add that to my list"
// from the todo app means the thing they were just discussing. Routines,
// runs, memory and proposals are `assistant.svelte.ts`, and are drawn in
// Settings now -- this store is only the talking.
//
// It is the only store whose state is mostly *in flight*: a turn arrives over
// a channel as a stream of events, and this is what turns those into
// something a panel can draw. See `AgentEvent` in `types.ts` for the shapes,
// and `crate::agent` in the shell for what emits them.
//
// What is deliberately not here: any notion of what a tool does. The panel
// draws a card saying `create_task` ran and what it said about itself; it has
// no table mapping tool names to behaviour, because that table would go stale
// the moment the catalogue changed and nobody would notice.

import { api, sendMessage } from './api'
import {
  applyEvent,
  cutReply,
  DeltaBatch,
  emptyTurn,
  liveTurn,
  replay,
  settle,
  type Turn,
} from './agent'
import { models } from './models.svelte'
import { pref } from './prefs'
import { app, handle, isLocked, quietly } from './state.svelte'
import type {
  AgentEvent,
  AgentSettings,
  GrowthSettings,
  Attachment,
  ConversationId,
  ConversationSummary,
  FileId,
  Memory,
  OnScreen,
} from './types'

export type { ToolCard, Turn } from './agent'

/** Whether the rail is showing. `'1'`/`'0'`, from before this file used `pref`. */
const openPref = pref<boolean>(
  'jatayu:assistant-open',
  (raw) => raw === '1',
  false,
  (v) => (v ? '1' : '0'),
)

class AgentState {
  /** Threads, newest first. Loaded when the panel opens. */
  threads = $state<ConversationSummary[]>([])
  /** The thread on screen. Null before the panel has opened one. */
  conversationId = $state<ConversationId | null>(null)
  turns = $state<Turn[]>([])
  settings = $state<AgentSettings | null>(null)
  memories = $state<Memory[]>([])

  /** Whether the panel is showing. Persisted; see `restore`. */
  open = $state(false)
  /** Set while a turn is in flight, so the composer disables and spins. */
  busy = $state(false)
  /** Shown above the composer. Cleared by the next send. */
  error = $state<string | null>(null)
  /**
   * Bumped to ask whichever composer is on screen to take the caret.
   *
   * A counter rather than a flag, so asking twice in a row still moves it:
   * the composer watches the number, and a flag already `true` would not
   * change when it was asked again.
   */
  focusTick = $state(0)
  /**
   * Whether somebody has something typed in the composer and not yet sent.
   * Only the bird reads it -- it listens while you write to it.
   */
  composing = $state(false)

  constructor() {
    // A conversation quotes the vault back at you — entry titles, task names,
    // whatever you asked about. It goes when the key does, for the same
    // reason the search index does.
    app.onLock(() => this.reset())
  }

  reset() {
    this.#words.flush()
    this.threads = []
    this.conversationId = null
    this.turns = []
    this.settings = null
    this.memories = []
    this.busy = false
    this.#spoken = null
    this.error = null
    this.composing = false
  }

  /**
   * What to call it on screen: always Jatayu. The wake word is trained on that
   * name, so the assistant is no longer named by the person; a vault that
   * still holds an old name keeps it in the record and nowhere else.
   */
  get displayName(): string {
    return 'Jatayu'
  }

  /** Does this vault's backend carry the assistant's domain at all? */
  get supported(): boolean {
    return app.status?.capabilities?.agent === true
  }

  /**
   * Is there enough configuration to send anything?
   *
   * The three states the panel draws differently: unsupported (no panel),
   * supported but unconfigured (a link to settings), and ready.
   */
  get ready(): boolean {
    // Switched on, and the medium model -- the assistant's -- configured and
    // keyed. A model on this machine needs no key; see `models.usable`.
    return this.settings?.enabled === true && models.usable('medium')
  }

  async toggle() {
    this.open = !this.open
    openPref.set(this.open)
    if (this.open) await this.load()
  }

  /** Restore whether the panel was showing. Called once, at startup. */
  restore() {
    this.open = openPref.get()
  }

  /**
   * Load if the panel is showing and has nothing.
   *
   * `toggle` is not enough on its own. The rail can be on screen without
   * anybody having clicked it this session -- restored at startup, or still
   * open after a lock cleared its state -- and in both cases a fully
   * configured assistant would otherwise draw its "not set up yet" screen
   * until somebody closed the panel and opened it again.
   */
  async ensureLoaded() {
    if (this.open && this.supported && !this.settings) await this.load()
  }

  /** Settings and threads. Cheap, and repeated whenever the panel opens. */
  /**
   * The settings alone, without the threads.
   *
   * What `quick` needs, and it needs it without the rest: `load` also fetches
   * fifty conversations and *starts a thread*, which is a write, and nothing
   * about a shelf filling in its own fields should mint a conversation.
   */
  async loadSettings() {
    if (!this.supported) return
    if (this.settings) return
    try {
      ;[this.settings] = await Promise.all([api.agentSettings(), models.load()])
    } catch (e) {
      // Quiet: every caller of this draws a suggestion or nothing, and the
      // rail's own `load` reports properly for the case somebody is looking.
      await quietly(e)
    }
  }

  /**
   * Settings and threads, and a conversation to be in.
   *
   * The conversation is the last one, not a fresh one. It used to start a new
   * thread every time the rail first opened in a session, which made the
   * assistant something you asked one question at a time and then lost --
   * and made "what did we decide yesterday" a trip to the history list. Now
   * it is one long conversation that carries on until somebody presses New;
   * the service keeps the model's view of it to the recent part, so a thread
   * months long costs no more per turn than one a day old.
   */
  async load() {
    if (!this.supported) return
    try {
      ;[this.settings] = await Promise.all([api.agentSettings(), models.load()])
      this.threads = await api.conversations(50)
      if (!this.conversationId) {
        const last = this.threads[0]
        if (last) await this.openThread(last.id)
        else await this.startThread()
      }
    } catch (e) {
      if (isLocked(e)) return void (await handle(e))
      this.error = e instanceof Error ? e.message : String(e)
    }
  }

  /** Begin a thread. Not saved until something is said in it. */
  async startThread() {
    if (this.busy) return
    try {
      const conversation = await api.newConversation()
      this.conversationId = conversation.id
      this.turns = []
      this.error = null
      this.focusComposer()
    } catch (e) {
      await handle(e)
    }
  }

  /** Ask the composer on screen to take the caret. See `focusTick`. */
  focusComposer() {
    this.focusTick += 1
  }

  /** The thread on screen, as the list knows it -- for a title to draw. */
  get current(): ConversationSummary | null {
    return this.threads.find((t) => t.id === this.conversationId) ?? null
  }

  /** Open a thread from the history list and replay it. */
  async openThread(id: ConversationId) {
    if (this.busy) return
    try {
      const messages = await api.conversationMessages(id)
      this.conversationId = id
      this.turns = replay(messages)
      this.error = null
    } catch (e) {
      await handle(e)
    }
  }

  async deleteThread(id: ConversationId) {
    try {
      await api.deleteConversation(id)
      this.threads = this.threads.filter((t) => t.id !== id)
      if (this.conversationId === id) await this.startThread()
    } catch (e) {
      await handle(e)
    }
  }

  /**
   * Say something, and draw what comes back as it arrives.
   *
   * The person's turn is appended locally before the request goes out, so the
   * panel shows what was asked even while the model is still thinking about
   * it — and if the request fails, the question is still on screen rather
   * than having vanished with it.
   *
   * `pictures` go with it, each made ready by `api.preparePicture`; and
   * `files`, any file at all, by its id in the files catalog -- `addFiles`
   * has already put it there, so nothing large goes through this call. A
   * picture or a file with nothing typed is a message too.
   */
  /** A conversation is being talked here: what is said is its next turn, and
   *  a typed one beside it would run alongside and be stopped with it. */
  talking = $state(false)

  async send(
    prompt: string,
    onScreen: OnScreen | null,
    pictures: Attachment[] = [],
    files: FileId[] = [],
  ): Promise<boolean> {
    const text = prompt.trim()
    if ((!text && pictures.length === 0 && files.length === 0) || this.busy || this.talking) {
      return false
    }
    if (!this.conversationId) {
      // Nothing to send into: an unlock cleared the thread, or minting one
      // failed. Said out loud, because the composer clears on the strength
      // of this answer and silence would eat what was typed.
      this.error = 'No conversation is open. Try again in a moment.'
      return false
    }

    this.error = null
    this.busy = true
    this.turns.push(emptyTurn('user', this.#nextLocalId(), text, pictures, files))

    // Pushed first, then read back out. `turns` is `$state`, so pushing an
    // object stores a *proxy* of it and the reference handed in is not the
    // one the panel watches: folding the stream into that raw object updates
    // nothing on screen -- no prose, no tool cards, and so no confirm
    // buttons on a destructive call. Everything below must go through the
    // array.
    this.turns.push(liveTurn(this.#nextLocalId()))
    const reply = this.turns[this.turns.length - 1]!
    this.#reply = reply
    const conversationId = this.conversationId

    try {
      await sendMessage(conversationId, text, onScreen, pictures, files, (event) =>
        this.#fold(reply, event),
      )
      // The thread has a title now, and has moved to the top of the list.
      this.threads = await api.conversations(50)
    } catch (e) {
      if (isLocked(e)) {
        await handle(e)
        // Accepted, then interrupted. The prompt was written down before the
        // model was called, so it is not lost and must not be put back in
        // the composer to be asked twice.
        return true
      }
      reply.error = e instanceof Error ? e.message : String(e)
    } finally {
      this.#words.flush()
      this.busy = false
      this.#reply = null
      // A card still open when the turn ends is stranded: the run has gone,
      // so no result can arrive and no answer can reach it.
      settle(reply)
    }
    return true
  }

  /** The reply being streamed into, while there is one. For `stop`. */
  #reply: Turn | null = null

  /**
   * Stop the turn that is running.
   *
   * Marked on the turn before the request goes, so the panel says "Stopped"
   * at once rather than after a round trip, and so `settle` draws a card
   * that was still running as stopped rather than failed. The turn then
   * ends the ordinary way -- the service sends `finished` with whatever had
   * been said -- which is what clears `busy`.
   *
   * A spoken turn is stopped the same way. If the service says there was
   * nothing of that kind to stop, the mark comes off again, so a reply that
   * carries on is not drawn as stopped.
   */
  async stop() {
    const typed = this.#reply
    const reply = typed ?? this.#spoken
    if (!this.busy || !reply || !this.conversationId || reply.stopped) return
    reply.stopped = true
    try {
      const reached = await api.cancelTurn(this.conversationId)
      if (!reached && !typed) reply.stopped = false
    } catch (e) {
      await handle(e)
    }
  }

  // ── A turn spoken aloud ─────────────────────────────────────────────
  //
  // The voice session runs its own turns and tells the window about them
  // (`voice.svelte.ts`), so what `send` does for a typed turn -- push the
  // question, push a live reply, fold the stream into it -- is done here in
  // pieces, by whoever is hearing the events.

  /** The reply a spoken turn is streaming into, while there is one. */
  #spoken: Turn | null = null

  /**
   * Somebody has said something out loud: draw it as their message, and open
   * the reply it is about to get.
   *
   * A reply still open from before is settled first -- a person who talks over
   * the assistant starts a new turn, and the old one must not be left
   * spinning above it.
   */
  beginSpoken(text: string) {
    this.endSpoken()
    this.error = null
    this.busy = true
    this.turns.push(emptyTurn('user', this.#nextLocalId(), text))
    // Pushed first and read back, for the reason `send` gives: `turns` is
    // `$state`, and only the proxy the array hands out is watched.
    this.turns.push(liveTurn(this.#nextLocalId()))
    this.#spoken = this.turns[this.turns.length - 1]!
  }

  /**
   * One thing from the spoken turn, folded into its reply as a typed turn's
   * stream is. `finished` and `failed` end it. Nothing is drawn for an event
   * that arrives with no turn open.
   */
  applySpoken(event: AgentEvent) {
    const reply = this.#spoken
    if (!reply) return
    this.#fold(reply, event)
    if (event.type === 'finished' || event.type === 'failed') this.endSpoken()
  }

  /** The person talked over reply `messageId`: it now reads what they heard. */
  cutSpoken(messageId: string, text: string) {
    // What was held back was said before the cut, and the cut replaces it.
    this.#words.flush()
    cutReply(this.turns, messageId, text)
  }

  /**
   * The spoken turn is over, one way or another. A card still open is
   * stranded and is settled, as `send` does after its request returns.
   */
  endSpoken() {
    const reply = this.#spoken
    if (!reply) return
    this.#words.flush()
    this.#spoken = null
    // Not while a typed turn is running beside it: that one clears it.
    if (this.#reply === null) this.busy = false
    settle(reply)
  }

  /** Read the thread list again: a spoken turn gives a new thread its title. */
  async refreshThreads() {
    try {
      this.threads = await api.conversations(50)
    } catch (e) {
      await quietly(e)
    }
  }

  /**
   * An id for a turn the vault has not named yet.
   *
   * Unique per turn rather than a shared literal, because the panel keys its
   * `{#each}` on it: two turns sharing one key is a runtime error that takes
   * the whole render down, and a turn keeps its local id whenever a request
   * fails before the backend reports the real one.
   */
  #localSeq = 0
  #nextLocalId(): string {
    this.#localSeq += 1
    return `local-${this.#localSeq}`
  }

  /**
   * Answer a confirmation: confirm, decline, or -- for a card that offers it
   * -- park the call as a proposal for later. See `docs/plans/dreaming.md`'s
   * Phase 5. `'always'` is a yes that also adds the question's website to the
   * safe websites; only a card with a `site` offers it, and the backend reads
   * it as a plain yes for one that does not.
   *
   * A false result means nothing was waiting any more — the turn was
   * cancelled between the question and the click — so the card is marked
   * rather than left with buttons that do nothing.
   */
  async confirm(callId: string, answer: 'confirm' | 'decline' | 'later' | 'always') {
    const card = this.turns.flatMap((t) => t.cards).find((c) => c.callId === callId)
    if (!card || card.state !== 'waiting') return
    // Marked before the round trip so a second click cannot answer twice.
    const yes = answer === 'confirm' || answer === 'always'
    card.state = yes ? 'running' : answer === 'later' ? 'later' : 'declined'
    // `site` is what the card offered; `trusted` is what this answer asked
    // to add -- the card says it was added only once the settings show it.
    if (answer === 'always') card.trusted = card.site ?? null
    try {
      const answered = await api.confirmToolCall(
        callId,
        yes,
        answer === 'later',
        answer === 'always',
      )
      if (!answered) {
        card.state = 'failed'
        card.trusted = null
      }
    } catch (e) {
      card.trusted = null
      await handle(e)
    }
  }

  /**
   * The words streaming in, drawn once a frame rather than once a fragment;
   * see `DeltaBatch`. Flushed before anything else touches the turn.
   */
  #words = new DeltaBatch()

  /**
   * Fold an event into the turn it belongs to -- and, when it is the end of a
   * call somebody answered "Always allow", read the settings. The service
   * saves the website as it takes that answer, and by the time the call has
   * finished it has either done so or logged why not; nothing sooner says
   * which, so this is the one read, and the card's note waits for it.
   */
  #fold(turn: Turn, event: AgentEvent) {
    if (event.type === 'delta' || event.type === 'thinking') return this.#words.add(turn, event)
    // Anything else lands after the words that came before it.
    this.#words.flush()
    applyEvent(turn, event)
    if (event.type !== 'toolFinished') return
    // Told how to say a word: the list Settings draws is the store's.
    if (event.name === 'remember_pronunciation' && event.ok) {
      void this.#reloadSettings()
      return
    }
    if (turn.cards.some((c) => c.callId === event.callId && c.trusted)) void this.#reloadSettings()
  }

  /**
   * Read the settings again once an answer has changed them behind this
   * store's back -- "always allow" adds a website -- so Settings and the
   * card's note show what is stored. A failure here changes nothing: the
   * settings stay as they were and the note stays unsaid.
   */
  async #reloadSettings() {
    try {
      this.settings = await api.agentSettings()
    } catch (e) {
      await quietly(e)
    }
  }

  // ── Settings ──────────────────────────────────────────────────────────

  async saveSettings(settings: AgentSettings) {
    this.settings = await api.saveAgentSettings(settings)
  }

  /**
   * How often feedback may come and where it may look. Not `saveSettings`:
   * like the safe websites, the backend keeps what is stored for feedback
   * when the rest is saved whole, so another window's older copy never puts
   * a choice back.
   */
  async saveGrowth(growth: GrowthSettings) {
    this.settings = await api.saveGrowthSettings(growth)
  }

  /**
   * Let the assistant open pages on `site` without asking. `site` may be an
   * address or a host; what the backend stores is in the settings it answers
   * with. Throws its refusal -- "not a website's address" -- for the pane to
   * show beside the box that was typed in.
   *
   * Not `saveSettings`: the list is the backend's to change only through
   * these two, so saving the pane's other settings never carries it.
   */
  async trustSite(site: string) {
    this.settings = await api.trustSite(site)
  }

  /** Take `site` off the safe websites. Throws as `trustSite` does. */
  async untrustSite(site: string) {
    this.settings = await api.untrustSite(site)
  }

  /**
   * Have every voice say `word` as `say`. Throws the backend's refusal for
   * the pane to show. Like the safe websites, never part of `saveSettings`:
   * the assistant can add one while the pane is open.
   */
  async setPronunciation(word: string, say: string) {
    this.settings = await api.setPronunciation(word, say)
  }

  /** Let the voices say `word` their own way again. Throws as `setPronunciation` does. */
  async removePronunciation(word: string) {
    this.settings = await api.removePronunciation(word)
  }

  async loadMemories() {
    try {
      this.memories = await api.memories()
    } catch (e) {
      await handle(e)
    }
  }

  async forget(id: string) {
    try {
      await api.deleteMemory(id)
      this.memories = this.memories.filter((m) => m.id !== id)
    } catch (e) {
      await handle(e)
    }
  }
}

export const agent = new AgentState()
