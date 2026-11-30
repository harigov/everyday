// The wizard's pure rules for the Apps and Devices steps and the Connect
// screen's found servers (`components/onboarding/setup-helpers.ts`): what an
// interest is searched for, the link a found server becomes, and the commands
// a household server needs. A wrong link or a quoted path fails quietly: the
// shell says "bad link" or a command runs on the wrong folder.

import assert from 'node:assert/strict'
import { load } from './harness.mjs'

const {
  modules: [h],
  close,
} = await load(['/src/components/onboarding/setup-helpers.ts'])

// Chips read as words, the typed particulars split on commas, each once.
assert.deepEqual(h.interestTerms(['scifi', 'chess'], 'Seahawks, chess , '), [
  'science fiction',
  'chess',
  'Seahawks',
])
assert.deepEqual(h.interestTerms(['formula-one'], ''), ['formula one'])
assert.equal(h.interestTerms([], 'a,b,c,d,e,f,g,h').length, h.MAX_INTEREST_TERMS)

const personal = {
  name: 'Study Mac',
  host: '100.64.0.5:7397',
  via: 'tailnet',
  fingerprint: 'ab:cd',
  multiUser: false,
  locked: false,
}
const link = h.foundServerLink(personal, ' 123456 ')
assert.ok(link.startsWith('jatayu://pair?'))
const q = new URLSearchParams(link.slice('jatayu://pair?'.length))
assert.equal(q.get('host'), '100.64.0.5:7397')
assert.equal(q.get('fp'), 'ab:cd')
assert.equal(q.get('name'), 'Study Mac')
assert.equal(q.get('code'), '123456')
assert.equal(new URLSearchParams(h.foundServerLink(personal).split('?')[1]).has('code'), false)

const household = { ...personal, multiUser: true }
assert.ok(h.foundServerLink(household, '999').startsWith('jatayu://enroll?'))
assert.equal(h.foundServerLink(household, '999').includes('code'), false)

// A server found on the local network is only a claim: no link is built from
// what the probe saw, personal or household.
assert.equal(h.foundServerLink({ ...personal, via: 'lan' }, '123456'), '')
assert.equal(h.foundServerLink({ ...household, via: 'lan' }), '')

assert.equal(h.shellQuote("it's here"), `'it'\\''s here'`)
const cmds = h.householdCommands('/home/a b/vault', 'hari', '~/srv')
assert.equal(cmds[0], "jatayu admin init --adopt '/home/a b/vault' --handle hari")
assert.equal(cmds[1], 'jatayu serve --multi-user --root ~/srv')
assert.match(
  h.householdCommands('', '', '')[0],
  /--adopt "<path to this vault>" --handle <a sign-in name>/,
)

await close()
console.log('onboarding-ua2: ok')
