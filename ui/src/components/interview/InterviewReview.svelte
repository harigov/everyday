<script lang="ts">
  // "Here's what I'll set up": the draft laid out to be read before anything is
  // written. The soul, the about-you and this month's priority are editable
  // right here; everything else is a row that can be ticked off. In the wizard
  // everything starts ticked, because the person came to be set up; in
  // Settings only the soul does, because they came to write that and nothing
  // else should change under them.
  //
  // Applying never throws: what was done and what was not is listed afterwards,
  // and the person goes on from there.

  import { onMount } from 'svelte'
  import { api } from '../../lib/api'
  import { interestPhrases } from '../../lib/interview'
  import type { InterviewAnswers, InterviewDraft } from '../../lib/types'
  import { allChoices, applyDraft, soulOnly, type Applied, type Choices } from './apply'

  let {
    draft,
    answers,
    mode = 'wizard',
    onapplied,
    ondone,
    onback,
  }: {
    draft: InterviewDraft
    answers: InterviewAnswers
    mode?: 'wizard' | 'settings'
    /** Runs once the writes are over, with what happened; the review stays to show it. */
    onapplied?: (results: Applied[]) => void
    /** The button under the results. */
    ondone: () => void
    /** Back to the interview, before anything is written. */
    onback?: () => void
  } = $props()

  // The review's own copy, so editing the soul does not rewrite the draft the
  // caller holds, and going back and forth cannot lose either.
  // svelte-ignore state_referenced_locally
  const d = $state<InterviewDraft>(structuredClone($state.snapshot(draft)))
  // svelte-ignore state_referenced_locally
  const pick = $state<Choices>(mode === 'wizard' ? allChoices(d, answers) : soulOnly(d, answers))

  // A soul the person already has is theirs: the wizard (a re-run, say)
  // leaves it alone unless they tick the row, where "Help me write this" in
  // Settings is asking for exactly that replacement.
  let hadSoul = $state(false)
  onMount(() => {
    if (mode !== 'wizard') return
    void api
      .agentSettings()
      .then((s) => {
        const mine = s.instructions.trim()
        if (mine && mine !== d.soul.trim()) {
          hadSoul = true
          pick.soul = false
        }
      })
      .catch(() => {})
  })

  const phrases = $derived(interestPhrases(answers))
  const people = $derived(answers.family.map((f, i) => ({ f, i })).filter(({ f }) => f.name.trim()))
  const wakes = $derived(!!answers.wake)

  let busy = $state(false)
  let results = $state<Applied[] | null>(null)
  const failures = $derived(results?.filter((r) => !r.ok) ?? [])

  async function apply() {
    busy = true
    try {
      // What is written is what is on screen, edits and all.
      const list = await applyDraft($state.snapshot(d), answers, $state.snapshot(pick))
      results = list
      onapplied?.(list)
    } finally {
      busy = false
    }
  }
</script>

