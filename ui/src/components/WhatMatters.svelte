<script lang="ts">
  // What matters now, and the days the assistant leaves the person be: the two
  // things About you holds that the assistant's day reads.
  //
  // Both write as they are changed, each with its own control, and that is
  // deliberate: a sentence typed into a box that waits for a distant Save is a
  // sentence that does not get said. So this is not part of the profile's
  // draft, and About you gives it a tab with no Save of its own.

  import { assistantDay } from '../lib/assistant-day.svelte'
  import Loading from './Loading.svelte'
  import { friendlyDate, longDate } from '../lib/format'

  /** When a priority was said, as part of a sentence: "today", "on Monday", "on 3 November". */
  function saidWhen(iso: string): string {
    const when = friendlyDate(iso)
    if (when === 'Today' || when === 'Yesterday') return when.toLowerCase()
    return `on ${when}`
  }
  import type { Pause, PriorityHorizon } from '../lib/types'

  void assistantDay.load()

  const view = $derived(assistantDay.view)

  // ── What matters now ─────────────────────────────────────────────────

  const HORIZONS: { id: PriorityHorizon; label: string; placeholder: string }[] = [
    { id: 'month', label: 'This month', placeholder: 'Ship the beta; run three times a week' },
    { id: 'week', label: 'This week', placeholder: 'Hire a BDR; finish the quarterly review' },
    { id: 'day', label: 'Today', placeholder: 'The one thing that has to happen' },
  ]
  let said = $state<Record<PriorityHorizon, string>>({ month: '', week: '', day: '' })
  /** The box being typed in, which a re-read must not overwrite. */
  let typing = $state<PriorityHorizon | null>(null)
  let priorityError = $state<string | null>(null)

  $effect(() => {
    const p = view?.priorities
    if (!p) return
    for (const h of HORIZONS) {
      if (typing !== h.id) said[h.id] = p[h.id]?.text ?? ''
    }
  })

  async function commit(h: PriorityHorizon) {
    typing = null
    const was = view?.priorities[h]?.text ?? ''
    const now = said[h].trim()
    if (now === was) return
    priorityError = null
    try {
      await assistantDay.setPriority(h, now)
    } catch (e) {
      priorityError = e instanceof Error ? e.message : String(e)
    }
  }

  // ── Days it leaves you be ────────────────────────────────────────────

  let from = $state('')
  let to = $state('')
  let why = $state('')
  let pauseError = $state<string | null>(null)
  let pausing = $state(false)

  const addable = $derived(!!from && !!to && from <= to)

  async function writePauses(next: Pause[]) {
    pausing = true
    pauseError = null
    try {
      await assistantDay.savePauses(next)
      return true
    } catch (e) {
      pauseError = e instanceof Error ? e.message : String(e)
      return false
    } finally {
      pausing = false
    }
  }
  async function addPause() {
    if (!addable || pausing) return
    const entry: Pause = { from, to, ...(why.trim() ? { why: why.trim() } : {}) }
    const next = [...(view?.pauses ?? []), entry].sort((a, b) => a.from.localeCompare(b.from))
    if (await writePauses(next)) {
      from = ''
      to = ''
      why = ''
    }
  }
  async function removePause(at: number) {
    if (pausing || !view) return
    await writePauses(view.pauses.filter((_, i) => i !== at))
  }
  function span(p: Pause): string {
    return p.from === p.to ? longDate(p.from) : `${longDate(p.from)} to ${longDate(p.to)}`
  }
</script>

