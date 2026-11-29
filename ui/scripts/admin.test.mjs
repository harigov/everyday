// Behaviour checks for Settings → Server's pure half: the handle rule shared
// with the command line, the operations the page sends, the words it uses, the
// shared-model draft that must not disturb what it did not touch, who sees the
// page, and the mock that stands in for the server -- plus a read of the
// page's own sources, which must never reach for the vault's door.
//
// Also covers the small helpers of the other three step-5 features that are
// pure: the month's usage card and the quota sentence, the mirror's folder
// choices and status words, and the restart notice's contact checks.

import { readdirSync, readFileSync } from 'node:fs'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { load, makeCheck, stubBrowser } from './harness.mjs'

const { check, ok, finish } = makeCheck()

stubBrowser({
  window: true,
  localStorage: true,
  navigator: { userAgent: 'node', language: 'en-US' },
  location: new URL('http://localhost/?multiuser&admin'),
})

const {
  modules: [a, mock, usage, mirror, wake, errors],
  close,
} = await load([
  '/src/lib/admin.ts',
  '/src/lib/mock-admin.ts',
  '/src/lib/usage.ts',
  '/src/lib/mirror.ts',
  '/src/lib/wake.ts',
  '/src/lib/errors.ts',
])

// ── handles: the same table as the command line's ───────────────────────

for (const good of ['asha', 'a', 'a.b_c-d', '0abc', 'x'.repeat(32)]) {
  ok(`"${good}" is a handle`, a.validHandle(good))
}
for (const bad of ['', 'Asha', '-a', '.a', '_a', 'a/b', '../x', 'x'.repeat(33), 'a b', 'é']) {
  ok(`"${bad}" is not a handle`, !a.validHandle(bad))
}
check('an empty box is not scolded', a.handleProblem(''), null)
check('upper case is said', a.handleProblem('Asha'), 'Use lower-case letters.')
check('a leading dash is said', a.handleProblem('-a'), 'Start with a letter or a digit.')
check('a good handle has no problem', a.handleProblem('asha'), null)
ok('three days is a length', a.validDays(3))
ok('zero days is not', !a.validDays(0))
ok('ninety days is the most', a.validDays(90) && !a.validDays(91))

// ── operations: exact JSON, and the list is complete ────────────────────

check('invite leaves out what was not given', a.adminOps.invite('asha'), {
  op: 'invite',
  handle: 'asha',
})
check(
  'invite carries what was',
  a.adminOps.invite('asha', { displayName: ' Asha ', days: 5, host: ' h:1 ' }),
  { op: 'invite', handle: 'asha', displayName: 'Asha', days: 5, host: 'h:1' },
)
check('revokeDevice', a.adminOps.revokeDevice('ravi', 'd-1'), {
  op: 'revokeDevice',
  handle: 'ravi',
  deviceId: 'd-1',
})
check('revokeToken is not forced by default', a.adminOps.revokeToken('t'), {
  op: 'revokeToken',
  id: 't',
})
check('revokeToken can be forced', a.adminOps.revokeToken('t', true), {
  op: 'revokeToken',
  id: 't',
  force: true,
})
check('setModelKey names the slot and the key', a.adminOps.setModelKey('medium', 'k'), {
  op: 'setModelKey',
  tier: 'medium',
  key: 'k',
})
check(
  'there is a builder for every op, and no more',
  Object.keys(a.adminOps).sort(),
  [...a.ADMIN_OPS].sort(),
)

// ── the mock answers every op, so it cannot drift ──────────────────────

