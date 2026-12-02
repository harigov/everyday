// The sharing panel names when each paired device was last used, and the
// server says that as an instant. Handed on as it came, it made the date
// formatter throw and the panel never drew -- so this calls the function the
// panel's rows call, with what the server sends.

import { load, makeCheck, stubBrowser } from './harness.mjs'

const { check, finish } = makeCheck()

stubBrowser({
  window: true,
  localStorage: true,
  matchMedia: true,
  document: true,
  navigator: true,
  location: true,
})

const { modules, close } = await load(
  ['/src/components/SharePanel.svelte', '/src/lib/format.ts', '/src/lib/time.ts'],
  { svelte: true },
)
const [{ lastUsed }, { friendlyDate }, { isoDate }] = modules

// Nanoseconds and all, which is how the server writes one.
const instant = (at) => at.toISOString().replace('Z', '753438Z')
const device = (at, expired = false) => ({ lastSeen: instant(at), expired })

const now = new Date()
check('a device used just now', lastUsed(device(now)), 'Last used Today')

const older = new Date(now.getFullYear(), now.getMonth(), now.getDate() - 10, 12)
check(
  'a device used ten days ago names that day',
  lastUsed(device(older)),
  `Last used ${friendlyDate(isoDate(older))}`,
)

check(
  'one unused for a month says it must pair again',
  lastUsed(device(older, true)),
  'Not used for a month — it must pair again',
)

await close()
finish('share-panel')
