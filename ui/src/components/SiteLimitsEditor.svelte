<script lang="ts">
  // Website limits: the list, an on/off switch for each, and the form that
  // makes or changes one. Every change goes to the vault with the whole
  // list, and what is shown is what the vault hands back -- a limit it
  // refuses is shown with its reason and the list stays as it was.
  import { screentime } from '../lib/screentime.svelte'
  import {
    WEEKDAYS,
    blankDraft,
    draftOf,
    limitOf,
    limitSummary,
    limitTitle,
    type LimitDraft,
    type LimitKind,
  } from '../lib/site-limits'
  import type { SiteLimit } from '../lib/types'
  import Icon from './Icon.svelte'

  const limits = $derived<SiteLimit[]>(screentime.settings?.limits ?? [])

  const KINDS: { id: LimitKind; label: string; help: string }[] = [
    {
      id: 'minutes',
      label: 'Minutes a day',
      help: 'The sites close for the day once the time is used.',
    },
    {
      id: 'sessions',
      label: 'Sessions',
      help: 'The sites open only when you start a session on purpose, for a set time.',
    },
    { id: 'block', label: 'Block', help: 'The sites stay closed while the limit is in force.' },
  ]

  let draft = $state<LimitDraft | null>(null)
  let isNew = $state(false)
  let saving = $state(false)
  let problem = $state<string | null>(null)
  let listProblem = $state<string | null>(null)
  let confirming = $state<string | null>(null)
  let working = $state<string | null>(null)

  function add() {
    draft = blankDraft()
    isNew = true
    problem = null
  }

  function edit(limit: SiteLimit) {
    draft = draftOf(limit)
    isNew = false
    problem = null
  }

  function cancel() {
    draft = null
    problem = null
  }

  function toggleDay(n: number) {
    if (!draft) return
    draft.days = draft.days.includes(n) ? draft.days.filter((d) => d !== n) : [...draft.days, n]
  }

  async function submit(e: SubmitEvent) {
    e.preventDefault()
    if (!draft || saving) return
    const made = limitOf(draft)
    const next = isNew ? [...limits, made] : limits.map((l) => (l.id === made.id ? made : l))
    saving = true
    problem = null
    try {
      const refused = await screentime.saveLimits(next)
      if (refused) problem = refused
      else draft = null
    } finally {
      saving = false
    }
  }

  async function change(id: string, next: SiteLimit[]) {
    working = id
    listProblem = null
    try {
      listProblem = await screentime.saveLimits(next)
    } finally {
      working = null
    }
  }

  function toggle(limit: SiteLimit, enabled: boolean) {
    void change(
      limit.id,
      limits.map((l) => (l.id === limit.id ? { ...l, enabled } : l)),
    )
  }

  function remove(limit: SiteLimit) {
    confirming = null
    void change(
      limit.id,
      limits.filter((l) => l.id !== limit.id),
    )
  }
</script>

