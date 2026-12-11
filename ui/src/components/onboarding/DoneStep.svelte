<script lang="ts">
  // The last screen: what was set up and what was passed over. Anything
  // skipped can be done from here, and otherwise waits on Home.
  import { onboarding, type StepId, type StepProps } from '../../lib/onboarding.svelte'

  let { done }: StepProps = $props()

  const rows = $derived(
    onboarding.shown
      .filter((s) => s.id !== 'done')
      .map((s) => ({
        ...s,
        kept: onboarding.progress.done.includes(s.id),
      })),
  )

  /** What each step was about, in the words a person would use. */
  const ABOUT: Record<StepId, string> = {
    ai: 'The models that think for you',
    you: 'What Jatayu knows about you',
    accounts: 'Your mail and calendars',
    apps: 'The apps you use',
    devices: 'Your other devices and people',
    done: '',
  }
</script>

<section class="step">
  <ul class="summary">
    {#each rows as r (r.id)}
      <li class:kept={r.kept}>
        <span class="mark" aria-hidden="true">{r.kept ? '✓' : '–'}</span>
        <span class="what">
          <b>{r.label}</b>
          <small>{ABOUT[r.id]}</small>
        </span>
        {#if r.kept}
          <span class="state">Done</span>
        {:else}
          <span class="state">Skipped</span>
          <button type="button" class="btn btn-sm" onclick={() => onboarding.goTo(r.id)}
            >Set up now</button
          >
        {/if}
      </li>
    {/each}
  </ul>

  <p class="hint next">
    Anything you skipped shows up on Home as a “Finish setting up” card, and every choice here can
    be changed later in Settings.
  </p>

  <div class="save-row">
    <button type="button" class="btn btn-primary" disabled={onboarding.busy} onclick={() => done()}
      >Start using Jatayu</button
    >
  </div>
</section>

<style>
  .summary {
    display: grid;
    gap: var(--sp-2);
    margin: 0;
    padding: 0;
    list-style: none;
  }
  li {
    display: flex;
    align-items: center;
    gap: var(--sp-3);
    padding: var(--sp-3);
    border: 1px solid var(--border);
    border-radius: var(--radius);
  }
  .mark {
    width: 1.2em;
    text-align: center;
    color: var(--fg-faint);
  }
  .kept .mark {
    color: var(--accent);
  }
  .what {
    display: flex;
    flex: 1;
    flex-direction: column;
    min-width: 0;
  }
  small {
    color: var(--fg-subtle);
    font-size: var(--text-sm);
  }
  .state {
    color: var(--fg-muted);
    font-size: var(--text-sm);
  }
  .next {
    margin-top: var(--sp-4);
  }
  .save-row {
    justify-content: center;
    margin-top: var(--sp-4);
  }

  /* A phone: a skipped step's row stacks, so its button has the width of the
     card and a finger's height; the main button spans the sticky row. */
  :global([data-phone]) li {
    flex-wrap: wrap;
  }
  :global([data-phone]) li .btn {
    flex: 1 0 100%;
    min-height: 44px;
  }
  :global([data-phone]) .save-row .btn {
    flex: 1;
  }
</style>
