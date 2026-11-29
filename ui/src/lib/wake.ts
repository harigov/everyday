// "Tell me when the server restarts": how a person on a shared server is
// reached while their vault is locked.
//
// Mirrors `jatayu_server::wire::{ContactView, SetContact}`. The server holds
// the contact in its clear directory, because it has to send the notice while
// nothing of theirs can be read, and what it sends is fixed: that the server
// restarted. Never anything from the vault.

/** What the server says about how this person is reached. */
export interface WakeContact {
  /** The topic to subscribe to in the ntfy app; the server makes it, it is a secret. */
  ntfyTopic?: string | null
  /** The administrator's ntfy address, for the "add this server" line. */
  ntfyServer?: string | null
  email?: string | null
  remindHours?: number | null
  /** What the administrator has switched on, so the page hides what cannot work. */
  ntfyAvailable: boolean
  emailAvailable: boolean
  serverName: string
}

/** A change to ask for. A field left out stays as it is. */
export interface WakeChange {
  /** True makes a topic if there is none; false removes it. */
  ntfy?: boolean
  /** An address, or `''` to clear it. */
  email?: string
  remindHours?: number
}

/** How one channel did when tested. */
export interface WakeOutcome {
  channel: 'ntfy' | 'email'
  sent: boolean
  error?: string | null
}

export interface WakeTest {
  outcomes: WakeOutcome[]
}

/** Whether there is anything the administrator has set up, so the section is worth drawing. */
export function wakeOffered(c: Pick<WakeContact, 'ntfyAvailable' | 'emailAvailable'>): boolean {
  return c.ntfyAvailable || c.emailAvailable
}

/** Whether `raw` could be an address: one `@`, no spaces or separators. The server decides the rest. */
export function plausibleEmail(raw: string): boolean {
  const s = raw.trim()
  if (s === '' || s.length > 254) return false
  // eslint-disable-next-line no-control-regex
  if (/[\s\u0000-\u001f<>,;"]/.test(s)) return false
  const [local, domain, ...rest] = s.split('@')
  return (
    rest.length === 0 &&
    !!local &&
    domain !== undefined &&
    domain.includes('.') &&
    !domain.endsWith('.')
  )
}

/** The line under a test: which channels got it and which did not. */
export function testSentence(outcomes: WakeOutcome[]): string {
  if (outcomes.length === 0) return 'Nothing is switched on to test.'
  return outcomes
    .map((o) => {
      const how = o.channel === 'ntfy' ? 'ntfy' : 'email'
      return o.sent
        ? `Sent by ${how}.`
        : `${how === 'ntfy' ? 'ntfy' : 'Email'} did not get through.`
    })
    .join(' ')
}
