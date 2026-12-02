<script lang="ts">
  // The library app's half of the sidebar: what is still ahead of you across
  // every shelf, and then the shelves.
  //
  // A shelf -- a `Kind` -- is defined here rather than in Settings, for the
  // reason the Overview's areas are: a thing is defined where its data is
  // seen, and a shelf you have to go to Settings for is a shelf you will not
  // rename. Everything one can have done to it is on its right-click menu.

  import { article } from '../lib/format'
  import { focusOnMount } from '../lib/focus'
  import { library } from '../lib/library.svelte'
  import { NO_SOURCE, sourceLabel } from '../lib/websearch'
  import { menu } from '../lib/menu.svelte'
  import { SEP, tidyMenu, type MenuItem } from '../lib/menu'
  import { KINDS_BY_APP } from '../lib/trash.svelte'
  import { colourItems } from '../lib/menus'
  import { web } from '../lib/websearch'
  import type { Kind, KindInfo, SourceInfo } from '../lib/types'
  import ConfirmDialog from './ConfirmDialog.svelte'
  import RecentlyDeleted from './RecentlyDeleted.svelte'
  import Icon from './Icon.svelte'
  import Symbol from './Symbol.svelte'

  let creating = $state(false)
  let draft = $state('')
  let pendingDelete = $state<KindInfo | null>(null)

  /**
   * The catalogues a shelf can be looked up in.
   *
   * Asked for once, when the panel appears, because the menu below is built
   * synchronously the instant somebody right-clicks and a submenu that is
   * empty the first time you open it is one people conclude is broken. It
   * costs nothing: the list is eight constants on the Rust side, the answer
   * is cached for the session, and nothing leaves the machine to get it.
   *
   * It is here rather than in a settings screen for the reason the colour
   * and the verbs are: a shelf is defined where it is seen. The default is
   * right for the seeded shelves, so this is for the second case -- a Games
   * shelf made before Steam was one of the answers, and every shelf somebody
   * invented for themselves.
   */
  let sources = $state<SourceInfo[]>([])
  void web.sources().then((all) => (sources = all))

  async function create() {
    const name = draft.trim()
    draft = ''
    creating = false
    if (name) await library.newShelf(name)
  }

  function deleteDetail(kind: KindInfo): string {
    const n = kind.items
    return n > 0
      ? `Its ${n} ${n === 1 ? 'item' : 'items'} go with it, along with everything you recorded about them. It goes to Recently deleted first, where it can be put back.`
      : 'It goes to Recently deleted first, where it can be put back.'
  }

  const stats = $derived(library.stats)
  /**
   * Shelves somebody has hidden.
   *
   * Listed, faintly, at the foot of the panel rather than left out. A `Kind`
   * has always carried a `visible` flag -- "unticking hides the shelf without
   * deleting it, exactly as unticking a calendar hides it without
   * unsubscribing" -- but nothing in the interface ever drew a tick to untick
   * or a row to find it again. The consequence, if a shelf ever went hidden
   * by any route at all, was the worst kind of missing: the items on it still
   * appear in Everything, still count in the tally at the bottom of this
   * panel, and still turn up in search, while the shelf itself is nowhere and
   * there is no way back. A hidden thing has to be findable.
   */
  const hidden = $derived(library.kinds.filter((k) => !k.visible))
  const counts = $derived(new Map(stats?.byKind.map((c) => [c.kindId, c]) ?? []))
  /**
   * Everything still ahead of you, across every shelf.
   *
   * Summed from the per-shelf counts rather than read off `stats.items`,
   * which is the *total*. One column of numbers has to mean one thing: the
   * shelves below say what is left on them, so the row above them cannot say
   * how many things have ever been on any of them. The total is in the
   * tooltip, exactly as it is for a shelf.
   */
  const openEverywhere = $derived(stats?.byKind.reduce((sum, c) => sum + c.open, 0) ?? 0)

  /**
   * What a right-click on a shelf offers.
   *
   * The gesture used to go straight to the delete confirmation, as the
   * journal and project rows once did. The deletion is still the last line
   * of this -- a shelf takes everything on it with it -- with the things
   * anybody does more than once a year above it.
   */
  function shelfMenu(kind: KindInfo): MenuItem[] {
    const open = library.shelf === kind.id && !library.favouritesOnly
    return tidyMenu([
      {
        label: `Open ${kind.name.toLowerCase()}`,
        icon: 'layers',
        disabled: open,
        run: () => {
          library.favouritesOnly = false
          void library.selectShelf(kind.id)
        },
      },
      {
        label: `Add ${article(kind.singular)} ${kind.singular.toLowerCase()}`,
        icon: 'plus',
        run: async () => {
          library.favouritesOnly = false
          await library.selectShelf(kind.id)
          library.focusCapture()
        },
      },
      SEP,
      {
        label: 'Colour',
        dot: kind.color,
        items: colourItems(kind.color, (color) => library.saveShelf({ ...shelfOnly(kind), color })),
      },
      sources.length > 0 && {
        label: 'Look things up on',
        icon: 'search' as const,
        hint: sourceLabel(kind.source),
        items: [
          ...sources.map((source) => ({
            label: source.label,
            checked: kind.source === source.id,
            run: () => library.saveShelf({ ...shelfOnly(kind), source: source.id }),
          })),
          SEP,
          // Contacts' setting, and anyone else's shelf whose titles should
          // stay on this machine.
          {
            label: 'Nowhere',
            checked: kind.source === NO_SOURCE,
            run: () => library.saveShelf({ ...shelfOnly(kind), source: NO_SOURCE }),
          },
        ],
      },
      {
        label: 'Show in this list',
        icon: kind.visible ? 'tick' : 'hidden',
        checked: kind.visible,
        hint: kind.visible ? undefined : `${kind.items} still on it`,
        run: () => library.saveShelf({ ...shelfOnly(kind), visible: !kind.visible }),
      },
      SEP,
      {
        label: `Delete the ${kind.name.toLowerCase()} shelf…`,
        icon: 'trash',
        danger: true,
        run: () => (pendingDelete = kind),
      },
    ])
  }

  /**
   * A shelf as the backend holds it: the record without the counts.
   *
   * `KindInfo` is a shelf plus how many items are on it, and those are
   * counted from the items rather than stored on the shelf -- so writing
   * them back would be handing the backend two of its own answers.
   */
  function shelfOnly(kind: KindInfo): Kind {
    const { items: _items, open: _open, ...shelf } = kind
    return shelf
  }

  /** The panel itself, where there is no shelf under the pointer. */
  /** Recently deleted shelves, items and logs, over the app. */
  let showDeleted = $state(false)

  function navMenu(): MenuItem[] {
    return tidyMenu([
      { label: 'New shelf', icon: 'plus', run: () => (creating = true) },
      SEP,
      {
        label: 'Everything',
        icon: 'layers',
        checked: library.shelf === null && !library.favouritesOnly,
        run: () => {
          library.favouritesOnly = false
          void library.selectShelf(null)
        },
      },
      {
        label: 'Favourites',
        icon: 'star',
        checked: library.favouritesOnly,
        run: () => {
          library.favouritesOnly = true
          void library.selectShelf(null)
        },
      },
      SEP,
      // Every shelf the vault has, ticked or not, so a hidden one can be
      // brought back from the panel it is missing from as well as from the
      // list of hidden ones at its foot.
      library.kinds.length > 0 && {
        label: 'Show these shelves',
        icon: 'layers',
        items: library.kinds.map((kind) => ({
          label: kind.name,
          dot: kind.color,
          checked: kind.visible,
          run: () => library.saveShelf({ ...shelfOnly(kind), visible: !kind.visible }),
        })),
      },
      SEP,
      { label: 'Recently deleted', icon: 'trash', run: () => (showDeleted = true) },
    ])
  }