<div class="limits">
  <p class="hint">
    The browser extension enforces these, counting each browser on its own. Nothing is blocked
    unless a limit is set here.
  </p>

  {#if limits.length === 0 && !draft}
    <p class="hint">No limits yet.</p>
  {/if}

  {#if limits.length > 0}
    <ul class="list">
      {#each limits as limit (limit.id)}
        <li class="item" class:off={!limit.enabled}>
          <button
            class="switch"
            class:on={limit.enabled}
            role="switch"
            aria-checked={limit.enabled}
            aria-label="{limitTitle(limit)} is {limit.enabled ? 'on' : 'off'}"
            disabled={working !== null}
            onclick={() => toggle(limit, !limit.enabled)}
          >
            <span class="knob"></span>
          </button>
          <span class="words">
            <b>{limitTitle(limit)}</b>
            <small>{limitSummary(limit)}</small>
          </span>
          <span class="acts">
            {#if confirming === limit.id}
              <button class="btn btn-sm btn-outline btn-ghost-danger" onclick={() => remove(limit)}>
                Delete it
              </button>
              <button class="btn btn-sm btn-outline" onclick={() => (confirming = null)}>
                Keep
              </button>
            {:else}
              <button
                class="btn btn-sm btn-outline"
                disabled={working !== null}
                aria-label="Edit {limitTitle(limit)}"
                onclick={() => edit(limit)}>Edit</button
              >
              <button
                class="btn btn-sm btn-outline btn-ghost-danger"
                disabled={working !== null}
                aria-label="Delete {limitTitle(limit)}"
                onclick={() => (confirming = limit.id)}>Delete</button
              >
            {/if}
          </span>
        </li>
      {/each}
    </ul>
  {/if}

  {#if listProblem}<p class="error" role="alert">{listProblem}</p>{/if}

  {#if draft}
    <form class="form" onsubmit={(e) => void submit(e)}>
      <label class="part">
        <span>Name (optional)</span>
        <input bind:value={draft.name} placeholder="Social" maxlength="60" autocomplete="off" />
      </label>

      <label class="part">
        <span>Websites</span>
        <textarea
          bind:value={draft.sites}
          rows="3"
          placeholder="youtube.com, reddit.com"
          spellcheck="false"
          autocomplete="off"
        ></textarea>
        <small class="hint">
          One a line, or separated by commas. A pasted address is fine. Each covers its own
          subdomains.
        </small>
      </label>

      <div class="part">
        <span id="limit-kind">Kind</span>
        <div class="seg-group" role="radiogroup" aria-labelledby="limit-kind">
          {#each KINDS as k (k.id)}
            <button
              type="button"
              class="seg-opt"
              role="radio"
              class:on={draft.kind === k.id}
              aria-checked={draft.kind === k.id}
              onclick={() => {
                if (draft) draft.kind = k.id
              }}>{k.label}</button
            >
          {/each}
        </div>
        <small class="hint">{KINDS.find((k) => k.id === draft?.kind)?.help}</small>
      </div>

      {#if draft.kind === 'minutes'}
        <label class="inline">
          <span>Allow</span>
          <input type="number" min="1" max="1440" bind:value={draft.dailyMinutes} />
          <span>minutes a day</span>
        </label>
      {:else if draft.kind === 'sessions'}
        <label class="inline">
          <span>Each session lasts</span>
          <input type="number" min="1" max="1440" bind:value={draft.sessionMinutes} />
          <span>minutes</span>
        </label>
        <label class="inline">
          <span>At most</span>
          <input
            type="number"
            min="1"
            max="100"
            placeholder="any"
            bind:value={draft.sessionsPerDay}
          />
          <span>sessions a day</span>
        </label>
        <label class="inline">
          <span>With a break of</span>
          <input
            type="number"
            min="0"
            max="1440"
            placeholder="none"
            bind:value={draft.cooldownMinutes}
          />
          <span>minutes between (optional)</span>
        </label>
        <label class="inline">
          <span>And no more than</span>
          <input
            type="number"
            min="0"
            max="1440"
            placeholder="any"
            bind:value={draft.sessionDailyMinutes}
          />
          <span>minutes a day (optional)</span>
        </label>
      {/if}

      <div class="part">
        <span id="limit-days">Days</span>
        <div class="days" role="group" aria-labelledby="limit-days">
          {#each WEEKDAYS as w (w.n)}
            <button
              type="button"
              class="btn btn-sm btn-outline day"
              class:on={draft.days.includes(w.n)}
              aria-pressed={draft.days.includes(w.n)}
              aria-label={w.long}
              onclick={() => toggleDay(w.n)}>{w.short}</button
            >
          {/each}
        </div>
        <small class="hint">None picked means every day.</small>
      </div>

      <label class="check-row">
        <input type="checkbox" bind:checked={draft.useWindow} />
        <span>
          <b>Only between certain hours</b>
          <small
            >Outside them the sites are not limited at all. An end before the start runs past
            midnight.</small
          >
        </span>
      </label>
      {#if draft.useWindow}
        <div class="inline">
          <span>From</span>
          <input type="time" bind:value={draft.windowStart} aria-label="From" required />
          <span>to</span>
          <input type="time" bind:value={draft.windowEnd} aria-label="To" required />
        </div>
      {/if}

      {#if problem}<p class="error" role="alert">{problem}</p>{/if}

      <div class="buttons">
        <button type="button" class="btn btn-outline" disabled={saving} onclick={cancel}>
          Cancel
        </button>
        <button type="submit" class="btn btn-primary" disabled={saving}>
          {saving ? 'Saving…' : isNew ? 'Add limit' : 'Save limit'}
        </button>
      </div>
    </form>
  {:else}
    <div>
      <button class="btn btn-outline" onclick={add}>
        <Icon name="plus" size={14} /> Add a limit
      </button>
    </div>
  {/if}
</div>

<style>
  .limits {
    display: flex;
    flex-direction: column;
    gap: var(--sp-3);
    min-width: 0;
  }
  .hint {
    margin: 0;
    font-size: var(--text-sm);
    line-height: var(--leading-normal);
    color: var(--fg-subtle);
  }
  .error {
    margin: 0;
  }
  .list {
    display: flex;
    flex-direction: column;
    gap: var(--sp-2);
    margin: 0;
    padding: 0;
    list-style: none;
  }
  .item {
    display: flex;
    align-items: center;
    gap: var(--sp-3);
    padding: var(--sp-2) var(--sp-3);
    border: 1px solid var(--border);
    border-radius: var(--radius);
    min-width: 0;
  }
  .item.off .words {
    opacity: 0.55;
  }
  .words {
    display: flex;
    flex: 1;
    flex-direction: column;
    gap: 2px;
    min-width: 0;
  }
  .words b {
    font-size: var(--text-base);
    font-weight: 600;
    overflow-wrap: anywhere;
  }
  .words small {
    font-size: var(--text-sm);
    color: var(--fg-subtle);
    overflow-wrap: anywhere;
  }
  .acts {
    display: flex;
    flex: none;
    gap: var(--sp-2);
  }

  .switch {
    flex: none;
    position: relative;
    width: 34px;
    height: 20px;
    border-radius: 10px;
    background: var(--bg-sunken);
    border: 1px solid var(--border);
    transition: background var(--fast) var(--ease);
  }
  .switch.on {
    background: var(--accent);
    border-color: var(--accent);
  }
  .knob {
    position: absolute;
    top: 2px;
    left: 2px;
    width: 14px;
    height: 14px;
    border-radius: 50%;
    background: var(--bg-raised);
    box-shadow: var(--shadow-sm);
    transition: translate var(--fast) var(--ease);
  }
  .switch.on .knob {
    translate: 14px 0;
  }
  .switch:disabled {
    opacity: 0.6;
  }

  .form {
    display: flex;
    flex-direction: column;
    gap: var(--sp-4);
    padding: var(--sp-3);
    border: 1px solid var(--border);
    border-radius: var(--radius);
    background: var(--bg-sunken);
  }
  .part {
    display: flex;
    flex-direction: column;
    gap: var(--sp-2);
    min-width: 0;
  }
  .part > span,
  .inline > span:first-child {
    font-size: var(--text-sm);
    font-weight: 550;
    color: var(--fg-muted);
  }
  .inline {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: var(--sp-2);
    font-size: var(--text-sm);
    color: var(--fg-muted);
  }
  input:not([type='checkbox']),
  textarea {
    min-width: 0;
    padding: var(--sp-2) var(--sp-3);
    border: 1px solid var(--border);
    border-radius: var(--radius);
    background: var(--bg);
    color: var(--fg);
    font: inherit;
    font-size: var(--text-base);
    user-select: text;
  }
  input:not([type='checkbox']):focus,
  textarea:focus {
    outline: none;
    border-color: var(--accent);
    box-shadow: 0 0 0 3px color-mix(in oklab, var(--accent) 16%, transparent);
  }
  .part input {
    max-width: 24rem;
  }
  .inline input[type='number'] {
    width: 5.5rem;
    text-align: right;
  }
  textarea {
    resize: vertical;
    max-width: 24rem;
  }
  .days {
    display: flex;
    flex-wrap: wrap;
    gap: var(--sp-1);
  }
  .day.on {
    background: var(--bg-selected);
    border-color: var(--accent);
    color: var(--fg);
  }
  .buttons {
    display: flex;
    justify-content: flex-end;
    gap: var(--sp-2);
  }
</style>
