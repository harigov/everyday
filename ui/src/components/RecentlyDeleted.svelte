<script lang="ts">
  // Recently deleted: what was deleted lately and can still be put back, each
  // with what went with it, when it went and when it goes for good.
  //
  // One component for every place that shows it. An app's own entry (Notes,
  // Tasks, Journal, Library) opens it as a sheet filtered to the kinds that
  // app makes; Settings shows everything as a page, and is the one place
  // that can empty the lot. All of them read the one list in `trash`, so a
  // thing put back from a sheet is gone from the page without a reload.
  //
  // Putting a thing back writes it under its old id, so anything that was
  // pointing at it finds it again; the app that owns it is told to read
  // itself again, since the backend's own announcement of the restore is a
  // `trash` change and a window never reloads for its own writes.

  import { onMount } from 'svelte'
  import { plural } from '../lib/format'
  import { RELOAD, RELOADS } from '../lib/live.svelte'
  import { notify } from '../lib/notify.svelte'
  import { KIND_LABELS, deletedAgo, goesForGood, trash as store } from '../lib/trash.svelte'
  import type { ChangeKind, TrashKind, TrashSummary } from '../lib/types'
  import ConfirmDialog from './ConfirmDialog.svelte'
  import EmptyState from './EmptyState.svelte'
  import Loading from './Loading.svelte'
  import Sheet from './Sheet.svelte'

  interface Props {
    /** Only these kinds; everything when absent. */
    kinds?: readonly TrashKind[]
    /** The heading over the list. */
    title?: string
    /** Drawn as a dialog over the app rather than filling a page. */
    sheet?: boolean
    onclose?: () => void
  }

  const { kinds, title = 'Recently deleted', sheet = false, onclose }: Props = $props()

  onMount(() => {
    void store.load()
  })

  /** Emptying is the whole list's, so only the Settings page, which shows it all, offers it. */
  const canEmpty = $derived(!kinds && !sheet)

  const shown = $derived(kinds ? store.items.filter((t) => kinds.includes(t.kind)) : store.items)

  /** The change kind that reloads what a kind of record belongs to. */
  function changeKindOf(kind: TrashKind): ChangeKind | null {
    const name: string = kind === 'lab' ? 'labResult' : kind === 'writingAssist' ? 'note' : kind
    return Object.hasOwn(RELOADS, name) ? (name as ChangeKind) : null
  }

  /** Read again the app a restored record belongs to. */
  function reloadFor(kind: TrashKind) {
    const changed = changeKindOf(kind)
    const target = changed ? RELOADS[changed] : null
    if (target) void Promise.resolve(RELOAD[target]()).catch(() => {})
  }

  let pendingDelete = $state<TrashSummary | null>(null)
  let pendingEmpty = $state(false)
  /** Rows whose restore or delete is under way, so a double press does nothing. */
  let busy = $state(new Set<string>())

  async function restore(t: TrashSummary) {
    if (busy.has(t.id)) return
    busy = new Set(busy).add(t.id)
    const restored = await store.restore(t.id)
    busy.delete(t.id)
    busy = new Set(busy)
    if (!restored) return
    reloadFor(t.kind)
    notify.success(`Put back ${t.title || KIND_LABELS[t.kind].toLowerCase()}`)
  }

  async function removeForGood() {
    const t = pendingDelete
    pendingDelete = null
    if (!t) return
    await store.remove(t.id)
  }

  async function emptyAll() {
    pendingEmpty = false
    const n = await store.empty()
    if (n !== null) notify.success(`Deleted ${plural(n, 'thing')} for good`)
  }
</script>

