// The mock answers for writing help -- `suggest_replies`, `draft_with_ai`
// and `improve_writing` -- so the interface can be driven in a browser
// without a model behind it. Each keeps the shape of a short, plain email
// rather than anything that reads as generated: a greeting, a line or two,
// a sign-off, the same as `mock-mail.ts`'s own seeded messages do. And what
// writing help has learned from the replies sent -- `voice_learning` and the
// two commands that change it.

import { htmlToPlainText, splitQuoted, splitSignature } from './mailwrite'
import { mockGetThread, mockListDrafts, mockMailWriting } from './mock-mail'
import { VaultError } from './types'
import type {
  DraftCheckReport,
  DraftCheckResult,
  ImproveMode,
  MailMessageDetail,
  NeedsReply,
  ReplySuggestion,
  ReplySuggestions,
  ThreadId,
  VoiceLearningView,
  WrittenText,
} from './types'

/**
 * The two seeded accounts' own addresses (`mock.ts`'s `acct-google` and
 * `acct-fastmail`), named here rather than looked up: `mock.ts` already
 * imports the three functions below, so reaching back into it -- or into
 * `mock-mail.ts`'s own unexported `ME` -- for an account's address would be
 * this pair's one circular import. Two short-lived string literals cost
 * less than that.
 */
const MOCK_OWN_ADDRESSES = new Set(['me@gmail.com', 'me@fastmail.com'])

function isOwnAddress(email: string): boolean {
  return MOCK_OWN_ADDRESSES.has(email.trim().toLowerCase())
}

function delay(ms: number): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, ms))
}

function firstName(message: MailMessageDetail): string {
  const name = message.from.name.trim()
  return name ? name.split(' ')[0]! : message.from.email.split('@')[0]!
}

/** Plain lines, each its own paragraph -- the same shape `quote_html`'s own
 *  `<p>` wrapping expects a draft's body in. */
function paragraphs(lines: string[]): string {
  return lines.map((l) => `<p>${l}</p>`).join('')
}

/** `needs_reply`: the backend's free rules (`mailfollowup::waits_on_reply`),
 *  then what the follow-up pass decided, then a stand-in for the decision
 *  model -- a question in the newest message -- after about as long as a
 *  provider takes to answer one. */
export async function mockNeedsReply(id: ThreadId): Promise<NeedsReply> {
  const { thread, messages } = mockGetThread(id)
  const newest = messages.at(-1)
  if (!newest || isOwnAddress(newest.from.email)) return { needed: false }
  const filed = newest.category ?? thread.category
  const addressed = [...newest.to, ...newest.cc].some((a) => isOwnAddress(a.email))
  if (
    filed === 'newsletter' ||
    filed === 'promotion' ||
    filed === 'notification' ||
    /no-?reply|notifications?@|alerts?@/i.test(newest.from.email) ||
    !addressed
  ) {
    return { needed: false }
  }
  if (thread.followUp?.message === newest.id) return { needed: thread.followUp.kind === 'reply' }
  await delay(300)
  return { needed: /\?/.test(`${newest.snippet} ${thread.subject}`) }
}

export async function mockSuggestReplies(id: ThreadId): Promise<ReplySuggestions> {
  // Long enough to see the shimmering placeholders this is answering for.
  // As the real command: nothing for a thread waiting on no reply.
  if (!(await mockNeedsReply(id)).needed) return { suggestions: [] }
  await delay(700)
  const { messages } = mockGetThread(id)
  const newest = messages.at(-1)
  if (!newest) return { suggestions: [] }
  const name = firstName(newest)
  const suggestions: ReplySuggestion[] = [
    {
      label: 'Sounds good',
      bodyText: `Sounds good, ${name} — let's go with that.`,
      bodyHtml: paragraphs([`Sounds good, ${name} — let's go with that.`]),
    },
    {
      label: 'Not this time',
      bodyText: `Thanks for thinking of me, ${name}, but I'll have to pass this time.`,
      bodyHtml: paragraphs([
        `Thanks for thinking of me, ${name}, but I'll have to pass this time.`,
      ]),
    },
    {
      label: 'A quick question',
      bodyText: `Before I answer — could you say a bit more about the timing?`,
      bodyHtml: paragraphs([`Before I answer — could you say a bit more about the timing?`]),
    },
  ]
  return { suggestions }
}

