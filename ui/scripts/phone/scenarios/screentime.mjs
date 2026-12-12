// The screen time app on a phone: the summary over a day, a week and a month,
// a column read, a category chosen, the timeline, the apps and sites with the
// picker that files each under a category, the categories with their colours,
// the drawer, and Screen time's settings -- this phone's own half (its app
// usage, the focus guard and what they still need, on Android and on an
// iPhone) and the limits editor with the apps a limit names. See
// ../scenarios.mjs.
//
// The mock records two devices with a few categories, so every screen has
// something on it; playing a phone, it records the phone too, and keeps one
// limit naming an app. The sidebar is a drawer on a phone and a column beside
// the app on a desktop (this runs with `--desktop` too, which clicks: the
// screens are what `compare.py` holds still while the phone's rules change);
// the range chips are the header's on a phone and the sidebar's on a desktop.
// The phone's half exists only on a phone, so those scenarios stop at the
// settings page on a desktop.

import { back, barAction, barView, menuRow, openSearch, press } from '../helpers.mjs'

const desktop = () => globalThis.PHONE_CHECK_DESKTOP === true

/** The sidebar's drawer, on a phone. */
async function drawer({ page, settle }) {
  if (desktop()) return
  await press(page.getByRole('button', { name: 'Show the sidebar' }))
  await settle()
}

/** A pane by the name on its row. */
const pane = (name) => async (ctx) => {
  await drawer(ctx)
  await press(ctx.page.locator('.side-row', { hasText: name }).first())
  await ctx.settle()
}

const steps =
  (...fns) =>
  async (ctx) => {
    for (const fn of fns) await fn(ctx)
  }

/**
 * How long the summary covers: the top bar's views on a phone, the sidebar's
 * chips on a desktop. The pane a person last looked at is remembered, so it starts by
 * going to the summary, which is where the range is.
 */
const range = (label) => async (ctx) => {
  await pane('Summary')(ctx)
  // The top bar's views on a phone; the sidebar's chips on a desktop.
  await barView(ctx.page, label, () =>
    press(
      ctx.page
        .getByRole('group', { name: 'How long the summary covers' })
        .getByRole('button', { name: label, exact: true })
        .first(),
    ),
  )
  await ctx.settle()
}

/** The end of what scrolls: a pane's page, the list of apps. */
const scrollEnd = async ({ page, settle }) => {
  await page.evaluate(() => {
    for (const el of document.querySelectorAll('.scroll, .list')) el.scrollTop = el.scrollHeight
  })
  await settle()
}

const timeline = pane('Timeline')
const apps = pane('Apps & sites')
const categories = pane('Categories')

/** The first app's category chip, tapped. */
const openPicker = steps(apps, async ({ page, settle }) => {
  await press(page.locator('.list-row [aria-haspopup="listbox"]').first())
  await settle()
})

const openSummaryPicker = async ({ page, settle }) => {
  await press(page.locator('.top [aria-haspopup="listbox"]').first())
  await settle()
}

// ── Settings: this phone, and the limits ───────────────────────────────

/** Start again with more of the mock's flags: `ios` for an iPhone,
 *  `phonedenied` for a person who allows nothing when the system asks. */
async function reopen(ctx, ...flags) {
  const url = new URL(ctx.page.url())
  for (const flag of flags) url.searchParams.set(flag, '')
  await ctx.page.goto(url.toString())
  const password = ctx.page.locator('input[type=password]')
  await password.waitFor({ timeout: 15000 })
  await password.fill('jatayu')
  await password.press('Enter')
  await ctx.page.locator('.shell').waitFor({ timeout: 15000 })
  await ctx.settle(600)
}

/** Screen time's settings, from the row at the foot of its sidebar. */
const settings = async (ctx) => {
  await drawer(ctx)
  await press(ctx.page.locator('.side-row.settings').first())
  await ctx.settle()
}

/** One of this phone's two switches, by the words on it. */
const turnOn =
  (words) =>
  async ({ page, settle }) => {
    if (desktop()) return
    await press(page.getByRole('checkbox', { name: words }).first())
    await settle()
  }
