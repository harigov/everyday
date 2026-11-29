<script lang="ts">
  // Settings → Models, on a shared server: this person's month so far in the
  // server's models.
  //
  // Only counts, and only theirs -- the server builds it from who is asking,
  // never from anything the page says. Drawn only when the server's models are
  // answering for something (`shared`); a personal installation, an old server
  // and a failed read all draw nothing, because a usage card that explains why
  // it is empty is worse than none. Bars are quiet until four fifths of a
  // limit, amber then, and red at the limit, with the day the count starts
  // again. A kind with no limit and no use is left out.

  import { onMount } from 'svelte'
  import { api } from '../lib/api'
  import { monthLabel } from '../lib/admin'
  import { resetSentence, usageRows, type UsageSummary } from '../lib/usage'

  let summary = $state<UsageSummary | null>(null)

  onMount(() => {
    void api
      .usageThisMonth()
      .then((s) => (summary = s))
      .catch(() => {})
  })

  const rows = $derived(summary?.shared ? usageRows(summary) : [])
</script>

{#if summary?.shared}
  <section class="usage" aria-labelledby="usage-head">
    <div class="head">
      <span class="eyebrow" id="usage-head">This month</span>
      <span class="when">{monthLabel(summary.month)}</span>
    </div>
    {#if rows.length === 0}
      <p class="hint">You have not used the server’s models yet this month.</p>
    {:else}
      <ul>
        {#each rows as row (row.key)}
          <li>
            <div class="line">
              <span class="what">{row.label}</span>
              <span class="amount">
                {row.used}{row.cap ? ` of ${row.cap}` : ''}
              </span>
            </div>
            {#if row.cap}
              <div
                class="bar"
                role="progressbar"
                aria-label={row.label}
                aria-valuemin="0"
                aria-valuemax="100"
                aria-valuenow={Math.round(row.share * 100)}
              >
                <span class="fill {row.tone}" style:width="{row.share * 100}%"></span>
              </div>
            {/if}
          </li>
        {/each}
      </ul>
    {/if}
    <p class="hint">
      {resetSentence(summary.resetsAt)} Ask the administrator if you need more.
    </p>
  </section>
{/if}

<style>
  .usage {
    display: flex;
    flex-direction: column;
    gap: var(--sp-3);
    padding: var(--sp-4);
    border-radius: var(--radius);
    background: var(--bg-sunken);
  }
  .head {
    display: flex;
    align-items: baseline;
    justify-content: space-between;
    gap: var(--sp-3);
  }
  .when {
    font-size: var(--text-sm);
    color: var(--fg-subtle);
  }
  p {
    margin: 0;
  }
  ul {
    display: flex;
    flex-direction: column;
    gap: var(--sp-3);
    margin: 0;
    padding: 0;
    list-style: none;
  }
  .line {
    display: flex;
    justify-content: space-between;
    gap: var(--sp-3);
    font-size: var(--text-sm);
  }
  .what {
    font-weight: 600;
  }
  .amount {
    color: var(--fg-muted);
    font-variant-numeric: tabular-nums;
  }
  .bar {
    height: 6px;
    margin-top: 4px;
    border-radius: 3px;
    background: var(--bg-active);
    overflow: hidden;
  }
  .fill {
    display: block;
    height: 100%;
    border-radius: 3px;
    background: var(--accent);
  }
  .fill.warn {
    background: var(--warning, #d9a100);
  }
  .fill.full {
    background: var(--danger);
  }
</style>
