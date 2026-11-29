// Behaviour checks for `admin.svelte.ts`: the Server page's state.
//
// Driven through the real mock backend (`mock-admin.ts`, `?multiuser&admin`)
// the way `connections-store.test.mjs` is. What is worth checking is the
// shape of the behaviour: the page is visible only with all four of its
// conditions, the timer starts with the first watcher and stops with the
// last and with a hidden window, a refused token asks for another and does
// not forget the old, a server whose own vault is shut is not the lock
// screen, an invitation's one-time code goes when the card is put away, and a
// different connection starts from nothing.

import assert from 'node:assert/strict'
import { load, stubBrowser } from './harness.mjs'

const doc = {
  visibilityState: 'visible',
  querySelector: () => null,
  documentElement: {
    style: { setProperty: () => {} },
    classList: { toggle: () => {} },
    setAttribute: () => {},
    removeAttribute: () => {},
  },
  addEventListener: () => {},
}

stubBrowser({
  window: globalThis,
  localStorage: true,
  matchMedia: true,
  document: doc,
  navigator: { userAgent: 'node', language: 'en-US' },
  location: new URL('http://localhost/?unlocked=1&multiuser&admin'),
  createObjectURL: () => 'blob:stub',
})

const {
  modules: [storeModule, stateModule, apiModule, typesModule],
  close,
} = await load(
  ['/src/lib/admin.svelte.ts', '/src/lib/state.svelte.ts', '/src/lib/api.ts', '/src/lib/types.ts'],
  { svelte: true },
)
const { admin } = storeModule
const { app } = stateModule
const { api } = apiModule
const { VaultError } = typesModule

const connection = (id) => ({
  id,
  name: 'My Journal',
  host: 'server.example:7397',
  fingerprint: '00',
  certPem: '',
  paired: new Date().toISOString(),
  user: 'asha',
})

// ── visibility ───────────────────────────────────────────────────────────

assert.equal(admin.visible, false, 'nothing is visible before the shell has been asked')
app.remote = connection('mock-shared')
assert.equal(app.onSharedServer, true, 'a connection with a user is a shared server')
assert.equal(admin.visible, false, 'a shared server alone is not enough')
await admin.refresh()
assert.equal(admin.supported, true)
assert.equal(admin.held, true, '&admin holds the token')
assert.equal(admin.visible, true, 'all four conditions hold')

// ── reading ──────────────────────────────────────────────────────────────

await admin.loadAll()
assert.equal(admin.error, null)
assert.deepEqual(
  admin.users.map((u) => u.handle),
  ['asha', 'ravi', 'meera', 'dev'],
)
assert.equal(admin.usersRead, true)
assert.equal(admin.health?.people.total, 4)
assert.ok(admin.models, 'the shared models were read')
assert.equal(admin.usage?.available, true)
assert.ok(admin.backups?.configured)
assert.equal(admin.tokens.length, 2)

// ── the timer ────────────────────────────────────────────────────────────

let reads = 0
admin.loadUsers = async () => {
  reads += 1
}
admin.loadHealth = async () => {}
admin.loadAll = async () => {}
assert.equal(admin.polling, false)
const stopA = admin.watch()
const stopB = admin.watch()
assert.equal(admin.polling, true, 'the first watcher starts the timer')
await admin.tick()
assert.equal(reads, 1, 'a tick reads the people')
doc.visibilityState = 'hidden'
await admin.tick()
assert.equal(reads, 1, 'a hidden window reads nothing')
doc.visibilityState = 'visible'
stopA()
stopA()
assert.equal(admin.polling, true, 'one watcher left, and stopping twice counts once')
stopB()
assert.equal(admin.polling, false, 'the last watcher stops it')
// Put the real methods back.
delete admin.loadUsers
delete admin.loadHealth
delete admin.loadAll

// ── writes ───────────────────────────────────────────────────────────────

const made = await admin.invite('newbie', { displayName: 'Newbie', days: 3 })
assert.ok(made?.code, 'an invitation carries a code')
assert.equal(admin.invited?.code, made.code, 'it is held for the card')
assert.ok(admin.users.some((u) => u.handle === 'newbie' && u.state === 'invited'))
admin.dismissInvite()
assert.equal(admin.invited, null, 'putting the card away drops the code')
await admin.reinvite('meera')
assert.ok(admin.invited, 'a new code can be made for somebody invited')
admin.reset()
assert.equal(admin.invited, null, 'a reset drops the code too')
assert.deepEqual(admin.users, [])

