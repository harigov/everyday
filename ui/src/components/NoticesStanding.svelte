<script lang="ts">
  // Settings → Notices → Standing requests: what the person asked for that
  // keeps holding -- "keep me posted on the agents by voice until I'm back
  // at my desk" -- each with a way to end it, and a small form to make one
  // by hand. Most are made by saying so to the assistant; this is where they
  // can be seen and ended without asking.
  //
  // Each add and each end is saved at once, through its own command: a
  // standing request is a thing made or ended, not a choice in a draft.

  import { UNTIL_CHOICES, requestText, sourceName, untilText } from '../lib/notices'
  import { notices } from '../lib/notices.svelte'
  import type { NoticeChannel, NoticeUntil, StandingRequest } from '../lib/types'
  import EmptyState from './EmptyState.svelte'
  import NoticesChannels from './NoticesChannels.svelte'
  import NoticesTime from './NoticesTime.svelte'

  /** The requests that still hold, newest first. */
  const active = $derived(notices.standing)
  /** What a request can be about: every source but feedback on what the
   *  person did themselves, which is never routed anywhere else. */
  const choosable = $derived(notices.sources.filter((s) => !s.ownAction))

  type UntilKind = NoticeUntil['type']
  /** The ways one can end, in the words it is said back with, and a time. */
  const UNTILS: { id: UntilKind; label: string }[] = [
    ...UNTIL_CHOICES.map((u) => ({ id: u.type, label: capital(untilText(u)) })),
    { id: 'at', label: 'Until a time' },
  ]

  function capital(s: string): string {
    return s.charAt(0).toUpperCase() + s.slice(1)
  }

  let source = $state('*')
  let channel = $state<NoticeChannel | null>(null)
  let until = $state<UntilKind>('endOfDay')
  /** The instant, for `until` at a time. */
  let at = $state<string | null>(null)
  let adding = $state(false)
  /** The request whose End is under way, so a double press does nothing. */
  let ending = $state<string | null>(null)
  /** What the last add came to, said beside its button. */
  let said = $state<string | null>(null)

  const canAdd = $derived(!adding && (until !== 'at' || at !== null))

  /** The `until` the form says, or `null` while a time is wanted and missing. */
  function chosenUntil(): NoticeUntil | null {
    switch (until) {
      case 'at':
        return at ? { type: 'at', at } : null
      case 'stop':
        return { type: 'stop' }
      case 'endOfDay':
        return { type: 'endOfDay' }
      case 'voiceEnds':
        return { type: 'voiceEnds' }
      case 'backAtDesk':
        return { type: 'backAtDesk' }
    }
  }

  async function add(e: Event) {
    e.preventDefault()
    const ends = chosenUntil()
    if (!canAdd || !ends) return
    adding = true
    said = null
    try {
      const made = await notices.addRequest({
        source,
        ...(channel ? { channel } : {}),
        until: ends,
      })
      if (made) {
        said = 'Added.'
        at = null
      }
    } finally {
      adding = false
    }
  }

  async function end(r: StandingRequest) {
    if (ending) return
    ending = r.id
    said = null
    try {
      await notices.endRequest(r.id)
    } finally {
      ending = null
    }
  }
</script>

<section>
  <p class="hint">
    Something you asked for that keeps holding until the time you gave. Say it to the assistant,
    “keep me posted on the agents by voice until I’m back”, or add one here.
  </p>

  {#if active.length === 0}
    <EmptyState lead="No standing requests." centred={false}>
      {#snippet note()}
        Everything reaches you the way How you’re reached says.
      {/snippet}
    </EmptyState>
  {:else}
    <ul class="rows">
      {#each active as r (r.id)}
        {@const words = requestText(r, notices.sources)}
        <li class="row">
          <div class="what">
            <span class="name">{words}</span>
            {#if r.said}<span class="said">You said “{r.said}”</span>{/if}
          </div>
          <button
            class="btn btn-outline btn-sm"
            disabled={ending !== null}
            aria-label="End: {words}"
            onclick={() => void end(r)}
          >
            End
          </button>
        </li>
      {/each}
    </ul>
  {/if}
</section>

<section>
  <h3 class="eyebrow">Add one</h3>
  <form class="add" onsubmit={add}>
    <label class="setting">
      <span>About</span>
      <select class="field" bind:value={source}>
        <option value="*">Everything</option>
        {#each choosable as s (s.key)}
          <option value={s.key}>{sourceName(s.key, notices.sources)}</option>
        {/each}
      </select>
    </label>

    <div class="setting">
      <span>Reach me</span>
      <NoticesChannels bind:value={channel} label="Where to reach you" />
    </div>

    <div class="until">
      <label class="setting">
        <span>For how long</span>
        <select class="field" bind:value={until}>
          {#each UNTILS as u (u.id)}
            <option value={u.id}>{u.label}</option>
          {/each}
        </select>
      </label>
      {#if until === 'at'}
        <div class="setting">
          <span>Time</span>
          <NoticesTime bind:value={at} label="Until what time" />
        </div>
      {/if}
    </div>

    <div class="row-end">
      {#if said}<span class="said-now" role="status">{said}</span>{/if}
      <button class="btn btn-primary" type="submit" disabled={!canAdd}>
        {adding ? 'Adding…' : 'Add standing request'}
      </button>
    </div>
  </form>
</section>

<style>
  section {
    display: flex;
    flex-direction: column;
    gap: var(--sp-3);
    min-width: 0;
  }
  section + section {
    margin-top: var(--sp-6);
  }

  .rows {
    display: grid;
    gap: var(--sp-2);
    margin: 0;
    padding: 0;
    list-style: none;
  }
  .row {
    display: flex;
    align-items: center;
    gap: var(--sp-4);
    padding: var(--sp-3) var(--sp-4);
    border: 1px solid var(--border);
    border-radius: var(--radius);
    background: var(--bg);
  }
  .what {
    display: grid;
    flex: 1;
    gap: 2px;
    min-width: 0;
  }
  .name {
    font-weight: 550;
    overflow-wrap: anywhere;
  }
  .said {
    font-size: var(--text-xs);
    color: var(--fg-subtle);
    overflow-wrap: anywhere;
  }
  .row .btn {
    flex: none;
  }

  .add {
    display: flex;
    flex-direction: column;
    gap: var(--sp-4);
    min-width: 0;
  }
  /* A caption over its control, the way Assistant's settings draw theirs. */
  .setting {
    display: flex;
    flex-direction: column;
    gap: var(--sp-2);
    min-width: 0;
  }
  .setting > span {
    font-size: var(--text-sm);
    font-weight: 550;
    color: var(--fg-muted);
  }
  .until {
    display: flex;
    flex-wrap: wrap;
    align-items: flex-end;
    gap: var(--sp-3);
  }
  .until > .setting:first-child {
    flex: 1;
  }
  .row-end {
    display: flex;
    align-items: center;
    justify-content: flex-end;
    gap: var(--sp-3);
  }
  .said-now {
    flex: 1;
    font-size: var(--text-sm);
    color: var(--fg-muted);
  }

  :global([data-phone]) .row {
    flex-direction: column;
    align-items: stretch;
  }
</style>
