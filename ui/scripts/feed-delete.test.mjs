// Behaviour checks for what the Feed deletes and re-sorts: one article, every
// article of some sources, several feeds unfollowed together, and newsletters
// sorted again by the decision model's read of them.
//
// Driven through the real mock backend (`mock-feed.ts`), as `feed-store.test.mjs`
// is, and in a file of its own so that what it deletes does not change the
// seed that file's numbers are written against. A failing service is a
// stubbed `api` call, since that is the one thing the mock never does.

import assert from 'node:assert/strict'
import { load, stubBrowser } from './harness.mjs'

const stored = new Map([['jatayu.feed.newsletters', 'followed']])

stubBrowser({
  window: globalThis,
  localStorage: {
    getItem: (key) => stored.get(key) ?? null,
    setItem: (key, value) => stored.set(key, String(value)),
    removeItem: (key) => stored.delete(key),
  },
  matchMedia: true,
  document: {
    querySelector: () => null,
    documentElement: {
      style: { setProperty: () => {} },
      classList: { toggle: () => {} },
      setAttribute: () => {},
      removeAttribute: () => {},
    },
    addEventListener: () => {},
  },
  navigator: { userAgent: 'node', language: 'en-GB' },
  location: new URL('http://localhost/?unlocked=1'),
  createObjectURL: () => 'blob:stub',
})

const {
  modules: [feedModule, stateModule, apiModule, notifyModule, rulesModule],
  close,
} = await load(
  [
    '/src/lib/feed.svelte.ts',
    '/src/lib/state.svelte.ts',
    '/src/lib/api.ts',
    '/src/lib/notify.svelte.ts',
    '/src/lib/feed.ts',
  ],
  { svelte: true },
)
const { feed } = feedModule
const { app } = stateModule
const { api } = apiModule
const { notify } = notifyModule
const { groupByCategory, votesLine, clearDetail, clearTitle } = rulesModule

const ids = (list) => list.map((s) => s.id)
const sourceNamed = (title) => feed.sources.find((s) => s.source.title === title)
const followed = (id) => feed.sources.some((s) => s.source.id === id)

await app.start()
assert.equal(app.screen, 'main', 'the mock vault should open unlocked')
await feed.start()
await feed.setFilter('all')

// ── one article ──────────────────────────────────────────────────────

{
  await feed.select({ kind: 'all' })
  const rows = ids(feed.visible)
  const [first, second] = rows
  assert.ok(first && second, 'there are stories to delete')

  // The one open goes, and the pane moves on to the next row.
  await feed.open(first)
  const source = feed.sources.find((s) => s.source.id === feed.story.sourceId)
  const totalBefore = source.total
  await feed.deleteStories([first])
  assert.ok(!ids(feed.stories).includes(first), 'it leaves the list')
  assert.equal(feed.selected, second, 'and the pane advances to the story below')
  assert.equal(
    (await api.stories({ limit: 500 })).stories.some((s) => s.id === first),
    false,
  )
  await until(() => feed.sources.find((s) => s.source.id === source.source.id).total < totalBefore)

  // Without advancing -- a phone -- the pane closes.
  await feed.open(second)
  await feed.deleteStories([second], { advance: false })
  assert.equal(feed.selected, null, 'the pane closes when it is not to advance')

  // A story that is not open leaves the pane alone.
  const [a, b] = ids(feed.visible)
  await feed.open(a)
  await feed.deleteStories([b])
  assert.equal(feed.selected, a, 'deleting another story leaves the open one open')
  feed.close()
}

// A refused delete puts everything back.
{
  const [target] = ids(feed.visible)
  const real = api.deleteStories
  api.deleteStories = async () => {
    throw new Error('the vault refused')
  }
  await feed.deleteStories([target])
  api.deleteStories = real
  assert.ok(ids(feed.stories).includes(target), 'a story the vault kept is back on the screen')
  for (const t of [...notify.toasts]) notify.dismiss(t.id)
}

// ── every article of some sources ────────────────────────────────────

{
  await feed.select({ kind: 'all' })
  await feed.setFilter('saved')
  const savedBefore = feed.stories.length
  assert.ok(savedBefore > 0, 'the seed has saved stories to keep')
  await feed.setFilter('all')

  const radio = sourceNamed('The Old Radio Blog')
  const target = feed.clearTargetFor({ kind: 'source', id: radio.source.id })
  assert.deepEqual(target.sources, [radio.source.id])
  assert.deepEqual(target.names, ['The Old Radio Blog'])
  assert.equal(target.articles, radio.total, 'the question can say how many')
  assert.equal(
    clearTitle(target.names, target.label),
    'Delete all articles from “The Old Radio Blog”?',
  )
  assert.match(
    clearDetail(3, true),
    /Saved articles are kept\. A newsletter’s emails stay in Mail\./,
  )

  assert.equal(
    feed.clearTargetFor({ kind: 'all' }).sources,
    'all',
    'All, under no chip, is every source',
  )
  assert.equal(feed.clearTargetFor({ kind: 'upnext' }), null, 'Up Next is not a list of articles')
  assert.equal(
    feed.clearTargetFor({ kind: 'folder', name: 'No such folder' }),
    null,
    'a folder with nothing in it is nothing, and never everything',
  )

  await feed.clearStories(target)
  const left = (await api.stories({ sources: [radio.source.id], limit: 500 })).stories
  assert.ok(
    left.every((s) => s.saved),
    'only saved articles are left in it',
  )
  assert.ok(followed(radio.source.id), 'the source is still followed')
  const said = notify.toasts.find((t) => t.key === 'feed-deleted')
  assert.ok(said, 'it says how many went')
  notify.dismiss(said.id)

  // Everything: nothing but saved articles stays anywhere.
  await feed.clearStories(feed.clearTargetFor({ kind: 'all' }))
  const rest = (await api.stories({ limit: 500 })).stories
  assert.ok(
    rest.every((s) => s.saved),
    'every article but the saved ones is gone',
  )
  for (const t of [...notify.toasts]) notify.dismiss(t.id)
}

