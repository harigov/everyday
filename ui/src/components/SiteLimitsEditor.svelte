<script lang="ts">
  // Limits: the list, an on/off switch for each, and the form that makes or
  // changes one. Every change goes to the vault with the whole list, and
  // what is shown is what the vault hands back -- a limit it refuses is
  // shown with its reason and the list stays as it was.
  //
  // A limit names websites, which the browser extension keeps to, and apps,
  // which the phone app keeps to on Android. Apps are chosen from those
  // Screen time has seen -- a phone's first -- or typed as an id. On an
  // iPhone each limit also covers what is chosen for it there, with Apple's
  // own picker ("Choose on this iPhone…"): iOS hands back tokens only that
  // iPhone can read, so the choice stays on it and the list says only how
  // much was chosen. See docs/plans/phone.md.
  import { untrack } from 'svelte'
  import { phoneSync } from '../lib/phonesync.svelte'
  import { screentime } from '../lib/screentime.svelte'
  import {
    MAX_APPS,
    WEEKDAYS,
    appChoices,
    appName,
    blankDraft,
    cleanApp,
    draftOf,
    limitOf,
    limitSummary,
    limitTitle,
    matchApps,
    namesNothing,
    parseApps,
    type LimitDraft,
    type LimitKind,
  } from '../lib/site-limits'
  import type { ScreenItem, SiteLimit } from '../lib/types'
  import Icon from './Icon.svelte'

  const limits = $derived<SiteLimit[]>(screentime.settings?.limits ?? [])

  const KINDS: { id: LimitKind; label: string; help: string }[] = [
    {
      id: 'minutes',
      label: 'Minutes a day',
      help: 'Its sites and apps close for the day once the time is used.',
    },
    {
      id: 'sessions',
      label: 'Sessions',
      help: 'Its sites and apps open only when you start a session on purpose, for a set time.',
    },
    {
      id: 'block',
      label: 'Block',
      help: 'Its sites and apps stay closed while the limit is in force.',
    },
  ]

  let draft = $state<LimitDraft | null>(null)
  let isNew = $state(false)
  let saving = $state(false)
  let problem = $state<string | null>(null)
  let listProblem = $state<string | null>(null)
  let confirming = $state<string | null>(null)
  /** The limit a change is on its way for: the list's buttons wait. */
  let working = $state<string | null>(null)

  // ── the apps a limit can name ─────────────────────────────────────

  /** The apps the phones reported lately, most used first. */
  let phoneItems = $state<ScreenItem[]>([])
  let choicesAsked = false
  /** What is typed in the Apps field's box. */
  let appQuery = $state('')
  let appProblem = $state<string | null>(null)

  const choices = $derived(appChoices(screentime.apps, phoneItems))
  const offered = $derived(draft ? matchApps(choices, appQuery, draft.apps) : [])
  /** The box's text as an app id, offered to add as it stands: when it is
   *  one, not chosen yet, not among the apps listed, and either looks like
   *  a package (`com.example.app`) or matches nothing Screen time has seen
   *  -- a single word is far likelier a search than an id. */
  const typedId = $derived.by(() => {
    const id = cleanApp(appQuery)
    if (!draft || id === null || draft.apps.includes(id)) return null
    if (offered.some((c) => c.id === id)) return null
    return id.includes('.') || offered.length === 0 ? id : null
  })
  const nameOf = (id: string): string => appName(id, choices)

  /** On an iPhone: each limit's own choice there, and the button to make it. */
  const iphone = $derived(phoneSync.status?.platform === 'ios')

  /** Read what the Apps field offers, once: the first time the form opens,
   *  or as soon as a limit in the list names an app, which the list shows
   *  by name. */
  function loadChoices() {
    if (choicesAsked) return
    choicesAsked = true
    void screentime.ensureLabels()
    void screentime.phoneApps().then((items) => (phoneItems = items))
  }

  $effect(() => {
    if (limits.some((l) => (l.apps?.length ?? 0) > 0)) untrack(loadChoices)
  })

  function addApps(ids: string[]) {
    if (!draft) return
    const next = [...draft.apps]
    for (const id of ids) if (!next.includes(id)) next.push(id)
    if (next.length > MAX_APPS) {
      appProblem = `A limit names at most ${MAX_APPS} apps.`
      return
    }
    draft.apps = next
    appQuery = ''
    appProblem = null
  }

  function removeApp(id: string) {
    if (!draft) return
    draft.apps = draft.apps.filter((a) => a !== id)
    appProblem = null
  }

  /**
   * Enter in the box: the app whose name or id is exactly what was typed;
   * else the id as typed, when the box offers it as one (`typedId`); else
   * the first one listed under the box; else what was typed, as ids --
   * several at once when pasted with commas or spaces between them.
   * Something that is not an app id is said so, and left in the box to
   * mend.
   *
   * The typed id comes before the first listed: `com.whatsapp` typed in
   * full, with only WhatsApp Business (`com.whatsapp.w4b`) seen so far,
   * means WhatsApp -- the business app listed above it would leave the
   * one meant uncovered. A partial id typed and Entered is added as it
   * stands, and its chip shows the id, so the slip is seen.
   */
  function addFromBox() {
    const typed = appQuery.trim()
    if (!typed) return
    const lower = typed.toLowerCase()
    const exact = offered.find((c) => c.name.toLowerCase() === lower || c.id === lower)
    const listed = exact ?? (typedId ? null : offered[0])
    if (listed) {
      addApps([listed.id])
      return
    }
    if (typedId) {
      addApps([typedId])
      return
    }
    const { apps, bad } = parseApps(typed)
    if (bad.length > 0) {
      appProblem = `“${bad[0]}” is not an app id such as com.instagram.android.`
      return
    }
    addApps(apps)
  }

  // ── the list and the form ─────────────────────────────────────────

  function open(next: LimitDraft, fresh: boolean) {
    draft = next
    isNew = fresh
    problem = null
    appQuery = ''
    appProblem = null
    loadChoices()
  }

  function add() {
    open(blankDraft(), true)
  }

  function edit(limit: SiteLimit) {
    open(draftOf(limit), false)
  }

  function cancel() {
    draft = null
    problem = null
  }

  /** A phone keeping to the limits has the new ones at once rather than at
   *  its next sync, ten minutes off. */
  function handOver() {
    if (phoneSync.status?.guard.enabled) void phoneSync.sync()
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
      if (refused) {
        problem = refused
      } else {
        draft = null
        handOver()
      }
    } finally {
      saving = false
    }
  }

  async function change(id: string, next: SiteLimit[]) {
    working = id
    listProblem = null
    try {
      listProblem = await screentime.saveLimits(next)
      if (!listProblem) handOver()
    } finally {
      working = null
    }
  }

  /** iPhone: Apple's picker for one saved limit. What was chosen comes back
   *  in words, in the phone's status. */
  async function choose(limit: SiteLimit) {
    working = limit.id
    listProblem = null
    try {
      await phoneSync.pickApps(limit.id, limit.name)
      if (phoneSync.error) listProblem = phoneSync.error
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
    The browser extension keeps to a limit’s websites, counting each browser on its own, and the
    Jatayu app keeps to its apps on an Android phone with the focus guard on. On an iPhone a limit
    covers the apps you choose for it there. Nothing is blocked unless a limit is set here.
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
            aria-label="{limitTitle(limit, nameOf)} is {limit.enabled ? 'on' : 'off'}"
            disabled={working !== null}
            onclick={() => toggle(limit, !limit.enabled)}
          >
            <span class="knob"></span>
          </button>
          <span class="words">
            <b>{limitTitle(limit, nameOf)}</b>
            <small>{limitSummary(limit, nameOf)}</small>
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
                aria-label="Edit {limitTitle(limit, nameOf)}"
                onclick={() => edit(limit)}>Edit</button
              >
              <button
                class="btn btn-sm btn-outline btn-ghost-danger"
                disabled={working !== null}
                aria-label="Delete {limitTitle(limit, nameOf)}"
                onclick={() => (confirming = limit.id)}>Delete</button
              >
            {/if}
          </span>
          {#if iphone}
            {@const chosen = phoneSync.status?.guard.picked[limit.id]}
            <span class="iphone">
              <small>
                {chosen ? `On this iPhone: ${chosen}` : 'Nothing chosen on this iPhone yet'}
              </small>
              <button
                class="btn btn-sm btn-outline"
                disabled={working !== null || phoneSync.busy}
                aria-label="Choose on this iPhone what {limitTitle(limit, nameOf)} covers"
                onclick={() => void choose(limit)}>Choose on this iPhone…</button
              >
            </span>
          {/if}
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
          Kept to by the browser extension. One a line, or separated by commas. A pasted address is
          fine. Each covers its own subdomains.
        </small>
      </label>

      <div class="part">
        <span id="limit-apps">Apps</span>
        {#if draft.apps.length > 0}
          <ul class="chips" aria-labelledby="limit-apps">
            {#each draft.apps as id (id)}
              <li class="chip" title={id}>
                <span class="chip-name">{nameOf(id)}</span>
                <button
                  type="button"
                  class="chip-x"
                  aria-label="Take {nameOf(id)} off this limit"
                  onclick={() => removeApp(id)}
                >
                  <Icon name="close" size={12} />
                </button>
              </li>
            {/each}
          </ul>
        {/if}
        <input
          class="app-box"
          type="search"
          bind:value={appQuery}
          placeholder="Find an app, or type its id"
          aria-label="Find an app to add"
          aria-describedby="limit-apps-hint"
          spellcheck="false"
          autocomplete="off"
          autocapitalize="off"
          enterkeyhint="done"
          oninput={() => (appProblem = null)}
          onkeydown={(e) => {
            // Enter adds an app here; it must not send the form.
            if (e.key === 'Enter') {
              e.preventDefault()
              addFromBox()
            }
          }}
        />
        {#if offered.length > 0 || typedId}
          <ul class="found" aria-label="Apps to add">
            {#each offered as c (c.id)}
              <li>
                <button type="button" class="found-row" onclick={() => addApps([c.id])}>
                  <Icon name="plus" size={14} />
                  <span class="found-words">
                    <b>{c.name}</b>
                    {#if c.name !== c.id}<small>{c.id}</small>{/if}
                  </span>
                  {#if c.phone}<span class="tag">Phone</span>{/if}
                </button>
              </li>
            {/each}
            {#if typedId}
              {@const id = typedId}
              <li>
                <button type="button" class="found-row" onclick={() => addApps([id])}>
                  <Icon name="plus" size={14} />
                  <span class="found-words">
                    <b>{id}</b>
                    <small>Add it as it is typed</small>
                  </span>
                </button>
              </li>
            {/if}
          </ul>
        {/if}
        {#if appProblem}<p class="error" role="alert">{appProblem}</p>{/if}
        <small class="hint" id="limit-apps-hint">
          Kept to by the Jatayu app on an Android phone with its focus guard on. Choose from the
          apps Screen time has seen, or type an app’s id, such as com.instagram.android.
          {#if iphone}On this iPhone, choose a limit’s apps from the list once it is saved.{/if}
        </small>
      </div>

      {#if namesNothing(draft)}
        <p class="hint nothing">
          <Icon name="info" size={14} />
          <span>
            No websites or apps yet. As it stands it covers only apps you choose on an iPhone: the
            browser extension and an Android phone pass it by.
          </span>
        </p>
      {/if}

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
            >Outside them nothing is limited at all. An end before the start runs past midnight.</small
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
    flex-wrap: wrap;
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

  /* An iPhone's own choice for the limit: a line of its own under the rest
     of the row, lined up with the words. */
  .iphone {
    display: flex;
    flex-basis: 100%;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: var(--sp-2);
    padding-left: calc(34px + var(--sp-3));
    min-width: 0;
  }
  .iphone small {
    font-size: var(--text-sm);
    color: var(--fg-subtle);
    overflow-wrap: anywhere;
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

  /* The Apps field: what is chosen as chips, the box under them, and what
     the box finds as rows a press adds. */
  .chips {
    display: flex;
    flex-wrap: wrap;
    gap: var(--sp-1);
    margin: 0;
    padding: 0;
    list-style: none;
  }
  .chip {
    display: inline-flex;
    align-items: center;
    gap: 2px;
    max-width: 100%;
    min-height: 26px;
    padding: 0 2px 0 var(--sp-2);
    border: 1px solid var(--border);
    border-radius: 99px;
    background: var(--bg);
    font-size: var(--text-sm);
    color: var(--fg);
  }
  .chip-name {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .chip-x {
    flex: none;
    display: grid;
    place-items: center;
    width: 20px;
    height: 20px;
    border-radius: 50%;
    color: var(--fg-subtle);
  }
  .chip-x:hover {
    background: var(--bg-sunken);
    color: var(--fg);
  }
  .app-box {
    max-width: 24rem;
  }
  .found {
    display: flex;
    flex-direction: column;
    max-width: 24rem;
    margin: 0;
    padding: var(--sp-1);
    border: 1px solid var(--border);
    border-radius: var(--radius);
    background: var(--bg);
    list-style: none;
  }
  .found-row {
    display: flex;
    align-items: center;
    gap: var(--sp-2);
    width: 100%;
    min-height: 32px;
    padding: var(--sp-1) var(--sp-2);
    border-radius: var(--radius-sm);
    color: var(--fg-subtle);
    text-align: left;
  }
  .found-row:hover {
    background: var(--bg-hover);
    color: var(--fg);
  }
  .found-words {
    display: flex;
    flex: 1;
    flex-direction: column;
    min-width: 0;
  }
  .found-words b {
    font-size: var(--text-sm);
    font-weight: 550;
    color: var(--fg);
    overflow-wrap: anywhere;
  }
  .found-words small {
    font-size: var(--text-xs);
    color: var(--fg-faint);
    overflow-wrap: anywhere;
  }
  .nothing {
    display: flex;
    align-items: baseline;
    gap: var(--sp-2);
  }
  .nothing :global(svg) {
    flex: none;
    translate: 0 2px;
  }

  /* Finger-sized on a phone: the switch, a chip's remove button and the
     rows the box finds. */
  :global([data-phone]) .switch {
    width: 46px;
    height: 28px;
    border-radius: 14px;
  }
  :global([data-phone]) .knob {
    width: 22px;
    height: 22px;
  }
  :global([data-phone]) .switch.on .knob {
    translate: 18px 0;
  }
  /* The track stays the size it looks; what a finger can press reaches
     past it, to 46 px tall (measured from inside its 1 px border), and
     stays within the row's own padding. */
  :global([data-phone]) .switch::before {
    content: '';
    position: absolute;
    inset: -10px -4px;
  }
  :global([data-phone]) .iphone {
    padding-left: 0;
  }
  :global([data-phone]) .chip {
    min-height: 36px;
    padding-left: var(--sp-3);
  }
  :global([data-phone]) .chip-x {
    width: 32px;
    height: 32px;
  }
  :global([data-phone]) .found-row {
    min-height: 44px;
  }
</style>