const usageOn = turnOn(/Record this phone/)
const guardOn = turnOn(/^Focus guard/)

/** The form for a new limit. */
const newLimit = async ({ page, settle }) => {
  await press(page.getByRole('button', { name: 'Add a limit' }))
  await settle()
}

/** Something typed into the Apps field's box. */
const findApp =
  (text) =>
  async ({ page, settle }) => {
    await page.getByLabel('Find an app to add').fill(text)
    await settle()
  }

/** The first app the box lists, added. */
const addFirstApp = async ({ page, settle }) => {
  await press(page.locator('.found-row').first())
  await settle()
}

/** A step for a phone only: the phone's half is not there on a desktop. */
const phoneOnly = (fn) => async (ctx) => {
  if (!desktop()) await fn(ctx)
}

/** Reopened as an iPhone, a phone only. */
const asIphone = phoneOnly((ctx) => reopen(ctx, 'ios'))

export default {
  screentime: [
    // The app as it opens: today's summary.
    { name: 'home' },
    { name: 'home-bottom', run: scrollEnd },
    { name: 'drawer', run: drawer },

    // The summary's day: a column read, a category chosen, a day back.
    {
      name: 'day-column',
      run: async ({ page, settle }) => {
        await press(page.locator('.plot .slot').nth(8))
        await settle()
      },
    },
    {
      name: 'views',
      run: async ({ page, settle }) => {
        await barView(page, 'Week')
        await settle()
      },
    },
    {
      name: 'devices',
      run: async ({ page, settle }) => {
        await barAction(page, 'devices', 'Devices')
        await settle()
      },
    },
    {
      name: 'category-only',
      run: async ({ page, settle }) => {
        // Narrowed to one category: the chip that says so, and the way out.
        await press(page.locator('.entry.pick').first())
        await settle()
      },
    },
    {
      name: 'day-before',
      run: async ({ page, settle }) => {
        await press(page.getByRole('button', { name: 'The one before' }))
        await settle()
      },
    },
    { name: 'summary-picker', run: openSummaryPicker },

    // The timeline of one day, and what was in front of the person.
    { name: 'timeline', run: timeline },
    { name: 'timeline-bottom', run: steps(timeline, scrollEnd) },
    {
      name: 'timeline-before',
      run: steps(timeline, async ({ page, settle }) => {
        await press(page.getByRole('button', { name: 'The day before' }))
        await settle()
      }),
    },

    // Apps and sites, with the category picker over them.
    { name: 'apps', run: apps },
    { name: 'apps-bottom', run: steps(apps, scrollEnd) },
    {
      name: 'apps-search',
      run: steps(apps, async ({ page, settle }) => {
        // The search is the top bar's (it narrows the Apps pane through the
        // store), not a field in the pane; a phone folds it behind a button.
        await openSearch(page)
        await page.keyboard.type('c')
        await settle()
      }),
    },
    {
      name: 'apps-uncategorised',
      run: steps(apps, async ({ page, settle }) => {
        await barAction(page, 'filter', 'Filter', () =>
          press(page.getByRole('button', { name: /^Uncategorised/ }).first()),
        )
        if (!desktop()) await menuRow(page, 'Uncategorised')
        await settle()
      }),
    },
    {
      name: 'apps-filter',
      run: steps(apps, async ({ page, settle }) => {
        await barAction(page, 'filter', 'Filter')
        await settle()
      }),
    },
    { name: 'apps-picker', run: openPicker },
    {
      name: 'apps-picker-new',
      run: steps(openPicker, async ({ page, settle }) => {
        await page.getByLabel('Find or make a category').fill('Reading')
        await settle()
      }),
    },
    {
      name: 'apps-picker-back',
      run: steps(openPicker, async ({ page, settle }) => {
        await back(page)
        await settle()
      }),
    },
    {
      name: 'apps-more',
      run: steps(apps, async ({ page, settle }) => {
        await press(page.getByRole('button', { name: /^More for/ }).first())
        await settle()
      }),
    },

    // Categories: the list, the colours, a new one.
    { name: 'categories', run: categories },
    {
      name: 'categories-colour',
      run: steps(categories, async ({ page, settle }) => {
        await press(page.getByRole('button', { name: /^Colour of/ }).first())
        await settle()
      }),
    },
    {
      name: 'categories-new',
      run: steps(categories, async ({ page, settle }) => {
        await page.getByLabel('New category').fill('Reading')
        await settle()
      }),
    },

    // The summary over a week and a month, with a column read. The range is
    // remembered, so these come last: each leaves the next with another.
    { name: 'week', run: range('Week') },
    {
      name: 'week-column',
      run: steps(range('Week'), async ({ page, settle }) => {
        // One day's column: its figures are read out, and a second tap opens it.
        const slots = page.locator('.plot .slot')
        await press(slots.nth((await slots.count()) > 2 ? 2 : 0))
        await settle()
      }),
    },
    { name: 'month', run: range('Month') },
    { name: 'month-bottom', run: steps(range('Month'), scrollEnd) },

    // Settings on a phone: this phone's half with nothing on yet...
    { name: 'settings', run: settings },
    // ...app usage and the focus guard on, everything allowed at once, the
    // guard keeping the one limit that names an app...
    { name: 'settings-phone-on', run: steps(settings, usageOn, guardOn) },
    // ...the same with nothing allowed: each thing still missing a row with
    // its button, the hint about restricted settings, and why nothing was
    // sent...
    {
      name: 'settings-phone-needs',
      run: steps(
        phoneOnly((ctx) => reopen(ctx, 'phonedenied')),
        settings,
        usageOn,
        guardOn,
      ),
    },
    // ...one of them allowed from its button, and the rest still waiting...
    {
      name: 'settings-phone-allowed',
      run: steps(
        phoneOnly((ctx) => reopen(ctx, 'phonedenied')),
        settings,
        usageOn,
        guardOn,
        phoneOnly(async ({ page, settle }) => {
          await press(page.getByRole('button', { name: 'Open settings: Usage access' }))
          await settle()
        }),
      ),
    },
    // ...and on an iPhone, where Screen Time keeps the limits and no limit
    // has apps chosen there yet.
    { name: 'settings-iphone', run: steps(asIphone, settings, usageOn, guardOn) },

    // The limits: the list, a new one with the apps the phone has used
    // offered under the box, an app found by name and added, an id typed, a
    // saved one opened, and on an iPhone the choice made there.
    {
      name: 'limits',
      run: steps(settings, async ({ page, settle }) => {
        await page.locator('#st-limits').scrollIntoViewIfNeeded()
        await settle()
      }),
    },
    { name: 'limit-new', run: steps(settings, newLimit) },
    { name: 'limit-find-app', run: steps(settings, newLimit, findApp('you')) },
    {
      name: 'limit-apps',
      run: steps(settings, newLimit, findApp('you'), addFirstApp, findApp('wh'), addFirstApp),
    },
    { name: 'limit-typed-id', run: steps(settings, newLimit, findApp('com.example.reader')) },
    {
      name: 'limit-bad-id',
      run: steps(settings, newLimit, findApp('https://example.com'), async ({ page, settle }) => {
        await page.getByLabel('Find an app to add').press('Enter')
        await settle()
      }),
    },
    {
      name: 'limit-edit',
      run: steps(
        settings,
        phoneOnly(async ({ page, settle }) => {
          await press(page.getByRole('button', { name: 'Edit Social' }))
          await settle()
        }),
      ),
    },
    {
      name: 'limit-iphone',
      run: steps(
        asIphone,
        settings,
        phoneOnly(async ({ page, settle }) => {
          await press(page.getByRole('button', { name: /^Choose on this iPhone what/ }).first())
          await settle()
        }),
      ),
    },
    // A limit with neither websites nor apps: on an iPhone it covers what is
    // chosen there, and the form says so.
    { name: 'limit-iphone-only', run: steps(asIphone, settings, newLimit) },
  ],
}