{#snippet body()}
  <div class="panel" class:in-sheet={sheet}>
    <header class="head">
      <div class="pane-titles">
        <!-- Settings draws the page's own title above this. -->
        {#if sheet || kinds}<h2 class="pane-title">{title}</h2>{/if}
        <span class="pane-sub">
          {#if store.loaded}
            {shown.length === 0 ? 'Nothing here' : plural(shown.length, 'thing')}
          {:else}
            &nbsp;
          {/if}
        </span>
      </div>
      {#if canEmpty && shown.length > 0}
        <button class="btn btn-outline" onclick={() => (pendingEmpty = true)}>
          Empty Recently deleted
        </button>
      {/if}
    </header>
    <p class="hint">
      Deleting something puts it here first. Put it back and it returns exactly as it was; or leave
      it, and it goes for good when the time shown is up.
    </p>

    {#if !store.loaded}
      <Loading />
    {:else if shown.length === 0}
      <EmptyState lead="Nothing has been deleted lately." centred={false} />
    {:else}
      <ul class="rows">
        {#each shown as t (t.id)}
          {@const gone = goesForGood(t.purgeAt)}
          <li class="row">
            <div class="what">
              <span class="name">{t.title || KIND_LABELS[t.kind]}</span>
              <span class="kind">{KIND_LABELS[t.kind]}</span>
              {#if t.detail}<span class="detail">{t.detail}</span>{/if}
              <span class="when">
                {deletedAgo(t.deletedAt)}{#if gone}&ensp;·&ensp;{gone}{/if}
              </span>
            </div>
            <div class="acts">
              <button class="btn" disabled={busy.has(t.id)} onclick={() => void restore(t)}>
                Restore
              </button>
              <button
                class="btn btn-outline"
                disabled={busy.has(t.id)}
                onclick={() => (pendingDelete = t)}
              >
                Delete forever
              </button>
            </div>
          </li>
        {/each}
      </ul>
    {/if}

    {#if sheet}
      <div class="sheet-row">
        <span class="spacer"></span>
        <button class="btn" onclick={() => onclose?.()}>Close</button>
      </div>
    {/if}
  </div>
{/snippet}

{#if sheet}
  <Sheet label={title} onclose={() => onclose?.()}>
    {@render body()}
  </Sheet>
{:else}
  {@render body()}
{/if}

{#if pendingDelete}
  <ConfirmDialog
    title={'Delete “' + (pendingDelete.title || KIND_LABELS[pendingDelete.kind]) + '” for good?'}
    detail="It cannot be put back after this."
    confirmLabel="Delete forever"
    onconfirm={() => void removeForGood()}
    oncancel={() => (pendingDelete = null)}
  />
{/if}

{#if pendingEmpty}
  <ConfirmDialog
    title="Empty Recently deleted?"
    detail={`Everything in it — ${plural(store.items.length, 'thing')} — is deleted for good. It cannot be put back after this.`}
    confirmLabel="Empty it"
    onconfirm={() => void emptyAll()}
    oncancel={() => (pendingEmpty = false)}
  />
{/if}

<style>
  .panel {
    display: flex;
    flex-direction: column;
    gap: var(--sp-3);
    min-width: 0;
  }

  /* In a dialog: the sheet's own width (`.sheet` in app.css), and the list
     scrolls inside it rather than the sheet growing past the window. A row's
     buttons go under what it names there, where both do not fit beside. */
  .panel.in-sheet {
    width: 100%;
    max-height: 70vh;
  }
  .in-sheet .row {
    flex-wrap: wrap;
  }
  .in-sheet .acts {
    margin-left: auto;
  }
  .in-sheet .rows {
    overflow-y: auto;
    min-height: 0;
  }

  .head {
    display: flex;
    align-items: flex-start;
    gap: var(--sp-4);
  }

  .spacer {
    flex: 1;
  }

  .rows {
    display: grid;
    gap: var(--sp-2);
    margin: 0;
    padding: 0;
    list-style: none;
  }

  .row {
    display: flex;
    align-items: center;
    gap: var(--sp-4);
    padding: var(--sp-3) var(--sp-4);
    border: 1px solid var(--border);
    border-radius: var(--radius);
    background: var(--bg);
  }

  .what {
    display: grid;
    flex: 1;
    gap: 2px;
    min-width: 0;
  }

  .name {
    font-weight: 600;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .kind,
  .detail,
  .when {
    color: var(--fg-muted);
    font-size: var(--text-xs);
  }

  .when {
    color: var(--fg-subtle);
    font-variant-numeric: tabular-nums;
  }

  .acts {
    display: flex;
    gap: var(--sp-2);
    flex-shrink: 0;
  }

  :global([data-phone]) .row {
    flex-direction: column;
    align-items: stretch;
  }
</style>
