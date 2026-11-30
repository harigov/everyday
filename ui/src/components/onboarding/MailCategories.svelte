<script lang="ts">
  // The categories a decision model sorts mail into, as a list to keep or
  // drop. The full editor (descriptions, inbox tabs, order, follow-ups) is
  // Settings → Mail sorting; this is the same record and the same save, seen
  // small, so a new person can prune what they will never use.
  //
  // `save` writes only when something was unticked, and never leaves the
  // list empty: a sorter with no categories files nothing anywhere.
  import { sorting } from '../../lib/sorting.svelte'
  import Loading from '../Loading.svelte'

  /** Ids of the categories dropped. */
  let dropped = $state<Record<string, boolean>>({})
  let loading = $state(true)

  void sorting.refresh().finally(() => (loading = false))

  const categories = $derived(sorting.sorting?.categories ?? [])
  const keptCount = $derived(categories.filter((c) => !dropped[c.id]).length)

  /** Keep the unticked ones out. Does nothing when nothing changed. */
  export async function save(): Promise<void> {
    const current = sorting.sorting
    if (!current) return
    const kept = current.categories.filter((c) => !dropped[c.id])
    if (kept.length === current.categories.length || kept.length === 0) return
    await sorting.save({ ...$state.snapshot(current), categories: $state.snapshot(kept) })
    dropped = {}
  }
</script>

<div class="cats">
  <span class="eyebrow">Mail categories</span>
  <p class="hint">
    New mail is filed under these, going by what each is for. Untick any you do not want. Names,
    descriptions and the inbox tab each files under are in Settings.
  </p>

  {#if loading && categories.length === 0}
    <Loading />
  {/if}

  {#each categories as category (category.id)}
    <label class="check-row">
      <input
        type="checkbox"
        checked={!dropped[category.id]}
        disabled={!dropped[category.id] && keptCount <= 1}
        onchange={(e) => (dropped[category.id] = !e.currentTarget.checked)}
      />
      <span>
        <b>{category.name}</b>
        {#if category.description}<small title={category.description}>{category.description}</small
          >{/if}
      </span>
    </label>
  {/each}
</div>

<style>
  .cats {
    display: flex;
    flex-direction: column;
    gap: var(--sp-2);
  }

  .hint {
    margin: 0;
  }

  /* Descriptions can run to a paragraph; two lines, the rest in the tooltip. */
  .check-row small {
    overflow: hidden;
    display: -webkit-box;
    -webkit-line-clamp: 2;
    line-clamp: 2;
    -webkit-box-orient: vertical;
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
</style>
