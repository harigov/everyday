// Behaviour checks for `notices.svelte.ts`, driven through the mock backend
// (`mock-notices.ts`): the first read, what needs the person, answering once
// and only once, seen never sent empty, standing requests and away round-
// tripping, a `notice` change reading the settings again once they have been
// read, following Paseo's agents, and a lock dropping it all.
//
// The 20-second poll itself is not waited for; what is checked is that a
// user reads at once and that letting go is safe to do twice. The file ends
// with `process.exit(0)`, as every test that opens the mock vault does.

import assert from 'node:assert/strict'
import { load, stubBrowser } from './harness.mjs'

stubBrowser({
  window: globalThis,
  localStorage: true,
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
  modules: [noticesModule, stateModule, liveApply, apiModule, live, words, jobsModule],
  close,
} = await load(
  [
    '/src/lib/notices.svelte.ts',
    '/src/lib/state.svelte.ts',
    '/src/lib/live-apply.ts',
    '/src/lib/api.ts',
    '/src/lib/live.svelte.ts',
    '/src/lib/notices.ts',
    '/src/lib/jobs.svelte.ts',
  ],
  { svelte: true },
)
const { notices, POLL_MS } = noticesModule
const { app } = stateModule
const { api } = apiModule
const { jobs } = jobsModule
const { requestText, deliveryLine } = words

/** Wait until `done()`, a few turns of the event loop at most. */
async function until(done) {
  for (let i = 0; i < 50 && !done(); i++) await new Promise((r) => setTimeout(r, 5))
  return done()
}

/** Count the calls to `api[name]`, passing each on. */
function spy(name) {
  const real = api[name]
  const calls = []
  api[name] = (...args) => {
    calls.push(args)
    return real(...args)
  }
  return { calls, restore: () => (api[name] = real) }
}

const ids = (list) => list.map((n) => n.id)

await app.start()
assert.equal(app.screen, 'main', 'the mock vault should open unlocked')
assert.equal(notices.enabled, true, 'the mock vault has the assistant')
assert.equal(POLL_MS, 20_000)

// ── Routing: a `notice` change reaches this store ─────────────────────

assert.equal(live.RELOADS.notice, 'notices', 'a notice change asks for the notices target')
assert.ok('notices' in live.RELOAD, 'and that target exists')
const apply = liveApply.applierFor('notices')
assert.ok(apply, 'the store registered an apply for it')
{
  const reads = spy('noticeSettings')
  assert.equal(apply([]), true, 'it always takes the batch itself')
  await new Promise((r) => setTimeout(r, 20))
  assert.equal(reads.calls.length, 0, 'settings nobody has read are not read for a change')
  assert.equal(notices.settings, null)
  reads.restore()
}

// ── The first read ────────────────────────────────────────────────────

assert.equal(notices.loaded, false, 'nothing is read before it is asked for')
await notices.start()
assert.equal(notices.loaded, true)
assert.deepEqual(
  ids(notices.notices),
  ['notice-5', 'notice-4', 'notice-3', 'notice-2', 'notice-1'],
  'newest first, as the service answers',
)
assert.equal(notices.sources[0]?.key, 'helpers', 'the sources, in the order to list them')
assert.equal(notices.sources.length, 17)
assert.ok(notices.settings, 'the settings are read with the list')
assert.equal(notices.away, false, 'nobody is away')
assert.equal(notices.standing.length, 1)
assert.equal(
  requestText(notices.standing[0], notices.sources),
  'Agents and helpers, by voice, until you end voice mode',
)

// What needs the person: the agent's question, not the answered permission,
// not the finished agent, not the mail or the job's update.
assert.equal(notices.needsYouCount, 1)
assert.deepEqual(ids(notices.needing), ['notice-5'])
const question = notices.byId('notice-5')
assert.equal(question.answers[question.recommended].label, 'A new table')
assert.equal(deliveryLine(notices.byId('notice-2')), 'Shown on the desktop · 31 min ago')
assert.equal(notices.byId('notice-2').legacy, true, 'the mail was delivered by today’s path')

// ── Seen, never sent empty ────────────────────────────────────────────

{
  const sent = spy('markNoticesSeen')
  await notices.markSeen(['notice-2'])
  assert.equal(sent.calls.length, 0, 'one already seen is no call at all')
  await notices.markSeen()
  assert.deepEqual(sent.calls, [[['notice-5', 'notice-4']]], 'no ids: every unseen one loaded')
  assert.ok(
    notices.notices.every((n) => n.seen),
    'and the rows are marked at once',
  )
  await notices.markSeen()
  await notices.markSeen([])
  assert.equal(sent.calls.length, 1, 'never asks the service to mark nothing')
  sent.restore()
  await notices.refresh()
  assert.ok(
    notices.notices.every((n) => n.seen),
    'the mock kept it',
  )
}

// ── Answering, once ───────────────────────────────────────────────────

{
  const answers = spy('answerNotice')
  const outcome = await notices.answer('notice-5', 'A new table')
  assert.equal(outcome, 'Told brave chipmunk: “A new table”.')
  assert.equal(notices.byId('notice-5').state, 'answered')
  assert.equal(notices.byId('notice-5').answer.value, 'A new table')
  assert.equal(notices.needsYouCount, 0, 'nothing needs them now')
  assert.ok(await until(() => notices.answering.length === 0))

  // The same notice again: the service refuses -- the first answer won --
  // and says so over the window, as any failed write does.
  app.error = null
  assert.equal(await notices.answer('notice-5', 'A column on the old one'), null)
  assert.match(app.error ?? '', /answered already/)
  app.error = null

  // Two presses before the first comes back are one answer.
  const before = answers.calls.length
  const [first, second] = await Promise.all([
    notices.answer('notice-4', 'Run the tests and show me'),
    notices.answer('notice-4', 'Run the tests and show me'),
  ])
  assert.equal(first, 'Passed on to quiet otter: “Run the tests and show me”.')
  assert.equal(second, null, 'the second press is not sent')
  assert.equal(answers.calls.length, before + 1)

  assert.equal(await notices.answer('notice-3', '   '), null, 'no words, no call')
  assert.equal(answers.calls.length, before + 1)
  answers.restore()

  // A read after the answer shows where it stands.
  await notices.refresh()
  assert.equal(notices.byId('notice-4').state, 'answered')
}

// ── Standing requests ─────────────────────────────────────────────────

{
  const made = await notices.addRequest({
    source: 'jobs',
    channel: 'chat',
    until: { type: 'endOfDay' },
    said: 'Tell me about the background work in my chat today',
  })
  assert.ok(made?.id, 'the request as kept')
  assert.deepEqual(
    notices.standing.map((r) => r.id),
    [made.id, 'standing-1'],
    'the new one first',
  )
  assert.equal(
    requestText(notices.standing[0], notices.sources),
    'Background work, in your chat, until the end of your day',
  )

  assert.equal(await notices.endRequest(made.id), true)
  assert.deepEqual(
    notices.standing.map((r) => r.id),
    ['standing-1'],
  )
  const ended = notices.settings.standing.find((r) => r.id === made.id)
  assert.equal(ended.endedWhy, 'you asked me to stop', 'an ended one is kept, saying why')

  app.error = null
  assert.equal(await notices.endRequest(made.id), false, 'ending one already ended')
  assert.match(app.error ?? '', /not found/)
  app.error = null

  assert.equal(await notices.addRequest({ source: 'nope', until: { type: 'stop' } }), null)
  assert.match(app.error ?? '', /no source called/)
  app.error = null
}

// ── Choices per source ────────────────────────────────────────────────

{
  assert.equal(await notices.savePrefs([{ source: 'mail', muted: true }], 4), true)
  assert.deepEqual(notices.settings.prefs, [{ source: 'mail', muted: true }])
  assert.equal(notices.settings.limitPerHour, 4)
  assert.equal(await notices.savePrefs([{ source: 'nope' }], 4), false)
  assert.equal(notices.settings.limitPerHour, 4, 'a refused save changes nothing')
  app.error = null
}

// ── Away ──────────────────────────────────────────────────────────────

{
  const back = new Date(Date.now() + 2 * 3_600_000).toISOString()
  assert.equal(await notices.setAway(back, 'Out for a hike'), true)
  assert.equal(notices.away, true)
  assert.equal(notices.settings.away.said, 'Out for a hike')
  const since = notices.settings.away.since
  const later = new Date(Date.now() + 3 * 3_600_000).toISOString()
  await notices.setAway(later, 'Back at six')
  assert.equal(notices.settings.away.since, since, 'saying it again moves the return only')
  assert.equal(await notices.endAway(), true)
  assert.equal(notices.away, false)
  assert.equal(
    await notices.setAway(new Date(Date.now() - 60_000).toISOString(), 'gone'),
    false,
    'a time already gone is refused',
  )
  assert.equal(notices.away, false)
  app.error = null
}

// ── A change from elsewhere reads the settings again ──────────────────

{
  const before = notices.settings
  await api.addStandingRequest({ source: 'mail', channel: 'desktop', until: { type: 'stop' } })
  assert.equal(apply([]), true)
  assert.ok(
    await until(() => notices.settings !== before),
    'a loaded store reads its settings again',
  )
  assert.equal(notices.standing.length, 2)
}

// ── Following Paseo's agents ──────────────────────────────────────────

{
  // The Connections panel offers "Follow its agents" by the name the server
  // gives itself and the two tools following needs, as `helper_spec` does --
  // so the mock's Paseo has to say it is Paseo's agent daemon for the offer
  // to be seen in a browser at all.
  const view = await api.connections()
  const paseo = view.connections.find((c) => c.connection.id === 'conn-paseo')
  assert.equal(paseo?.state.server?.name, 'agent-mcp', 'Paseo’s daemon, as it calls itself')
  const tools = new Set(paseo?.state.tools.map((t) => t.name))
  assert.ok(tools.has('list_agents') && tools.has('send_agent_prompt'))

  await notices.refreshHelpers()
  assert.equal(notices.helpersLoaded, true)
  assert.deepEqual(notices.helpers, [], 'nothing is followed yet')

  const id = await notices.follow('conn-paseo')
  assert.ok(id, 'the follow job’s id')
  assert.equal(jobs.byId(id)?.kind.type, 'follow', 'its card is in the jobs list at once')
  assert.equal(jobs.byId(id)?.kind.connection, 'Paseo')
  assert.equal(jobs.byId(id)?.status, 'waiting', 'asleep between looks')
  assert.equal(await notices.follow('conn-paseo'), id, 'following again is the same job')

  assert.ok(await until(() => notices.helpers.length === 3), 'its helpers, now it is followed')
  assert.ok(notices.helpers.some((h) => h.name === 'brave chipmunk' && h.needs === 'question'))

  app.error = null
  assert.equal(await notices.follow('conn-linear'), null, 'Linear has no helpers to follow')
  assert.match(app.error ?? '', /no helpers/)
  app.error = null

  await jobs.cancel(id)
  await notices.refreshHelpers()
  assert.deepEqual(notices.helpers, [], 'stopping the job stops following')
}

// ── Use and release ───────────────────────────────────────────────────

{
  const reads = spy('listNotices')
  const release = notices.use()
  assert.ok(await until(() => reads.calls.length === 1), 'a user reads at once')
  assert.deepEqual(reads.calls[0], [false, 200])
  const second = notices.use()
  release()
  release()
  second()
  reads.restore()
}

// ── Lock ──────────────────────────────────────────────────────────────

notices.reset()
assert.deepEqual(notices.notices, [])
assert.equal(notices.settings, null)
assert.equal(notices.loaded, false)
assert.equal(notices.needsYouCount, 0)
assert.deepEqual(notices.helpers, [])
assert.equal(notices.helpersLoaded, false)
{
  const reads = spy('noticeSettings')
  apply([])
  await new Promise((r) => setTimeout(r, 20))
  assert.equal(reads.calls.length, 0, 'a locked store reads nothing for a change')
  reads.restore()
}

console.log('notices-store: all checks passed')
close()
process.exit(0)
