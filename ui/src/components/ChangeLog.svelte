<script lang="ts">
  // What the assistant changed on its own, newest first, with the reason it
  // gave and a "Put back" for each.
  //
  // Undo is all or nothing, and the service refuses it when anything the
  // change touched has been changed since -- by you, or by a later change.
  // That sentence is shown under the row it is about, where the finger was,
  // rather than as a notice that could belong to anything.

  import { assistant } from '../lib/assistant.svelte'
  import { friendlyDate, relativeTime } from '../lib/format'
  import { isoDate } from '../lib/time'
  import type { AssistantChange, ChangeArea } from '../lib/types'
  import EmptyState from './EmptyState.svelte'
  import Icon from './Icon.svelte'

  const AREAS: { id: ChangeArea | null; label: string }[] = [
    { id: null, label: 'All' },
    { id: 'schedule', label: 'Schedule' },
    { id: 'memory', label: 'Memory' },
    { id: 'goal', label: 'Goals' },
  ]

  const area = $derived(assistant.changeArea)
  const shown = $derived(assistant.changes.filter((c) => area === null || c.area === area))

  /** The days present, newest first, each with its changes in order. */
  const days = $derived.by(() => {
    const out: { key: string; label: string; rows: AssistantChange[] }[] = []
    for (const change of shown) {
      // The day here, not the day in UTC: an evening's change belongs to that
      // evening.
      const key = isoDate(new Date(change.at))
      let day = out.find((d) => d.key === key)
      if (!day) {
        day = { key, label: friendlyDate(key), rows: [] }
        out.push(day)
      }
      day.rows.push(change)
    }
    return out
  })

  let errors = $state<Record<string, string>>({})
  let busy = $state<string | null>(null)

  async function putBack(change: AssistantChange) {
    busy = change.id
    delete errors[change.id]
    const refused = await assistant.undoChange(change.id)
    busy = null
    if (refused) errors[change.id] = refused
  }
</script>

<div class="log">
  <p class="lead">
    What it did on its own, with its reason. Put back anything you would rather it had left alone —
    it is told, and does not do it again. Kept for 30 days.
  </p>

  <div class="seg-group" role="radiogroup" aria-label="Show changes to">
    {#each AREAS as a (a.label)}
      <button
        class="seg-opt"
        class:on={area === a.id}
        role="radio"
        aria-checked={area === a.id}
        onclick={() => (assistant.changeArea = a.id)}
      >
        {a.label}
      </button>
    {/each}
  </div>

  {#if shown.length === 0}
    <EmptyState lead="Nothing changed on its own">
      {#snippet icon()}<Icon name="tick" size={34} weight={1.4} />{/snippet}
      {#snippet note()}
        When it moves a task, sets time aside or rewrites what it remembers, it turns up here with
        why.
      {/snippet}
    </EmptyState>
  {/if}

  {#each days as day (day.key)}
    <section aria-label={day.label}>
      <p class="lead heading">{day.label}</p>
      {#each day.rows as change (change.id)}
        <div class="change" class:undone={!!change.undoneAt}>
          <div class="said">
            <span class="summary">{change.summary}</span>
            {#if change.why}<span class="why">{change.why}</span>{/if}
            {#if errors[change.id]}
              <span class="refused" role="alert">{errors[change.id]}</span>
            {/if}
          </div>
          {#if change.undoneAt}
            <span class="dim">Put back {relativeTime(change.undoneAt)}</span>
          {:else}
            <button
              class="btn"
              disabled={busy === change.id}
              aria-label={'Put back: ' + change.summary}
              onclick={() => void putBack(change)}
            >
              Put back
            </button>
          {/if}
        </div>
      {/each}
    </section>
  {/each}
</div>

<style>
  .log {
    display: grid;
    gap: var(--sp-3);
    min-width: 0;
  }

  .lead {
    color: var(--fg-muted);
    font-size: var(--text-sm);
    line-height: 1.55;
  }

  .heading {
    margin-top: var(--sp-2);
    color: var(--fg);
    font-weight: 600;
  }

  .change {
    display: flex;
    align-items: flex-start;
    gap: var(--sp-3);
    padding: var(--sp-3) 0;
    border-bottom: 1px solid var(--border);
  }

  .said {
    flex: 1;
    display: grid;
    gap: 2px;
    min-width: 0;
  }

  .summary {
    color: var(--fg);
    font-size: var(--text-base);
  }

  .why {
    color: var(--fg-muted);
    font-size: var(--text-sm);
    line-height: 1.5;
  }

  .refused {
    color: var(--danger);
    font-size: var(--text-sm);
    line-height: 1.5;
  }

  .undone .summary,
  .undone .why {
    color: var(--fg-faint);
  }

  .undone .summary {
    text-decoration: line-through;
    text-decoration-color: var(--fg-faint);
  }

  .dim {
    flex: none;
    color: var(--fg-faint);
    font-size: var(--text-xs);
  }

  :global([data-phone]) .change {
    flex-wrap: wrap;
  }
  :global([data-phone]) .change .btn {
    min-height: 44px;
  }
</style>
