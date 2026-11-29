<script lang="ts">
  // Settings → Coach: the assistant as part of your life -- looking in on you
  // when it has a reason, rather than waiting to be asked.
  //
  // Four tabs. Today is a read-only account of what it senses, what it has in
  // mind and what it did, so there is something to check before trusting it;
  // "How it works with you" is the one draft with a Save, as the Assistant tab
  // is; Priorities and Pauses change as they are said, each with its own
  // control, because a sentence typed into a box that waits for a distant
  // Save is a sentence that does not get said.
  //
  // The model makes every judgement -- when, whether, how. What is set here is
  // only the body: the switches, the limits, the hours it may never call, and
  // the words that tell it who to be. See `docs/plans/behaviour-change.md`.

  import { onDestroy } from 'svelte'
  import { agent } from '../lib/agent.svelte'
  import { coach } from '../lib/coach.svelte'
  import {
    formatClock,
    formatInstantTime,
    friendlyDate,
    formatMinutes,
    longDate,
    plural,
    relativeTime,
  } from '../lib/format'
  import type { IconName } from '../lib/icons'
  import { renderMarkdown } from '../lib/markdown'
  import { notes } from '../lib/notes.svelte'
  import { app } from '../lib/state.svelte'
  import { isoDate } from '../lib/time'
  import type {
    CoachChannel,
    CoachSettings,
    Contact,
    Pause,
    PriorityHorizon,
    Push,
    ReasoningEffort,
  } from '../lib/types'

  /** The local day an instant falls on, as `friendlyDate` wants it. */
  function localDay(at: string): string {
    return isoDate(new Date(at))
  }
  import Icon from './Icon.svelte'
  import Loading from './Loading.svelte'
  import SubTabs from './SubTabs.svelte'

  type Sub = 'today' | 'how' | 'priorities' | 'pauses'
  const SUBS: { id: Sub; label: string }[] = [
    { id: 'today', label: 'Today' },
    { id: 'how', label: 'How it works with you' },
    { id: 'priorities', label: 'Priorities' },
    { id: 'pauses', label: 'Pauses' },
  ]
  let sub = $state<Sub>('today')

  void coach.load()
  void agent.load()

  const view = $derived(coach.view)

  // ── Today ────────────────────────────────────────────────────────────

  const CHANNELS: Record<CoachChannel, { label: string; icon: IconName }> = {
    desktop: { label: 'On the desktop', icon: 'monitor' },
    phone: { label: 'Phone', icon: 'mail' },
    voice: { label: 'Spoken', icon: 'volume' },
    call: { label: 'Call', icon: 'mic' },
    silent: { label: 'Stayed quiet', icon: 'eye' },
  }

  /** What came of a contact, in the person's terms. */
  function outcomeOf(c: Contact): string {
    switch (c.outcome) {
      case 'answered':
        return c.answer ? `Answered: “${c.answer}”` : 'Answered'
      case 'ignored':
        return 'No answer'
      case 'held':
        return 'Would have sent (held)'
      case 'failed':
        return 'Could not be sent'
      default:
        return c.expectsReply ? 'Sent, waiting for an answer' : 'Sent'
    }
  }

  /** The situation as a few plain lines. */
  const lines = $derived.by(() => {
    const s = view?.situation
    if (!s) return []
    const out: string[] = []
    if (s.desk.activeNow) out.push('You are at the desk.')
    else if (s.desk.idleMinutes != null)
      out.push(`You have been away from the desk for ${formatMinutes(s.desk.idleMinutes)}.`)
    else out.push('You have not been seen at the desk yet.')
    if (s.inEvent) out.push(`In ${s.inEvent.title} until ${formatInstantTime(s.inEvent.end)}.`)
    else if (s.nextEvent)
      out.push(`Next: ${s.nextEvent.title} at ${formatInstantTime(s.nextEvent.start)}.`)
    else out.push('Nothing else on the calendar today.')
    if (s.today) {
      const first = formatInstantTime(s.today.first)
      out.push(
        s.usual
          ? `First sign of you today at ${first}; usually ${formatClock(s.usual.first)}.`
          : `First sign of you today at ${first}.`,
      )
    }
    if (s.paused) out.push('Today is paused: it is leaving you be.')
    else if (s.quietNow) out.push('It is quiet hours.')
    out.push(
      `${plural(s.contactsToday, 'contact')} today, ${s.answeredToday} answered; ` +
        `${s.budget.contactsLeft} left of today's allowance.`,
    )
    return out
  })

  const status = $derived.by(() => {
    const s = view?.settings
    if (!s) return ''
    if (!s.on) return 'Off. It does not look in on you.'
    return s.reachOut
      ? 'On, and reaching out.'
      : 'On, practising: it thinks and plans, and keeps what it would have sent.'
  })

  /** The note is another app's; switching to it leaves Settings. */
  async function openNote(id: string) {
    if (await app.goTo('notes')) await notes.openNote(id)
  }
  async function openThread(id: string) {
    await agent.load()
    if (await app.goTo('assistant')) await agent.openThread(id)
  }

  let thinkError = $state<string | null>(null)
  async function thinkNow() {
    thinkError = null
    try {
      await coach.thinkNow()
    } catch (e) {
      thinkError = e instanceof Error ? e.message : String(e)
    }
  }

  // ── How it works with you ────────────────────────────────────────────

  /** The most the charter may be, as the service counts it: bytes. */
  const CHARTER_BYTES = 4000
  const PUSHES: { id: Push; label: string; about: string }[] = [
    { id: 'gentle', label: 'Gentle', about: 'Mentions things once, and lets them go.' },
    { id: 'steady', label: 'Steady', about: 'Comes back to what matters, without nagging.' },
    { id: 'firm', label: 'Firm', about: 'Holds you to what you said, and says so.' },
  ]
  const EFFORTS: { id: ReasoningEffort; label: string }[] = [
    { id: 'high', label: 'High' },
    { id: 'xhigh', label: 'Extra high' },
    { id: 'max', label: 'Max' },
  ]

  // Edited on a copy: the Save is the choice.
  let draft = $state<CoachSettings | null>(null)
  $effect(() => {
    if (!draft && view) draft = structuredClone($state.snapshot(view.settings))
  })

  const dirty = $derived(
    !!draft && !!view && JSON.stringify($state.snapshot(draft)) !== JSON.stringify(view.settings),
  )
  const charterBytes = $derived(draft ? new TextEncoder().encode(draft.charter).length : 0)
  const bytesLeft = $derived(CHARTER_BYTES - charterBytes)
  const efforts = $derived(
    draft && !EFFORTS.some((e) => e.id === draft!.effort)
      ? [...EFFORTS, { id: draft.effort, label: draft.effort }]
      : EFFORTS,
  )

  /** An emptied time box is `''`, which the service refuses; put back what was there. */
  function setNoCallTime(field: 'start' | 'end', input: HTMLInputElement) {
    if (!draft) return
    if (input.value) draft.noCalls = { ...draft.noCalls, [field]: input.value }
    else input.value = draft.noCalls[field]
  }
  function clampTo(n: number, lo: number, hi: number, fallback: number): number {
    return Number.isFinite(n) ? Math.min(hi, Math.max(lo, Math.round(n))) : fallback
  }

  let notice = $state<string | null>(null)
  let saving = $state(false)
  let noticeTimer: ReturnType<typeof setTimeout> | null = null
  /** A confirmation stops being true the moment anything is typed after it, so it fades; a failure stays. */
  function say(message: string) {
    notice = message
    if (noticeTimer) clearTimeout(noticeTimer)
    noticeTimer = setTimeout(() => {
      noticeTimer = null
      notice = null
    }, 4000)
  }
  onDestroy(() => {
    if (noticeTimer) clearTimeout(noticeTimer)
  })

  async function save() {
    if (!draft) return
    if (noticeTimer) clearTimeout(noticeTimer)
    noticeTimer = null
    notice = null
    if (bytesLeft < 0) {
      notice = `The charter is ${-bytesLeft} bytes too long.`
      return
    }
    saving = true
    try {
      const s = $state.snapshot(draft)
      s.maxContacts = clampTo(s.maxContacts, 0, 30, 8)
      s.maxDeep = clampTo(s.maxDeep, 1, 8, 3)
      s.maxChecks = clampTo(s.maxChecks, 4, 200, 48)
      draft = structuredClone(await coach.saveSettings(s))
      say('Saved.')
    } catch (e) {
      notice = e instanceof Error ? e.message : String(e)
    } finally {
      saving = false
    }
  }

  // ── Priorities ───────────────────────────────────────────────────────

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
      await coach.setPriority(h, now)
    } catch (e) {
      priorityError = e instanceof Error ? e.message : String(e)
    }
  }

  // ── Pauses ───────────────────────────────────────────────────────────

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
      await coach.savePauses(next)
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

