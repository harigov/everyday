// The library app on a phone: the shelf as covers and as a list, the shelves
// in the drawer, an item opened over the grid (its notes, history, cover
// search, delete) and back out of each layer, adding a thing, and the empty
// states. See ../scenarios.mjs.
//
// The mock's shelves: Books (Dune, Pnin, ...), Movies, Games, Albums,
// Restaurants, Recipes, Drinks, Articles, People. "Pnin" is a book being
// read; "Dune" is finished and rated.
//
// A screen only a phone has -- the drawer -- is skipped in a `--desktop` run
// (see `check.mjs`): the desktop is compared screen for screen, and a
// scenario that cannot reach the screen shows the app's home instead.

import { back, barAction, barView, menuRow, press, openSearch } from '../helpers.mjs'

const desktop = () => globalThis.PHONE_CHECK_DESKTOP === true

const openDrawer = async ({ page, settle }) => {
  await press(page.getByRole('button', { name: 'Show the sidebar' }))
  await settle()
}

/** A shelf, chosen in the drawer on a phone and in the sidebar on a desktop. */
const chooseShelf = (name) => async (ctx) => {
  if (!desktop()) await openDrawer(ctx)
  await press(ctx.page.locator('.side-row', { hasText: name }).first())
  await ctx.settle()
}

/** The shelf as covers: the view last used is kept in the browser, so this
 *  only presses the phone's one button when the list is what is showing. */
const showGrid = async ({ page, settle }) => {
  if (desktop()) await press(page.getByRole('button', { name: 'Covers', exact: true }))
  else if ((await page.locator('.library .rows').count()) > 0)
    await barAction(page, 'view', 'Show as covers')
  await settle()
}

const openCard = (title) => async (ctx) => {
  await showGrid(ctx)
  await press(ctx.page.getByRole('button', { name: title, exact: true }).first())
  await ctx.settle(500)
}

const scrollDetailToEnd = async ({ page, settle }) => {
  await page.evaluate(() => {
    for (const el of document.querySelectorAll('.detail .scroll')) el.scrollTop = el.scrollHeight
  })
  await settle()
}

const showList = async ({ page, settle }) => {
  if (desktop()) await press(page.getByRole('button', { name: 'List', exact: true }))
  else if ((await page.locator('.library .rows').count()) === 0)
    await barAction(page, 'view', 'Show as a list')
  await settle()
}

/** The filter menu's row (the chips and the star on a desktop). */
const filterRow = async ({ page }, row, onDesktop) => {
  await barAction(page, 'filter', 'Filter', onDesktop)
  if (!desktop()) await menuRow(page, row)
}

/** What the library remembers (the shelf, the order) outlives a scenario, so
 *  each starts by putting both back. */
const restore = async ({ page }) => {
  await page.evaluate(async () => {
    const { library } = await import('/src/lib/library.svelte.ts')
    library.setSort('addedDesc')
    await library.selectShelf(null)
  })
}

const addAction = (page, onDesktop) => barAction(page, 'add', 'Add a book', onDesktop)

const quick = (run) => async (ctx) => {
  // A scenario that cannot find its control fails in seconds, not half a minute.
  ctx.page.setDefaultTimeout(8000)
  await restore(ctx)
  await run?.(ctx)
}

