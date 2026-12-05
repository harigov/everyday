// Pairing and invitation links: a pasted `jatayu://pair?` or `jatayu://enroll?`
// link enables Connect, anything else does not, and an invitation is read for
// the fields the join form fills. See `lib/pairing.ts`.

import { load, makeCheck } from './harness.mjs'

const { module, close } = await load('/src/lib/pairing.ts')
const { isPairingLink, parseEnrollLink } = module
const { check, ok, finish } = makeCheck()

ok('a pairing link', isPairingLink('jatayu://pair?host=a:1&code=X'))
ok('with space around it', isPairingLink('  jatayu://pair?host=a:1&code=X \n'))
ok('wrapped in angle brackets', isPairingLink('<jatayu://pair?host=a:1&code=X>'))
ok('not a web address', !isPairingLink('https://example.com/pair?host=a:1'))
ok('not another of our addresses', !isPairingLink('jatayu://mail/img/m/t'))
ok('not nothing', !isPairingLink(''))
ok('an invitation link', isPairingLink('jatayu://enroll?host=a:1&code=X&user=ann&name=Home'))
check(
  'an invitation link is read for its code, name and server',
  parseEnrollLink('<jatayu://enroll?host=a%3A1&fp=ab&code=C0DE&user=ann&name=Home%20Server>'),
  { code: 'C0DE', user: 'ann', name: 'Home Server' },
)
check('a pairing link is not an invitation', parseEnrollLink('jatayu://pair?host=a:1&code=X'), null)
check('an invitation with no code', parseEnrollLink('jatayu://enroll?host=a:1'), {
  code: '',
  user: '',
  name: '',
})

finish('pairing')
await close()
