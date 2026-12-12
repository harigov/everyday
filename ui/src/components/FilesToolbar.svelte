<script lang="ts">
  // The bar over the Files list, and over Photos and Albums too: where this is
  // (the folder's path, with every step a way back), how it is sorted and laid
  // out, whether hidden files show, and the ways to add. When files are
  // selected a second row gives way to what can be done to them -- a different
  // set in the trash and under Missing, where what the files need is getting
  // back, not tagging.
  //
  // There is no search here: the bar at the top of the window searches Files
  // (`apps.ts`), and a second field over the list would be two boxes for one
  // thing.
  //
  // It also draws the two small questions the pane asks over itself, because
  // a menu, a key and a button all reach them: a name (a new folder, an
  // album, some tags) and a folder to move into. The pane's own menus raise
  // them through `filesUi` and this is where they appear.

  import { untrack } from 'svelte'
  import { api, mobileShell } from '../lib/api'
  import { isReadable } from '../lib/documents'
  import { formatSize } from '../lib/files'
  import { files, type FilesView } from '../lib/files.svelte'
  import {
    acceptDrag,
    clearAll,
    crumbsOf,
    dropInto,
    filesUi,
    menuUnder,
    newAlbumAsk,
    parseWords,
  } from '../lib/files-ui.svelte'
  import { focusOnMount, trapFocus } from '../lib/focus'
  import { plural } from '../lib/format'
  import { SEP, tidyMenu, type MenuItem } from '../lib/menu'
  import { closesOnBack, details, phone } from '../lib/phone.svelte'
  import { inTopBar } from '../lib/topbar.svelte'
  import { stackSize } from '../lib/photos'
  import type { FileSort, FolderInfo } from '../lib/types'
  import Icon from './Icon.svelte'

  /** The pane's own width, not the window's: the details rail narrows the
   *  pane, so a media query would still leave the selection bar cramped. */
  let room = $state(1200)
  /** Below this the bar keeps to icons and the less-asked actions fold into More. */
  const ROOM_FOR_LABELS = 900
  const tight = $derived(!phone.on && room < ROOM_FOR_LABELS)

  const view = $derived(files.view)
  const browsing = $derived(view === 'browse')

  const TITLES: Record<FilesView, string> = {
    browse: 'Files',
    recent: 'Recent',
    photos: 'Photos',
    albums: 'Albums',
    favourites: 'Favourites',
    encrypted: 'Encrypted',
    unused: 'Unused',
    missing: 'Missing',
    trash: 'Trash',
  }

  // ── Where this is ──────────────────────────────────────────────────

  const trail = $derived(crumbsOf(files.dir))
  /** The last few steps; a deep path keeps its end and a way to the rest. */
  const shownTrail = $derived(trail.slice(-3))
  const hiddenAbove = $derived(trail.length > shownTrail.length ? trail[trail.length - 4] : null)
  /** An album is open: it heads itself, with its name to rename in place, so
   *  this bar says nothing over it. */
  const inAlbum = $derived(view === 'albums' && files.album !== null)
  const title = $derived(
    browsing ? (trail.length > 0 ? trail[trail.length - 1]!.name : TITLES.browse) : TITLES[view],
  )

  const sub = $derived.by(() => {
    if (browsing) {
      const folders = files.listing?.folders.length ?? 0
      const n = files.visibleFiles.length
      // A folder of folders only: "0 files" says nothing the cards don't.
      return [
        folders > 0 ? plural(folders, 'folder') : '',
        n > 0 || folders === 0 ? plural(n, 'file') : '',
      ]
        .filter(Boolean)
        .join(' · ')
    }
    const total = files.page?.total
    const count = total === undefined ? '' : plural(total, 'file')
    const days = files.settings?.trashDays ?? 0
    switch (view) {
      case 'photos':
        return total === undefined ? '' : plural(total, 'photo')
      case 'albums':
        return files.albums.length > 0 ? plural(files.albums.length, 'album') : ''
      case 'trash':
        return [count, days > 0 ? `emptied after ${plural(days, 'day')}` : '']
          .filter(Boolean)
          .join(' · ')
      case 'missing':
        return [count, 'gone from the folder; what you added is kept'].filter(Boolean).join(' · ')
      case 'unused':
        return [count, 'in no entry, note or message'].filter(Boolean).join(' · ')
      default:
        return count
    }
  })

  /** The crumb a drag is over. */
  let over = $state<string | null>(null)

  // ── Sort, layout, adding ───────────────────────────────────────────

  const SORTS: { id: FileSort; label: string }[] = [
    { id: 'when', label: 'Date' },
    { id: 'added', label: 'Added' },
    { id: 'name', label: 'Name' },
    { id: 'size', label: 'Size' },
  ]

  const order = $derived.by(() => {
    const down = files.descending
    switch (files.sort) {
      case 'name':
        return down ? 'Z to A' : 'A to Z'
      case 'size':
        return down ? 'Largest first' : 'Smallest first'
      default:
        return down ? 'Newest first' : 'Oldest first'
    }
  })

  /** Recent, Photos and Albums keep their own order, and only the lists are
   *  laid out as a choice of grid or rows. */
  const ordered = $derived(view !== 'recent' && view !== 'photos' && view !== 'albums')
  const laidOut = $derived(view !== 'photos' && view !== 'albums')
  const canAdd = $derived(view !== 'trash' && view !== 'missing' && view !== 'albums')

  /** Where the way back goes on a phone: the folder above this one. */
  const parentName = $derived(trail.length > 1 ? trail[trail.length - 2]!.name : TITLES.browse)

  /** The sort, and the way round, as rows of a menu: a phone's sort button. */
  const sortItems = (): MenuItem[] => [
    ...SORTS.map((s): MenuItem => ({
      label: s.label,
      checked: files.sort === s.id,
      run: () => files.setSort(s.id, files.descending),
    })),
    SEP,
    {
      label: order,
      icon: 'refresh',
      hint: 'Reverse',
      run: () => files.setSort(files.sort, !files.descending),
    },
  ]

  function newFolder() {
    filesUi.askName({
      title: 'New folder',
      label: 'Name',
      confirm: 'Create',
      run: (name) => files.createFolder(name.trim()),
    })
  }

  // ── What is selected ───────────────────────────────────────────────

  const ids = $derived(files.selection)
  const chosen = $derived(files.selectedFiles)
  const bytes = $derived(chosen.reduce((sum, f) => sum + f.size, 0))
  const allFavourite = $derived(chosen.length > 0 && chosen.every((f) => f.favourite))
  const allSealed = $derived(chosen.length > 0 && chosen.every((f) => f.storage.kind === 'sealed'))
  const one = $derived(ids.length === 1 ? chosen[0] : undefined)
  /** The one file is a document the reader can open, and is there to open. */
  const readable = $derived(one !== undefined && isReadable(one))

  function rateMenu(e: MouseEvent) {
    const rated = one?.rating ?? 0
    menuUnder(e.currentTarget as HTMLElement, [
      ...[1, 2, 3, 4, 5].map((n): MenuItem => ({
        label: n === 1 ? '1 star' : `${n} stars`,
        checked: rated === n,
        run: () => files.setRating(ids, n),
      })),
      SEP,
      { label: 'No rating', run: () => files.setRating(ids, 0) },
    ])
  }

  function tag() {
    filesUi.askName({
      title: ids.length > 1 ? `Tag ${ids.length} files` : 'Tag this file',
      label: 'Tags, separated by commas',
      confirm: 'Add',
      run: (text) => files.update(ids, { addTags: parseWords(text) }),
    })
  }

  async function albumMenu(e: MouseEvent) {
    const button = e.currentTarget as HTMLElement
    await filesUi.ensureAlbums()
    menuUnder(
      button,
      tidyMenu([
        ...files.albums.map((a): MenuItem => ({
          label: a.album.name,
          run: () => files.addToAlbum(a.album.id, ids),
        })),
        files.albums.length > 0 && SEP,
        { label: 'New album…', run: () => filesUi.askName(newAlbumAsk(ids)) },
      ]),
    )
  }

  function moreMenu(e: MouseEvent) {
    menuUnder(e.currentTarget as HTMLElement, moreItems())
  }

  // A phone's selection has no Album button: its menu holds the albums.
  $effect(() => {
    if (phone.on && ids.length > 0) void filesUi.ensureAlbums()
  })

  /** What only a picture can be: left out of the timeline, stacked, and in an
   *  open album its cover or taken out of it. A phone has these here; a
   *  desktop has them in `PhotosBar`. */
  function pictureItems(): MenuItem[] {
    const allHidden = chosen.length > 0 && chosen.every((f) => f.hidden)
    const stacked = chosen.some((f) => f.stack || stackSize(f, files.page?.stackCounts) > 0)
    const album =
      view === 'albums' && files.album !== null
        ? (files.albums.find((v) => v.album.id === files.album)?.album ?? null)
        : null
    return tidyMenu([
      {
        label: allHidden ? 'Show in the timeline again' : 'Leave out of the timeline',
        icon: 'hidden',
        run: () => void files.update(ids, { hidden: !allHidden }),
      },
      ids.length > 1 && {
        label: 'Stack under the first',
        icon: 'layers',
        run: () => void files.stack(ids[0]!, ids.slice(1)),
      },
      stacked && { label: 'Unstack', icon: 'layers', run: () => void files.unstack(ids) },
      album && {
        label: 'Set as the album’s cover',
        icon: 'pin',
        disabled: ids.length !== 1,
        run: () => void files.setAlbumCover(album, ids[0]!),
      },
      album && {
        label: 'Remove from this album',
        icon: 'minus',
        run: () => void files.removeFromAlbum(album.id, ids),
      },
      SEP,
    ])
  }

  function moreItems(): MenuItem[] {
    // A phone's bar has room for the few that are asked for most; the rest
    // are here. A narrow desktop pane folds Rate, Tag and Export in too, but
    // keeps its Album button.
    const folded = phone.on || tight
    return tidyMenu([
      ...(phone.on && (view === 'photos' || view === 'albums') ? pictureItems() : []),
      folded && {
        label: 'Rate',
        icon: 'star',
        items: [
          ...[1, 2, 3, 4, 5].map((n): MenuItem => ({
            label: n === 1 ? '1 star' : `${n} stars`,
            checked: (one?.rating ?? 0) === n,
            run: () => files.setRating(ids, n),
          })),
          SEP,
          { label: 'No rating', run: () => files.setRating(ids, 0) },
        ],
      },
      folded && { label: 'Tag…', icon: 'tag', run: tag },
      phone.on && {
        label: 'Add to album',
        icon: 'image',
        items: tidyMenu([
          ...files.albums.map((a): MenuItem => ({
            label: a.album.name,
            run: () => files.addToAlbum(a.album.id, ids),
          })),
          files.albums.length > 0 && SEP,
          { label: 'New album…', run: () => filesUi.askName(newAlbumAsk(ids)) },
        ]),
      },
      folded &&
        !mobileShell && {
          label: 'Export…',
          icon: 'download',
          run: () => void files.exportFiles(ids),
        },
      folded && SEP,
      one && { label: 'Open', icon: 'eye', run: () => files.open(one.id) },
      // A document is also read, in the reader with its contents beside it.
      // For a PDF or an EPUB "Open" goes there too, and this is the same.
      one && readable && { label: 'Read', icon: 'book', run: () => files.read(one.id) },
      one &&
        files.canPickNatively && {
          label: 'Open in another program',
          icon: 'share',
          run: () => files.openExternally(one.id),
        },
      one &&
        files.canPickNatively &&
        one.storage.kind === 'plain' && {
          label: 'Show in folder',
          icon: 'folder',
          run: () => files.reveal(one.id),
        },
      SEP,
      !files.sealsEverything && {
        label: allSealed ? 'Store as a plain file' : 'Encrypt',
        icon: 'lock',
        run: async () => {
          for (const f of chosen) await files.setEncrypted(f.id, !allSealed)
        },
      },
    ])
  }

  // ── A phone's top bar ──────────────────────────────────────────────
  //
  // The title row, with its way up, and the bar of what a selection can be
  // given were two bands over the list. On a phone they are the top bar's:
  // the folder and what is in it, Add, and the sort and layout; and once
  // something is selected, the selection's own count and buttons.

  inTopBar(() => {
    if (ids.length > 0) {
      return {
        title: `${ids.length} selected`,
        detail: bytes > 0 ? formatSize(bytes) : undefined,
        back: { label: title, run: clearAll },
        actions:
          view === 'trash'
            ? [
                {
                  id: 'restore',
                  label: 'Restore',
                  icon: 'refresh',
                  run: () => void files.restore(ids),
                },
                {
                  id: 'delete-forever',
                  label: 'Delete forever…',
                  icon: 'trash',
                  danger: true,
                  run: () => files.deleteForever(ids),
                },
              ]
            : view === 'missing'
              ? [
                  ids.length === 1 && {
                    id: 'restore-backup',
                    label: 'Restore from backup',
                    icon: 'archive',
                    run: () => void files.restoreFromBackup(ids[0]!),
                  },
                  {
                    id: 'forget',
                    label: 'Forget…',
                    icon: 'trash',
                    danger: true,
                    run: () => files.forgetMissing(ids),
                  },
                ]
              : [
                  {
                    id: 'favourite',
                    label: allFavourite ? 'Unfavourite' : 'Favourite',
                    icon: 'star',
                    on: allFavourite,
                    run: () => void files.update(ids, { favourite: !allFavourite }),
                  },
                  {
                    id: 'move',
                    label: 'Move',
                    icon: 'folder',
                    run: () => filesUi.pickFolder([...ids]),
                  },
                  ids.length === 1 && {
                    id: 'details',
                    label: 'Details',
                    icon: 'info',
                    run: showDetails,
                  },
                  {
                    id: 'trash',
                    label: 'Trash',
                    icon: 'trash',
                    danger: true,
                    run: () => void files.trash(ids),
                  },
                ],
        more: view === 'trash' || view === 'missing' ? undefined : moreItems,
      }
    }
    // An open album heads itself, in `AlbumsView`.
    if (inAlbum) return null
    return {
      title,
      detail: sub || undefined,
      back: browsing && trail.length > 0 ? { label: parentName, run: () => files.up() } : undefined,
      // A folder is a list, however deep.
      search: true,
      actions: [
        view === 'trash' &&
          (files.status?.usage.trashedFiles ?? 0) > 0 && {
            id: 'empty-trash',
            label: 'Empty trash…',
            icon: 'trash',
            danger: true,
            run: () => files.emptyTrash(),
          },
        canAdd && {
          id: 'add',
          label: 'Add files',
          icon: 'upload',
          primary: true,
          run: () => files.create(),
        },
        ordered && { id: 'sort', label: 'Sort by', icon: 'sort', menu: sortItems },
        laidOut && {
          id: 'layout',
          label: files.layout === 'grid' ? 'Show as a list' : 'Show as a grid',
          icon: files.layout === 'grid' ? 'list' : 'grid',
          run: () => files.setLayout(files.layout === 'grid' ? 'list' : 'grid'),
        },
      ],
      more: () =>
        tidyMenu([
          {
            label: 'Show hidden files',
            icon: files.showHidden ? 'eye' : 'hidden',
            checked: files.showHidden,
            run: () => files.setShowHidden(!files.showHidden),
          },
          browsing && { label: 'New folder', icon: 'plus', run: newFolder },
        ]),
    }
  })

  // ── Questions ──────────────────────────────────────────────────────

  let nameText = $state('')
  $effect(() => {
    const ask = filesUi.name
    if (ask) nameText = ask.initial ?? ''
  })

  function submitName(e: SubmitEvent) {
    e.preventDefault()
    const ask = filesUi.name
    const text = nameText.trim()
    if (!ask || !text) return
    filesUi.name = null
    void Promise.resolve(ask.run(text))
  }

  /** The folder being looked into, and what is in it. */
  let into = $state('')
  let inside = $state<FolderInfo[]>([])
  let reading = $state(false)
  let readError = $state<string | null>(null)

  $effect(() => {
    if (filesUi.moving === null) return
    // Opened on the folder the pane is showing.
    into = untrack(() => (files.view === 'browse' ? files.dir : ''))
  })

  $effect(() => {
    const dir = into
    if (filesUi.moving === null) return
    let gone = false
    reading = true
    readError = null
    void api
      .listFolder(dir)
      .then((listing) => {
        if (!gone) inside = listing.folders
      })
      .catch((e: unknown) => {
        if (!gone) {
          inside = []
          readError = e instanceof Error ? e.message : String(e)
        }
      })
      .finally(() => {
        if (!gone) reading = false
      })
    return () => {
      gone = true
    }
  })

  const intoTrail = $derived(crumbsOf(into))

  function moveHere() {
    const moving = filesUi.moving
    filesUi.moving = null
    if (moving && moving.length > 0) void files.moveFiles(moving, into)
  }

  function closeQuestions() {
    if (filesUi.name) filesUi.name = null
    else if (filesUi.moving) filesUi.moving = null
  }

  // On a phone, back puts a question away.
  closesOnBack(
    () => filesUi.name !== null,
    () => (filesUi.name = null),
  )
  closesOnBack(
    () => filesUi.moving !== null,
    () => (filesUi.moving = null),
  )

  /** The selection's details, as a page over the list. */
  function showDetails() {
    details.open('files')
  }
