<script lang="ts">
  // What the assistant did today, above the log of its runs: when it will look
  // in next, who it reached and what came of each, and a way to have it think
  // the day through now.
  //
  // Read-only, so there is something to check before trusting it. While it is
  // practising (Reach out off under Your day) the contacts it would have made
  // are here as held, and nothing was sent. Shown only while it is proactive,
  // which is the caller's to decide.

  import { agent } from '../lib/agent.svelte'
  import { assistantDay } from '../lib/assistant-day.svelte'
  import { app } from '../lib/state.svelte'
  import { formatInstantTime, friendlyDate } from '../lib/format'
  import type { IconName } from '../lib/icons'
  import { isoDate } from '../lib/time'
  import type { Contact, ContactChannel } from '../lib/types'
  import Icon from './Icon.svelte'

  const view = $derived(assistantDay.view)

  const CHANNELS: Record<ContactChannel, { label: string; icon: IconName }> = {
    desktop: { label: 'On the desktop', icon: 'monitor' },
    phone: { label: 'Phone', icon: 'mail' },
    voice: { label: 'Spoken', icon: 'volume' },
    call: { label: 'Call', icon: 'mic' },
    silent: { label: 'Stayed quiet', icon: 'eye' },
  }

  /** The local day an instant falls on, as `friendlyDate` wants it. */
  function localDay(at: string): string {
    return isoDate(new Date(at))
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

  // Today's only: the view also carries yesterday's, which the day's log
  // does not need. Newest first, as the service sends them. The owner's day
  // turns over at four in the morning, as the service reckons it, so
  // something said at half past midnight still belongs to the day before.
  const TURNS_AT_MS = 4 * 60 * 60 * 1000
  const ownerDay = (at: number) => isoDate(new Date(at - TURNS_AT_MS))
  const today = $derived(
    (view?.contacts ?? []).filter(
      (c) => ownerDay(new Date(c.at).getTime()) === ownerDay(Date.now()),
    ),
  )
  // None left today of the times it may stop to think: "Think now" would
  // only be skipped.
  const noThinkingLeft = $derived((view?.situation.budget.deepLeft ?? 1) <= 0)

  /** Today's conversation, in the assistant's own thread list. */
  async function openThread(id: string) {
    await agent.load()
    if (await app.goTo('assistant')) await agent.openThread(id)
  }

  let thinkError = $state<string | null>(null)
  async function thinkNow() {
    thinkError = null
    try {
      await assistantDay.thinkNow()
    } catch (e) {
      thinkError = e instanceof Error ? e.message : String(e)
    }
  }
</script>

{#if view?.on}
  <section class="today">
    <p class="heading">Today</p>
    {#if view.nextWake}
      <p class="hint">
        Next look in: <b
          >{friendlyDate(localDay(view.nextWake.at))} at {formatInstantTime(view.nextWake.at)}</b
        >
        — {view.nextWake.reason}
      </p>
    {:else}
      <p class="hint">It has not set a time to look in next.</p>
    {/if}

    {#if today.length === 0}
      <p class="hint">It has not been in touch today.</p>
    {:else}
      <ul class="contacts">
        {#each today as c (c.id)}
          <li class="contact">
            <div class="contact-head">
              <Icon name={CHANNELS[c.channel].icon} size={14} />
              <span>{CHANNELS[c.channel].label}</span>
              <span class="dim">{formatInstantTime(c.at)}</span>
            </div>
            <p class="said-text">{c.text}</p>
            <p class="why">Why now: {c.whyNow}</p>
            <p class="outcome" data-outcome={c.outcome}>{outcomeOf(c)}</p>
          </li>
        {/each}
      </ul>
    {/if}

    {#if agent.settings && !agent.settings.reachOut}
      <p class="hint">
        Reaching out is off, so it is practising: it plans and decides, and nothing here was sent.
      </p>
    {/if}

    <div class="row">
      {#if view.thread}
        <button class="link" onclick={() => void openThread(view.thread!)}>
          Open today’s conversation
        </button>
      {/if}
      <button
        class="btn btn-outline"
        disabled={assistantDay.thinking || noThinkingLeft}
        title={noThinkingLeft
          ? 'It has used today’s times to think it through; raise the limit under Settings → Assistant → Your day.'
          : undefined}
        onclick={() => void thinkNow()}
      >
        {assistantDay.thinking ? 'Thinking…' : 'Think now'}
      </button>
    </div>
    {#if thinkError}<p class="error" role="alert">{thinkError}</p>{/if}
  </section>
{/if}

<style>
  .heading {
    margin: 0;
    color: var(--fg);
    font-size: var(--text-sm);
    font-weight: 600;
  }
  .dim {
    color: var(--fg-faint);
    font-weight: 400;
  }
  .today {
    display: flex;
    flex-direction: column;
    gap: var(--sp-3);
    min-width: 0;
    margin-bottom: var(--sp-4);
  }
  .hint,
  .contact p {
    margin: 0;
    overflow-wrap: anywhere;
  }
  .row {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--sp-3);
  }
  .contacts {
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
</style>
