<!--
  The topics of what is playing, to jump between: when each begins and what
  it is about, the one playing marked with how far into it the player is,
  and the ads between them, said quietly and not offered as places to go.

  Or, until there are topics, where they are: the transcript being made, the
  topics being found, why they could not be, a way to ask for them now, or
  that they are switched off. All of it comes from the `topics` store, which
  asks the service only when Find is pressed; playing is what asks otherwise.

  A list of its own that scrolls, in a column of the player's panel that
  gives it the rest of the height; on a phone the whole sheet scrolls, and
  this is a stretch of it.
-->
<script lang="ts">
  import { phone } from '../lib/phone.svelte'
  import { player } from '../lib/player.svelte'
  import { formatDuration } from '../lib/podcast'
  import { topics } from '../lib/topics.svelte'
  import type { AdBreak } from '../lib/types'
  import Loading from './Loading.svelte'

  /** A line of the list: a topic to jump to, or an ad between two, said. */
  interface Row {
    kind: 'topic' | 'ad'
    /** Its place in `topics.list`, or in `topics.ads`. */
    index: number
    startMs: number
    /** The topic's title, or the ad's line ("Ad · Sponsor · 1:10"). */
    text: string
  }

  /** Topics and ads in the order they are heard; an ad after the topic it falls in. */
  const rows = $derived.by<Row[]>(() => {
    const out: Row[] = topics.list.map((topic, index) => ({
      kind: 'topic',
      index,
      startMs: topic.startMs,
      text: topic.title,
    }))
    topics.ads.forEach((ad, index) =>
      out.push({ kind: 'ad', index, startMs: ad.startMs, text: adLine(ad) }),
    )
    return out.sort((a, b) => a.startMs - b.startMs || (a.kind === 'topic' ? -1 : 1))
  })

  /** The place in the list of the topic playing, or -1. */
  const here = $derived(topics.index)
  const adNow = $derived(topics.ad)

  /** How far into topic `index` the player is, as a percentage of it. */
  function into(index: number): number {
    const start = topics.list[index]?.startMs ?? 0
    const end = topics.endOf(index)
    if (end <= start) return 0
    return Math.min(100, Math.max(0, ((player.positionMs - start) / (end - start)) * 100))
  }

  /** "Ad · Sponsor · 1:10": who it is for, when that was said, and how long. */
  function adLine(ad: AdBreak): string {
    const parts = ['Ad']
    if (ad.sponsor?.trim()) parts.push(ad.sponsor.trim())
    parts.push(formatDuration(ad.endMs - ad.startMs))
    return parts.join(' · ')
  }

  /** Jump there, and play: choosing a topic is wanting to hear it. */
  function jump(index: number) {
    topics.play(index)
    if (!player.playing) player.resume()
  }

  const transcribingLabel = $derived(
    topics.transcribing !== null
      ? `Transcribing… ${Math.round(Math.min(1, Math.max(0, topics.transcribing)) * 100)}%`
      : 'Transcribing…',
  )

  let list = $state<HTMLElement | null>(null)

  // On the desktop the list scrolls on its own, and the topic that begins as
  // it plays is brought into it. Not on a phone, where the list is part of
  // the sheet, and scrolling it would move the controls away from a thumb.
  $effect(() => {
    const index = here
    const scroller = list
    if (phone.on || !scroller || index < 0) return
    const row = scroller.querySelector<HTMLElement>(`[data-topic="${index}"]`)
    if (!row) return
    const box = scroller.getBoundingClientRect()
    const at = row.getBoundingClientRect()
    if (at.top < box.top) scroller.scrollTop += at.top - box.top - 8
    else if (at.bottom > box.bottom) scroller.scrollTop += at.bottom - box.bottom + 8
  })
</script>