</script>

<svelte:window
  onkeydown={(e: KeyboardEvent) => {
    if (e.key === 'Escape' && (filesUi.name || filesUi.moving)) {
      e.preventDefault()
      closeQuestions()
    }
  }}
/>

<!-- A phone has these in its top bar: `inTopBar`, above. -->
<header class="top desktop-only" bind:clientWidth={room}>
  <div class="pane-titles">
    {#if browsing}
      <nav class="crumbs" aria-label="Folder">
        {#if trail.length > 0}
          <button
            class="crumb"
            class:drop={over === ''}
            onclick={() => files.openFolder('')}
            ondragover={(e) => {
              if (acceptDrag(e)) over = ''
            }}
            ondragleave={() => (over = null)}
            ondrop={(e) => {
              over = null
              dropInto(e, '')
            }}>{TITLES.browse}</button
          >
          <span class="crumb-sep" aria-hidden="true"><Icon name="chevron" size={12} /></span>
        {/if}
        {#if hiddenAbove}
          <button class="crumb" onclick={() => files.openFolder(hiddenAbove.path)}>…</button>
          <span class="crumb-sep" aria-hidden="true"><Icon name="chevron" size={12} /></span>
        {/if}
        {#each shownTrail.slice(0, -1) as c (c.path)}
          <button
            class="crumb"
            class:drop={over === c.path}
            onclick={() => files.openFolder(c.path)}
            ondragover={(e) => {
              if (acceptDrag(e)) over = c.path
            }}
            ondragleave={() => (over = null)}
            ondrop={(e) => {
              over = null
              dropInto(e, c.path)
            }}>{c.name}</button
          >
          <span class="crumb-sep" aria-hidden="true"><Icon name="chevron" size={12} /></span>
        {/each}
        <h1 class="pane-title">{title}</h1>
      </nav>
    {:else if !inAlbum}
      <h1 class="pane-title">{title}</h1>
    {/if}
    {#if sub && !inAlbum}<span class="pane-sub">{sub}</span>{/if}
  </div>

  <div class="tools">
    {#if ordered}
      <select
        class="sort desktop-only"
        aria-label="Sort by"
        value={files.sort}
        onchange={(e) => files.setSort(e.currentTarget.value as FileSort, files.descending)}
      >
        {#each SORTS as s (s.id)}
          <option value={s.id}>{s.label}</option>
        {/each}
      </select>
      <button
        class="order desktop-only"
        title="Reverse the order"
        aria-label="{order}. Reverse the order"
        onclick={() => files.setSort(files.sort, !files.descending)}
      >
        {#if !tight}<span>{order}</span>{/if}
        <span class="arrow" class:down={files.descending}><Icon name="chevron" size={14} /></span>
      </button>
    {/if}

    {#if laidOut}
      <div class="layout desktop-only" role="group" aria-label="Layout">
        <button
          class:on={files.layout === 'grid'}
          aria-pressed={files.layout === 'grid'}
          title="Grid"
          aria-label="Grid"
          onclick={() => files.setLayout('grid')}
        >
          <Icon name="grid" size={15} />
        </button>
        <button
          class:on={files.layout === 'list'}
          aria-pressed={files.layout === 'list'}
          title="List"
          aria-label="List"
          onclick={() => files.setLayout('list')}
        >
          <Icon name="list" size={15} />
        </button>
      </div>
    {/if}

    <button
      class="round desktop-only"
      class:on={files.showHidden}
      aria-pressed={files.showHidden}
      title={files.showHidden ? 'Hide the files marked hidden' : 'Show the files marked hidden'}
      aria-label="Show hidden files"
      onclick={() => files.setShowHidden(!files.showHidden)}
    >
      <Icon name={files.showHidden ? 'eye' : 'hidden'} size={15} />
    </button>

    {#if browsing}
      {#if tight}
        <button
          class="round desktop-only"
          title="New folder"
          aria-label="New folder"
          onclick={newFolder}
        >
          <Icon name="plus" size={15} />
        </button>
      {:else}
        <button class="btn desktop-only" onclick={newFolder}>
          <Icon name="plus" size={14} /> New folder
        </button>
      {/if}
    {/if}
    {#if view === 'trash' && (files.status?.usage.trashedFiles ?? 0) > 0}
      <button class="btn btn-outline btn-ghost-danger" onclick={() => files.emptyTrash()}>
        Empty trash…
      </button>
    {/if}
    {#if canAdd}
      <!-- The store picks the way: the system picker on the vault's own
           machine, an input anywhere else, into the folder on screen. -->
      <button class="btn btn-primary" onclick={() => files.create()}>
        <Icon name="upload" size={15} />
        {tight ? 'Add' : 'Add files'}
      </button>
    {/if}
  </div>
</header>

{#if ids.length > 0}
  <div class="selbar desktop-only" role="toolbar" aria-label="Selected files">
    <span class="count">
      {plural(ids.length, 'file')} selected{bytes > 0 ? ` · ${formatSize(bytes)}` : ''}
    </span>
    <button class="clear" onclick={clearAll}>Clear</button>
    <span class="grow"></span>

    {#if view === 'trash'}
      <button class="btn btn-sm" onclick={() => void files.restore(ids)}>
        <Icon name="refresh" size={14} /> Restore
      </button>
      <button class="btn btn-sm btn-ghost-danger" onclick={() => files.deleteForever(ids)}>
        <Icon name="trash" size={14} /> Delete forever…
      </button>
    {:else if view === 'missing'}
      {#if ids.length === 1}
        <button class="btn btn-sm" onclick={() => void files.restoreFromBackup(ids[0]!)}>
          <Icon name="archive" size={14} /> Restore from backup
        </button>
      {/if}
      <button class="btn btn-sm btn-ghost-danger" onclick={() => files.forgetMissing(ids)}>
        <Icon name="trash" size={14} /> Forget…
      </button>
    {:else}
      <button
        class="btn btn-sm"
        class:icon={tight}
        aria-pressed={allFavourite}
        aria-label={allFavourite ? 'Unfavourite' : 'Favourite'}
        title={allFavourite ? 'Unfavourite' : 'Favourite'}
        onclick={() => void files.update(ids, { favourite: !allFavourite })}
      >
        <Icon name="star" size={14} filled={allFavourite} />
        {#if !tight}{allFavourite ? 'Unfavourite' : 'Favourite'}{/if}
      </button>
      {#if !tight}
        <button class="btn btn-sm" onclick={rateMenu}><Icon name="star" size={14} /> Rate</button>
        <button class="btn btn-sm" onclick={tag}><Icon name="tag" size={14} /> Tag</button>
      {/if}
      <button
        class="btn btn-sm"
        class:icon={tight}
        aria-label="Album"
        title="Add to album"
        onclick={(e) => void albumMenu(e)}
      >
        <Icon name="book" size={14} />
        {#if !tight}Album{/if}
      </button>
      <button
        class="btn btn-sm"
        class:icon={tight}
        aria-label="Move"
        title="Move"
        onclick={() => filesUi.pickFolder([...ids])}
      >
        <Icon name="folder" size={14} />
        {#if !tight}Move{/if}
      </button>
      {#if !mobileShell && !tight}
        <button class="btn btn-sm" onclick={() => void files.exportFiles(ids)}>
          <Icon name="download" size={14} /> Export
        </button>
      {/if}
      <button class="btn btn-sm icon" aria-label="More" title="More" onclick={moreMenu}>
        <Icon name="more" size={14} />
      </button>
      <button
        class="btn btn-sm btn-ghost-danger"
        class:icon={tight}
        aria-label="Trash"
        title="Trash"
        onclick={() => void files.trash(ids)}
      >
        <Icon name="trash" size={14} />
        {#if !tight}Trash{/if}
      </button>
    {/if}
  </div>
{/if}

{#if filesUi.name}
  {@const ask = filesUi.name}
  <!-- svelte-ignore a11y_no_static_element_interactions, a11y_click_events_have_key_events -->
  <div class="scrim" onclick={() => (filesUi.name = null)}></div>
  <div class="sheet" role="dialog" aria-modal="true" aria-label={ask.title} use:trapFocus>
    <form onsubmit={submitName}>
      <h2>{ask.title}</h2>
      <label class="field-label asked" for="files-name">{ask.label}</label>
      <input
        id="files-name"
        class="field"
        bind:value={nameText}
        placeholder={ask.placeholder ?? ''}
        autocomplete="off"
        spellcheck="false"
        use:focusOnMount
      />
      <div class="sheet-row">
        <span class="spacer"></span>
        <button type="button" class="btn" onclick={() => (filesUi.name = null)}>Cancel</button>
        <button type="submit" class="btn btn-primary" disabled={nameText.trim() === ''}>
          {ask.confirm}
        </button>
      </div>
    </form>
  </div>
{/if}

{#if filesUi.moving}
  <!-- svelte-ignore a11y_no_static_element_interactions, a11y_click_events_have_key_events -->
  <div class="scrim" onclick={() => (filesUi.moving = null)}></div>
  <div class="sheet" role="dialog" aria-modal="true" aria-label="Move to a folder" use:trapFocus>
    <h2>Move {plural(filesUi.moving.length, 'file')} to</h2>
    <nav class="where" aria-label="Folder to move into">
      <button class="crumb" onclick={() => (into = '')} disabled={into === ''}>Files</button>
      {#each intoTrail as c (c.path)}
        <span class="crumb-sep" aria-hidden="true"><Icon name="chevron" size={12} /></span>
        <button class="crumb" disabled={c.path === into} onclick={() => (into = c.path)}>
          {c.name}
        </button>
      {/each}
    </nav>
    <ul class="folders scroll">
      {#each inside as f (f.path)}
        <li>
          <button class="side-row" onclick={() => (into = f.path)}>
            <span class="side-icon"><Icon name="folder" size={15} /></span>
            <span class="side-text">{f.name}</span>
            <span class="side-count"><Icon name="chevron" size={12} /></span>
          </button>
        </li>
      {/each}
      {#if readError}
        <li class="error">{readError}</li>
      {:else if !reading && inside.length === 0}
        <li class="none">No folders in here.</li>
      {/if}
    </ul>
    <div class="sheet-row">
      <span class="spacer"></span>
      <button class="btn" onclick={() => (filesUi.moving = null)}>Cancel</button>
      <button class="btn btn-primary" use:focusOnMount onclick={moveHere}>Move here</button>
    </div>
  </div>
{/if}

<style>
  .top {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--sp-3);
    height: var(--header-h);
    padding: 0 var(--sp-4) 0 var(--sp-6);
    flex: none;
  }
  .tools {
    flex: none;
    display: flex;
    align-items: center;
    gap: var(--sp-2);
  }

  /* The path: every step but the last is a way back, the last is the heading. */
  .crumbs {
    display: flex;
    align-items: baseline;
    gap: 2px;
    min-width: 0;
    overflow: hidden;
    white-space: nowrap;
  }
  /* The folder you are in is the last to give up its name: the steps above it
     shrink first, the heading keeps at least ten characters. */
  .crumbs .pane-title {
    flex: 0 1 auto;
    min-width: 10ch;
  }
  .crumb {
    flex: 0 1 auto;
    min-width: 2.2em;
    max-width: 14em;
    overflow: hidden;
    text-overflow: ellipsis;
    padding: 0 var(--sp-1);
    border-radius: var(--radius-sm);
    font-size: var(--text-lg);
    font-weight: 560;
    letter-spacing: -0.015em;
    line-height: var(--leading-tight);
    color: var(--fg-subtle);
  }
  .crumb:hover:not(:disabled) {
    background: var(--bg-hover);
    color: var(--fg);
  }
  .crumb.drop {
    background: var(--bg-selected);
    color: var(--accent);
    outline: 2px solid var(--accent);
    outline-offset: -2px;
  }
  .crumb-sep {
    flex: none;
    align-self: center;
    display: flex;
    color: var(--fg-faint);
  }

  .sort {
    height: 32px;
    padding: 0 var(--sp-2);
    border: 0;
    border-radius: var(--radius-pill);
    background: var(--bg-sunken);
    color: var(--fg-muted);
    font: inherit;
    font-size: var(--text-sm);
    font-weight: 550;
  }
  .round {
    display: grid;
    place-items: center;
    flex: none;
    width: 32px;
    height: 32px;
    border-radius: 50%;
    color: var(--fg-muted);
    transition:
      background var(--fast) var(--ease),
      color var(--fast) var(--ease);
  }
  .round:hover {
    background: var(--bg-hover);
    color: var(--fg);
  }
  .round.on {
    background: var(--bg-selected);
    color: var(--accent);
  }
  /* The order is said in words beside its arrow, so it is not mistaken for a
     second menu. */
  .order {
    display: inline-flex;
    align-items: center;
    gap: var(--sp-1);
    height: 32px;
    padding: 0 var(--sp-2);
    border-radius: var(--radius-pill);
    color: var(--fg-muted);
    font-size: var(--text-sm);
    font-weight: 550;
    transition:
      background var(--fast) var(--ease),
      color var(--fast) var(--ease);
  }
  .order:hover {
    background: var(--bg-hover);
    color: var(--fg);
  }
  .arrow {
    display: grid;
    place-items: center;
    rotate: -90deg;
  }
  .arrow.down {
    rotate: 90deg;
  }

  /* Grid and list in the chips' rounded track, as Money's month is. */
  .layout {
    display: flex;
    gap: 2px;
    padding: 2px;
    border-radius: var(--radius-pill);
    background: var(--bg-sunken);
  }
  .layout button {
    display: grid;
    place-items: center;
    width: 28px;
    height: 28px;
    border-radius: 50%;
    color: var(--fg-subtle);
  }
  .layout button:hover {
    color: var(--fg);
  }
  .layout button.on {
    background: var(--bg-raised);
    color: var(--accent);
  }

  .selbar {
    display: flex;
    align-items: center;
    gap: var(--sp-2);
    flex: none;
    margin: 0 var(--sp-4) var(--sp-2) var(--sp-6);
    padding: var(--sp-1) var(--sp-2) var(--sp-1) var(--sp-3);
    border-radius: var(--radius-lg);
    background: var(--bg-selected);
  }
  .count {
    white-space: nowrap;
    font-size: var(--text-sm);
    font-weight: 600;
    color: var(--accent);
    font-variant-numeric: tabular-nums;
  }
  .selbar :global(.btn.icon) {
    padding-inline: var(--sp-2);
  }
  .clear {
    font-size: var(--text-sm);
    color: var(--fg-subtle);
  }
  .clear:hover {
    color: var(--fg);
    text-decoration: underline;
  }
  .grow {
    flex: 1;
  }

  /* The sheets. */
  .sheet h2 {
    font-size: var(--text-md);
    font-weight: 620;
    letter-spacing: -0.008em;
    margin-bottom: var(--sp-3);
  }
  .asked {
    margin-bottom: var(--sp-2);
  }
  .where {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 2px;
    margin-bottom: var(--sp-2);
  }
  .where .crumb {
    font-size: var(--text-sm);
    font-weight: 600;
    color: var(--fg-muted);
  }
  .where .crumb:disabled {
    color: var(--fg);
  }
  .folders {
    list-style: none;
    margin: 0;
    padding: 0;
    height: 14rem;
    border: 1px solid var(--border);
    border-radius: var(--radius);
    overflow-y: auto;
  }
  .none,
  .error {
    margin: var(--sp-3);
    font-size: var(--text-sm);
    color: var(--fg-subtle);
  }
  .error {
    color: var(--danger);
  }

  /* ── A phone ──────────────────────────────────────────────────────────── */

  :global([data-phone]) .where .crumb {
    min-height: 36px;
    padding: 0 var(--sp-2);
  }
</style>
