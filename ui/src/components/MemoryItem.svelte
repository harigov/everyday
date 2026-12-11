<script lang="ts">
  // One memory in the Memory view: its words (edited in place), what sort of
  // thing it is, where it came from, and what it rests on.
  //
  // The wording and the promises are the old pane's: a noticed memory "may be
  // wrong -- say so, and it stops assuming it", a struck-out one is kept so a
  // later dream cannot learn it again, and a pin means it will not be
  // forgotten to make room.

  import { assistant } from '../lib/assistant.svelte'
  import { focusOnMount } from '../lib/focus'
  import { relativeTime } from '../lib/format'
  import { hasReasons, MEMORY_KIND_LABELS, trackRecord, type TopicRow } from '../lib/memory-topics'
  import { app } from '../lib/state.svelte'
  import type { Memory } from '../lib/types'
  import Icon from './Icon.svelte'

  let {
    memory,
    rows,
    onforget,
  }: {
    memory: Memory
    /** Every topic, as the rows of the tree, for "Move to". */
    rows: TopicRow[]
    onforget: (memory: Memory) => void
  } = $props()

  let editing = $state(false)
  let draft = $state('')
  let open = $state(false)

  const kind = $derived(memory.kind ?? 'fact')
  const noticed = $derived(memory.origin === 'inferred')
  const struck = $derived(memory.origin === 'rejected')
  const record = $derived(trackRecord(memory))

  /** "from your journal (Daily, 3 Dec)". Never the page's words. */
  const source = $derived.by(() => {
    const from = memory.fromJournal
    if (!from) return null
    const name = app.journals.find((j) => j.id === from.journalId)?.name ?? 'a journal'
    const day = new Date(from.day + 'T00:00:00').toLocaleDateString(undefined, {
      day: 'numeric',
      month: 'short',
    })
    return `from your journal (${name}, ${day})`
  })

  function begin() {
    draft = memory.text
    editing = true
  }

  function commit() {
    if (!editing) return
    editing = false
    void assistant.rewrite(memory, draft)
  }
</script>