/** Up to two short sentences out of a free-form instruction -- "yes to
 *  Thursday, ask for the agenda" becomes two; "just checking in" becomes
 *  one, the same as somebody actually would. */
function sentencesFromInstruction(instruction: string): string[] {
  const clauses = instruction
    .split(/,| and /i)
    .map((c) => c.trim())
    .filter(Boolean)
  if (clauses.length === 0) return ['Just following up on this.']
  return clauses.slice(0, 2).map((c) => {
    const bare = c.replace(/\.$/, '')
    return `${bare.charAt(0).toUpperCase()}${bare.slice(1)}.`
  })
}

export async function mockDraftWithAi(opts: {
  account: string
  inReplyTo?: string | null
  instruction: string
  currentText?: string | null
  spoken?: boolean
}): Promise<WrittenText> {
  await delay(500)
  // Words dictated arrive with the fillers a person speaks with; the real
  // model is told to ignore them, so the stand-in drops the plainest ones.
  const instruction = opts.spoken
    ? opts.instruction.replace(/\b(um+|uh+|er+|you know)\b,?\s*/gi, '')
    : opts.instruction
  const lines = ['Hi,', ...sentencesFromInstruction(instruction), 'Best,']
  // Only a new message is given a subject, as the real model is asked.
  const subject = opts.inReplyTo ? undefined : subjectFromInstruction(instruction)
  return { bodyText: lines.join('\n'), bodyHtml: paragraphs(lines), ...(subject && { subject }) }
}

/** A few words naming what the message is about: the first clause of the
 *  instruction, cut at six words and capitalised -- what a model would give. */
function subjectFromInstruction(instruction: string): string {
  const clause = instruction.split(/[,.;]| and /i)[0]?.trim() ?? ''
  const words = clause.split(/\s+/).filter(Boolean).slice(0, 6).join(' ')
  return words ? words.charAt(0).toUpperCase() + words.slice(1) : ''
}

/** A small, visible rewrite per mode -- not a real model, but each mode
 *  still has to look like it did something different from the others. */
