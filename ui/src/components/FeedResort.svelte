<script lang="ts">
  // "Sort again": ask the decision model what each of some newsletters is,
  // and let the person say yes, or something else, before anything moves.
  //
  // The model reads a sample of each newsletter's issues and the answer is the
  // category most of them were put in, so the votes are shown beside it in
  // quiet words -- a newsletter whose issues split four and one is not the
  // same call as one that split two and three. Each choice is a menu of Mail's
  // categories and can be changed. A source the model could not sort says why
  // and has nothing to choose.
  //
  // Nothing is done until Apply. Left as a newsletter, a source stays in the
  // Feed; any other category takes it out and moves its emails there in Mail
  // (`feed.applyCategories`, one call a category). Cancel leaves everything.
  // Asking can take several seconds a newsletter on a model that runs on this
  // computer, so there is a waiting line, and a failure -- most often that no
  // decision model is set up -- is said in the dialog where the question was.

  import { feed } from '../lib/feed.svelte'
  import { SORT_CATEGORIES, categoryLabel, sourceLabel, votesLine } from '../lib/feed'
  import { errorMessage } from '../lib/state.svelte'
  import type { MailCategory, NewsCategorySuggestion, NewsSourceId } from '../lib/types'
  import Loading from './Loading.svelte'
  import Sheet from './Sheet.svelte'

  let { ids }: { ids: readonly NewsSourceId[] } = $props()

  let loading = $state(true)
  let error = $state<string | null>(null)
  let suggestions = $state.raw<NewsCategorySuggestion[]>([])
  /** What each sortable source is to be put in: the model's answer until it is changed. */
  let choices = $state<Record<NewsSourceId, MailCategory>>({})
  let applying = $state(false)

  /** Counts asks, so an answer that arrives after the dialog was closed is ignored. */
  let asks = 0

  $effect(() => {
    const wanted = [...ids]
    const mine = ++asks
    loading = true
    error = null
    feed
      .suggestCategories(wanted)
      .then((got) => {
        if (mine !== asks) return
        suggestions = got
        const next: Record<NewsSourceId, MailCategory> = {}
        for (const s of got) if (s.category) next[s.id] = s.category
        choices = next
        loading = false
      })
      .catch((e: unknown) => {
        if (mine !== asks) return
        error = errorMessage(e)
        loading = false
      })
    return () => {
      asks++
    }
  })

  /** A source by the name the sidebar knows it by; the id if it is gone. */
  function nameOf(id: NewsSourceId): string {
    const known = feed.sources.find((s) => s.source.id === id)
    return known ? sourceLabel(known.source) : id
  }

  const sortable = $derived(suggestions.filter((s) => s.category !== null))
  /** How many would leave the Feed: every choice but "stay a newsletter". */
  const leaving = $derived(sortable.filter((s) => choices[s.id] !== 'newsletter').length)

  async function apply() {
    if (applying) return
    applying = true
    try {
      await feed.applyCategories(choices)
    } finally {
      applying = false
    }
  }
</script>

<Sheet
  label="Sort newsletters again"
  sheetClass="resort-sheet"
  fit
  onclose={() => feed.closeResort()}
>
  <div class="sheet-scroll">
    <h2>Sort again</h2>
    <p class="hint lead">
      The decision model looks at a few recent issues of each newsletter and says what they are. You
      decide before anything moves.
    </p>

    {#if loading}
      <Loading
        label={ids.length === 1
          ? 'Reading its recent issues…'
          : 'Reading recent issues of each newsletter…'}
      />
    {:else if error}
      <p class="trouble" role="alert">{error}</p>
    {:else}
      <ul class="rows">
        {#each suggestions as s (s.id)}
          <li class="row">
            <div class="who">
              <span class="name">{nameOf(s.id)}</span>
              {#if s.category}
                <span class="votes">{votesLine(s)}</span>
              {:else}
                <span class="votes">{s.reason || 'This one cannot be sorted.'}</span>
              {/if}
            </div>
            {#if s.category}
              <select
                class="field pick"
                aria-label="Category for {nameOf(s.id)}"
                value={choices[s.id]}
                onchange={(e) => (choices[s.id] = e.currentTarget.value as MailCategory)}
              >
                {#each SORT_CATEGORIES as c (c)}
                  <option value={c}>{categoryLabel(c)}</option>
                {/each}
              </select>
            {/if}
          </li>
        {/each}
      </ul>
      {#if sortable.length > 0}
        <p class="hint">
          {#if leaving > 0}
            Applying takes {leaving === 1 ? 'one newsletter' : `${leaving} newsletters`} out of the Feed
            and moves their emails to the tab chosen in Mail.
          {:else}
            Everything here stays a newsletter, so there is nothing to move.
          {/if}
        </p>
      {/if}
    {/if}

    <div class="sheet-row">
      <span class="spacer"></span>
      <button class="btn" onclick={() => feed.closeResort()}>Cancel</button>
      {#if !loading && !error}
        <button
          class="btn btn-primary"
          disabled={applying || sortable.length === 0}
          onclick={() => void apply()}
        >
          Apply
        </button>
      {/if}
    </div>
  </div>
</Sheet>

<style>
  h2 {
    font-size: var(--text-md);
    font-weight: 620;
    letter-spacing: -0.008em;
  }
  .lead {
    margin: var(--sp-2) 0 var(--sp-3);
  }
  .rows {
    display: flex;
    flex-direction: column;
    gap: var(--sp-2);
    margin: 0 0 var(--sp-3);
    padding: 0;
    list-style: none;
  }
  .row {
    display: flex;
    align-items: center;
    gap: var(--sp-3);
    min-height: var(--side-row-h);
  }
  .who {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
  }
  .name {
    font-weight: 600;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .votes {
    font-size: var(--text-xs);
    color: var(--fg-subtle);
    line-height: var(--leading-normal);
  }
  .pick {
    flex: none;
    width: auto;
    min-width: 9rem;
  }
  .trouble {
    margin: var(--sp-3) 0;
    color: var(--danger);
    font-size: var(--text-sm);
  }

  /* Wider than the shared sheet: a name, how the sample voted, and a menu. */
  :global(.sheet.resort-sheet) {
    width: min(560px, calc(100vw - var(--sp-8)));
  }
</style>