</script>

<nav class="scroll side-nav" oncontextmenu={(e) => menu.show(e, navMenu())}>
  <button
    class="side-row"
    class:sel={library.shelf === null && !library.favouritesOnly}
    title="Everything — {stats?.items ?? 0} {stats?.items === 1 ? 'item' : 'items'}"
    onclick={() => {
      library.favouritesOnly = false
      void library.selectShelf(null)
    }}
  >
    <span class="side-icon"><Symbol name="layers" size={17} /></span>
    <span class="side-text">Everything</span>
    {#if openEverywhere > 0}<span class="side-count">{openEverywhere}</span>{/if}
  </button>

  <button
    class="side-row"
    class:sel={library.favouritesOnly}
    onclick={() => {
      library.favouritesOnly = true
      void library.selectShelf(null)
    }}
  >
    <span class="side-icon star"><Symbol name="star" size={16} /></span>
    <span class="side-text">Favourites</span>
  </button>

  <div class="side-head">
    <span class="eyebrow">Shelves</span>
    <button
      class="side-add"
      title="New shelf"
      aria-label="New shelf"
      onclick={() => (creating = true)}
    >
      <Icon name="plus" size={15} />
    </button>
  </div>

  {#each library.visibleKinds as kind (kind.id)}
    {@const count = counts.get(kind.id)}
    <button
      class="side-row"
      class:sel={library.shelf === kind.id && !library.favouritesOnly}
      onclick={() => {
        library.favouritesOnly = false
        void library.selectShelf(kind.id)
      }}
      oncontextmenu={(e) => menu.show(e, shelfMenu(kind))}
      title="{kind.name} — {kind.items} {kind.items === 1 ? 'item' : 'items'}"
    >
      <span class="side-icon">{kind.icon}</span>
      <span class="side-text">{kind.name}</span>
      <!-- What is still ahead of you, not the total: a shelf of four hundred
           read books is not four hundred things to do something about. The
           total is in the tooltip, where it belongs. -->
      {#if count && count.open > 0}
        <span class="side-count">{count.open}</span>
      {/if}
      <span class="side-dot" style:--dot={kind.color} aria-hidden="true"></span>
    </button>
  {/each}

  {#if creating}
    <input
      class="side-new"
      placeholder="Shelf name"
      bind:value={draft}
      use:focusOnMount
      onblur={create}
      onkeydown={(e) => {
        if (e.key === 'Enter') void create()
        if (e.key === 'Escape') {
          draft = ''
          creating = false
        }
      }}
    />
  {/if}

  {#if hidden.length > 0}
    <div class="side-head">
      <span class="eyebrow">Hidden</span>
    </div>
    {#each hidden as kind (kind.id)}
      <button
        class="side-row muted"
        title="{kind.name} — hidden, {kind.items} {kind.items === 1 ? 'item' : 'items'} still on it"
        onclick={() => library.saveShelf({ ...shelfOnly(kind), visible: true })}
        oncontextmenu={(e) => menu.show(e, shelfMenu(kind))}
      >
        <span class="side-icon">{kind.icon}</span>
        <span class="side-text">{kind.name}</span>
        {#if kind.items > 0}<span class="side-count">{kind.items}</span>{/if}
        <span class="reveal"><Icon name="hidden" size={13} /></span>
      </button>
    {/each}
  {/if}

  {#if stats && (stats.finishedThisYear > 0 || stats.active > 0)}
    <!-- The one number worth a permanent place. "Eleven this year" is what
         makes somebody open a reading list again in November. -->
    <div class="tally">
      {#if stats.active > 0}
        <div class="line"><b>{stats.active}</b> underway</div>
      {/if}
      {#if stats.finishedThisYear > 0}
        <div class="line"><b>{stats.finishedThisYear}</b> finished this year</div>
      {/if}
    </div>
  {/if}

  <button class="side-row quiet" onclick={() => (showDeleted = true)}>
    <span class="side-icon"><Icon name="trash" size={14} /></span>
    <span class="side-text">Recently deleted</span>
  </button>
</nav>

{#if showDeleted}
  <RecentlyDeleted sheet kinds={KINDS_BY_APP.library} onclose={() => (showDeleted = false)} />
{/if}

{#if pendingDelete}
  <ConfirmDialog
    title={'Delete the “' + pendingDelete.name + '” shelf?'}
    detail={deleteDetail(pendingDelete)}
    confirmLabel="Delete shelf"
    onconfirm={() => {
      const kind = pendingDelete
      pendingDelete = null
      if (kind) void library.deleteShelf(kind.id)
    }}
    oncancel={() => (pendingDelete = null)}
  />
{/if}

<style>
  .side-row.quiet .side-text {
    color: var(--fg-muted);
  }

  /* The rows, headings and counts are the shared sidebar's -- see app.css's
     "Sidebars". What is the library's own: the Favourites row's star, the
     hidden shelves at the foot and the tally under them. */

  /* A hidden shelf is still a shelf: legible, one click from coming back,
     and never mistaken for a live one. */
  .side-row.muted {
    opacity: 0.55;
  }

  .reveal {
    display: grid;
    flex: none;
    place-items: center;
    width: 14px;
    color: var(--fg-faint);
  }

  .star {
    color: var(--star);
  }

  /* Set in by the rows' own padding, so the lines start where the shelf
     names' icons do. */
  .tally {
    margin-top: var(--sp-6);
    padding: var(--sp-3) var(--sp-3) 0;
    border-top: 1px solid var(--border);
    display: flex;
    flex-direction: column;
    gap: 3px;
  }
  .line {
    font-size: var(--text-sm);
    color: var(--fg-subtle);
  }
  .line b {
    font-weight: 650;
    color: var(--fg-muted);
    font-variant-numeric: tabular-nums;
  }
</style>
