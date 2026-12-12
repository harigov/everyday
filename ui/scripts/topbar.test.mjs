// What fits in a phone's top bar, and what its ⋯ menu holds.
//
// An app lists its actions in the order it wants them kept; these check that
// the order is kept, that nothing is ever lost, and that the newest screen
// with something to say has the bar. See `lib/topbar.ts` and
// `lib/topbar.svelte.ts`.

import { load, makeCheck, stubBrowser } from './harness.mjs'

stubBrowser({})
const { modules, close } = await load(['/src/lib/topbar.ts', '/src/lib/topbar.svelte.ts'], {
  svelte: true,
})
const [{ BUTTON, STEP, fit, moreMenu, settleSearch, titleRoom }, { topbar }] = modules
const { check, ok, finish } = makeCheck()

const action = (id, more = {}) => ({ id, label: id, icon: 'plus', ...more })
const ids = (list) => list.map((a) => a.id)
const rows = (items) => items.map((i) => (i.kind === 'separator' ? '—' : i.label))

// ── What fits ──────────────────────────────────────────────────────────

const three = { title: 'Today', actions: [action('add'), action('filter'), action('view')] }
let got = fit(three, 400)
check('with room, every action is a button', ids(got.shown), ['add', 'filter', 'view'])
check('and there is no ⋯ to open on nothing', got.more, false)

got = fit(three, titleRoom(three) + BUTTON * 2)
check('short of room, the first stay', ids(got.shown), ['add'])
check('the rest go in the ⋯, in order', ids(got.rest), ['filter', 'view'])
check('which is drawn', got.more, true)

got = fit(three, 0)
check('with none, everything is in the ⋯', [ids(got.shown), ids(got.rest).length], [[], 3])

got = fit({ ...three, more: () => [] }, 400)
check('rows of its own draw the ⋯ beside every button', [got.shown.length, got.more], [3, true])
got = fit({ ...three, search: false }, 400)
check('so does a search that gave up its room', got.more, true)

got = fit({ title: 'Goals', actions: [action('add')] }, 0)
check('one action alone is its own button, not a ⋯ over one row', ids(got.shown), ['add'])

const long = {
  title: 'Everything I ever meant to read',
  actions: [action('add', { primary: true }), action('filter')],
}
got = fit(long, titleRoom(long) + BUTTON)
check('a long title gives way to the primary action', ids(got.shown), ['add'])
got = fit({ ...long, actions: [action('add'), action('filter')] }, titleRoom(long) + BUTTON)
check('but to no other', ids(got.shown), [])

const stepped = {
  ...three,
  step: { prev: { label: 'Before', run() {} }, next: { label: 'After', run() {} } },
}
got = fit(stepped, titleRoom(three) + STEP * 2 + BUTTON * 2)
check('the chevrons have their room before the actions', ids(got.shown), ['add'])
check(
  'and so does the way back',
  ids(fit({ ...three, back: { label: '', run() {} } }, titleRoom(three) + BUTTON * 3).shown),
  ['add'],
)

got = fit({ actions: [false, action('a'), null, undefined, action('b')] }, 400)
check('conditions written inline are skipped', ids(got.shown), ['a', 'b'])
got = fit({ actions: [action('add', { label: 'New' }), action('add', { label: 'Old' })] }, 400)
check(
  'and an id said twice is drawn once, the first',
  [got.shown.length, got.shown[0].label],
  [1, 'New'],
)
check('nothing to do here draws no ⋯, however little room', fit({ title: 'A' }, 0), {
  shown: [],
  rest: [],
  more: false,
})
check('unless there are rows for it', fit({ more: () => [] }, 0).more, true)
ok('a title claims no more than its share', titleRoom(long) <= 140)
check('and a page without one claims none', titleRoom({}), 0)

// ── The ⋯ menu ─────────────────────────────────────────────────────────

const command = { label: 'Find a command…', run() {} }
check(
  'the actions left over, then the rows of its own',
  rows(moreMenu({ more: () => [{ label: 'Rename…', run() {} }] }, [action('view')], command)),
  ['view', '—', 'Rename…'],
)
check(
  'finding a command, where the search button made room',
  rows(moreMenu({ search: false }, [], command)),
  ['Find a command…'],
)
check(
  'a menu of its own does not say an action twice, drawn or not',
  rows(
    moreMenu(
      {
        actions: [action('Star'), action('Delete')],
        more: () => [
          { label: 'Star', run() {} },
          { label: 'Snooze…', run() {} },
          { kind: 'separator', label: '' },
          { label: 'Delete', run() {} },
        ],
      },
      [action('Delete')],
      command,
    ),
  ),
  ['Delete', '—', 'Snooze…'],
)
let ran = 0
const [item] = moreMenu({}, [action('sync', { on: true, count: 3, run: () => ran++ })])
check('an action keeps its mark and its number', [item.checked, item.hint], [true, '3'])
item.run()
check('and does the same thing', ran, 1)
const [group] = moreMenu({}, [action('group', { menu: () => [{ label: 'By date' }] })])
check(
  'one that opens a menu becomes a submenu',
  [rows(group.items), group.run],
  [['By date'], undefined],
)

// ── The search button ─────────────────────────────────────────────────

check('drawn where there is something to search', settleSearch(three, true).search, true)
check('its room given up where there is not', settleSearch(three, false).search, false)
check('but not for a menu of that one row', settleSearch({ title: 'Plain' }, false).search, true)
check(
  'a screen can ask for the room',
  settleSearch({ ...three, search: false }, true).search,
  false,
)
check(
  'a page has no search, and no row for it either',
  settleSearch({ ...three, back: { label: '', run() {} } }, false).search,
  undefined,
)
check(
  'unless the page is a list itself, and asks',
  settleSearch({ ...three, search: true, back: { label: '', run() {} } }, true).search,
  true,
)

// ── Whose bar it is ────────────────────────────────────────────────────

check('nobody has said anything', topbar.spec, null)
let page = null
const list = topbar.place()
const over = topbar.place()
// A child's effect runs before its parent's: added out of order on purpose.
const closePage = topbar.add(over, () => page)
const closeList = topbar.add(list, () => ({ title: 'Inbox', actions: [{ id: 'sync' }] }))
check('a page that is not open leaves the bar to its list', topbar.spec?.title, 'Inbox')
page = { title: 'A thread' }
check('opened, it takes it', topbar.spec?.title, 'A thread')
const gone = topbar.add(topbar.place(), () => null.title)
const warn = console.warn
console.warn = () => {}
check('one that throws, its record gone, is passed over', topbar.spec?.title, 'A thread')
console.warn = warn
gone()
closePage()
check('and gives it back as it goes', topbar.spec?.title, 'Inbox')

const closePane = topbar.add(topbar.place(), () => [{ id: 'rule', label: 'New rule' }])
check(
  "a pane's actions join its page's, and come first",
  [topbar.spec?.title, topbar.spec?.actions?.map((a) => a.id)],
  ['Inbox', ['rule', 'sync']],
)
const closeOver = topbar.add(topbar.place(), () => ({ title: 'A rule' }))
check('but not those of a page opened over them', topbar.spec?.actions, undefined)
closeOver()
closePane()
check('and go with the pane', topbar.spec?.actions?.length, 1)
closeList()
check('and the list in its turn', topbar.spec, null)

await close()
finish('topbar')