check('the mock holds a token with &admin', mock.mockAdmin('admin_status', {}), {
  supported: true,
  held: true,
})
const sample = {
  whoami: a.adminOps.whoami(),
  health: a.adminOps.health(),
  users: a.adminOps.users(),
  invite: a.adminOps.invite('newbie'),
  reinvite: a.adminOps.reinvite('meera'),
  disable: a.adminOps.disable('ravi'),
  enable: a.adminOps.enable('ravi'),
  remove: a.adminOps.remove('dev'),
  devices: a.adminOps.devices('asha'),
  revokeDevice: a.adminOps.revokeDevice('asha', 'd-asha-1'),
  tokens: a.adminOps.tokens(),
  revokeToken: a.adminOps.revokeToken('t-2'),
  models: a.adminOps.models(),
  saveModels: null,
  setModelKey: a.adminOps.setModelKey('medium', 'sk-secret'),
  clearModelKey: a.adminOps.clearModelKey('medium'),
  backups: a.adminOps.backups(),
  usage: a.adminOps.usage(),
}
const models = mock.mockAdmin('admin_call', { op: a.adminOps.models() })
sample.saveModels = a.adminOps.saveModels(models.settings)
for (const name of a.ADMIN_OPS) {
  let answer
  try {
    answer = mock.mockAdmin('admin_call', { op: sample[name] })
  } catch (e) {
    ok(`the mock answers ${name}: ${e.message}`, false)
    continue
  }
  ok(`the mock answers ${name}`, answer !== undefined)
}
const invited = mock.mockAdmin('admin_call', { op: a.adminOps.invite('fresh') })
ok(
  'an invitation carries a code, a link and a picture',
  !!invited.code && !!invited.link && !!invited.qrSvg,
)
const afterKey = mock.mockAdmin('admin_call', { op: a.adminOps.models() })
ok('a key set in the mock is never in the view', !JSON.stringify(afterKey).includes('sk-secret'))
let refused = ''
try {
  mock.mockAdmin('set_admin_token', { token: 'wrong' })
} catch (e) {
  refused = e.code
}
check('a wrong token is unauthorized', refused, 'unauthorized')
const users = mock.mockAdmin('admin_call', { op: a.adminOps.users() }).users
ok('a removed person leaves the list', !users.some((u) => u.handle === 'dev'))
const keyset = new Set(users.flatMap((u) => Object.keys(u)))
for (const forbidden of ['codeHash', 'code_hash', 'email', 'entries', 'files', 'mail']) {
  ok(`no user field is called ${forbidden}`, !keyset.has(forbidden))
}

// ── words ──────────────────────────────────────────────────────────────

const now = Date.parse('2026-11-28T12:00:00Z')
check('two days left', a.inviteExpiry('2026-11-30T13:00:00Z', now), 'expires in 2 days')
check('hours left', a.inviteExpiry('2026-11-28T20:00:00Z', now), 'expires today')
check('a lapsed code', a.inviteExpiry('2026-11-27T20:00:00Z', now), 'code expired')
check('state: active', a.stateLabel({ state: 'active' }, now), 'Active')
check(
  'state: invited',
  a.stateLabel({ state: 'invited', inviteExpiresAt: '2026-11-30T13:00:00Z' }, now),
  'Invited, expires in 2 days',
)
ok(
  'state: disabled says since',
  a
    .stateLabel({ state: 'disabled', disabledSince: '2026-11-03T12:00:00Z' }, now)
    .startsWith('Disabled since'),
)
check('last seen: never', a.lastSeenLabel(null), 'Never')
check('storage: unmeasured', a.storageLabel(null), 'Not measured yet')
check(
  'storage: vault and files together',
  a.storageLabel({ vaultBytes: 1024 * 1024, filesBytes: 1024 * 1024, measuredAt: '' }),
  '2.0 MB',
)
check('vault: open', a.vaultLabel({ state: 'active', open: true, deviceUnlock: false }), 'Open')
check(
  'vault: shut, will reopen',
  a.vaultLabel({ state: 'active', open: false, deviceUnlock: true }),
  'Locked since restart, will reopen by itself',
)
check('vault: not for the invited', a.vaultLabel({ state: 'invited', open: false }), '–')
check('no backup line', a.backupLabel(undefined), 'No copies yet')
ok(
  'failing backup says since',
  a.backupLabel({ failingSince: '2026-11-26T00:00:00Z' }).startsWith('Failing since'),
)
check('every 24 hours', a.everyLabel(24), 'Every day')
check('every 12 hours', a.everyLabel(12), 'Every 12 hours')
check(
  'people line skips zeros',
  a.peopleLine({ active: 3, invited: 1, disabled: 0 }),
  '3 active, 1 invited',
)
check('up for days', a.upFor('2026-11-18T12:00:00Z', now), 'up 10 days')
ok(
  'the invitation sentence carries the code and says once',
  a
    .inviteSentence({ handle: 'meera', code: 'K7QM-2XPD', expiresAt: '2026-12-01T00:00:00Z' })
    .includes('K7QM-2XPD'),
)
const removedText = a.removedSentence({ handle: 'dev', folder: 'users/dev-01' })
ok(
  'removal says the files are still there',
  removedText.includes('still on the server in users/dev-01'),
)
ok('removal never claims deletion', !/\bdeleted\b/.test(removedText))
check('a month in words', a.monthLabel('2026-11'), 'November 2026')
check(
  'token counts',
  [a.tokenLabel(999), a.tokenLabel(1500), a.tokenLabel(12000), a.tokenLabel(3400000)],
  ['999', '1.5k', '12k', '3.4M'],
)
check(
  'share of a cap is clamped',
  [a.usageShare(50, 100), a.usageShare(500, 100), a.usageShare(1, 0)],
  [0.5, 1, 0],
)
check('a token problem: none for empty', a.tokenProblem(''), null)
ok('a control character is a problem', a.tokenProblem('ab\ncd') !== null)
ok('a plain token is fine', a.tokenProblem('abc123') === null)

