// Behaviour checks for the pure rules behind Settings → Accounts -- see
// `src/lib/accounts.ts`.

import assert from 'node:assert/strict'
import { load } from './harness.mjs'

const { module: accounts, close } = await load('/src/lib/accounts.ts')
const {
  DEFAULT_AGENT_ACCESS,
  NO_AGENT_ACCESS,
  signInArgs,
  validateCustomEndpoint,
  statusLabel,
  diffAccess,
  accessEqual,
  providerLabel,
  endpointOf,
  speechEndpointOf,
  speechProviderLabel,
  providersLabel,
  isPasswordAuth,
  mailNotifyOf,
  mailNotifyForChoice,
  withChosen,
  MAIL_NOTIFY_CHOICES,
} = accounts

// ── signInArgs ────────────────────────────────────────────────────────

const oauth = {
  authUrl: 'https://accounts.google.com/o/oauth2/v2/auth',
  tokenUrl: 'https://oauth2.googleapis.com/token',
  mailScopes: ['https://mail.google.com/'],
  calendarScopes: ['https://www.googleapis.com/auth/calendar.readonly'],
}

const mailOnly = signInArgs(oauth, { mail: true, calendar: false }, 'client-1', 'me@gmail.com')
assert.deepEqual(mailOnly.scopes, ['https://mail.google.com/'], 'calendar off asks for mail alone')
assert.equal(mailOnly.clientId, 'client-1')
assert.equal(mailOnly.loginHint, 'me@gmail.com')
assert.equal(mailOnly.clientSecret, undefined, 'no secret when none is given')

const withCalendar = signInArgs(
  oauth,
  { mail: true, calendar: true },
  'client-1',
  'me@gmail.com',
  'shh',
)
assert.deepEqual(
  withCalendar.scopes,
  ['https://mail.google.com/', 'https://www.googleapis.com/auth/calendar.readonly'],
  'calendar on widens the scope list',
)
assert.equal(withCalendar.clientSecret, 'shh')

// ── validateCustomEndpoint ───────────────────────────────────────────────

const tls = (host, port) => ({ host, port, security: 'tls' })

assert.match(
  validateCustomEndpoint(tls('', 993), tls('smtp.example.test', 587)) ?? '',
  /incoming/,
  'a blank IMAP host is refused',
)
assert.match(
  validateCustomEndpoint(tls('imap.example.test', 993), tls('', 587)) ?? '',
  /outgoing/,
  'a blank SMTP host is refused',
)
assert.match(
  validateCustomEndpoint(tls('imap.example.test', 0), tls('smtp.example.test', 587)) ?? '',
  /port/,
  'a port of zero is refused',
)
assert.match(
  validateCustomEndpoint(tls('imap.example.test', 993), tls('smtp.example.test', 99_999)) ?? '',
  /port/,
  'a port above 65535 is refused',
)
assert.equal(
  validateCustomEndpoint(tls('imap.example.test', 993), tls('smtp.example.test', 587)),
  null,
  'a filled-in, in-range pair is fine',
)

// ── statusLabel ───────────────────────────────────────────────────────

assert.deepEqual(statusLabel({ type: 'ok' }), { label: 'Ok', detail: null, tone: 'ok' })
assert.deepEqual(statusLabel({ type: 'needsSignIn', reason: 'not yet signed in' }), {
  label: 'Needs sign-in',
  detail: 'not yet signed in',
  tone: 'warn',
})
assert.deepEqual(statusLabel({ type: 'error', message: 'the server refused the connection' }), {
  label: 'Error',
  detail: 'the server refused the connection',
  tone: 'error',
})

// ── diffAccess / accessEqual ─────────────────────────────────────────────

assert.deepEqual(diffAccess(DEFAULT_AGENT_ACCESS, DEFAULT_AGENT_ACCESS), [])
assert.ok(accessEqual(DEFAULT_AGENT_ACCESS, { ...DEFAULT_AGENT_ACCESS }))
assert.deepEqual(diffAccess(DEFAULT_AGENT_ACCESS, { ...DEFAULT_AGENT_ACCESS, send: true }), [
  'send',
])
assert.deepEqual(diffAccess(DEFAULT_AGENT_ACCESS, NO_AGENT_ACCESS), [
  'read',
  'draft',
  'edit',
  'remove',
  'archive',
])
assert.ok(!accessEqual(DEFAULT_AGENT_ACCESS, NO_AGENT_ACCESS))

// ── providerLabel ─────────────────────────────────────────────────────

assert.equal(providerLabel(null), 'OpenAI')
assert.equal(providerLabel(''), 'OpenAI')
assert.equal(providerLabel('http://localhost:11434/v1'), 'Ollama')
assert.equal(providerLabel('https://openrouter.ai/api/v1'), 'OpenRouter')
assert.equal(
  providerLabel('https://my-company-gateway.example.com/v1'),
  'my-company-gateway.example.com',
  'an unknown endpoint is named by its host',
)
assert.equal(providerLabel('not a url'), 'not a url', 'an unparsable value is echoed back')

