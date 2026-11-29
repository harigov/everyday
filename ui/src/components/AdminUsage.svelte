<script lang="ts">
  // Server → Usage: each person's month in the shared models, as counts.
  //
  // Calls and tokens, never what was asked. A bar shows a person's tokens
  // against their share for the month when the server has set one -- quiet
  // until four fifths of it, amber then, red at the limit -- and nothing when
  // it has not. Not drawn at all until the server counts usage.

  import { admin } from '../lib/admin.svelte'
  import { monthLabel, tokenLabel, usageShare } from '../lib/admin'
  import { usageTone } from '../lib/usage'
  import Loading from './Loading.svelte'

  const usage = $derived(admin.usage)
</script>

<div class="usage">
  {#if !usage}
    <Loading label="Reading this month’s use…" />
  {:else}
    <p class="hint">
      {monthLabel(usage.month)}. Counts only: how many requests and how many tokens, never what was
      asked.
    </p>
    <ul>
      {#each usage.people as p (p.handle)}
        {@const used = p.inputTokens + p.outputTokens}
        <li>
          <div class="line">
            <b>@{p.handle}</b>
            <span class="amount">
              {p.calls.toLocaleString()} requests · {tokenLabel(used)} tokens
              {#if p.limitTokens}of {tokenLabel(p.limitTokens)}{/if}
            </span>
          </div>
          {#if p.limitTokens}
            <div
              class="bar"
              role="progressbar"
              aria-label="@{p.handle}"
              aria-valuemin="0"
              aria-valuemax="100"
              aria-valuenow={Math.round(usageShare(used, p.limitTokens) * 100)}
            >
              <span
                class="fill {usageTone(used, p.limitTokens)}"
                style:width="{usageShare(used, p.limitTokens) * 100}%"
              ></span>
            </div>
          {/if}
        </li>
      {:else}
        <li class="none">Nobody has used the shared models this month.</li>
      {/each}
    </ul>
  {/if}
</div>

<style>
  .usage {
    display: flex;
    flex-direction: column;
    gap: var(--sp-3);
    min-width: 0;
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
  .none {
    color: var(--fg-subtle);
    font-size: var(--text-sm);
  }
</style>