// ── shared models: untouched slots go back as they came ────────────────

const current = {
  large: null,
  medium: {
    provider: 'openAi',
    baseUrl: null,
    model: 'm',
    temperature: null,
    maxTokens: null,
    reasoningEffort: null,
  },
  small: null,
  decision: { api: 'typeSafe', url: null, model: 'jev' },
  speech: { transcriber: { type: 'openAi', model: 'w' } },
  voice: null,
  image: null,
}
const edited = {
  large: null,
  medium: { ...current.medium, model: 'm2' },
  small: { ...current.medium, model: 's' },
}
const proposed = a.withTiers(current, edited)
check('the edit lands', [proposed.medium.model, proposed.small.model], ['m2', 's'])
check('decision is unchanged', proposed.decision, current.decision)
check('speech is unchanged', proposed.speech, current.speech)
ok('the original is not mutated', current.medium.model === 'm' && current.small === null)
ok(
  'a model name alone is not an endpoint change',
  !a.endpointsChanged(
    current,
    a.withTiers(current, { ...edited, small: null, medium: { ...current.medium, model: 'x' } }),
  ),
)
ok(
  'a new base URL is',
  a.endpointsChanged(
    current,
    a.withTiers(current, {
      ...edited,
      small: null,
      medium: { ...current.medium, baseUrl: 'https://x.example/v1' },
    }),
  ),
)
ok('turning small on is', a.endpointsChanged(current, proposed))
check(
  'a slot summary for a tier',
  a.slotSummary(proposed, 'medium'),
  'Set: m2 at the default provider',
)
check('a slot summary for nothing', a.slotSummary(current, 'image'), 'Not set')

// ── who sees the page ─────────────────────────────────────────────────

const all = { sharedServer: true, web: false, mobile: false, supported: true, held: true }
ok('all four: visible', a.adminVisible(all))
ok('personal server: hidden', !a.adminVisible({ ...all, sharedServer: false }))
ok('web: hidden', !a.adminVisible({ ...all, web: true }))
ok('phone: hidden', !a.adminVisible({ ...all, mobile: true }))
ok('unsupported: hidden', !a.adminVisible({ ...all, supported: false }))
ok('no token: hidden', !a.adminVisible({ ...all, held: false }))

// ── a month in the models, and the quota sentence ──────────────────────

check(
  'the quota sentence is lifted out of its wrapper',
  usage.quotaSentence(
    'chat failed: quota_reached: Your share is used up. It starts again on 1 December.\nmore',
  ),
  'Your share is used up. It starts again on 1 December.',
)
check('a plain error is not a quota sentence', usage.quotaSentence('connection refused'), null)
check(
  'errorMessage says the sentence alone',
  errors.errorMessage(new Error('quota_reached: Your share is used up.')),
  'Your share is used up.',
)
check('errorMessage leaves other errors', errors.errorMessage(new Error('boom')), 'boom')
check(
  'tone: quiet, warn, full',
  [usage.usageTone(10, 100), usage.usageTone(80, 100), usage.usageTone(100, 100)],
  ['ok', 'warn', 'full'],
)
check('tone: no cap is quiet', usage.usageTone(1e9, null), 'ok')
const summary = {
  shared: true,
  month: '2026-11',
  resetsAt: '2026-12-01T00:00:00Z',
  kinds: [
    { kind: 'medium', counts: {}, used: 4_000_000, cap: 5_000_000, metric: 'units' },
    { kind: 'large', counts: {}, used: 0, cap: null, metric: 'units' },
    { kind: 'speech', counts: {}, used: 1800, cap: 7200, metric: 'seconds' },
  ],
  heavyUsed: 0,
  heavyCap: 1_000_000,
}
const rows = usage.usageRows(summary)
check(
  'an unused, unlimited kind is left out; deep thinking is kept for its cap',
  rows.map((r) => r.key),
  ['medium', 'speech', 'heavy'],
)
check(
  'the medium row reads in tokens',
  [rows[0].used, rows[0].cap, rows[0].tone],
  ['4.0M tokens', '5.0M tokens', 'warn'],
)
check('speech reads in minutes', [rows[1].used, rows[1].cap], ['30 minutes', '120 minutes'])
ok('the reset sentence names the day', usage.resetSentence('2026-12-01T00:00:00Z').includes('1'))

// ── the mirror's choices and words ────────────────────────────────────