<div class="topic-list scroll" bind:this={list}>
  {#if topics.state === 'transcribing'}
    <div class="state">
      <Loading label={transcribingLabel} />
      <p class="hint">The topics follow.</p>
    </div>
  {:else if topics.state === 'finding'}
    <div class="state"><Loading label="Finding topics…" /></div>
  {:else if topics.state === 'failed'}
    <div class="state">
      <p class="error" role="alert">{topics.error ?? 'The topics could not be found.'}</p>
      <button class="btn btn-sm btn-outline" onclick={() => void topics.find()}>Try again</button>
    </div>
  {:else if topics.state === 'waiting'}
    <div class="state">
      <p class="hint">Topics appear after you have listened for a moment.</p>
      {#if topics.canFind}
        <button class="btn btn-sm btn-outline" onclick={() => void topics.find()}>
          Find topics now
        </button>
      {/if}
    </div>
  {:else if topics.state === 'off'}
    <div class="state"><p class="hint">Topics are off in Settings → Feed.</p></div>
  {/if}

  {#if topics.list.length > 0}
    <ol class="rows" aria-label="Topics">
      {#each rows as row (`${row.kind}${row.index}`)}
        {#if row.kind === 'topic'}
          {@const now = row.index === here}
          <li>
            <button
              class="row list-row"
              class:now
              data-topic={row.index}
              aria-current={now ? 'true' : undefined}
              title="Play from {formatDuration(row.startMs)}"
              onclick={() => jump(row.index)}
            >
              <span class="at">{formatDuration(row.startMs)}</span>
              <span class="text">
                <span class="name">{row.text}</span>
                {#if now}
                  <span class="bar" aria-hidden="true">
                    <span style:width="{into(row.index)}%"></span>
                  </span>
                {/if}
              </span>
            </button>
          </li>
        {:else}
          <li class="ad" class:now={adNow?.startMs === row.startMs}>
            <span class="at">{formatDuration(row.startMs)}</span>
            <span class="name">{row.text}</span>
          </li>
        {/if}
      {/each}
    </ol>
  {/if}
</div>

<style>
  /* The rest of the panel's column, scrolling on its own. */
  .topic-list {
    flex: 1;
    min-height: 0;
    padding: var(--sp-1) 0 var(--sp-3);
  }

  .state {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: var(--sp-2);
    padding: var(--sp-2) var(--sp-4) var(--sp-3);
  }
  .state .hint,
  .state .error {
    margin: 0;
  }
  .state .error {
    font-size: var(--text-sm);
  }

  .rows {
    margin: 0;
    padding: 0;
    list-style: none;
  }

  .row {
    display: flex;
    align-items: baseline;
    gap: var(--sp-3);
    min-height: 40px;
    padding: var(--sp-2) var(--sp-3);
  }
  .at {
    flex: none;
    min-width: 3.2em;
    font-size: var(--text-xs);
    font-variant-numeric: tabular-nums;
    color: var(--fg-faint);
  }
  .text {
    display: flex;
    flex-direction: column;
    gap: var(--sp-1);
    min-width: 0;
    flex: 1;
  }
  .name {
    display: -webkit-box;
    overflow: hidden;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 2;
    line-clamp: 2;
    font-size: var(--text-sm);
    font-weight: 550;
    line-height: var(--leading-tight);
    overflow-wrap: anywhere;
  }

  /* The topic playing: in the accent, with how far into it. */
  .row.now {
    background: color-mix(in oklab, var(--accent) 10%, transparent);
  }
  .row.now .name,
  .row.now .at {
    color: var(--accent);
  }
  .row.now .name {
    font-weight: 650;
  }
  .bar {
    display: block;
    height: 2px;
    border-radius: 1px;
    background: color-mix(in oklab, var(--accent) 22%, transparent);
    overflow: hidden;
  }
  .bar span {
    display: block;
    height: 100%;
    background: var(--accent);
  }

  /* An ad: a quiet line between the topics, not a place to go. */
  .ad {
    display: flex;
    align-items: baseline;
    gap: var(--sp-3);
    margin-inline: var(--sp-2);
    padding: var(--sp-1) var(--sp-3);
    color: var(--fg-faint);
  }
  .ad .name {
    display: block;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: var(--text-xs);
    font-weight: 500;
  }
  .ad.now {
    color: var(--warning);
  }
  .ad.now .at {
    color: inherit;
  }

  /* ── On a phone ──────────────────────────────────────────────────────── */

  /* Part of the sheet, which scrolls whole; rows a finger can land on. */
  :global([data-phone]) .topic-list {
    flex: none;
    min-height: 0;
    overflow: visible;
  }
  :global([data-phone]) .row {
    align-items: center;
    min-height: 56px;
    padding: var(--sp-2) var(--sp-4);
  }
  :global([data-phone]) .name {
    font-size: var(--text-base);
  }
  :global([data-phone]) .at {
    font-size: var(--text-sm);
  }
  :global([data-phone]) .ad {
    align-items: center;
    min-height: 32px;
    padding: 0 var(--sp-4);
  }
  :global([data-phone]) .ad .name {
    font-size: var(--text-xs);
  }
  :global([data-phone]) .state {
    padding: var(--sp-3) var(--sp-4) var(--sp-4);
  }
</style>