await admin.loadUsers()
assert.equal(await admin.disable('ravi'), true)
assert.equal(admin.users.find((u) => u.handle === 'ravi')?.state, 'disabled')
assert.equal(admin.users.find((u) => u.handle === 'ravi')?.devices, 0, 'disabling revokes devices')
assert.equal(await admin.enable('ravi'), true)
assert.equal(admin.users.find((u) => u.handle === 'ravi')?.state, 'active')
const gone = await admin.remove('dev')
assert.equal(gone?.handle, 'dev')
assert.ok(!admin.users.some((u) => u.handle === 'dev'), 'the row is gone')
assert.ok(admin.notice?.includes('still on the server'), 'the notice says where the files are')
await admin.loadDevices('asha')
assert.equal(admin.devices.asha.length, 1)

// ── shared models ────────────────────────────────────────────────────────

await admin.loadModels()
const settings = JSON.parse(JSON.stringify(admin.models.settings))
settings.medium.model = 'gpt-next'
assert.equal(await admin.saveModels(settings), true)
assert.equal(admin.models.settings.medium.model, 'gpt-next', 'the view is the server’s answer')
assert.equal(await admin.setModelKey('medium', 'sk-never-shown'), true)
assert.ok(!JSON.stringify(admin.models).includes('sk-never-shown'), 'a key is never in the view')

// ── "locked" is the server's vault, not the lock screen ──────────────────

const realCall = api.adminCall
api.adminCall = async () => {
  throw new VaultError('locked', 'The server’s own vault is locked.')
}
const before = admin.models
await admin.loadModels()
assert.equal(admin.systemLocked, true)
assert.equal(admin.models, before, 'the models already read are kept')
assert.equal(app.screen === 'lock', false, 'the window is not sent to the lock screen')
api.adminCall = async () => {
  throw new VaultError('boom', 'something broke')
}
await admin.loadUsers()
assert.equal(admin.error, 'something broke', 'any other failure is said')
api.adminCall = async () => {
  throw new VaultError('not_found', 'no such route')
}
await admin.loadHealth()
assert.equal(admin.notOffered, true, 'a server without the routes says so')
api.adminCall = realCall
await admin.loadHealth()
assert.equal(admin.notOffered, false, 'and recovers when it answers')

// ── a refused token ──────────────────────────────────────────────────────

await admin.forget()
assert.equal(admin.held, false)
assert.equal(admin.visible, false, 'no token, no page')
assert.deepEqual(admin.users, [], 'forgetting clears what was read')
await admin.loadUsers()
assert.equal(admin.needsToken, true, 'an unauthorized answer asks for a token')
assert.equal(await admin.setToken('wrong'), null)
assert.equal(admin.tokenError, 'The server does not accept that token.')
assert.equal(admin.held, false, 'a refused token is not kept')
assert.ok(await admin.setToken('mock-admin-token'))
assert.equal(admin.held, true)
assert.equal(admin.tokenError, null)
assert.equal(admin.needsToken, false)

// ── another connection starts from nothing ───────────────────────────────

await admin.loadUsers()
assert.ok(admin.users.length > 0)
app.remote = connection('another')
await admin.refresh()
assert.deepEqual(admin.users, [], 'a new connection drops what the old one read')
assert.equal(admin.usersRead, false)
app.remote = connection('mock-shared')

// ── revoking the token this computer uses ────────────────────────────────

await admin.refresh()
await admin.loadTokens()
const mine = admin.tokens.find((t) => t.current)
assert.ok(mine)
assert.equal(await admin.revokeToken(mine.id), true)
assert.equal(admin.held, false, 'the computer holds nothing after revoking its own token')

// ── a personal server never shows it ─────────────────────────────────────

app.remote = null
await admin.refresh()
assert.equal(admin.supported, false)
assert.equal(admin.visible, false)

await close()
console.log('admin-store: all checks passed')