const fresh = { enabled: true, root: null, include: [], exclude: ['Feed'], maxMb: null }
const top = ['Docs', 'Feed', 'Notes', 'Photos']
ok('Feed is left out by default', !mirror.folderKept('Feed', fresh))
ok('Docs is kept by default', mirror.folderKept('Docs', fresh))
check('unticking Docs names the rest', mirror.toggleFolder(fresh, top, 'Docs', false), {
  include: ['Notes', 'Photos'],
  exclude: ['Feed'],
})
check(
  'ticking Feed with nothing else changed clears the list',
  mirror.toggleFolder(fresh, top, 'Feed', true),
  { include: [], exclude: [] },
)
const some = { ...fresh, include: ['Notes', 'Photos'] }
check(
  'ticking Docs back in makes it all of them again',
  mirror.toggleFolder(some, top, 'Docs', true),
  { include: [], exclude: ['Feed'] },
)
ok('a folder off the include list is not kept', !mirror.folderKept('Docs', some))
check(
  'the shell’s two spellings of a state',
  [mirror.mirrorState('idle').kind, mirror.mirrorState({ state: 'syncing', done: 3, total: 9 })],
  ['idle', { kind: 'syncing', done: 3, total: 9, reason: undefined, message: undefined }],
)
check('an unknown word reads as idle', mirror.mirrorState('nonsense').kind, 'idle')
check('nothing reads as off', mirror.mirrorState(null).kind, 'off')
const base = {
  available: true,
  includesSealed: true,
  settings: fresh,
  root: '/r',
  files: 3,
  bytes: 2048,
  topFolders: [],
  lastPass: null,
}
check(
  'syncing line',
  mirror.statusLine({ ...base, state: { state: 'syncing', done: 40, total: 300 } }),
  'Syncing 40 of 300…',
)
check(
  'unavailable line',
  mirror.statusLine({ ...base, state: { state: 'unavailable', reason: 'the drive is away' } }),
  'Not available: the drive is away.',
)
check(
  'first pass not done',
  mirror.statusLine({ ...base, state: 'idle' }),
  '3 files, 2.0 KB. Not synced yet.',
)
check(
  'the held-back sentence says nothing was removed',
  mirror.heldBackSentence({ deletesLocal: 0, trashesRemote: 24, present: 30 }),
  '24 files disappeared on this computer at once. Nothing was removed.',
)
check(
  'a conflict names both files without folders',
  mirror.conflictSentence({ path: 'Docs/r.docx', conflictPath: 'Docs/r (conflict).docx' }),
  'Kept both: r.docx and r (conflict).docx',
)
ok('an old server is "too old"', mirror.tooOld('unknown_command') && !mirror.tooOld('locked'))
check(
  'a saved cap that is not offered is added in order',
  mirror.sizeCapChoices(200).map((c) => c.mb),
  [null, 100, 200, 500, 1024, 5120],
)

// ── the restart notice's contact checks ───────────────────────────────

ok('an address is plausible', wake.plausibleEmail('a@b.example'))
for (const bad of [
  '',
  'a',
  'a@b',
  'a@b,c@d.example',
  'a b@c.example',
  'a@@b.example',
  'a@b.',
  'a@b.example\r\nBcc: x',
]) {
  ok(`"${bad.replace(/\r\n/g, '\\r\\n')}" is not an address`, !wake.plausibleEmail(bad))
}
ok(
  'offered when either channel is on',
  wake.wakeOffered({ ntfyAvailable: false, emailAvailable: true }),
)
ok(
  'not offered when neither is',
  !wake.wakeOffered({ ntfyAvailable: false, emailAvailable: false }),
)
check(
  'a test says which got through',
  wake.testSentence([
    { channel: 'ntfy', sent: true },
    { channel: 'email', sent: false },
  ]),
  'Sent by ntfy. Email did not get through.',
)

// ── the page's sources never reach for the vault's door ───────────────

const here = dirname(fileURLToPath(import.meta.url))
const src = join(here, '..', 'src')
const pages = readdirSync(join(src, 'components'))
  .filter((f) => /^(Admin.*|ServerPanel)\.svelte$/.test(f))
  .map((f) => join(src, 'components', f))
pages.push(join(src, 'lib', 'admin.svelte.ts'), join(src, 'lib', 'admin.ts'))
ok('the page has its components', pages.length >= 10)
for (const file of pages) {
  const text = readFileSync(file, 'utf8')
  ok(
    `${file.split('/').pop()} does not call the vault's door`,
    !/\bapi\.call\(|\bcallCommand\b/.test(text),
  )
}

await close()
finish('admin')
