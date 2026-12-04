<script lang="ts">
  // One notice: who or where it is from, the one line, and -- while it still
  // wants an answer -- its answers as buttons, the one Jatayu would pick
  // marked. Drawn by Settings → Notices under Needs you (answers, nothing
  // about where it went) and under Recent (where it went and how it ended).
  //
  // Everything here but the buttons' meaning was written by a source: a
  // coding agent's question, a mail's sender, a page. It is drawn as plain
  // text, never as markup, and the detail is folded under More so a long
  // one does not push the next notice off the page.
  //
  // A notice that needs the person but has no answers to press is answered
  // the way the router would take it: words typed for a helper that takes
  // them, and for the rest a line saying where it is answered instead --
  // a question on its card or in the chat, which the router refuses here --
  // so no row under Needs you is a dead end.
  //
  // One that must reach them is never marked seen by being drawn (seeing it
  // stops the router carrying it on to the chat and a call), so while it is
  // unseen and has nothing to press it offers "Got it": the person saying
  // they have seen it.

  import { agent } from '../lib/agent.svelte'
  import {
    answeredText,
    answerWay,
    deliveryLine,
    mayEscalate,
    needsYou,
    recommendedAnswer,
    sourceName,
    stateLabel,
    urgencyLabel,
    whenText,
  } from '../lib/notices'
  import { notices } from '../lib/notices.svelte'
  import { panels } from '../lib/panels.svelte'
  import { app } from '../lib/state.svelte'
  import type { Notice } from '../lib/types'

  let {
    notice,
    recent = false,
    onanswered,
  }: {
    notice: Notice
    /** Recent's row: where it went and how it ended, rather than only what it asks. */
    recent?: boolean
    /**
     * An answer given, with what came of it. Under Needs you the row leaves
     * the list the moment it is answered, so the list says it instead.
     */
    onanswered?: (label: string, outcome: string) => void
  } = $props()

  const answers = $derived(notice.answers ?? [])
  const recommended = $derived(recommendedAnswer(notice) ?? null)
  /** Still asking: open, with something to press. */
  const asking = $derived(notice.state === 'open' && answers.length > 0)
  const where = $derived(recent ? deliveryLine(notice) : '')
  /** How it is answered from here, for one that waits on the person. */
  const way = $derived(needsYou(notice) ? answerWay(notice) : null)
  /** Must reach them, unseen, with no answer to press: "Got it" stops it. */
  const canAcknowledge = $derived(
    !notice.seen && way?.way !== 'buttons' && mayEscalate(notice, notices.settings),
  )
  /** A question asked in a conversation: the way there. */
  const thread = $derived(notice.reply?.type === 'question' ? (notice.conversation ?? null) : null)

  /** How it stands, in a few words, for Recent. Open ones say whether they wait on the person. */
  const stateText = $derived.by(() => {
    if (notice.state === 'answered') return answeredText(notice) || stateLabel('answered')
    if (notice.state === 'open') {
      if (notice.held) return 'Held for later'
      if (needsYou(notice)) return 'Waiting for you'
    }
    return stateLabel(notice.state)
  })

  /** The answer pressed, while it is on its way. The store refuses a second. */
  let pressed = $state<string | null>(null)
  const busy = $derived(pressed !== null || notices.answering.includes(notice.id))
  /** What came of the answer, said under the buttons. */
  let outcome = $state<string | null>(null)

  async function answer(label: string, value: string): Promise<boolean> {
    if (busy) return false
    pressed = value
    outcome = null
    try {
      const said = await notices.answer(notice.id, value)
      if (said === null) return false
      outcome = said.trim() || null
      onanswered?.(label, said.trim())
      return true
    } finally {
      pressed = null
    }
  }

  /** The words being written for a helper that takes words. */
  let words = $state('')

  async function sendWords(e: Event) {
    e.preventDefault()
    const text = words.trim()
    if (!text) return
    if (await answer(text, text)) words = ''
  }

  /** "Got it" under way, so a double press is one call. */
  let acknowledging = $state(false)

  async function acknowledge() {
    if (acknowledging) return
    acknowledging = true
    try {
      await notices.markSeen([notice.id])
    } finally {
      acknowledging = false
    }
  }

  /** The conversation the question was asked in, put on screen over Settings. */
  async function openThread(id: string) {
    panels.closeSettings()
    // Loaded first, because loading opens the latest conversation when none
    // is open; this one is then put on screen over the top.
    await agent.load()
    if (await app.goTo('assistant')) await agent.openThread(id)
  }
</script>

