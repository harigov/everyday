// The small pure rules behind the wizard's Accounts, Apps and Devices steps and
// the Connect screen's "Found nearby" list. Kept apart from the components so
// `scripts/onboarding-ua2.test.mjs` can load them without a compiler.

import type { FoundServer } from '../../lib/types'

/**
 * What a chip id from the interview is searched for as. A chip's id is a
 * slug, which is not always what somebody would type into a directory
 * ("sci-fi" finds more than "scifi"); anything not listed is its own id with
 * the dashes read as spaces.
 */
const INTEREST_WORDS: Record<string, string> = {
  scifi: 'science fiction',
  'sci-fi': 'science fiction',
  tech: 'technology',
  film: 'movies',
  films: 'movies',
  movie: 'movies',
  cooking: 'cooking recipes',
  fitness: 'fitness health',
  diy: 'DIY projects',
  ai: 'artificial intelligence',
}

/** How many searches the Feed step makes; each is a request to a public directory. */
export const MAX_INTEREST_TERMS = 6

/** The words to search the feed directories for: chips first, then the
 *  particulars the person typed (split on commas), each once, no more than
 *  `MAX_INTEREST_TERMS` of them. */
export function interestTerms(chips: readonly string[], more: string): string[] {
  const words = [
    ...chips.map((id) => INTEREST_WORDS[id.toLowerCase()] ?? id.replace(/[-_]+/g, ' ')),
    ...more.split(','),
  ]
  const seen = new Set<string>()
  const out: string[] = []
  for (const raw of words) {
    const word = raw.trim()
    const key = word.toLowerCase()
    if (!word || seen.has(key)) continue
    seen.add(key)
    out.push(word)
  }
  return out.slice(0, MAX_INTEREST_TERMS)
}

/** The link the Connect screen builds for a server found nearby, or '' when
 *  none may be built.
 *
 *  Only a server found on the tailnet qualifies: its address is vouched for by
 *  Tailscale's own keys, so the fingerprint the probe saw is the real
 *  computer's. A server found on the local network (`via: 'lan'`) is only a
 *  claim -- anybody on the same Wi-Fi can announce a fake one with a
 *  certificate of their own -- and pinning what the probe saw would send the
 *  one-time code, or a person's password, to them. For those the answer is
 *  '' and the person pastes a link copied from the real computer.
 *
 *  A personal server's link still needs its one-time `code`; a household
 *  server's is an invitation link, which takes the code and name in the join
 *  form instead. */
export function foundServerLink(server: FoundServer, code = ''): string {
  if (server.via !== 'tailnet') return ''
  const base = server.multiUser ? 'jatayu://enroll?' : 'jatayu://pair?'
  const query = new URLSearchParams({ host: server.host, fp: server.fingerprint })
  if (server.name) query.set('name', server.name)
  if (!server.multiUser && code.trim()) query.set('code', code.trim())
  return base + query.toString()
}

/** Quote `text` for a POSIX shell, so a path with spaces pastes as one word. */
export function shellQuote(text: string): string {
  return `'${text.replace(/'/g, `'\\''`)}'`
}

/** The commands that turn this vault into a household server, in order. */
export function householdCommands(vaultPath: string, handle: string, root: string): string[] {
  const vault = vaultPath.trim() || '<path to this vault>'
  return [
    `jatayu admin init --adopt ${vault.startsWith('<') ? `"${vault}"` : shellQuote(vault)} --handle ${handle.trim() || '<a sign-in name>'}`,
    `jatayu serve --multi-user --root ${root.trim() || '<server folder>'}`,
    'jatayu users add <name>',
  ]
}