<section class="review">
  {#if results === null}
    <h3>Here's what I'll set up</h3>
    <p class="hint">
      Change any of it, or untick what you would rather I leave alone. All of it can be changed
      later in Settings.
    </p>

    <div class="block">
      <label class="check-row">
        <input type="checkbox" bind:checked={pick.soul} />
        <span
          ><b>My soul</b><small
            >{hadSoul
              ? 'You already wrote one. Tick this to replace it with the one below.'
              : 'Who I am to you, sent with every message.'}</small
          ></span
        >
      </label>
      <textarea
        class="field"
        rows="6"
        bind:value={d.soul}
        disabled={!pick.soul}
        aria-label="Soul"
        placeholder="Nothing was said that belongs here. Write what you want true of me."
      ></textarea>
    </div>

    <div class="block">
      <label class="check-row">
        <input type="checkbox" bind:checked={pick.about} />
        <span
          ><b>About you</b><small>What I know of you; it joins what is already there.</small></span
        >
      </label>
      <textarea
        class="field"
        rows="4"
        bind:value={d.about}
        disabled={!pick.about}
        aria-label="About you"
      ></textarea>
    </div>

    {#if d.month.trim() || pick.month}
      <div class="block">
        <label class="check-row">
          <input type="checkbox" bind:checked={pick.month} />
          <span><b>This month</b><small>What matters most, so I weigh your days by it.</small></span
          >
        </label>
        <input class="field" bind:value={d.month} disabled={!pick.month} aria-label="This month" />
      </div>
    {/if}

    {#if d.goals.length}
      <div class="block">
        <span class="eyebrow">Goals</span>
        {#each d.goals as g, i (i)}
          <label class="check-row">
            <input type="checkbox" bind:checked={pick.goals[i]} />
            <span><b>{g.title}</b><small>Under {g.area || 'Myself'}</small></span>
          </label>
        {/each}
      </div>
    {/if}

    {#if d.habits.length}
      <div class="block">
        <span class="eyebrow">Habits to track</span>
        {#each d.habits as h, i (i)}
          <label class="check-row">
            <input type="checkbox" bind:checked={pick.habits[i]} />
            <span><b>{h.name}</b><small>{h.perWeek} days a week</small></span>
          </label>
        {/each}
      </div>
    {/if}

    {#if people.length}
      <div class="block">
        <span class="eyebrow">People</span>
        {#each people as { f, i } (i)}
          <label class="check-row">
            <input type="checkbox" bind:checked={pick.family[i]} />
            <span>
              <b>{f.name}</b>
              <small>
                {f.relationship || 'On your Contacts shelf'}{f.birthday
                  ? `, birthday ${f.birthday}`
                  : ''}
              </small>
            </span>
          </label>
        {/each}
        <p class="hint">Added to Contacts, and Keeping in touch is switched on for them.</p>
      </div>
    {/if}

    {#if phrases.length}
      <div class="block">
        <span class="eyebrow">Feed</span>
        <label class="check-row">
          <input type="checkbox" bind:checked={pick.interests} />
          <span>
            <b>Put these first in your Feed</b>
            <small>{phrases.join(', ')}</small>
          </span>
        </label>
      </div>
    {/if}

    {#if wakes}
      <div class="block">
        <span class="eyebrow">Mornings</span>
        <label class="check-row">
          <input type="checkbox" bind:checked={pick.brief} />
          <span>
            <b>A morning brief</b>
            <small>Half an hour after you wake, at {answers.wake}.</small>
          </span>
        </label>
      </div>
    {/if}

    <div class="save-row">
      {#if onback}<button class="btn" onclick={onback} disabled={busy}>Back</button>{/if}
      <span class="grow"></span>
      <button class="btn btn-primary" onclick={() => void apply()} disabled={busy}>
        {busy ? 'Setting up…' : mode === 'wizard' ? 'Set this up' : 'Use this soul'}
      </button>
    </div>
  {:else}
    <h3>{failures.length ? 'Mostly done' : 'All set'}</h3>
    {#if results.length === 0}
      <p class="hint">Nothing was ticked, so nothing was changed.</p>
    {/if}
    <ul class="done">
      {#each results as r, i (i)}
        <li class:bad={!r.ok}>
          <span class="mark" aria-hidden="true">{r.ok ? '✓' : '!'}</span>
          <span><b>{r.what}</b> — {r.note}</span>
        </li>
      {/each}
    </ul>
    {#if failures.length}
      <p class="hint">
        What did not go in can be added by hand in Settings; nothing else was affected.
      </p>
    {/if}
    <div class="save-row">
      <span class="grow"></span>
      <button class="btn btn-primary" onclick={ondone}>Continue</button>
    </div>
  {/if}
</section>

<style>
  .review {
    display: flex;
    flex-direction: column;
    gap: var(--sp-4);
  }
  h3 {
    margin: 0;
    font-size: var(--text-lg);
    font-weight: 650;
  }
  .block {
    display: flex;
    flex-direction: column;
    gap: var(--sp-2);
  }
  textarea.field {
    resize: vertical;
  }
  .field:disabled {
    opacity: 0.5;
  }
  .grow {
    flex: 1;
  }
  .done {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: var(--sp-2);
    font-size: var(--text-sm);
  }
  .done li {
    display: flex;
    gap: var(--sp-2);
  }
  .mark {
    flex: none;
    width: 1.2em;
    color: var(--success, var(--accent));
    font-weight: 700;
  }
  .bad .mark,
  .bad {
    color: var(--danger);
  }

  :global([data-phone]) .field {
    font-size: 16px;
  }
  :global([data-phone]) input.field {
    min-height: 44px;
  }
  :global([data-phone]) .check-row {
    min-height: 44px;
    align-items: center;
  }
  :global([data-phone]) .check-row > input {
    width: 20px;
    height: 20px;
    margin-top: 0;
  }
  :global([data-phone]) .done {
    font-size: var(--text-base);
    gap: var(--sp-3);
  }
  :global([data-phone]) .done li {
    overflow-wrap: anywhere;
    min-width: 0;
  }
  :global([data-phone]) .save-row .btn {
    min-height: 44px;
  }
</style>