function transform(text: string, mode: ImproveMode): string {
  const trimmed = text.trim()
  switch (mode) {
    case 'polish':
      return trimmed.replace(/\s+/g, ' ').replace(/\s+([,.!?])/g, '$1')
    case 'shorter':
      return trimmed.split(/(?<=[.!?])\s+/)[0] || trimmed
    case 'longer':
      return (
        `${trimmed} I wanted to add a little more detail, ` +
        'so there is no doubt about what I mean.'
      )
    case 'friendlier':
      return `Hope you're doing well! ${trimmed} Thanks so much!`
    case 'formal':
      return trimmed
        .replace(/\bhi\b/gi, 'Dear')
        .replace(/\bhey\b/gi, 'Dear')
        .replace(/\bthanks\b/gi, 'Thank you')
        .replace(/\bcan't\b/gi, 'cannot')
        .replace(/\bdon't\b/gi, 'do not')
    case 'fix':
      return trimmed.replace(/(^|[.!?]\s+)i\b/g, (_m, p1: string) => `${p1}I`)
  }
}

export async function mockImproveWriting(opts: {
  account: string
  text: string
  mode: ImproveMode
  instruction?: string | null
}): Promise<WrittenText> {
  await delay(500)
  const text = transform(opts.text, opts.mode)
  return { bodyText: text, bodyHtml: paragraphs(text.split(/\n+/).filter(Boolean)) }
}

// ── What it has learned from the replies sent ──────────────────────────

/** `MAX_NOTES_CHARS` in `crates/jatayu-core/src/mail/learning.rs`. */
const MAX_NOTES_CHARS = 2_000

/** Nothing learned yet, as a vault starts. */
let learning: VoiceLearningView = { notes: '', learnedAt: null, repliesRead: 0, edited: false }

export function mockVoiceLearning(): VoiceLearningView {
  return { ...learning }
}

/** `save_voice_learning`: the notes as the person left them, or -- empty --
 *  everything learned forgotten, the count with it. */
export function mockSaveVoiceLearning(notes: string): VoiceLearningView {
  const kept = notes.trim()
  if (kept.length > MAX_NOTES_CHARS) {
    throw new VaultError(
      'invalid',
      `that is too long to go with every reply; keep it under ${MAX_NOTES_CHARS} characters`,
    )
  }
  if (!kept) {
    learning = { notes: '', learnedAt: null, repliesRead: 0, edited: false }
  } else if (kept !== learning.notes) {
    learning = { ...learning, notes: kept, edited: true, learnedAt: new Date().toISOString() }
  }
  return mockVoiceLearning()
}

/** What a pass "learns": the sort of rules a model writes about how somebody
 *  replies, a line each, the newest pass rewriting the whole set. */
const LEARNED_NOTES = [
  'Accepting: says yes in the first sentence, then the one reason.',
  'Declining: says no plainly, once, with one reason and no apology.',
  'Scheduling: turns down times before 10 and offers a time instead of asking for one.',
  'Thanking: signs off "Thanks" with colleagues and with nothing at all with family.',
  'Everything else: replies are short, two or three sentences, opening with the first name ("Petra,"), never "Hope you are well".',
]

/** `learn_from_replies`: refused, saying why, as the real pass is when
 *  learning is off; otherwise the notes rewritten, and a few more replies
 *  read. Takes a moment, the way a model does. */
export async function mockLearnFromReplies(): Promise<VoiceLearningView> {
  if (mockMailWriting().learn === false) {
    throw new VaultError(
      'invalid',
      'learning from your replies is switched off under Settings → Mail writing',
    )
  }
  await delay(900)
  const read = learning.repliesRead + 4 + (learning.repliesRead % 3)
  learning = {
    notes: LEARNED_NOTES.slice(0, Math.min(LEARNED_NOTES.length, 3 + (read % 3))).join('\n'),
    learnedAt: new Date().toISOString(),
    repliesRead: read,
    edited: false,
  }
  return mockVoiceLearning()
}

/** The mock's two mail accounts, by id, for finding a draft by its own: the
 *  store of drafts is `mock-mail.ts`'s, which lists them per account. Named
 *  here for the reason `MOCK_OWN_ADDRESSES` is. */
const MOCK_MAIL_ACCOUNTS = ['acct-google', 'acct-fastmail']

/**
 * `check_draft`: the checks Settings → Mail writing lists, put to a pretend
 * model about the draft as stored. None switched on: nothing to say, and no
 * wait. Writing help off for the account (Fastmail, here): `off`, and no
 * wait either. Otherwise a short pause, as a model takes, and a deterministic read
 * of the person's own words (not the quote under them, not the signature):
 * a check about tone or being friendly fails on "ASAP" or "!!!", one about
 * grammar or spelling on " teh " or a lone lowercase " i ", and any other
 * passes.
 */
export async function mockCheckDraft(id: string): Promise<DraftCheckReport> {
  const checks = (mockMailWriting().sendChecks ?? [])
    .filter((c) => c.on !== false)
    .map((c) => c.text.trim())
    .filter(Boolean)
  if (checks.length === 0) return { results: [] }

  const draft = MOCK_MAIL_ACCOUNTS.flatMap((a) => mockListDrafts(a)).find((d) => d.id === id)
  if (!draft) throw new VaultError('notFound', 'no such draft')
  // Writing help is off on the Fastmail account, as `mock.ts` seeds it. The
  // real command says so with `off` -- in the words `MailAiRefusal::message`
  // gives -- and asks no model, so there is no wait.
  if (draft.accountId === 'acct-fastmail') {
    return {
      results: [],
      off:
        'me@fastmail.com does not have writing help switched on. Turn it on in ' +
        'Settings → AI features → Mail.',
    }
  }
  await delay(600)

  const words = htmlToPlainText(splitSignature(splitQuoted(draft.bodyHtml).own).words)
  // Spaced round, so a word at either end of a line still has one each side.
  const spaced = ` ${words.replace(/\s+/g, ' ')} `
  const results = checks.map((check): DraftCheckResult => {
    const notes: string[] = []
    if (/friendly|tone/i.test(check) && /asap|!!!/i.test(spaced)) {
      notes.push('"ASAP" and "!!!" read as pushy. Say when you need it, and calmly.')
    }
    if (/grammar|spelling/i.test(check) && (/ teh /i.test(spaced) || / i /.test(spaced))) {
      notes.push('"teh" should be "the", and a lone "i" should be "I".')
    }
    return notes.length > 0
      ? { check, passed: false, note: notes.join(' ') }
      : { check, passed: true }
  })
  return { results, model: 'small' }
}