// ── endpointOf ────────────────────────────────────────────────────────
//
// The same table as `the_endpoint_is_spelt_as_the_interface_spells_it` in
// crates/jatayu-core/src/llm.rs: a model key is stored under the Rust
// side's string, so the pane can only say a card has one if it spells the
// endpoint identically.

for (const [baseUrl, want] of [
  [null, 'https://api.openai.com/v1'],
  ['', 'https://api.openai.com/v1'],
  ['https://openrouter.ai/api/v1', 'https://openrouter.ai/api/v1'],
  ['https://openrouter.ai/api/v1/', 'https://openrouter.ai/api/v1'],
  ['http://localhost:11434/v1//', 'http://localhost:11434/v1'],
  [' https://openrouter.ai/api/v1 ', 'https://openrouter.ai/api/v1'],
  ['/', 'https://api.openai.com/v1'],
]) {
  assert.equal(endpointOf(baseUrl), want, `endpointOf(${JSON.stringify(baseUrl)})`)
}

// ── speechEndpointOf ──────────────────────────────────────────────────
//
// `TranscriberConfig::endpoint` in crates/jatayu-core/src/speech.rs: the
// speech model's key is filed under it, and OpenAI speech must spell OpenAI's
// address exactly as an OpenAI language model does, or the two would be two
// keys.

assert.equal(speechEndpointOf({ type: 'openAi', model: 'gpt-4o-transcribe' }), endpointOf(null))
assert.equal(
  speechEndpointOf({ type: 'google', model: 'gemini-2.5-flash' }),
  'https://generativelanguage.googleapis.com/v1beta',
)
assert.equal(
  speechEndpointOf({ type: 'compatible', baseUrl: 'http://localhost:8000/v1/', model: 'w' }),
  'http://localhost:8000/v1',
)
assert.equal(speechEndpointOf({ type: 'compatible', baseUrl: ' ', model: 'w' }), null)
assert.equal(speechEndpointOf({ type: 'local', model: 'parakeetV3' }), null, 'sent nothing')
assert.equal(speechProviderLabel({ type: 'local', model: 'whisperTurbo' }), 'this computer')
assert.equal(
  speechProviderLabel({ type: 'compatible', baseUrl: '', model: 'w' }),
  'a compatible server',
  'no address yet is not OpenAI',
)

// ── providersLabel ────────────────────────────────────────────────────

const at = (baseUrl) => ({
  provider: 'openAi',
  baseUrl,
  model: 'm',
  temperature: null,
  maxTokens: null,
})
assert.equal(providersLabel(null), 'OpenAI')
assert.equal(providersLabel({ large: null, medium: at(null), small: at(null) }), 'OpenAI')
assert.equal(
  providersLabel({
    large: at('https://openrouter.ai/api/v1'),
    medium: at(null),
    small: at('http://localhost:11434/v1'),
  }),
  'OpenRouter, OpenAI and Ollama',
  'every tier can carry mail, so the sentence names every provider once',
)

// ── isPasswordAuth ────────────────────────────────────────────────────

assert.ok(isPasswordAuth({ type: 'password', username: 'me@fastmail.com' }))
assert.ok(
  !isPasswordAuth({
    type: 'oAuth',
    clientId: '',
    authUrl: '',
    tokenUrl: '',
    scopes: [],
  }),
)

// ── Which new mail raises a notification ─────────────────────────────

assert.deepEqual(mailNotifyOf({}), { type: 'important' }, 'an account that never chose')
assert.deepEqual(mailNotifyOf({ mailNotify: { type: 'off' } }), { type: 'off' })
assert.deepEqual(
  MAIL_NOTIFY_CHOICES.map((c) => c.type).sort(),
  ['all', 'categories', 'important', 'off', 'replies'],
  'every rule is on offer',
)

const important = { type: 'important' }
assert.deepEqual(mailNotifyForChoice('all', important), { type: 'all' })
assert.deepEqual(
  mailNotifyForChoice('categories', important),
  { type: 'categories', tabs: ['priority', 'important'], sorted: [] },
  'choosing categories starts from what important means',
)
assert.deepEqual(
  mailNotifyForChoice('categories', { type: 'all' }).tabs,
  ['priority', 'important', 'other', 'newsletter', 'promotion', 'notification'],
  'and from everything, for somebody asking for everything',
)
for (const quiet of ['off', 'replies']) {
  assert.deepEqual(
    mailNotifyForChoice('categories', { type: quiet }).tabs,
    [],
    `and from nothing, coming from ${quiet}`,
  )
}
const picked = { type: 'categories', tabs: ['other'], sorted: ['bills'] }
assert.equal(
  mailNotifyForChoice('categories', { type: 'all' }, picked),
  picked,
  'a pick from a moment ago comes back',
)

assert.deepEqual(withChosen(['a'], 'b', true), ['a', 'b'])
assert.deepEqual(withChosen(['a', 'b'], 'a', false), ['b'])
assert.deepEqual(withChosen(['a'], 'a', true), ['a'], 'ticked once')

await close()
console.log('accounts: all checks passed')