{#if !view}
  {#if assistantDay.error}
    <p class="error" role="alert">{assistantDay.error}</p>
  {:else}
    <Loading centred />
  {/if}
{:else}
  <section>
    <h3 class="eyebrow">What matters now</h3>
    <p class="hint">
      In your own words, and expected to change. The assistant asks when they have gone stale, and
      notices when what you are doing has moved away from them. Saved as you leave each box.
    </p>
    {#each HORIZONS as h (h.id)}
      {@const p = view.priorities[h.id]}
      <div class="priority">
        <label class="field-label" for="priority-{h.id}">{h.label}</label>
        <input
          id="priority-{h.id}"
          class="field"
          bind:value={said[h.id]}
          placeholder={h.placeholder}
          maxlength="300"
          onfocus={() => (typing = h.id)}
          onblur={() => void commit(h.id)}
          onkeydown={(e) => {
            if (e.key !== 'Enter' || e.isComposing) return
            e.preventDefault()
            e.currentTarget.blur()
          }}
        />
        {#if p}
          <p class="hint">
            {#if p.fresh}
              Said {saidWhen(p.setOn)}.
            {:else}
              Said {saidWhen(p.setOn)}, left over: is it still true?
            {/if}
          </p>
        {/if}
      </div>
    {/each}
    {#if priorityError}<p class="error" role="alert">{priorityError}</p>{/if}
  </section>

  <section>
    <h3 class="eyebrow">Days it leaves you be</h3>
    <p class="hint">
      Away, ill, on holiday: habits are not expected on these days, they drop out of streaks, and
      the assistant lets you be. Saved as you add or remove one.
    </p>
    {#if view.pauses.length > 0}
      <ul class="pauses">
        {#each view.pauses as p, i (p.from + p.to + (p.why ?? ''))}
          <li>
            <span class="pause-text">
              <b>{span(p)}</b>
              {#if p.why}<span class="dim"> — {p.why}</span>{/if}
            </span>
            <button
              class="btn btn-sm btn-ghost-danger"
              aria-label="Remove the pause {span(p)}"
              disabled={pausing}
              onclick={() => void removePause(i)}
            >
              Remove
            </button>
          </li>
        {/each}
      </ul>
    {:else}
      <p class="hint">None.</p>
    {/if}

    <div class="add" role="group" aria-label="Add a pause">
      <label class="field-label" for="pause-from">From</label>
      <input id="pause-from" class="field" type="date" bind:value={from} />
      <label class="field-label" for="pause-to">To (inclusive)</label>
      <input id="pause-to" class="field" type="date" bind:value={to} min={from} />
      <label class="field-label" for="pause-why">Why</label>
      <input
        id="pause-why"
        class="field"
        bind:value={why}
        placeholder="Holiday"
        maxlength="100"
        onkeydown={(e) => {
          if (e.key !== 'Enter' || e.isComposing) return
          e.preventDefault()
          void addPause()
        }}
      />
      <button
        class="btn btn-sm btn-outline"
        disabled={!addable || pausing}
        onclick={() => void addPause()}
      >
        Add
      </button>
    </div>
    {#if pauseError}<p class="error" role="alert">{pauseError}</p>{/if}
  </section>
{/if}

<style>
  /* Matches About you's own sections, so the tab reads as one page. */
  section {
    display: grid;
    gap: var(--sp-2);
    padding: var(--sp-4) 0;
    border-bottom: 1px solid var(--border);
    min-width: 0;
  }
  .hint {
    margin: 0;
    color: var(--fg-faint);
    font-size: var(--text-xs);
    overflow-wrap: anywhere;
  }
  .priority {
    display: flex;
    flex-direction: column;
    gap: var(--sp-1);
    min-width: 0;
  }
  .priority .field-label {
    margin-bottom: 0;
  }
  .pauses {
    display: flex;
    flex-direction: column;
    gap: var(--sp-2);
    margin: 0;
    padding: 0;
    list-style: none;
  }
  .pauses li {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--sp-2);
    min-width: 0;
    padding: var(--sp-1) var(--sp-1) var(--sp-1) var(--sp-3);
    border: 1px solid var(--border);
    border-radius: var(--radius);
    background: var(--bg-raised);
  }
  .dim {
    color: var(--fg-muted);
  }
  .pause-text {
    min-width: 0;
    font-size: var(--text-sm);
    overflow-wrap: anywhere;
  }
  .add {
    display: flex;
    flex-direction: column;
    gap: var(--sp-1);
    align-items: stretch;
  }
  .add .field-label {
    margin: var(--sp-1) 0 0;
  }
  .add .btn {
    align-self: flex-start;
    margin-top: var(--sp-2);
  }
</style>