<div class="memory" class:noticed class:struck>
  <div class="line">
    {#if editing}
      <input
        class="field text"
        aria-label="What it remembers"
        bind:value={draft}
        use:focusOnMount
        onblur={commit}
        onkeydown={(e) => {
          if (e.key === 'Enter') commit()
          if (e.key === 'Escape') editing = false
        }}
      />
    {:else if struck}
      <span class="memtext text">{memory.text}</span>
    {:else}
      <button class="memtext text" title="Edit" onclick={begin}>{memory.text}</button>
    {/if}

    {#if !editing && !struck}
      <button
        class="pinbtn"
        class:on={memory.pinned}
        aria-pressed={memory.pinned}
        aria-label={memory.pinned ? 'Pinned: it will not forget this' : 'Pin: keep this'}
        title={memory.pinned ? 'It may forget this to make room' : 'Keep this'}
        onclick={() => void assistant.togglePinned(memory)}
      >
        <Icon name="pin" size={13} />
      </button>
    {/if}
  </div>

  <div class="meta">
    <span class="kind">{MEMORY_KIND_LABELS[kind]}</span>
    {#if source}<span class="dim">{source}</span>{/if}
    {#if noticed && memory.lastSupported}
      <span class="dim">last seen {relativeTime(memory.lastSupported)}</span>
    {/if}
    {#if hasReasons(memory)}
      <button class="link" aria-expanded={open} onclick={() => (open = !open)}>
        {open ? 'Hide why' : 'Why it thinks so'}
      </button>
    {/if}
  </div>

  {#if open}
    <div class="why">
      {#if memory.evidence?.length}
        <ul>
          {#each memory.evidence as line, i (i)}<li>{line}</li>{/each}
        </ul>
      {/if}
      {#if memory.prediction}
        <p>It predicts: {memory.prediction}</p>
      {/if}
      {#if record}<p class="dim">{record}</p>{/if}
    </div>
  {/if}

  {#if !editing}
    <div class="actions">
      {#if struck}
        <button class="link" onclick={() => void assistant.restore(memory.id)}>Restore</button>
        <button class="link" onclick={() => onforget(memory)}>Delete</button>
      {:else}
        {#if noticed}
          <button class="link" onclick={() => void assistant.answerNoticed(memory.id, 'confirmed')}>
            That’s right
          </button>
          <button class="link" onclick={() => void assistant.answerNoticed(memory.id, 'rejected')}>
            That’s wrong
          </button>
        {/if}
        <button class="link" onclick={begin}>Edit</button>
        <select
          class="move"
          aria-label="Move to another topic"
          value=""
          onchange={(e) => {
            const to = e.currentTarget.value
            e.currentTarget.value = ''
            if (to === '') return
            void assistant.file(memory.id, to === '__inbox' ? null : to)
          }}
        >
          <option value="">Move to…</option>
          {#if memory.topicId}<option value="__inbox">Not yet filed</option>{/if}
          {#each rows as row (row.topic.id)}
            {#if row.topic.id !== memory.topicId}
              <option value={row.topic.id}>{row.path}</option>
            {/if}
          {/each}
        </select>
        <button class="link" onclick={() => onforget(memory)}>Forget</button>
      {/if}
    </div>
  {/if}
</div>

<style>
  .memory {
    display: grid;
    gap: var(--sp-1);
    padding: var(--sp-3) 0;
    border-bottom: 1px solid var(--border);
  }

  .line {
    display: flex;
    align-items: flex-start;
    gap: var(--sp-2);
  }

  .text {
    flex: 1;
    min-width: 0;
  }

  .memtext {
    color: var(--fg);
    font-size: var(--text-base);
    text-align: left;
  }

  button.memtext:hover {
    text-decoration: underline dotted;
  }

  .noticed .memtext {
    opacity: 0.85;
  }

  .struck .memtext {
    opacity: 0.8;
    text-decoration: line-through;
    text-decoration-color: var(--fg-faint);
  }

  .pinbtn {
    display: grid;
    place-items: center;
    flex: none;
    width: 22px;
    height: 22px;
    border-radius: var(--radius-sm);
    color: var(--fg-faint);
  }

  .pinbtn.on {
    background: var(--bg-active);
    color: var(--fg);
  }

  .meta,
  .actions {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--sp-1) var(--sp-3);
  }

  .kind {
    padding: 0 var(--sp-2);
    border-radius: var(--radius-sm);
    background: var(--bg-hover);
    color: var(--fg-muted);
    font-size: var(--text-xs);
  }

  .dim {
    color: var(--fg-faint);
    font-size: var(--text-xs);
  }

  .link {
    color: var(--accent);
    font-size: var(--text-sm);
  }

  .link:hover {
    text-decoration: underline;
  }

  .why {
    display: grid;
    gap: var(--sp-1);
    padding: var(--sp-2) var(--sp-3);
    border-radius: var(--radius);
    background: var(--bg-sunken);
    color: var(--fg-muted);
    font-size: var(--text-sm);
    line-height: 1.5;
  }

  .why ul {
    margin: 0;
    padding-left: var(--sp-4);
  }

  .move {
    max-width: 11rem;
    padding: 0;
    border: 0;
    background: transparent;
    color: var(--accent);
    font-size: var(--text-sm);
  }

  :global([data-phone]) .actions .link,
  :global([data-phone]) .meta .link,
  :global([data-phone]) .move {
    display: inline-flex;
    align-items: center;
    min-height: 44px;
    font-size: var(--text-base);
  }
  :global([data-phone]) .memtext {
    min-height: 44px;
    padding: var(--sp-2) 0;
  }
  :global([data-phone]) .pinbtn {
    width: 44px;
    height: 44px;
  }
</style>