<li class="notice" class:urgent={notice.urgency === 'high' || notice.urgency === 'critical'}>
  <header class="head">
    <span class="eyebrow">{sourceName(notice.source, notices.sources)}</span>
    {#if notice.urgency === 'critical'}<span class="must">{urgencyLabel('critical')}</span>{/if}
    <span class="spacer"></span>
    <span class="when">{whenText(notice.createdAt)}</span>
  </header>

  <p class="title">{notice.title}</p>
  {#if notice.text}<p class="text">{notice.text}</p>{/if}

  {#if asking}
    <div class="answers" role="group" aria-label="Answers to {notice.title}">
      {#each answers as a, i (i)}
        {@const best = recommended !== null && i === notice.recommended}
        <button
          class="btn btn-sm"
          class:btn-primary={best}
          class:btn-outline={!best}
          disabled={busy}
          aria-label={best ? `${a.label} (recommended)` : a.label}
          title={best ? 'What Jatayu would pick' : undefined}
          onclick={() => void answer(a.label, a.value)}
        >
          {#if pressed === a.value}<span class="spinner" aria-hidden="true"></span>{/if}
          {a.label}
        </button>
      {/each}
    </div>
    {#if recommended}
      <p class="rec">Jatayu would pick “{recommended.label}”.</p>
    {/if}
  {:else if way?.way === 'words'}
    <form class="words" onsubmit={sendWords}>
      <input
        class="field"
        bind:value={words}
        disabled={busy}
        placeholder="Your answer"
        aria-label="Your answer to {notice.title}"
      />
      <button class="btn btn-sm btn-outline" type="submit" disabled={busy || !words.trim()}>
        {#if pressed !== null}<span class="spinner" aria-hidden="true"></span>{/if}
        Send
      </button>
    </form>
  {:else if way?.way === 'none'}
    <p class="rec">
      {way.note}
      {#if thread}
        <button class="link" onclick={() => void openThread(thread)}>Open the conversation</button>
      {/if}
    </p>
  {/if}
  {#if canAcknowledge}
    <div class="answers">
      <button
        class="btn btn-sm btn-outline"
        disabled={acknowledging}
        title="Stops it being carried on to your chat and a call"
        onclick={() => void acknowledge()}
      >
        Got it
      </button>
    </div>
  {/if}
  {#if outcome}<p class="outcome" role="status">{outcome}</p>{/if}

  {#if notice.detail}
    <details class="more">
      <summary>More</summary>
      <p class="detail">{notice.detail}</p>
    </details>
  {/if}

  {#if recent}
    <p class="facts">
      <span class="state" data-state={notice.state}>{stateText}</span>
      {#if where}<span class="where">{where}</span>{/if}
    </p>
  {/if}
</li>

<style>
  /* The card the background jobs and Recently deleted rows are drawn on. */
  .notice {
    display: grid;
    gap: var(--sp-2);
    min-width: 0;
    padding: var(--sp-3) var(--sp-4);
    border: 1px solid var(--border);
    border-radius: var(--radius);
    background: var(--bg);
  }
  .notice.urgent {
    border-color: color-mix(in oklab, var(--warning) 45%, var(--border));
  }

  .head {
    display: flex;
    align-items: baseline;
    gap: var(--sp-2);
    min-width: 0;
  }
  .spacer {
    flex: 1;
  }
  .must {
    font-size: var(--text-xs);
    font-weight: 600;
    color: color-mix(in oklab, var(--warning) 70%, var(--fg));
  }
  .when {
    flex: none;
    font-size: var(--text-xs);
    color: var(--fg-subtle);
    font-variant-numeric: tabular-nums;
  }

  .title {
    margin: 0;
    font-weight: 600;
    overflow-wrap: anywhere;
  }
  .text {
    margin: 0;
    color: var(--fg-muted);
    line-height: var(--leading-normal);
    overflow-wrap: anywhere;
  }

  .answers {
    display: flex;
    flex-wrap: wrap;
    gap: var(--sp-2);
    margin-top: var(--sp-1);
  }
  .rec,
  .outcome {
    margin: 0;
    font-size: var(--text-sm);
    color: var(--fg-subtle);
  }
  .outcome {
    color: var(--fg-muted);
  }

  /* Words for a helper: the field takes the room, the button keeps its own. */
  .words {
    display: flex;
    gap: var(--sp-2);
    align-items: center;
    margin-top: var(--sp-1);
  }
  /* As tall as the small button beside it, not the full-size field. */
  .words .field {
    flex: 1;
    min-width: 0;
    height: 28px;
  }
  .words .btn {
    flex: none;
  }
  .link {
    color: var(--accent);
    font-weight: 550;
  }
  .link:hover {
    text-decoration: underline;
  }

  .more > summary {
    cursor: pointer;
    font-size: var(--text-sm);
    color: var(--fg-muted);
  }
  /* A source's own words, kept as written: line breaks and all, and never
     wider than the card. */
  .detail {
    margin: var(--sp-2) 0 0;
    font-size: var(--text-sm);
    line-height: var(--leading-normal);
    color: var(--fg-muted);
    white-space: pre-wrap;
    overflow-wrap: anywhere;
    user-select: text;
  }

  .facts {
    display: flex;
    flex-wrap: wrap;
    gap: var(--sp-1) var(--sp-3);
    margin: 0;
    font-size: var(--text-xs);
    color: var(--fg-subtle);
  }
  .state {
    font-weight: 600;
    color: var(--fg-muted);
  }
  .state[data-state='expired'] {
    color: color-mix(in oklab, var(--warning) 70%, var(--fg));
  }
</style>
