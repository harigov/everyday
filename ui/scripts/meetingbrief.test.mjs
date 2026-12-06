// `lib/taskperson.ts`: reading somebody typed into a task's "Raise with" field.
//
// It has to come out as the core's `TaskPerson::said` makes it -- the cases
// below are the ones `parse_attendee`'s own test in `meeting/identify.rs`
// holds, and what `said` does with them -- because the brief before a meeting
// finds the person among its guests by address as well as by name. A
// `Jake Smith <jake@acme.com>` kept whole as a name would never be found.

import { load, makeCheck } from './harness.mjs'

const { check, finish } = makeCheck()

const { module: m, close } = await load('/src/lib/taskperson.ts')

// ── as the core reads an attendee ────────────────────────────────────────

check('a name and an address', m.parseAttendee('Petra Raman <petra@x.com>'), {
  name: 'Petra Raman',
  email: 'petra@x.com',
})
check('a quoted name keeps its comma', m.parseAttendee('"Raman, Petra" <p@x.com>'), {
  name: 'Raman, Petra',
  email: 'p@x.com',
})
check('a mailto: address', m.parseAttendee('mailto:p@x.com'), { email: 'p@x.com' })
check('a bare address', m.parseAttendee('p@x.com'), { email: 'p@x.com' })
check('a bare name', m.parseAttendee('Petra Raman'), { name: 'Petra Raman' })
check('nothing', m.parseAttendee(''), {})
check('only spaces', m.parseAttendee('   '), {})
check('an address in angle brackets alone', m.parseAttendee('<p@x.com>'), { email: 'p@x.com' })
check('a mailto: inside the brackets', m.parseAttendee('Petra <mailto:P@X.com>'), {
  name: 'Petra',
  email: 'p@x.com',
})
check('addresses are lower-cased', m.parseAttendee('Petra <Petra@X.COM>').email, 'petra@x.com')
check('names are not', m.parseAttendee('PETRA <p@x.com>').name, 'PETRA')
check('an opening bracket with no close is a name', m.parseAttendee('Petra <p@x.com'), {
  name: 'Petra <p@x.com',
})
check('an at-sign in a phrase is a name', m.parseAttendee('lunch @ noon'), { name: 'lunch @ noon' })

// ── as a person is stored ────────────────────────────────────────────────

check('Jake', m.personSaid('Jake'), { name: 'Jake' })
check('Jake, with room around him', m.personSaid('  Jake  '), { name: 'Jake' })
check('a name and an address', m.personSaid('Jake Smith <jake@acme.com>'), {
  name: 'Jake Smith',
  email: 'jake@acme.com',
})
check('a bare address is its own name', m.personSaid('Jake@Acme.com'), {
  name: 'jake@acme.com',
  email: 'jake@acme.com',
})
check('an address in brackets is its own name', m.personSaid('<jake@acme.com>'), {
  name: 'jake@acme.com',
  email: 'jake@acme.com',
})
check('nothing typed is no name', m.personSaid('').name, '')
check('empty brackets are no name', m.personSaid('<>').name, '')

await close()
finish('meetingbrief')
