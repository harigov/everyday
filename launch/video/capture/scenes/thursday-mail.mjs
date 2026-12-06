// Thursday 16:20 in Mail: staging for thu-mail.
//
// The mock mail seed is a generic team inbox with real brands in it (GitHub,
// Figma, Amazon, The Economist...), addresses at gmail.com, an account called
// "Personal Gmail", and Ana Ferreira only in Spam. Rather than touch `ui/`,
// the served modules are rewritten in flight for this browser context only
// (`context.route`): fictional senders, an illustrator's subjects, Sam's own
// addresses, Ana at ferreira.studio -- and a handle on the live seed, so a
// thread can be added that holds only Ana's new message. Each edit must
// apply, or the run stops: a silent miss would put a real brand on film.

/** A literal in the served JS, whichever quotes oxc printed it with. */
function lit(s) {
  const esc = s.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')
  return new RegExp(`(["'])${esc}\\1`, 'g')
}
/** Replace a quoted literal by another (keeping the quotes). */
const L = (from, to) => [lit(from), (_m, q) => `${q}${to}${q}`, from]
/** Replace raw text everywhere it occurs (domains inside longer strings). */
const T = (from, to) => [new RegExp(from.replace(/[.*+?^${}()|[\]\\]/g, '\\$&'), 'g'), to, from]

const OWN = [T('me@gmail.com', 'sam@weatherby.studio'), T('me@fastmail.com', 'sam@weatherby.me')]
const ANA = [T('ana@example.com', 'ana@ferreira.studio')]

export const REWRITES = [
  {
    path: /\/src\/lib\/mock-mail\.ts(\?|$)/,
    edits: [
      ...OWN,
      ...ANA,
      // Automated senders: fictional names and domains.
      L('GitHub', 'Folio'),
      T('notifications@github.com', 'notifications@folio.example.com'),
      T('reply.github.com', 'reply.folio.example.com'),
      T('https://github.com/', 'https://folio.example.com/'),
      L('Figma', 'Sketchroom'),
      T('notify@figma.com', 'notify@sketchroom.example.com'),
      L('Amazon', 'Papelaria Central'),
      T('shipment-tracking@amazon.example.com', 'shipping@papelaria.example.com'),
      L('Stripe', 'Ledgerly'),
      T('receipts@stripe.example.com', 'receipts@ledgerly.example.com'),
      L('The Economist', 'The Long Read Weekly'),
      T('economist.example.com', 'longread.example.com'),
      L('Linear', 'Tasklane'),
      T('notify@linear.app', 'notify@tasklane.example.com'),
      L('National Rail', 'Lisbon Transit'),
      T('nationalrail.example.com', 'transit.example.com'),
      L('Companies House', 'Tax Office'),
      T('companieshouse.example.com', 'taxoffice.example.com'),
      L('The Morning Edition', 'The Morning Sketch'),
      T('morning-edition.example.com', 'morning-sketch.example.com'),
      L('Claude Desktop', 'Desk client'),
      L('Claude Code', 'Code client'),
      // Subjects: a freelance illustrator's week, not a team's sprint.
      L('A new pull request needs your review', 'New comment on your portfolio'),
      L('Issue assigned to you', 'A card was assigned to you'),
      L('Confirmation statement due', 'Quarterly return due'),
      L('Re: Q3 numbers — one more pass', 'Re: chapter four sketches — one more pass'),
      L('Design review moved to Thursday', 'Cover review moved to Thursday'),
      L('Can you look at the deploy before I do', 'Can you look at the proofs before I send them'),
      L('Notes from the client call', 'Notes from the publisher call'),
      L('Re: the migration plan', 'Re: the picture book schedule'),
      L('Onboarding doc needs a second pair of eyes', 'The festival poster brief, for a second look'),
      L('Re: renewal — a few questions', 'Re: licence terms — a few questions'),
      L('Interview debrief: the 2pm candidate', 'Portfolio review: the 2pm slot'),
      L('Need your sign-off on the renewal before Friday', 'Need your sign-off on the cover before Friday'),
      L('Legal are waiting on this one, sorry to chase —', 'The printer is waiting on this one, sorry to chase —'),
      L("Ana's birthday — thoughts?", 'Picnic on Sunday — thoughts?'),
    ],
    // A handle on the live seed for staging (this context only).
    append: '\nexport const __film = { seed, drafts, ME, mailboxId, nextId };\n',
  },
  {
    path: /\/src\/lib\/mock\.ts(\?|$)/,
    edits: [
      ...OWN,
      ...ANA,
      L('Personal Gmail', 'Studio'),
      [/displayName: (["'])Fastmail\1/g, (_m, q) => `displayName: ${q}Personal${q}`, 'displayName: Fastmail'],
      L('<p>Sent from Fastmail</p>', ''),
    ],
  },
  { path: /\/src\/lib\/mock-mailwrite\.ts(\?|$)/, edits: [...OWN] },
]

/** Install every rewrite on `context`. Call before the page (re)loads. */
export async function installRewrites(context, rewrites = REWRITES) {
  for (const { path, edits, append } of rewrites) {
    await context.route(path, async (route) => {
      const res = await route.fetch()
      let js = await res.text()
      for (const [re, to, label] of edits) {
        re.lastIndex = 0
        if (!re.test(js)) throw new Error(`rewrite missed ${label} in ${route.request().url()}`)
        re.lastIndex = 0
        js = js.replace(re, to)
      }
      if (append) js += append
      await route.fulfill({ response: res, body: js, headers: { ...res.headers(), 'content-type': 'text/javascript' } })
    })
  }
}

// ── What is said ────────────────────────────────────────────────────────

export const ANA_ADDR = { name: 'Ana Ferreira', email: 'ana@ferreira.studio' }
export const SUBJECT = 'Today'
export const ANA_HTML =
  '<p>Hi Sam,</p>' +
  '<p>Lovely chat today! When can we pick this up next week — and what was that Seneca thing you mentioned?</p>' +
  '<p>Ana</p>'
export const ASK = 'Draft a reply: two times next week, the Seneca point, and a link to the letter.'
export const LETTER_URL = 'https://en.wikisource.org/wiki/Moral_letters_to_Lucilius/Letter_1'
/** The body_html the model writes for draft_reply: paragraphs. */
export const DRAFT_HTML =
  '<p>Hi Ana, lovely to see you too. Tuesday at 10:00 or Wednesday at 15:00 both work for me.</p>' +
  '<p>The Seneca thing: he argues we don’t lack time, we waste it — the trick is to claim it back. ' +
  `It’s his first letter, On saving time: <a href="${LETTER_URL}">${LETTER_URL.replace('https://', '')}</a></p>` +
  '<p>Sam</p>'
export const REPLY =
  'Drafted a reply to Ana, under her email: Tuesday at 10:00 or Wednesday at 15:00 (both free on your calendar), ' +
  'Seneca’s point in a sentence, and a link to his first letter, On saving time. It’s not sent — have a look first.'

/**
 * `compose::paragraphs_as_lines` (crates/jatayu-core/src/mail/compose.rs), as
 * run_draft_reply applies it before saving: an empty <p></p> between two
 * paragraphs that touch, since the editor takes a <p> for a line.
 */
export function paragraphsAsLines(html) {
  return html.replace(/<\/p>\s*<p>/g, '</p><p></p><p>')
}