{#if !agent.supported}
  <p class="hint">
    This vault's storage does not carry the assistant, so there is no coach. A SQLite or Postgres
    vault does.
  </p>
{:else if !agent.settings?.enabled}
  <p class="hint">
    The coach is the assistant looking in on you, so it needs the assistant switched on first, under
    Assistant.
  </p>
{:else if !view || !draft}
  {#if coach.error}
    <p class="error" role="alert">{coach.error}</p>
  {:else}
    <Loading centred />
  {/if}
{:else}
  <SubTabs tabs={SUBS} bind:value={sub} label="Coach" />

  <div class="panes">
    {#if sub === 'today'}
      <section>
        <span class="eyebrow">Status</span>
        <p class="lead">{status}</p>
        <div class="row">
          <button
            class="btn btn-outline"
            disabled={!view.settings.on || coach.thinking}
            onclick={() => void thinkNow()}
          >
            {coach.thinking ? 'Thinking…' : 'Think now'}
          </button>
          {#if view.thread}
            <button class="link" onclick={() => void openThread(view.thread!)}>
              Open today's conversation
            </button>
          {/if}
        </div>
        {#if thinkError}<p class="error" role="alert">{thinkError}</p>{/if}
        {#if view.nextWake}
          <p class="hint">
            Next look in: <b
              >{friendlyDate(localDay(view.nextWake.at))} at {formatInstantTime(
                view.nextWake.at,
              )}</b
            >
            — {view.nextWake.reason}
          </p>
        {:else if view.settings.on}
          <p class="hint">It has not set a time to look in next.</p>
        {/if}
      </section>

      <section>
        <span class="eyebrow">What it sees</span>
        <ul class="facts">
          {#each lines as line (line)}
            <li>{line}</li>
          {/each}
        </ul>
      </section>

      <section>
        <span class="eyebrow">The picture</span>
        {#if view.picture}
          <div class="picture">
            <!-- Safe by construction, and checked: `renderMarkdown` escapes the
                 text before it converts any of it, so every angle bracket that
                 comes back was written by that module -- the same argument the
                 rail and the briefs make, with the tests in
                 `scripts/markdown.test.mjs`. -->
            <!-- eslint-disable-next-line svelte/no-at-html-tags -->
            <div class="said">{@html renderMarkdown(view.picture.markdown)}</div>
          </div>
          <p class="hint">
            What it believes about your life right now; it rewrites this as it goes. Updated {relativeTime(
              view.picture.updatedAt,
            )}.
            <button class="link" onclick={() => void openNote(view.picture!.noteId)}>
              Open note
            </button>
            to correct it.
          </p>
        {:else}
          <p class="hint">Nothing yet. It writes the picture the first time it thinks.</p>
        {/if}
      </section>

      <section>
        <span class="eyebrow">Today and yesterday</span>
        {#if view.contacts.length === 0}
          <p class="hint">It has not been in touch.</p>
        {:else}
          <ul class="contacts">
            {#each view.contacts as c (c.id)}
              <li class="contact">
                <div class="contact-head">
                  <Icon name={CHANNELS[c.channel].icon} size={14} />
                  <span>{CHANNELS[c.channel].label}</span>
                  <span class="dim">
                    {friendlyDate(localDay(c.at))}, {formatInstantTime(c.at)}
                  </span>
                </div>
                <p class="said-text">{c.text}</p>
                <p class="why">Why now: {c.whyNow}</p>
                <p class="outcome" data-outcome={c.outcome}>{outcomeOf(c)}</p>
              </li>
            {/each}
          </ul>
        {/if}
      </section>
    {/if}

    {#if sub === 'how'}
      <section>
        <span class="eyebrow">Switches</span>
        <label class="check-row">
          <input type="checkbox" bind:checked={draft.on} />
          <span>
            <b>Let the assistant look in on me</b>
            <small>
              It reads your situation, your priorities and what the app already holds, and decides
              for itself when there is something worth saying.
            </small>
          </span>
        </label>
        <label class="check-row">
          <input type="checkbox" bind:checked={draft.reachOut} disabled={!draft.on} />
          <span>
            <b>Reach out</b>
            <small>
              Off, it practises: it thinks and plans, and keeps what it would have sent, so you can
              read it under Today before letting it.
            </small>
          </span>
        </label>
        <label class="check-row">
          <input type="checkbox" bind:checked={draft.calls} disabled={!draft.on} />
          <span>
            <b>Let it call</b>
            <small>Ring you when something cannot wait, outside the hours below.</small>
          </span>
        </label>
        <label class="check-row">
          <input
            type="checkbox"
            checked={draft.noCalls.enabled}
            disabled={!draft.on}
            onchange={(e) =>
              draft && (draft.noCalls = { ...draft.noCalls, enabled: e.currentTarget.checked })}
          />
          <span>
            <b>Your night</b>
            <small
              >It never calls in these hours, and sends nothing at all unless you have been up in
              the last twenty minutes.</small
            >
          </span>
        </label>
        <div class="pairs">
          <label for="nocall-start">From</label>
          <input
            id="nocall-start"
            class="field"
            type="time"
            value={draft.noCalls.start}
            disabled={!draft.on || !draft.noCalls.enabled}
            onchange={(e) => setNoCallTime('start', e.currentTarget)}
          />
          <label for="nocall-end">To</label>
          <input
            id="nocall-end"
            class="field"
            type="time"
            value={draft.noCalls.end}
            disabled={!draft.on || !draft.noCalls.enabled}
            onchange={(e) => setNoCallTime('end', e.currentTarget)}
          />
        </div>
      </section>

      <section>
        <span class="eyebrow" id="push-label">How hard it pushes</span>
        <div class="seg-group" role="radiogroup" aria-labelledby="push-label">
          {#each PUSHES as p (p.id)}
            <button
              class="seg-opt"
              class:on={draft.push === p.id}
              role="radio"
              aria-checked={draft.push === p.id}
              onclick={() => draft && (draft.push = p.id)}
            >
              {p.label}
            </button>
          {/each}
        </div>
        <p class="hint">{PUSHES.find((p) => p.id === draft!.push)?.about}</p>
      </section>

      <section>
        <label class="eyebrow" for="charter">Charter</label>
        <textarea
          id="charter"
          class="field"
          rows="7"
          bind:value={draft.charter}
          aria-describedby="charter-hint"
          placeholder="Be my chief of staff and coach. Keep me honest about exercise and the quality work. Push hard on anything I have said matters this month; leave Sunday mornings and anything about my family alone."
        ></textarea>
        <p class="hint" id="charter-hint">
          Who it is to you, how hard to push, what to leave alone — in your own words.
          <span class:over={bytesLeft < 0}>
            {bytesLeft < 0
              ? `${-bytesLeft} bytes over.`
              : `${bytesLeft.toLocaleString()} of ${CHARTER_BYTES.toLocaleString()} bytes left.`}
          </span>
        </p>
      </section>

      <section>
        <span class="eyebrow">Limits</span>
        <label class="setting narrow">
          <span>Contacts a day</span>
          <input type="number" min="0" max="30" bind:value={draft.maxContacts} />
        </label>
        <p class="hint">
          The most times it reaches out in a day, across every way. 0 keeps it silent while it still
          thinks.
        </p>
        <label class="setting narrow">
          <span>Deep passes a day</span>
          <input type="number" min="1" max="8" bind:value={draft.maxDeep} />
        </label>
        <p class="hint">
          How often it stops to think hard, reading widely and rewriting the picture. These cost the
          most.
        </p>
        <label class="setting narrow">
          <span>Quick looks a day</span>
          <input type="number" min="4" max="200" bind:value={draft.maxChecks} />
        </label>
        <p class="hint">
          How often it glances at your situation to see whether anything has changed. Cheap, and
          most end in doing nothing.
        </p>
        <label class="setting">
          <span>Thinking effort</span>
          <select class="field" bind:value={draft.effort}>
            {#each efforts as e (e.id)}
              <option value={e.id}>{e.label}</option>
            {/each}
          </select>
        </label>
        <p class="hint">How much reasoning a deep pass is given. Higher is slower and dearer.</p>
      </section>

      <div class="save save-row">
        {#if notice}<span class="notice" role="status">{notice}</span>{/if}
        <button class="btn btn-primary" onclick={() => void save()} disabled={saving || !dirty}>
          {saving ? 'Saving…' : 'Save'}
        </button>
      </div>
    {/if}

    {#if sub === 'priorities'}
      <section>
        <span class="eyebrow">What matters</span>
        <p class="hint">
          In your own words, and expected to change. It asks when they have gone stale, and notices
          when what you are doing has moved away from them. Saved as you leave each box.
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
                  Said on {friendlyDate(p.setOn)}.
                {:else}
                  Left over from {friendlyDate(p.setOn)}: is it still true?
                {/if}
              </p>
            {/if}
          </div>
        {/each}
        {#if priorityError}<p class="error" role="alert">{priorityError}</p>{/if}
      </section>
    {/if}

    {#if sub === 'pauses'}
      <section>
        <span class="eyebrow">Days it leaves you be</span>
        <p class="hint">
          Away, ill, on holiday: habits are not expected on these days, they drop out of streaks,
          and the coach lets you be.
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
  </div>
{/if}

<style>
  /* Every box here is `width: 100%` of a column with `min-width: 0` -- both
     halves are needed, or a text input's intrinsic width pushes the pane
     sideways. The same reasoning as the Assistant tab's. */
  .panes {
    display: flex;
    flex-direction: column;
    gap: var(--sp-6);
    min-width: 0;
  }
  section {
    display: flex;
    flex-direction: column;
    gap: var(--sp-3);
    min-width: 0;
  }
  .hint {
    margin: 0;
    overflow-wrap: anywhere;
  }
  .row {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--sp-3);
  }
  .facts {
    display: flex;
    flex-direction: column;
    gap: var(--sp-1);
    margin: 0;
    padding-left: var(--sp-4);
    font-size: var(--text-sm);
    line-height: var(--leading-normal);
  }

  .picture {
    max-height: 22rem;
    overflow: auto;
    padding: var(--sp-3) var(--sp-4);
    border: 1px solid var(--border);
    border-radius: var(--radius);
    background: var(--bg-raised);
    font-size: var(--text-sm);
    overflow-wrap: anywhere;
  }

  .contacts,
  .pauses {
    display: flex;
    flex-direction: column;
    gap: var(--sp-2);
    margin: 0;
    padding: 0;
    list-style: none;
  }
  .contact {
    display: flex;
    flex-direction: column;
    gap: var(--sp-1);
    padding: var(--sp-3);
    border: 1px solid var(--border);
    border-radius: var(--radius);
    background: var(--bg-raised);
    min-width: 0;
  }
  .contact-head {
    display: flex;
    align-items: center;
    gap: var(--sp-2);
    font-size: var(--text-xs);
    font-weight: 600;
    color: var(--fg-muted);
  }
  .contact p {
    margin: 0;
    overflow-wrap: anywhere;
  }
  .said-text {
    font-size: var(--text-sm);
  }
  .why,
  .outcome {
    font-size: var(--text-xs);
    color: var(--fg-subtle);
  }
  .outcome[data-outcome='failed'] {
    color: var(--danger);
  }

  .over {
    color: var(--danger);
    font-weight: 600;
  }

  .pairs {
    display: grid;
    grid-template-columns: minmax(0, 1fr) minmax(0, 14rem);
    align-items: center;
    gap: var(--sp-2) var(--sp-3);
    font-size: var(--text-sm);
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
