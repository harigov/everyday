// What scenarios share: see scenarios.mjs.

/** A finger's press on a phone; a click in a `--desktop` run, which has no
 *  touchscreen. */
export async function press(locator) {
  if (globalThis.PHONE_CHECK_DESKTOP) await locator.click()
  else await locator.tap()
}

/**
 * Open the top bar's search: on a phone it is a round button until it is
 * pressed (`CommandBar.svelte`), and the field itself everywhere else.
 */
export async function openSearch(page) {
  const unfold = page.locator('header.strip .unfold')
  if ((await unfold.count()) > 0) await press(unfold.first())
  else await press(page.locator('[data-search]').first())
}

/**
 * Do something from a phone's top bar (`inTopBar` in `topbar.svelte.ts`):
 * press the action's button, or its row in the ⋯ menu where the screen is too
 * narrow to have drawn it. `desktop` is how the same is done in a `--desktop`
 * run, where the app draws its own header and there is no such bar.
 */
export async function barAction(page, id, label, desktop) {
  if (globalThis.PHONE_CHECK_DESKTOP) return desktop?.()
  const button = page.locator(`header.strip [data-action="${id}"]`)
  if ((await button.count()) > 0) return press(button)
  await press(page.locator('header.strip [data-action="more"]'))
  await menuRow(page, label)
}

/** Press the top bar's title, and choose `label` from the other ways to look
 *  at this place that it opens. `desktop` as for `barAction`. */
export async function barView(page, label, desktop) {
  if (globalThis.PHONE_CHECK_DESKTOP) return desktop?.()
  await press(page.locator('header.strip .names-button'))
  await menuRow(page, label)
}

/** Press the open menu's row named `label`: the whole name, or a pattern. In
 *  the submenu, when one is open. */
export async function menuRow(page, label) {
  const name = typeof label === 'string' ? page.getByText(label, { exact: true }) : label
  const panel = page.locator('[role=menu]').last()
  const row = panel.locator('[role^=menuitem]')
  await press(
    (typeof label === 'string' ? row.filter({ has: name }) : row.filter({ hasText: name })).first(),
  )
  await page.waitForTimeout(150)
}

/** The first element matching `selector`, tapped as a finger would. */
export async function tap(page, selector) {
  await press(page.locator(selector).first())
}

/** The phone's back button: what Android sends is a history step back. */
export async function back(page) {
  await page.evaluate(() => history.back())
}

/** The first visible element with this text, tapped. */
export async function tapText(page, text) {
  await press(page.getByText(text, { exact: false }).first())
}