// ── several feeds unfollowed ─────────────────────────────────────────

{
  const feeds = feed.sources.filter((s) => s.source.kind.type === 'web').slice(0, 2)
  assert.equal(feeds.length, 2, 'the seed has web feeds to unfollow')
  const catchAll = feed.sources.find((s) => s.source.kind.type === 'newsletters')
  feed.startSelecting()
  feed.checkAllShown(feeds.map((s) => s.source.id))
  await feed.select({ kind: 'source', id: feeds[0].source.id })

  await feed.unfollowSources([...feed.checkedSources, catchAll.source.id])
  for (const f of feeds) assert.ok(!followed(f.source.id), `${f.source.title} is unfollowed`)
  assert.ok(followed(catchAll.source.id), 'the Newsletters source is not taken')
  assert.equal(feed.selecting, false, 'picking ends with what was done')
  assert.deepEqual(feed.scope, { kind: 'all' }, 'the list leaves a source that is gone')
  const said = notify.toasts.find((t) => t.key === 'feed-unfollowed')
  assert.equal(said?.title, 'Unfollowed 2 sources')
  notify.dismiss(said.id)

  // Refused: the rows come back.
  const [another] = feed.sources.filter((s) => s.source.kind.type === 'web')
  const real = api.deleteNewsSources
  api.deleteNewsSources = async () => {
    throw new Error('the vault refused')
  }
  await feed.unfollowSources([another.source.id])
  api.deleteNewsSources = real
  assert.ok(followed(another.source.id), 'a source the vault kept is back in the sidebar')
  for (const t of [...notify.toasts]) notify.dismiss(t.id)
}

// ── sorting newsletters again ────────────────────────────────────────

{
  const download = sourceNamed('The Download').source.id
  const algorithm = sourceNamed('The Algorithm').source.id
  const tldr = sourceNamed('TLDR').source.id
  const web = feed.sources.find((s) => s.source.kind.type === 'web').source.id

  const got = await feed.suggestCategories([download, algorithm, web])
  const by = Object.fromEntries(got.map((s) => [s.id, s]))
  assert.equal(by[algorithm].category, 'promotion', 'the model reads one as a promotion')
  assert.equal(by[download].category, 'newsletter', 'and another as what it is')
  assert.equal(by[web].category, null, 'a feed cannot be sorted')
  assert.ok(by[web].reason, 'and says why')
  assert.match(votesLine(by[algorithm]), /^Looked at \d+ issues?: \d+ Promotions, 1 Newsletters$/)
  assert.equal(votesLine({ sampled: 0, votes: [] }), '')

  // Grouping: a newsletter left as one stays, and the rest go a category at a time.
  const groups = groupByCategory({ a: 'newsletter', b: 'promotion', c: 'promotion', d: 'other' })
  assert.deepEqual(
    [...groups.entries()],
    [
      ['promotion', ['b', 'c']],
      ['other', ['d']],
    ],
  )

  // Applying calls `markNotNewsletters` once per category and says it once.
  const calls = []
  const realApi = api.markNotNewsletters
  api.markNotNewsletters = async (idList, category) => {
    calls.push([[...idList], category])
    return realApi(idList, category)
  }
  feed.openResort([download, algorithm, tldr])
  assert.deepEqual(feed.resort, [download, algorithm, tldr])
  await feed.applyCategories({
    [download]: 'newsletter',
    [algorithm]: 'promotion',
    [tldr]: 'other',
  })
  api.markNotNewsletters = realApi
  assert.deepEqual(
    calls.sort((x, y) => String(x[1]).localeCompare(String(y[1]))),
    [
      [[tldr], 'other'],
      [[algorithm], 'promotion'],
    ],
    'one call for each category, and none for what stays a newsletter',
  )
  assert.equal(feed.resort, null, 'the dialog closes')
  assert.ok(followed(download), 'the newsletter left as one stays in the Feed')
  assert.ok(!followed(algorithm) && !followed(tldr), 'the others leave it')
  const said = notify.toasts.find((t) => t.key === 'feed-sorted')
  assert.equal(said?.title, 'Sorted 2 newsletters out of the Feed')
  assert.equal(said.body, '1 newsletter stayed in the Feed.')
  notify.dismiss(said.id)

  // Cancel does nothing.
  feed.openResort([download])
  feed.closeResort()
  assert.equal(feed.resort, null)
  assert.ok(followed(download))
}

await close()
console.log('feed-delete: all checks passed')

// `app.start()` arms the idle-vault poll, which would hold this process open.
process.exit(0)

/** Wait for something that happens in the background, up to a second. */
async function until(condition) {
  for (let i = 0; i < 50; i++) {
    if (condition()) return
    await new Promise((r) => setTimeout(r, 20))
  }
  assert.fail('never happened')
}
