<script lang="ts">
  // "Finish setting up", at the top of the Overview's Home: the wizard's
  // skipped steps, each reopening the wizard where it was passed over.
  //
  // Drawn only while something is left and it has not been put away, the same
  // rule NeedsAttention follows, and styled to sit beside it.
  import { app } from '../lib/state.svelte'
  import { onboarding } from '../lib/onboarding.svelte'

  const show = $derived(app.setup != null && !app.setup.dismissed && onboarding.pending.length > 0)
  const rows = $derived(onboarding.shown.filter((s) => onboarding.pending.includes(s.id)))
</script>

{#if show}
  <section class="setup-checklist" aria-label="Finish setting up">
    <header>
      <h2>Finish setting up</h2>
      <span class="spacer"></span>
      <button
        type="button"
        class="btn btn-sm"
        disabled={onboarding.busy}
        onclick={() => onboarding.dismiss()}>Not now</button
      >
    </header>
    <ul>
      {#each rows as r (r.id)}
        <li>
          <span>{r.title}</span>
          <button
            type="button"
            class="btn btn-sm"
            disabled={onboarding.busy}
            onclick={() => onboarding.rerun(r.id)}>Set up</button
          >
        </li>
      {/each}
    </ul>
  </section>
{/if}

<style>
  .setup-checklist {
    margin-bottom: var(--sp-4);
    padding: var(--sp-4);
    border: 1px solid var(--border);
    border-left: 3px solid var(--accent);
    border-radius: var(--radius-lg);
    background: var(--bg-raised);
  }
  header {
    display: flex;
    align-items: center;
    gap: var(--sp-2);
  }
  h2 {
    margin: 0;
    color: var(--fg-faint);
    font-size: var(--text-xs);
    font-weight: 650;
    letter-spacing: 0.05em;
    text-transform: uppercase;
  }
  .spacer {
    flex: 1;
  }
  ul {
    display: grid;
    gap: var(--sp-2);
    margin: var(--sp-3) 0 0;
    padding: 0;
    list-style: none;
  }
  li {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--sp-3);
    color: var(--fg-muted);
    font-size: var(--text-sm);
  }

  /* A phone: the card's buttons are a finger tall and easy to hit. */
  :global([data-phone]) .setup-checklist .btn {
    min-height: 44px;
    padding-inline: var(--sp-4);
  }
  :global([data-phone]) li {
    font-size: var(--text-md, 1rem);
  }
</style>