const scenarios = [
  { name: 'home' },
  {
    name: 'home-end',
    run: async ({ page, settle }) => {
      await page.evaluate(() => {
        for (const el of document.querySelectorAll('.library .scroll'))
          el.scrollTop = el.scrollHeight
      })
      await settle()
    },
  },
  { name: 'list', run: showList },

  // What the top bar holds: the shelves, and what narrows or orders them.
  {
    name: 'views',
    run: async (ctx) => {
      if (desktop()) return
      await press(ctx.page.locator('header.strip .names-button'))
      await ctx.settle()
    },
  },
  {
    name: 'filter-menu',
    run: async (ctx) => {
      await barAction(ctx.page, 'filter', 'Filter')
      await ctx.settle()
    },
  },
  {
    name: 'sort-menu',
    run: async (ctx) => {
      if (desktop()) return
      await barAction(ctx.page, 'sort', 'Sort by')
      await ctx.settle()
    },
  },
  {
    name: 'sort-title',
    run: async (ctx) => {
      await barAction(ctx.page, 'sort', 'Sort by', () =>
        ctx.page.getByLabel('Sort', { exact: true }).selectOption('titleAsc'),
      )
      if (!desktop()) await menuRow(ctx.page, 'Title')
      await ctx.settle()
    },
  },
  {
    name: 'shelf-from-views',
    run: async (ctx) => {
      await barView(ctx.page, 'Movies', () =>
        press(ctx.page.locator('.side-row', { hasText: 'Movies' }).first()),
      )
      await ctx.settle()
    },
  },
  { name: 'shelf', run: chooseShelf('Books') },
  {
    name: 'shelf-list',
    run: async (ctx) => {
      await chooseShelf('Books')(ctx)
      await showList(ctx)
    },
  },
  { name: 'shelf-contacts', run: chooseShelf('Contacts') },
  {
    name: 'drawer',
    run: async (ctx) => {
      if (desktop()) return
      await openDrawer(ctx)
    },
  },
  {
    name: 'new-shelf',
    run: async (ctx) => {
      if (!desktop()) await openDrawer(ctx)
      await press(ctx.page.getByRole('button', { name: 'New shelf' }))
      await ctx.settle()
    },
  },

  // An item opened over the shelf, and back.
  { name: 'item', run: openCard('Dune') },
  {
    name: 'item-back',
    run: async (ctx) => {
      await openCard('Dune')(ctx)
      if (desktop()) return
      await back(ctx.page)
      await ctx.settle()
    },
  },
  {
    name: 'item-reading',
    // From its own shelf: too far down everything to have been drawn.
    run: async (ctx) => {
      await chooseShelf('Books')(ctx)
      await openCard('Pnin')(ctx)
    },
  },
  {
    name: 'item-end',
    run: async (ctx) => {
      await openCard('Dune')(ctx)
      await scrollDetailToEnd(ctx)
    },
  },
  {
    name: 'item-from-list',
    run: async (ctx) => {
      await showList(ctx)
      await press(ctx.page.locator('.row.list-row', { hasText: 'Arrival' }).first())
      await ctx.settle(500)
    },
  },
  {
    name: 'item-person',
    run: async (ctx) => {
      await chooseShelf('Contacts')(ctx)
      await showGrid(ctx)
      await press(ctx.page.getByRole('button', { name: 'Ada Byron', exact: true }).first())
      await ctx.settle(500)
    },
  },
  {
    name: 'item-cover-search',
    run: async (ctx) => {
      await openCard('Dune')(ctx)
      await press(ctx.page.getByRole('button', { name: 'Search for a picture' }))
      await ctx.settle(2500)
    },
  },
  {
    name: 'item-cover-address',
    run: async (ctx) => {
      await openCard('Dune')(ctx)
      await press(ctx.page.getByRole('button', { name: 'Use the address of a picture' }))
      await ctx.settle()
    },
  },
  {
    name: 'item-look-up',
    run: async (ctx) => {
      await openCard('Dune')(ctx)
      await press(ctx.page.getByRole('button', { name: /Look up again|Look this up/ }))
      await ctx.settle(900)
      await scrollDetailToEnd(ctx)
    },
  },
  {
    name: 'item-attach',
    run: async (ctx) => {
      await openCard('Dune')(ctx)
      await press(ctx.page.getByRole('button', { name: /Attach a file/ }))
      await ctx.settle(700)
    },
  },
  {
    name: 'item-delete',
    run: async (ctx) => {
      await openCard('Dune')(ctx)
      await barAction(ctx.page, 'delete', 'Delete', () =>
        press(ctx.page.getByRole('button', { name: 'Delete', exact: true })),
      )
      await ctx.settle()
    },
  },
  {
    name: 'item-delete-back',
    run: async (ctx) => {
      await openCard('Dune')(ctx)
      await barAction(ctx.page, 'delete', 'Delete', () =>
        press(ctx.page.getByRole('button', { name: 'Delete', exact: true })),
      )
      await ctx.settle()
      if (desktop()) return
      await back(ctx.page)
      await ctx.settle()
    },
  },

  // Adding a thing: the line, its shelf menu and the lookup's suggestions.
  {
    name: 'add-menu',
    run: async (ctx) => {
      await addAction(ctx.page)
      await press(ctx.page.getByRole('button', { name: /^Adding to/ }))
      await ctx.settle()
    },
  },
  {
    name: 'add-suggestions',
    run: async (ctx) => {
      await chooseShelf('Books')(ctx)
      await addAction(ctx.page)
      const field = ctx.page.getByRole('textbox', { name: /^Add a book/ })
      await field.fill('Dune')
      await ctx.settle(1500)
    },
  },
  {
    name: 'add-typed',
    run: async (ctx) => {
      await chooseShelf('Books')(ctx)
      await addAction(ctx.page)
      const field = ctx.page.getByRole('textbox', { name: /^Add a book/ })
      await field.fill('Something Entirely New')
      await field.press('Enter')
      await ctx.settle(900)
    },
  },

  // Nothing to show.
  {
    name: 'empty-filter',
    run: async (ctx) => {
      // Nothing on the Games shelf is paused.
      await chooseShelf('Games')(ctx)
      await filterRow(ctx, 'Paused', () => press(ctx.page.getByRole('tab', { name: 'Paused' })))
      await ctx.settle()
    },
  },
  {
    name: 'empty-shelf',
    run: async (ctx) => {
      await chooseShelf('Music')(ctx)
      await filterRow(ctx, 'To hear', () => press(ctx.page.getByRole('tab', { name: 'To hear' })))
      await ctx.settle()
    },
  },
  {
    name: 'empty-favourites',
    run: async (ctx) => {
      await chooseShelf('Recipes')(ctx)
      await filterRow(ctx, 'Favourites only', () => press(ctx.page.locator('.toolbar button.star')))
      await ctx.settle()
    },
  },
  {
    name: 'empty-search',
    run: async ({ page, settle }) => {
      await openSearch(page)
      const bar = page.getByRole('combobox', { name: /^Search the library/ })
      await bar.fill('zzzzqx')
      await bar.press('Enter')
      await settle(900)
    },
  },
  {
    name: 'favourites',
    run: async (ctx) => {
      await filterRow(ctx, 'Favourites only', () => press(ctx.page.locator('.toolbar button.star')))
      await ctx.settle()
    },
  },
]

export default { library: scenarios.map((s) => ({ ...s, run: quick(s.run) })) }
