// Pairing and invitation links: what the connect screen checks before it
// sends one to the shell.

/** How a pairing link copied from a Jatayu computer begins. */
const PAIRING_LINK = 'jatayu://pair?'

/** How an invitation copied from the administrator of a shared server begins. */
const ENROLL_LINK = 'jatayu://enroll?'

/**
 * Whether `link` looks like a pairing or invitation link. Only a first check,
 * for enabling a button: the shell reads the link properly when it is sent
 * (`jatayu_server::pairing::parse`), and says what is wrong with one it
 * cannot use, so this errs on letting it through -- including a link a mail
 * client wrapped in angle brackets, which the parser unwraps.
 */
export function isPairingLink(link: string): boolean {
  const text = link.trim().replace(/^</, '')
  return text.startsWith(PAIRING_LINK) || text.startsWith(ENROLL_LINK)
}

/** What an invitation link carries for the join form. */
export interface EnrollLink {
  /** The one-time invitation code; empty when the link has none. */
  code: string
  /** The name the person was invited as. */
  user: string
  /** What the server is called. */
  name: string
}

/**
 * Read an invitation link (`jatayu://enroll?host=..&fp=..&code=..&user=..&name=..`)
 * for the fields the join form asks for, so the person need not retype them.
 * Null for anything that is not one. The shell reads the same link properly
 * (host, certificate) when Join is pressed; this only fills the form.
 */
export function parseEnrollLink(link: string): EnrollLink | null {
  const text = link.trim().replace(/^</, '').replace(/>$/, '')
  if (!text.startsWith(ENROLL_LINK)) return null
  const query = new URLSearchParams(text.slice(ENROLL_LINK.length))
  return {
    code: query.get('code') ?? '',
    user: query.get('user') ?? '',
    name: query.get('name') ?? '',
  }
}
