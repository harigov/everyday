// Pure logic for the Mail app: nothing here touches the network, the vault
// or a component. Tested with `scripts/mail.test.mjs`, the way `entry-rows.ts`
// and `habits.ts` are tested -- see those for the harness.

import {
  dateFormat,
  daysBetween,
  friendlyDate,
  plural,
  relativeTime,
  rowDate,
  timeOfDay,
  weekdayShort,
} from './format'
import { splitSignature } from './mailwrite'
import { isoDate, startOfDay } from './time'
import type {
  Account,
  AccountId,
  CategoryCount,
  Draft,
  FollowUp,
  FollowUpAccountStatus,
  FollowUpKind,
  FollowUpModel,
  FollowUpSettings,
  FollowUpStatus,
  InboxSender,
  Mailbox,
  MailboxId,
  MailboxRole,
  MailAddress,
  MailCategory,
  MailInvite,
  MailMessage,
  MailOrigin,
  MailSyncProgress,
  OpKind,
  RecentAction,
  RemoteImageSettings,
  Thread,
  ThreadFilter,
  ThreadId,
  UnreadTarget,
} from './types'

// ── Previews ───────────────────────────────────────────────────────────

/**
 * A stored snippet as a row shows it: without the box-drawing characters
 * an HTML message's layout tables used to leave in it, and empty if that
 * is all it was.
 *
 * Mail synced before `jatayu_mail::text::html_to_text` stopped drawing
 * table borders kept a snippet made of them -- a newsletter laid out in a
 * table began with its top border, two hundred `─` long -- and a list row
 * drew that as ruled lines under the subject. The snippet is sealed with
 * the message, so it is cleaned here, where it is drawn, rather than
 * waiting on mail that has already been fetched to be fetched again.
 *
 * The same goes for a reply stored before `jatayu_mail::text`'s quote
 * detection learned that its text renderer writes a bold label as
 * `**From: **`: its snippet ran straight on into the message it answered. That
 * header and everything after it is cut here, along with the renderer's bold
 * markers wherever else they turned up.
 *
 * The renderer writes a link as `[Forge][1]` too, with `[1]: https://...` at the
 * foot of the text, and a short message's snippet reaches that foot. Snippets
 * no longer keep either (`jatayu_mail::text::snippet`), but one already stored
 * does, and may be cut off part way through one, so here the words are kept and
 * the rest goes.
 */
export function snippetText(snippet: string): string {
  const text = snippet
    .replace(/[\u2500-\u257f]+/g, ' ')
    .replace(/\s+/g, ' ')
    .replace(REPLY_HEADER, '')
    .replaceAll('**', '')
    .replace(LINK_FOOTNOTE, '')
    .replace(REFERENCE_LINK, '$1')
    .replace(CUT_LINK_NUMBER, '$1…')
    .replace(CUT_FOOTNOTE, '…')
    .replace(CUT_LINK_WORDS, '$1')
    .trim()
  return /[\p{L}\p{N}]/u.test(text) ? text : ''
}

/** The start of a quoted message, in a snippet: a bold `From:` always, a plain
 *  one with a `Sent:`/`Date:` after it, or "On … wrote:" with a date in it, which
 *  is what tells that from somebody's sentence. */
const REPLY_HEADER =
  /\s*(?:\*\*From:\s*\*\*|From:\s.{0,160}?\s(?:\*\*)?(?:Sent|Date):|\bOn\s[^.!?]{0,80}\d.{0,120}?\swrote:(?:\s|$)|-{3,}\s*Original Message).*$/

/** `[1]: https://...`, where the text renderer lists a link's address. */
const LINK_FOOTNOTE = /\s*\[\d+\]:\s*\S*/g
/** `[Forge][1]`, its way of writing a link, or `[[Company logo]][1]` for a linked
 *  picture. */
const REFERENCE_LINK = /\[+([^[\]]+)\]+\[\d+\]/g
/** What a snippet's length can leave at its very end: a link's number cut off,
 *  `[Forge][1…`; the start of a footnote, `[2…`; a link's words cut off,
 *  `[Forge dinner res…`. */
const CUT_LINK_NUMBER = /\[+([^[\]]+)\]+\[\d*…$/
const CUT_FOOTNOTE = /\s*\[\d*…$/
const CUT_LINK_WORDS = /\[+([^[\]]+…)$/

// ── Sender-list formatting ─────────────────────────────────────────────

/**
 * Who is on a list, in one line: "Priya Raman" for one, "Priya Raman, Tom
 * Fenwick" for a couple, "Priya Raman, Tom Fenwick +3" past that. A thread row
 * says it its own way, see `threadPeople`.
 *
 * Falls back to the address when a participant has no display name, which a
 * message straight off the wire very often does not yet.
 */
export function formatSenders(participants: MailAddress[], max = 2): string {
  const names = participants.map((p) => p.name.trim() || p.email)
  if (names.length === 0) return ''
  if (names.length <= max) return names.join(', ')
  return `${names.slice(0, max).join(', ')} +${names.length - max}`
}

/**
 * What a person is called in a thread: "Josh" for Josh Grischkan, "Dustin" for
 * "Cook, Dustin", and whatever comes before the `@` for someone who gave no
 * name. A long thread is read by who is talking, and the same few first names
 * say that with less to read past.
 *
 * Only a person has a first name: "The Economist", "Bank of America" and
 * "Dr. Lee" stay whole. After a comma is a given name only if it is not a suffix:
 * "Stripe, Inc." is Stripe and "Jane Doe, MD" is Jane.
 */
export function firstName(person: MailAddress): string {
  const name = person.name.trim().replace(/^["']|["']$/g, '')
  if (!name) return person.email.split('@')[0] || person.email
  const comma = name.indexOf(',')
  const after = comma > 0 ? name.slice(comma + 1).trim() : ''
  const whole = !after
    ? name
    : NAME_SUFFIX.test(after.split(/\s+/)[0] ?? '')
      ? name.slice(0, comma)
      : after
  const first = whole.split(/\s+/)[0] || whole
  return NOT_A_GIVEN_NAME.test(first) || NOT_A_PERSON.test(whole) ? whole : first
}

const NAME_SUFFIX =
  /^(?:inc|llc|ltd|limited|corp|co|gmbh|plc|llp|lp|pty|sa|ag|bv|nv|md|phd|dds|do|rn|cpa|mba|esq|jr|sr|ii|iii|iv)\.?$/i
const NOT_A_GIVEN_NAME = /^(?:the|a|an|my|your|our|team|mr|mrs|ms|mx|dr|prof|sir)\.?$/i
const NOT_A_PERSON =
  /(?:^|\s)(?:of|and|for|the|at|&|bank|team|support|calendar|notifications?|news|newsletter|billing|services?|updates|alerts|security|group|labs|university|college|foundation|company|customer|sales|help|info|noreply|no-reply|mail|mailer|digest|community)(?:\s|$)/i

/** "John & Me", "Dustin, Priya & Me", "Dustin, Priya, Tom, Ana +3": everybody a
 *  message went to, the reader last, because that is where a reader looks. */
export function peopleLine(
  people: readonly MailAddress[],
  own: ReadonlySet<string>,
  max = 4,
): string {
  const isOwn = (p: MailAddress) => own.has(p.email.toLowerCase())
  const others = people.filter((p) => !isOwn(p)).map(firstName)
  const names = people.some(isOwn) ? [...others, 'Me'] : others
  if (names.length <= 1) return names[0] ?? ''
  if (names.length > max) return `${names.slice(0, max).join(', ')} +${names.length - max}`
  return `${names.slice(0, -1).join(', ')} & ${names[names.length - 1]}`
}

/**
 * Who a thread row says it is with: "Erin Olsen" for one person, "Maggie,
 * Nickolay" for two, "Maggie, Nickolay +1" past that. The reader is left out,
 * being in nearly every thread and so saying nothing about any of them, unless
 * there is nobody else: then it is "Me".
 *
 * The comma separates people here, so "Cook, Dustin" alone is "Dustin", and two
 * people with one first name keep the rest of their names.
 */
export function threadPeople(
  participants: readonly MailAddress[],
  own: ReadonlySet<string>,
  max = 2,
): string {
  const others = participants.filter((p) => !own.has(p.email.toLowerCase()))
  if (others.length === 0) return participants.length > 0 ? 'Me' : ''
  const whole = (p: MailAddress) => p.name.trim() || p.email
  const [only] = others
  if (only && others.length === 1) return only.name.includes(',') ? firstName(only) : whole(only)
  const firsts = others.map(firstName)
  const names = others.map((p, i) =>
    firsts.indexOf(firsts[i] ?? '') === firsts.lastIndexOf(firsts[i] ?? '')
      ? (firsts[i] ?? '')
      : whole(p),
  )
  if (names.length <= max) return names.join(', ')
  return `${names.slice(0, max).join(', ')} +${names.length - max}`
}

/** Everybody on a list with the address each one really goes to -- for where
 *  a name alone could say anything: `formatSenders` is what a line shows, and a
 *  Reply-To can call itself whatever it likes. */
export function formatAddresses(addresses: readonly MailAddress[]): string {
  return addresses
    .map((a) => (a.name.trim() ? `${a.name.trim()} <${a.email}>` : a.email))
    .join(', ')
}

// ── Date formatting for the list ───────────────────────────────────────

/**
 * A date with no heading over it to say the day: a time of day for something
 * that arrived today, and `friendlyDate`'s existing rules -- "Yesterday", a
 * weekday, a full date -- for anything older. What a message in an open thread
 * says, and a Snoozed row with no snooze to report; a row in a list under
 * headings says `threadRowDate`.
 */
export function threadListDate(instant: string): string {
  const d = new Date(instant)
  const now = new Date()
  const sameDay =
    d.getFullYear() === now.getFullYear() &&
    d.getMonth() === now.getMonth() &&
    d.getDate() === now.getDate()
  // `friendlyDate` takes a local `YYYY-MM-DD`, the same as every entry's own
  // `localDate` -- a message's `date` is a full instant, so it is narrowed
  // to the local day here before being handed over.
  return sameDay ? timeOfDay(d) : friendlyDate(isoDate(d))
}

/** A thread row's date, under the `dateSection` heading that already named
 *  its day. `format.ts`'s `rowDate`, which the notes list shares. */
export const threadRowDate = rowDate

/**
 * "Today at 7:52 AM", "Yesterday at 6:30 AM", "Saturday at 9:10 PM": an open
 * message's own moment, where the list's `threadListDate` gives only one of
 * the two -- in a thread of several replies an hour apart, the day alone
 * cannot say which came first and the time alone cannot say which day.
 */
export function messageDateLabel(instant: string, now = new Date()): string {
  const d = new Date(instant)
  const sameDay =
    d.getFullYear() === now.getFullYear() &&
    d.getMonth() === now.getMonth() &&
    d.getDate() === now.getDate()
  const day = sameDay ? 'Today' : friendlyDate(isoDate(d), now)
  return `${day} at ${timeOfDay(d)}`
}

/**
 * "Tue 8:00": a weekday and a time together, for the two places a bare date
 * or a bare time says less than both at once -- the Snoozed view's own date
 * column (`snoozedUntilLabel`) and the Scheduled list's own one line
 * (`scheduledSendLabel`). Unlike `threadListDate`, which picks *either* a
 * time (today) *or* a date (everything else), both of these are always
 * naming a moment that is never today's own 24 hours alone -- a snooze or a
 * send-later is never due back in the next few minutes -- so the weekday is
 * always worth printing.
 */
export function weekdayAndTime(at: string): string {
  const d = new Date(at)
  return `${weekdayShort(isoDate(d))} ${timeOfDay(d)}`
}

/**
 * The Snoozed view's own date column: "Until Tue 8:00" rather than
 * `threadListDate`'s own "when it last arrived" -- what the row means here
 * is when the thread comes back, not when it was last touched.
 */
export function snoozedUntilLabel(until: string): string {
  return `Until ${weekdayAndTime(until)}`
}

/**
 * The Scheduled list's own one line: "Sends Tue 8:00 (in 3 hours)" -- the
 * same weekday-and-time half `snoozedUntilLabel` draws from, plus
 * `relativeTime`'s own "in 3 hours", the way the undo toast already spells
 * a send-later instant (`MailSendUndo.svelte`'s countdown).
 */
export function scheduledSendLabel(sendAt: string): string {
  return `Sends ${weekdayAndTime(sendAt)} (${relativeTime(sendAt)})`
}

// ── Date sections over the thread list ──────────────────────────────────
//
// Today, Yesterday, Earlier this week, Last week, Earlier this month, Last
// month, then every month still within this calendar year by name alone
// ("August"), and month-and-year once the year itself is no longer implied
// ("December 2025"). Weeks start Monday, irrespective of locale: a list of
// section headings is read as English prose ("Last week"), not as a
// calendar grid, where the week's own start day actually matters.
//
// Built for `instant` always at or before `now` -- a thread's own
// `lastDate` -- and not meant for a future instant: the Snoozed view's own
// `snoozedUntil` groups no other way than by not grouping at all
// (`MailView.svelte`'s own choice, not this function's).

export interface DateSection {
  key: string
  label: string
}

export function dateSection(instant: string, now = new Date()): DateSection {
  return { ...sectioner(now)(instant) }
}

const TODAY: Readonly<DateSection> = Object.freeze({ key: 'today', label: 'Today' })
const YESTERDAY: Readonly<DateSection> = Object.freeze({ key: 'yesterday', label: 'Yesterday' })
const THIS_WEEK: Readonly<DateSection> = Object.freeze({
  key: 'thisWeek',
  label: 'Earlier this week',
})
const LAST_WEEK: Readonly<DateSection> = Object.freeze({ key: 'lastWeek', label: 'Last week' })
const THIS_MONTH: Readonly<DateSection> = Object.freeze({
  key: 'thisMonth',
  label: 'Earlier this month',
})
const LAST_MONTH: Readonly<DateSection> = Object.freeze({ key: 'lastMonth', label: 'Last month' })

/**
 * `dateSection` for many instants against one `now`: the boundaries are
 * worked out once, and each instant is then a handful of number compares. A
 * list of a thousand rows is grouped again every time a row in it changes.
 *
 * Every boundary is a local midnight, so comparing the instant itself with
 * one says the same as comparing the start of its day, which is what the
 * calendar-day arithmetic used to work out per row.
 */
export function sectioner(now: Date): (instant: string) => Readonly<DateSection> {
  const today = startOfDay(isoDate(now))
  const yesterday = new Date(today)
  yesterday.setDate(yesterday.getDate() - 1)
  const mondayOffset = (now.getDay() + 6) % 7 // days since this week's own Monday
  const thisWeekStart = new Date(today)
  thisWeekStart.setDate(thisWeekStart.getDate() - mondayOffset)
  const lastWeekStart = new Date(thisWeekStart)
  lastWeekStart.setDate(lastWeekStart.getDate() - 7)
  const bounds: [number, Readonly<DateSection>][] = [
    [today.getTime(), TODAY],
    [yesterday.getTime(), YESTERDAY],
    [thisWeekStart.getTime(), THIS_WEEK],
    [lastWeekStart.getTime(), LAST_WEEK],
    [new Date(now.getFullYear(), now.getMonth(), 1).getTime(), THIS_MONTH],
    [new Date(now.getFullYear(), now.getMonth() - 1, 1).getTime(), LAST_MONTH],
  ]
  const months = new Map<string, Readonly<DateSection>>()
  return (instant) => {
    const at = new Date(instant)
    const t = at.getTime()
    for (const [from, section] of bounds) if (t >= from) return section
    const key = `${at.getFullYear()}-${at.getMonth()}`
    let month = months.get(key)
    if (!month) {
      const monthName = dateFormat({ month: 'long' }).format(at)
      month = Object.freeze(
        at.getFullYear() === now.getFullYear()
          ? { key, label: monthName }
          : { key, label: `${monthName} ${at.getFullYear()}` },
      )
      months.set(key, month)
    }
    return month
  }
}

/** One row `MailView.svelte`'s list column actually draws: a thread, or a
 *  `dateSection` heading ahead of a run of them. Never selectable on its
 *  own -- a header's `key` never collides with a `Thread.id`, so
 *  `VirtualList`'s own `selectedId` naturally never matches one. A thread
 *  drawn in a follow-up section at the top says which (`followUp`), so the
 *  row can carry its pill and its "Not needed". */
export type ListRow =
  | { type: 'header'; key: string; label: string }
  | { type: 'thread'; thread: Thread; followUp?: FollowUpKind }

/**
 * Interleaves `dateSection` headings ahead of each run of threads that
 * shares one -- a heading drawn once, immediately before the first row
 * under it, the way any grouped list reads, never once per row under it.
 *
 * `dateOf` is which field a row groups by: a thread's own `lastDate`
 * ordinarily. Threads are assumed already in the order the caller wants
 * them drawn (newest first, from the backend's own sort) -- this never
 * reorders them, only inserts headings between runs.
 *
 * A list's rows should come in `dateOf`'s order, since a row's date is the one
 * its list runs by, but this does not take that on trust. A row newer than the
 * heading it falls in stays under it, as only an older row opens a heading:
 * headings only move back in time, so no section is headed twice, which matters
 * beyond how it reads -- `MailView`'s rows are keyed by section, and a repeated
 * key is an error from `{#each}` that stops the list drawing.
 */
export function withDateSections(
  threads: readonly Thread[],
  dateOf: (t: Thread) => string,
  now = new Date(),
): ListRow[] {
  const out: ListRow[] = []
  const sectionOf = sectioner(now)
  let currentKey: string | null = null
  let openedAt = Infinity
  for (const thread of threads) {
    const instant = dateOf(thread)
    const section = sectionOf(instant)
    const at = Date.parse(instant)
    if (section.key !== currentKey && at < openedAt) {
      out.push({ type: 'header', key: section.key, label: section.label })
      currentKey = section.key
      openedAt = at
    }
    out.push({ type: 'thread', thread })
  }
  return out
}

// ── Follow-ups at the top of the Inbox ──────────────────────────────────
//
// Threads somebody is waiting on the person to answer ("reply"), and their
// own mail nobody has answered ("nudge"), drawn above the date sections the
// way Superhuman draws them. A decision model picks them in the background
// (`mail_follow_ups`); what is here is which of them a tab shows, where they
// go in the list, and how a row says how long it has waited.

/**
 * Which list `mail_follow_ups` is asked for, for the mailbox on screen: one
 * account's Inbox, every account's for "All inboxes" (`account: null`), and
 * none for anything else. Snoozed is an Inbox filtered to what is away, so it
 * is not one, whichever of its three shapes it takes.
 */
export function followUpScope(
  mailbox: Pick<Mailbox, 'id' | 'accountId' | 'role' | 'pseudo'> | null | undefined,
): { account: AccountId | null } | null {
  if (!mailbox || mailbox.role !== 'inbox' || isSnoozedMailbox(mailbox)) return null
  if (isUnifiedMailbox(mailbox)) {
    return mailbox.id === unifiedMailboxId('inbox') ? { account: null } : null
  }
  return { account: mailbox.accountId }
}

/** The follow-ups a list draws at the top, by kind, each in the order
 *  `mail_follow_ups` gave them -- newest first. */
export interface FollowUpRows {
  reply: Thread[]
  nudge: Thread[]
}

/**
 * Which follow-ups the list draws at the top, for the tab and toggles on: a
 * reply on the tab its thread is filed under (every one on All), a nudge only
 * on All and Priority -- what you are waiting on is no one kind of mail, and
 * those are the two tabs somebody reads for what needs doing. The toggles
 * narrow them as they narrow the list, but for a row in `keep`: one read or
 * unstarred here a moment ago, which stays put, as it does in the list (see
 * `MailState.#lingering`). A thread is drawn once, however often the backend
 * sent it, and one whose follow-up has gone -- dismissed here, before the
 * next load -- not at all.
 */
export function followUpRows(
  followUps: readonly Thread[],
  category: MailCategory | null,
  only: ReadonlySet<MailOnly>,
  keep: ReadonlySet<ThreadId> = new Set(),
): FollowUpRows {
  const rows: FollowUpRows = { reply: [], nudge: [] }
  const seen = new Set<ThreadId>()
  const nudges = category === null || category === 'priority'
  for (const thread of followUps) {
    const kind = thread.followUp?.kind
    if (!kind || seen.has(thread.id)) continue
    seen.add(thread.id)
    if (!matchesOnly(thread, only) && !keep.has(thread.id)) continue
    if (kind === 'reply' && category !== null && thread.category !== category) continue
    if (kind === 'nudge' && !nudges) continue
    rows[kind].push(thread)
  }
  return rows
}

/**
 * The threads in the order the list draws them: the follow-ups at the top,
 * then the mailbox's own without the ones already drawn above. What `j`/`k`,
 * Shift+click and Mod+A all walk, so the keys go where the eye does. `threads`
 * itself when there is nothing at the top.
 */
export function followUpsFirst(rows: FollowUpRows, threads: readonly Thread[]): readonly Thread[] {
  const top = [...rows.reply, ...rows.nudge]
  if (top.length === 0) return threads
  const drawn = new Set(top.map((t) => t.id))
  return [...top, ...threads.filter((t) => !drawn.has(t.id))]
}

/** The headings over the follow-ups, keyed apart from anything `dateSection`
 *  can answer: the list keys a heading by it, and two alike freeze the list. */
const FOLLOW_UP_HEADINGS: Record<FollowUpKind, { key: string; label: string }> = {
  reply: { key: 'followups:reply', label: 'Needs your reply' },
  nudge: { key: 'followups:nudge', label: 'Follow up' },
}

/**
 * The list column's rows with the follow-ups first: "Needs your reply" over
 * the replies, "Follow up" over the nudges -- each heading only over rows of
 * its own -- then `withDateSections` over the rest of `threads`, without any
 * thread already drawn above. A thread twice in one keyed list is the
 * `each_key_duplicate` error that stops `{#each}` drawing, so this is where
 * that is made impossible, whatever it is handed.
 */
export function withFollowUpSections(
  rows: FollowUpRows,
  threads: readonly Thread[],
  dateOf: (t: Thread) => string,
  now = new Date(),
): ListRow[] {
  const out: ListRow[] = []
  const drawn = new Set<ThreadId>()
  for (const kind of ['reply', 'nudge'] as const) {
    const fresh = rows[kind].filter((t) => !drawn.has(t.id))
    if (fresh.length === 0) continue
    out.push({ type: 'header', ...FOLLOW_UP_HEADINGS[kind] })
    for (const thread of fresh) {
      drawn.add(thread.id)
      out.push({ type: 'thread', thread, followUp: kind })
    }
  }
  if (drawn.size === 0) return withDateSections(threads, dateOf, now)
  return [
    ...out,
    ...withDateSections(
      threads.filter((t) => !drawn.has(t.id)),
      dateOf,
      now,
    ),
  ]
}

/** Whole days `since` has waited, and never fewer than one: a nudge is only
 *  offered days on, and "0 days" would read as nothing to wait for. */
export function followUpDays(since: string, now = new Date()): number {
  const days = Math.floor((now.getTime() - new Date(since).getTime()) / 86_400_000)
  return Number.isFinite(days) ? Math.max(1, days) : 1
}

/** A follow-up row's pill: "Reply", or "Nudge · 4d" -- how long your own
 *  message has gone unanswered, which is what decides whether to chase it. */
export function followUpPill(followUp: Pick<FollowUp, 'kind' | 'since'>, now = new Date()): string {
  return followUp.kind === 'reply' ? 'Reply' : `Nudge · ${followUpDays(followUp.since, now)}d`
}

/** "since 9:14", "since yesterday", "since Tuesday", "since 4 November": how
 *  long somebody has been waiting on a reply, for the open thread's banner. */
export function waitingSinceLabel(since: string, now = new Date()): string {
  const d = new Date(since)
  const ago = daysBetween(startOfDay(isoDate(d)), now)
  if (ago <= 0) return `since ${timeOfDay(d)}`
  if (ago === 1) return 'since yesterday'
  return `since ${friendlyDate(isoDate(d), now)}`
}

/**
 * Who a nudge would chase, for the banner: the people your last message went
 * to -- its To, or its Cc when the To was only you -- by first name, or by
 * address for somebody who gave none. "Priya", "Priya or Tom", "Priya, Tom or
 * Ana", "Priya, Tom or 3 others". Empty when it went to nobody but you.
 */
export function nudgeRecipients(
  message: Pick<MailMessage, 'to' | 'cc'>,
  own: ReadonlySet<string>,
): string {
  const others = (list: readonly MailAddress[]) =>
    list.filter((p) => !own.has(p.email.toLowerCase()))
  const to = others(message.to)
  const people = to.length > 0 ? to : others(message.cc)
  const names = people.map((p) => (p.name.trim() ? firstName(p) : p.email))
  if (names.length <= 1) return names[0] ?? ''
  if (names.length > 3) return `${names.slice(0, 2).join(', ')} or ${names.length - 2} others`
  return `${names.slice(0, -1).join(', ')} or ${names[names.length - 1]}`
}

/** `jatayu_core::mail::FollowUpSettings::default()` -- what a sorting
 *  record saved before follow-ups existed is read as. */
export const FOLLOW_UP_DEFAULTS: Readonly<FollowUpSettings> = {
  on: true,
  windowDays: 14,
  nudgeAfterDays: 3,
}
/** `MIN_WINDOW_DAYS` in `crates/jatayu-core/src/mail/follow_up.rs`. */
export const FOLLOW_UP_MIN_WINDOW_DAYS = 2
/** `MAX_WINDOW_DAYS` in `crates/jatayu-core/src/mail/follow_up.rs`. */
export const FOLLOW_UP_MAX_WINDOW_DAYS = 60

/** What is wrong with each follow-up number, for under its field. */
export interface FollowUpProblems {
  windowDays: string | null
  nudgeAfterDays: string | null
}

/**
 * What is wrong with each of Settings → Mail sorting's two follow-up numbers,
 * in words for under the field, or `null` -- the checks
 * `FollowUpSettings::validate` makes, so Save is held back rather than
 * refused. The nudge is only judged against a look-back that is itself right.
 * A field left empty arrives as something other than a number, and is wrong.
 */
export function followUpSettingsProblems(
  s: Pick<FollowUpSettings, 'windowDays' | 'nudgeAfterDays'>,
): FollowUpProblems {
  const given = (n: unknown): n is number => typeof n === 'number' && !Number.isNaN(n)
  const w = s.windowDays
  const n = s.nudgeAfterDays
  let windowDays: string | null = null
  // Two days at least: a nudge waits a day or more, and less than the window.
  if (!given(w) || w < FOLLOW_UP_MIN_WINDOW_DAYS || w > FOLLOW_UP_MAX_WINDOW_DAYS) {
    windowDays = `Between ${FOLLOW_UP_MIN_WINDOW_DAYS} and ${FOLLOW_UP_MAX_WINDOW_DAYS} days.`
  } else if (!Number.isInteger(w)) windowDays = 'Whole days only.'
  let nudgeAfterDays: string | null = null
  if (!given(n) || n < 1) nudgeAfterDays = 'At least a day.'
  else if (!Number.isInteger(n)) nudgeAfterDays = 'Whole days only.'
  else if (windowDays === null && n >= w) nudgeAfterDays = `Less than the ${w} days it looks back.`
  return { windowDays, nudgeAfterDays }
}

// ── Whether follow-ups are running ──────────────────────────────────────
//
// The pass that finds follow-ups runs in the background and says nothing when
// it cannot: an Inbox with no list at the top looked the same whether nothing
// was waiting or nothing was being asked. `FollowUpStatus` (read with the
// sorting view) is how it says which -- on what model, for which accounts,
// how far each got, and what stopped it. What is here turns that into the
// words Settings → Mail sorting and the Inbox's one-line notice show.

/**
 * How long ago `iso` was, in the few words a status line has room for: "just
 * now", "3 min ago", "2 hours ago", "4 days ago". Counted from `now`, not the
 * clock, so a test can say what it is; `format.ts`'s `relativeTime` reads the
 * clock and spells out "3 minutes ago". A moment in the future (a clock a
 * little behind the backend's) is "just now" too.
 */
export function agoLabel(iso: string, now = new Date()): string {
  const secs = Math.floor((now.getTime() - new Date(iso).getTime()) / 1000)
  if (!Number.isFinite(secs) || secs < 45) return 'just now'
  if (secs < 3600) return `${Math.max(1, Math.floor(secs / 60))} min ago`
  if (secs < 86_400) return `${plural(Math.floor(secs / 3600), 'hour')} ago`
  return `${plural(Math.floor(secs / 86_400), 'day')} ago`
}

/**
 * Which model decides the follow-ups, as a sentence -- the decision model
 * (named, when `decisionModel` says what it is) or the Small model it falls
 * back to -- or `null` when no model can be asked, which `followUpHint` says.
 */
export function followUpModelLine(
  model: FollowUpModel | null,
  decisionModel: string | null = null,
): string | null {
  if (model === 'small') return 'Follow-ups are decided on the Small model.'
  if (model === 'decision') {
    return decisionModel
      ? `Follow-ups are decided on the decision model (${decisionModel}).`
      : 'Follow-ups are decided on the decision model.'
  }
  return null
}

/**
 * One account's follow-up status, in a line: "Looked 3 min ago · 9 asked · 2
 * to follow up · 41 set aside by the rules · 5 waiting for sorting · 12 waiting
 * their turn". A count of nothing is left out, and a look with every count at
 * nothing says there was nothing to ask about rather than ending after the
 * time -- never when threads are waiting their turn, which is something asked
 * of it that it has not got to. Not for an account that is `blocked` (its
 * sentence is shown instead) or its `error`, which are shown apart. The first
 * three counts are this session's; the last two are as of the last look: Inbox
 * threads left until sorting has seen them, and threads left for a later look
 * because the account's share of it, or the minute's budget, was spent.
 */
export function followUpAccountLine(account: FollowUpAccountStatus, now = new Date()): string {
  const counts = [
    account.asked > 0 && `${account.asked.toLocaleString()} asked`,
    account.found > 0 && `${account.found.toLocaleString()} to follow up`,
    account.marked > 0 && `${account.marked.toLocaleString()} set aside by the rules`,
    account.waitingForSorting > 0 &&
      `${account.waitingForSorting.toLocaleString()} waiting for sorting`,
    account.waitingForTurn > 0 && `${account.waitingForTurn.toLocaleString()} waiting their turn`,
  ].filter((part): part is string => part !== false)
  if (!account.lookedAt) return ['Not looked at yet', ...counts].join(' · ')
  const lead = `Looked ${agoLabel(account.lookedAt, now)}`
  return [lead, ...(counts.length > 0 ? counts : ['nothing to ask about'])].join(' · ')
}

/**
 * Why follow-ups run on no model at all -- none switched on to ask, a decision
 * model that cannot answer yet -- as the sentence naming the fix, or `null`.
 * `on` is whether they are switched on in the saved settings: switched off,
 * the switch itself says so and nothing more is wanted. `null` too before the
 * status has been read.
 */
export function followUpHint(
  status: Pick<FollowUpStatus, 'blocked'> | null | undefined,
  on: boolean,
): string | null {
  if (!on || !status) return null
  return status.blocked || null
}

/** What the Inbox says when every account is held back and they differ -- each
 *  one's own sentence is in Settings → Mail sorting. */
const NO_ACCOUNT_READY =
  'No mail account is ready for follow-ups. Each needs sorting switched on and the assistant allowed to reach its mail: the switch is under Settings → AI features, the permission under Settings → Accounts.'

/**
 * Why follow-ups cannot run for the Inbox on screen, in a sentence naming the
 * fix, or `null` when they can -- even when they have found nothing, which is
 * a different thing to say. With follow-ups switched on (`on`, as saved), that
 * is `followUpHint`'s reason when no model can be asked, or else the account's
 * own when it is held back. `account` is the Inbox's, or `null` for All
 * inboxes, which is only stalled when every account is: one account's Inbox is
 * no better for the next account being fine, but All inboxes with one account
 * working has follow-ups to show. Several held back for their own reasons
 * share one sentence; Settings → Mail sorting has each.
 */
export function followUpStall(
  status: Pick<FollowUpStatus, 'blocked' | 'accounts'> | null | undefined,
  on: boolean,
  account: AccountId | null = null,
): string | null {
  if (!on || !status) return null
  if (status.blocked) return status.blocked
  const mine =
    account === null ? status.accounts : status.accounts.filter((a) => a.accountId === account)
  if (mine.length === 0 || mine.some((a) => !a.blocked)) return null
  if (mine.length === 1) return mine[0]?.blocked || null
  return NO_ACCOUNT_READY
}

// ── Marks from origin ───────────────────────────────────────────────────
//
// "Archived by the assistant", "Moved by an MCP client", "Couldn't archive:
// {error}" -- what `ThreadDetail.recentActions` turns into under a thread's
// subject. Person-made ops that succeeded say nothing: an action the person
// themself took needs no origin mark, and is not what this line is for.

const OP_LABELS: Record<OpKind['type'], { past: string; base: string }> = {
  markRead: { past: 'Marked read', base: 'mark it read' },
  markUnread: { past: 'Marked unread', base: 'mark it unread' },
  star: { past: 'Starred', base: 'star it' },
  unstar: { past: 'Unstarred', base: 'unstar it' },
  archive: { past: 'Archived', base: 'archive it' },
  trash: { past: 'Trashed', base: 'trash it' },
  move: { past: 'Moved', base: 'move it' },
  label: { past: 'Labelled', base: 'label it' },
  unlabel: { past: 'Unlabelled', base: 'unlabel it' },
  snooze: { past: 'Snoozed', base: 'snooze it' },
  send: { past: 'Sent', base: 'send it' },
  appendDraft: { past: 'Saved a draft copy', base: 'save a draft copy' },
  deleteForever: { past: 'Deleted forever', base: 'delete it forever' },
}

/** Who did it, in words -- `null` for a person, who needs no mark. */
export function originPhrase(origin: MailOrigin): string | null {
  switch (origin.type) {
    case 'assistant':
      return 'the assistant'
    case 'mcp':
      return 'an MCP client'
    case 'routine':
      return 'a routine'
    case 'person':
      return null
  }
}

/**
 * One line for a thread's "recent actions" -- `null` when this op is not
 * worth a line at all, per the rule above: a person's own action that
 * succeeded.
 */
export function recentActionLine(action: RecentAction): string | null {
  const label = OP_LABELS[action.kind.type]
  if (action.state.type === 'failed') return `Couldn't ${label.base}: ${action.state.message}`
  const by = originPhrase(action.origin)
  return by ? `${label.past} by ${by}` : null
}

// ── Optimistic apply and revert of row state ───────────────────────────

/** A row shape every function below asks of its argument: an id, nothing more. */
interface HasId {
  id: string
}

/**
 * Patch one row in place (a new array, a new row object) and hand back what
 * it was, so a failed write can restore it with {@link revertRow}.
 *
 * Rows are never mutated: every store here hands `VirtualList` a fresh array
 * on change, matching what that component's own doc asks for.
 */
export function applyRowPatch<T extends HasId>(
  rows: readonly T[],
  id: string,
  patch: Partial<T>,
): { rows: T[]; before: T | null } {
  const at = rows.findIndex((r) => r.id === id)
  if (at < 0) return { rows: rows.slice(), before: null }
  const before = rows[at]!
  const next = rows.slice()
  next[at] = { ...before, ...patch }
  return { rows: next, before }
}

/** Put `original` back where `id` was. The undo half of {@link applyRowPatch}. */
export function revertRow<T extends HasId>(rows: readonly T[], id: string, original: T): T[] {
  const at = rows.findIndex((r) => r.id === id)
  if (at < 0) return rows.slice()
  const next = rows.slice()
  next[at] = original
  return next
}

/**
 * Remove a row entirely -- what archiving or trashing does to the list on
 * screen -- keeping enough to put it back exactly where it was.
 */
export function removeRow<T extends HasId>(
  rows: readonly T[],
  id: string,
): { rows: T[]; removed: { row: T; index: number } | null } {
  const at = rows.findIndex((r) => r.id === id)
  if (at < 0) return { rows: rows.slice(), removed: null }
  const row = rows[at]!
  const next = rows.slice()
  next.splice(at, 1)
  return { rows: next, removed: { row, index: at } }
}

/** The undo half of {@link removeRow}. */
export function restoreRow<T extends HasId>(
  rows: readonly T[],
  removed: { row: T; index: number },
): T[] {
  const next = rows.slice()
  next.splice(Math.min(removed.index, next.length), 0, removed.row)
  return next
}

// ── The snooze picker's times ──────────────────────────────────────────

export interface SnoozeChoice {
  key: 'laterToday' | 'thisEvening' | 'tomorrow' | 'thisWeekend' | 'nextWeek'
  label: string
  at: Date
}

/**
 * The snooze picker's fixed choices, plus "pick a date" which the component
 * draws itself since it has no fixed time to test.
 *
 * Computed from `now` rather than memoised, so "later today" always means a
 * few hours from now: a fixed instant baked in at load time would drift
 * false the moment the picker had been open longer than it took to press.
 * Superhuman's own five, each dropping out once it would stop meaning what
 * its label says:
 *
 *   - Later today (+3h): gone once it is past 6pm -- three hours from then
 *     would spill into tomorrow, which is what "Tomorrow" already is.
 *   - This evening (a fixed 6pm): gone once it is past 5pm -- an hour out is
 *     close enough to "Later today" to be the same choice said twice.
 *   - Tomorrow (8am): always on offer.
 *   - This weekend (Saturday 9am): only Monday through Thursday -- pressed on
 *     a Friday, Saturday or Sunday, the weekend is already close enough that
 *     "Next week" is the more useful second choice.
 *   - Next week (next Monday 8am, not "+7 days"): always the same calendar
 *     Monday regardless of which day of the week this is pressed on.
 */
export function snoozeChoices(now = new Date()): SnoozeChoice[] {
  const out: SnoozeChoice[] = []
  const hour = now.getHours()
  const day = now.getDay() // 0 Sunday .. 6 Saturday

  if (hour < 18) {
    const laterToday = new Date(now)
    laterToday.setHours(laterToday.getHours() + 3, 0, 0, 0)
    out.push({ key: 'laterToday', label: 'Later today', at: laterToday })
  }

  if (hour < 17) {
    const evening = new Date(now)
    evening.setHours(18, 0, 0, 0)
    out.push({ key: 'thisEvening', label: 'This evening', at: evening })
  }

  const tomorrow = new Date(now)
  tomorrow.setDate(tomorrow.getDate() + 1)
  tomorrow.setHours(8, 0, 0, 0)
  out.push({ key: 'tomorrow', label: 'Tomorrow', at: tomorrow })

  if (day >= 1 && day <= 4) {
    const weekend = new Date(now)
    weekend.setDate(weekend.getDate() + (6 - day))
    weekend.setHours(9, 0, 0, 0)
    out.push({ key: 'thisWeekend', label: 'This weekend', at: weekend })
  }

  // The next Monday strictly after today: `(8 - day) % 7` lands on *this*
  // Monday (0 days out) when `day` already is one, which "next week" never
  // means -- the `|| 7` sends that one case a full week out instead.
  const nextWeek = new Date(now)
  const daysToNextMonday = (8 - day) % 7 || 7
  nextWeek.setDate(nextWeek.getDate() + daysToNextMonday)
  nextWeek.setHours(8, 0, 0, 0)
  out.push({ key: 'nextWeek', label: 'Next week', at: nextWeek })

  return out
}

/**
 * The instant the custom snooze picker's date and time fields mean together,
 * *local* to the reader: `timeStr`, on the day `dateStr` shows -- 8am when
 * the time field is left at its own default.
 *
 * `new Date('2026-09-20')` parses a bare date as UTC midnight; calling
 * `.setHours(...)` on that then reads back in whichever zone the reader is
 * in, not the zone the date was meant to be read in -- west of Greenwich
 * that silently lands on the *previous* day. Building the date from its
 * parsed `year`/`month`/`day` parts instead means the local constructor
 * picks local midnight for that calendar day, so `setHours` lands on the day
 * the field actually shows.
 *
 * Never in the past: guaranteed not by anything here but by the date field's
 * own `min`, `earliestSnoozeDate` below -- always tomorrow at the earliest,
 * which no time of day on it can land behind `now`.
 */
export function customSnoozeInstant(dateStr: string, timeStr = '08:00'): Date {
  const [year, month, day] = dateStr.split('-').map(Number)
  const [hours, minutes] = timeStr.split(':').map(Number)
  const at = new Date(year!, (month ?? 1) - 1, day ?? 1)
  at.setHours(hours ?? 8, minutes ?? 0, 0, 0)
  return at
}

/**
 * The earliest date the custom picker should offer: tomorrow, never today.
 *
 * Today's 8am may already be behind `now` by the time this is read -- an
 * instant already past would release the thread almost immediately, which
 * is not what picking "today" in a snooze picker means. `snoozeChoices`'s
 * own "Later today" is what "later, today" is for; the custom picker only
 * needs to cover days it does not.
 */
export function earliestSnoozeDate(now = new Date()): string {
  const tomorrow = new Date(now)
  tomorrow.setDate(tomorrow.getDate() + 1)
  return isoDate(tomorrow)
}

// ── Sizing a message body without touching what the iframe renders ────

/**
 * Guess a message's rendered height in pixels, from its HTML *string* --
 * never by reading the iframe back, which `allow-same-origin` alone would
 * let happen and which `MailThread.svelte`'s own doc explains why this app
 * never grants. Strip the tags, count the characters, divide by a plausible
 * line length at the width the reader actually has. Wrong on the first
 * paint of anything unusual -- a table, an image not yet loaded -- so the
 * frame scrolls what a short guess leaves over rather than clipping the
 * message.
 *
 * `bodyHtml` is the whole document `bodyDocument`/`body_document` builds --
 * `<head>`, the base style, a sender's own `<style>` block and all -- not
 * just what `<body>` renders. Bug: measuring before dropping the head counts
 * a style block's own CSS as if it were prose, which (by coincidence, not
 * design) padded the guess out for a short note but does nothing reliable
 * for a longer one or a newsletter with a real stylesheet. Dropped here, so
 * only what actually draws is ever counted.
 */
export function estimateBodyHeight(bodyHtml: string, widthPx: number): number {
  const body = bodyHtml.replace(/^[\s\S]*<body[^>]*>/i, '').replace(/<\/body>[\s\S]*$/i, '')
  const charsPerLine = Math.max(20, Math.floor(widthPx / 8.2))
  // A `<br>` or the end of a block element starts a fresh line. Without
  // this, every block's text pooled into one shared character budget, as if
  // a greeting ("Hi,"), the paragraph after it, and a two-line sign-off
  // might all share lines with each other -- undercounting exactly the
  // short-line, many-paragraph shape an ordinary note (a greeting, a
  // paragraph, "Best," on its own line, a name under it) actually has. This
  // was Bug: a four-line reply landing short enough to need its own inner
  // scrollbar in a pane with room to spare below it.
  const withBreaks = body.replace(/<(br|\/p|\/div|\/li|\/blockquote)[ >/]/gi, (m) => `\n${m}`)
  const segmentLines = withBreaks
    .split('\n')
    .map((s) =>
      s
        .replace(/<[^>]*>/g, ' ')
        .replace(/\s+/g, ' ')
        .trim(),
    )
    .filter((s) => s.length > 0)
    .map((s) => Math.max(1, Math.ceil(s.length / charsPerLine)))
  const lines = Math.max(
    3,
    segmentLines.reduce((a, b) => a + b, 0),
  )
  const blocks = (body.match(/<(p|blockquote|div|li)[ >]/gi) ?? []).length
  // 15px / 1.45 line-height and 16px body padding, both sides -- `BASE_STYLE`
  // in `mailview.rs` and `mockDocument` in `mailview.ts` agree on the body
  // style, so this agrees with both. `blockGapPx` stands in for the
  // `<p>`/`<blockquote>` margins neither style sheet resets.
  const lineHeightPx = 22
  const blockGapPx = 18
  // One spare line, because the guess errs short on the commonest reply of
  // all: a quoted message, whose `<blockquote>` is indented 40px a side and
  // so wraps sooner than the width above assumes. A line of blank under a
  // short note costs nothing; an inner scrollbar on one is the glitch.
  const headroomPx = lineHeightPx
  return Math.min(2400, lines * lineHeightPx + blocks * blockGapPx + 32 + headroomPx)
}

/**
 * {@link estimateBodyHeight}, with room for what an HTML email's layout adds
 * that its text does not say: a table row's own padding, a heading, and an
 * image's height (its `height` attribute, or a guess for one without). For
 * the compose sheet's quoted message, whose frame -- sandboxed, like a
 * message's -- cannot be measured from outside, and where a newsletter is
 * the usual thing being quoted.
 */
export function estimateQuoteHeight(html: string, widthPx: number): number {
  const rows = (html.match(/<tr[\s>]/gi) ?? []).length
  const headings = (html.match(/<h[1-6][\s>]/gi) ?? []).length
  const images = (html.match(/<img\b[^>]*>/gi) ?? []).reduce((sum, tag) => {
    const height = /\bheight\s*=\s*["']?(\d+)/i.exec(tag)
    return sum + Math.min(600, height ? Number(height[1]) : 160)
  }, 0)
  return Math.min(4000, estimateBodyHeight(html, widthPx) + rows * 28 + headings * 16 + images + 24)
}

// ── Compose: is there anything here worth keeping? ──────────────────────

/**
 * A draft with no recipient, subject or body -- what `MailCompose.svelte`'s
 * `discard()` treats as "never really started", deleting it outright rather
 * than autosaving it. Pulled out as its own function because that same
 * boolean also decides whether the sheet's autosave gets flushed or
 * forgotten on the way out: `discardDraft` and a subsequent autosave write
 * race, and the loser is either a wasted write or a draft the person just
 * asked to throw away reappearing behind their back.
 */
export function isBlankDraft(draft: Pick<Draft, 'subject' | 'bodyHtml' | 'to'>): boolean {
  // A signature is no reason to keep one: every new draft starts with it.
  const words = splitSignature(draft.bodyHtml).words
  return !draft.subject && !words.replace(/<[^>]*>/g, '').trim() && draft.to.length === 0
}

/**
 * Whether `header` is an upload of `draftId`.
 *
 * Every copy this app saves to the server names its draft in the
 * `Message-ID`, after the upload's own random hex and before the `@`
 * (`.draft-` plus the id with no hyphens). A copy synced back before the
 * draft's card has claimed it, or filed somewhere that is not Drafts, is
 * still that draft.
 */
export function messageIsDraftCopy(header: string, draftId: string): boolean {
  const bare = header.trim().replace(/^<|>$/g, '').toLowerCase()
  const at = bare.lastIndexOf('@')
  const local = at === -1 ? bare : bare.slice(0, at)
  const mark = `.draft-${draftId.replace(/-/g, '').toLowerCase()}`
  return local.length > mark.length && local.endsWith(mark)
}

/**
 * Draft cards to draw under a thread while `composingId` is open in the
 * composer. That draft is the composer, never also a card: its own card, and
 * an autosaved copy that arrived as a card of its own, which used to sit
 * above the editor and shove it down on every sync.
 */
export function draftsShownInThread<
  T extends { draft: { id: string } | null; copies: { messageIdHeader: string }[] },
>(drafts: readonly T[], composingId: string | null | undefined): T[] {
  if (!composingId) return [...drafts]
  return drafts.filter(
    (card) =>
      card.draft?.id !== composingId &&
      !card.copies.some((copy) => messageIsDraftCopy(copy.messageIdHeader, composingId)),
  )
}

/**
 * Messages to draw in a thread while `composingId` is open. An autosaved
 * copy filed outside Drafts, so it is not a draft card, is still that draft
 * and does not belong in the thread beside the editor.
 */
export function messagesShownInThread<T extends { messageIdHeader: string }>(
  messages: readonly T[],
  composingId: string | null | undefined,
): T[] {
  if (!composingId) return [...messages]
  return messages.filter((message) => !messageIsDraftCopy(message.messageIdHeader, composingId))
}

/**
 * An address typed into To/Cc/Bcc and committed without picking a
 * suggestion: a bare `ann@example.com`, or the `Ann Lee <ann@example.com>`
 * a pasted header line carries, with any quotes round the name dropped.
 * Trailing commas and semicolons -- what a person types to move on to the
 * next one -- are not part of it. `null` for nothing at all.
 */
export function parseTypedAddress(text: string): MailAddress | null {
  const trimmed = text
    .trim()
    .replace(/[,;]+$/, '')
    .trim()
  if (!trimmed) return null
  const angled = /^(.*?)\s*<([^<>]+)>$/.exec(trimmed)
  if (angled) {
    const name = angled[1]!
      .trim()
      .replace(/^"(.*)"$/, '$1')
      .trim()
    return { name, email: angled[2]!.trim() }
  }
  return { name: '', email: trimmed }
}

// ── (p) The split inbox: category tabs ─────────────────────────────────
//
// TODO(p): mirrors `Category::ALL`'s order in `jatayu_core::mail` --
// Priority, Important, Other, Newsletter, Notification -- which is also the
// order `MailCategory` in `types.ts` declares its five members in. Written
// out again here, as a value rather than derived from the type, because a
// type has no order at runtime for a tab strip to read.
//
// Priority leads rather than following Important: a thread lands there
// either by a standing per-sender rule (`setCategoryFor(id, 'priority')`,
// the VIP rule `set_thread_category` already carries) or by being flagged
// just this once (`setThreadPriority`/`mail.setPriority`), and either way it
// is the one tab worth checking before anything else in the split.
export const CATEGORY_TABS: { key: MailCategory; label: string }[] = [
  { key: 'priority', label: 'Priority' },
  { key: 'important', label: 'Important' },
  { key: 'other', label: 'Other' },
  { key: 'newsletter', label: 'Newsletters' },
  { key: 'promotion', label: 'Promotions' },
  { key: 'notification', label: 'Notifications' },
]

/** Mail sent to many rather than written to you: a newsletter, a promotion
 *  or a notification -- `Category::is_bulk`'s own three. */
export function isBulkCategory(category: MailCategory | null | undefined): boolean {
  return category === 'newsletter' || category === 'promotion' || category === 'notification'
}

/** `Tab`/`Shift+Tab`'s own arithmetic: the tab `step` positions from
 *  `current`, wrapping -- `null` for "All" (no category filter) wraps in
 *  alongside the four named ones, at the front. */
export function stepCategoryTab(current: MailCategory | null, step: 1 | -1): MailCategory | null {
  const order: (MailCategory | null)[] = [null, ...CATEGORY_TABS.map((t) => t.key)]
  const at = order.indexOf(current)
  const next = ((((at < 0 ? 0 : at) + step) % order.length) + order.length) % order.length
  return order[next]!
}

/**
 * A tab's badge, out of `category_counts`' rows: one category's threads, or
 * every row together for "All" (`null`) -- the uncategorised included,
 * since "All" lists them too.
 */
export function categoryTabCount(
  counts: readonly CategoryCount[],
  key: MailCategory | null,
): { threads: number; unread: number } {
  const rows = key === null ? counts : counts.filter((c) => c.category === key)
  return {
    threads: rows.reduce((sum, c) => sum + c.threads, 0),
    unread: rows.reduce((sum, c) => sum + c.unread, 0),
  }
}

// ── Showing only some of a list ─────────────────────────────────────────

/** The toggles over a list, each narrowing it to what one mark on a row
 *  says. Any mailbox has them, and turned on together they are an AND. */
export type MailOnly = 'unread' | 'starred' | 'attachments'

export const MAIL_ONLY: readonly { key: MailOnly; label: string }[] = [
  { key: 'unread', label: 'Unread' },
  { key: 'starred', label: 'Starred' },
  { key: 'attachments', label: 'Attachments' },
]

/** `filter`, narrowed by whichever toggles are on. */
export function withOnly(filter: ThreadFilter, only: ReadonlySet<MailOnly>): ThreadFilter {
  const narrowed = { ...filter }
  if (only.has('unread')) narrowed.unread = true
  if (only.has('starred')) narrowed.starred = true
  if (only.has('attachments')) narrowed.hasAttachments = true
  return narrowed
}

/** Would `thread` be listed with these toggles on? */
export function matchesOnly(
  thread: Pick<Thread, 'unreadCount' | 'starred' | 'hasAttachments'>,
  only: ReadonlySet<MailOnly>,
): boolean {
  return (
    (!only.has('unread') || thread.unreadCount > 0) &&
    (!only.has('starred') || thread.starred) &&
    (!only.has('attachments') || thread.hasAttachments)
  )
}

/**
 * A fresh page of a narrowed list, with the rows that have stopped matching
 * through what was done to them here put back where their date says --
 * see `MailState.#lingering`. Only ever a row still on screen, so one
 * archived while the page was on its way does not come back.
 */
export function keepLingering(
  page: readonly Thread[],
  shown: readonly Thread[],
  lingering: ReadonlySet<ThreadId>,
): Thread[] {
  const rows = page.slice()
  const listed = new Set(page.map((t) => t.id))
  for (const row of shown) {
    if (!lingering.has(row.id) || listed.has(row.id)) continue
    const at = rows.findIndex((t) => t.lastDate < row.lastDate)
    rows.splice(at < 0 ? rows.length : at, 0, row)
  }
  return rows
}

/** The toggles in words, for the assistant: "unread starred mail". */
export function onlyPhrase(only: ReadonlySet<MailOnly>): string {
  const kinds = MAIL_ONLY.filter((o) => o.key !== 'attachments' && only.has(o.key))
  const mail = [...kinds.map((o) => o.label.toLowerCase()), 'mail'].join(' ')
  return only.has('attachments') ? `${mail} with attachments` : mail
}

/** What a narrowed list says when nothing is left in it. */
export function onlyEmptyLead(only: ReadonlySet<MailOnly>): string {
  if (only.size !== 1) return 'Nothing matches these filters'
  if (only.has('unread')) return 'No unread mail here'
  if (only.has('starred')) return 'Nothing starred here'
  return 'No attachments here'
}

/** What a mailbox with nothing in it says, by what it is for: an empty Inbox
 *  is good news, an empty Trash is just empty. `note` is the quieter line. */
export function mailboxEmptyCopy(
  mailbox: Pick<Mailbox, 'role' | 'pseudo'> | null | undefined,
  snoozed: boolean,
): { lead: string; note: string } {
  if (snoozed)
    return {
      lead: 'Nothing snoozed',
      note: 'Snooze a conversation and it comes back here until then.',
    }
  if (mailbox?.pseudo === 'starred') {
    return { lead: 'Nothing starred', note: 'Star a conversation to keep it close.' }
  }
  switch (mailbox?.role) {
    case 'inbox':
      return { lead: 'Nothing needs you', note: 'New mail will show up here.' }
    case 'drafts':
      return { lead: 'No drafts', note: 'Messages you start and leave unfinished are kept here.' }
    case 'sent':
      return { lead: 'Nothing sent yet', note: 'Messages you send will be listed here.' }
    case 'trash':
      return {
        lead: 'Trash is empty',
        note: 'Conversations you delete wait here before they are gone for good.',
      }
    case 'spam':
      return { lead: 'No spam', note: 'Mail that looks unwanted is kept here.' }
    case 'archive':
      return {
        lead: 'Nothing archived',
        note: 'Archived conversations are kept here, out of your Inbox.',
      }
    default:
      return { lead: 'Nothing here', note: 'This mailbox has no conversations right now.' }
  }
}

/** Which toggles each mailbox was left on, as `jatayu.mail.list.only`
 *  holds them. Anything unreadable, or no longer a toggle, is dropped. */
export function parseOnlyPref(raw: string | null): Map<MailboxId, ReadonlySet<MailOnly>> {
  const parsed: unknown = raw ? JSON.parse(raw) : null
  const out = new Map<MailboxId, ReadonlySet<MailOnly>>()
  if (typeof parsed !== 'object' || parsed === null || Array.isArray(parsed)) return out
  const known = new Set<unknown>(MAIL_ONLY.map((o) => o.key))
  for (const [mailbox, keys] of Object.entries(parsed)) {
    if (!Array.isArray(keys)) continue
    const only = keys.filter((k): k is MailOnly => known.has(k))
    if (only.length > 0) out.set(mailbox, new Set(only))
  }
  return out
}

export function serializeOnlyPref(
  byMailbox: ReadonlyMap<MailboxId, ReadonlySet<MailOnly>>,
): string {
  return JSON.stringify(Object.fromEntries([...byMailbox].map(([box, only]) => [box, [...only]])))
}

/** Does this mailbox draw the split-inbox category tabs -- only the inbox
 *  does, per `MailView.svelte`'s own `showTabs` -- and so is a category
 *  filter ever meaningful to send for it. A mailbox with no tabs showing a
 *  category anyway is finding 1: the filter leaking into Sent, Archive, a
 *  label, wherever there is no tab strip to have set it from.
 *
 *  Reads `role` alone, never a mailbox's name: `refreshMailboxes`'s own
 *  `promoteGmailInbox` is what makes sure the one Gmail account's `\Inbox`
 *  label that is really the Inbox already carries `role: 'inbox'` by the
 *  time anything here asks, so nothing downstream needs to know a label
 *  was ever mistaken for a folder in the first place. */
export function mailboxHasTabs(mailbox: Pick<Mailbox, 'role'> | null | undefined): boolean {
  return mailbox?.role === 'inbox'
}

// ── Gmail's own system labels, still IMAP-escaped on the wire ──────────
//
// A Gmail account's special-use mailboxes arrive named `\Inbox`,
// `\Important`, `\Starred`, and so on -- RFC 6154's own backslash-prefixed
// spelling, which a parsing bug let straight through to `remoteName`
// instead of resolving to the right `role`. A sync agent is fixing the
// parser and repairing rows already on disk; this is the interface's own
// half: cope with both an old, still-escaped row and a new, correctly-typed
// one, so nobody has to wait for a resync before "Inbox" reads as "Inbox".

/** Gmail's system labels, case-insensitively, once IMAP's own backslash
 *  escaping is stripped -- `null` for an ordinary folder (a person's own,
 *  or any name escaping could not have produced). */
export type GmailSystemLabel =
  'inbox' | 'sent' | 'drafts' | 'starred' | 'important' | 'spam' | 'trash' | 'all'

const GMAIL_SYSTEM_LABELS: Record<string, GmailSystemLabel> = {
  inbox: 'inbox',
  sent: 'sent',
  draft: 'drafts',
  drafts: 'drafts',
  starred: 'starred',
  important: 'important',
  spam: 'spam',
  trash: 'trash',
  all: 'all',
}

/** Strips IMAP's own one- or two-backslash escaping from a mailbox name,
 *  leaving everything else -- including a `[Gmail]/` folder prefix, which
 *  is not escaping and is `mailboxDisplayName`'s own concern -- untouched. */
function unescapeImapName(remoteName: string): string {
  return remoteName.replace(/^\\{1,2}/, '').trim()
}

export function gmailSystemLabel(remoteName: string): GmailSystemLabel | null {
  return GMAIL_SYSTEM_LABELS[unescapeImapName(remoteName).toLowerCase()] ?? null
}

/** The rename table `mailboxDisplayName` reads once a `[Gmail]/` prefix and
 *  any IMAP escaping are gone -- wider than `GMAIL_SYSTEM_LABELS` above,
 *  since a reader-facing name draws a line `role` has no use for ("Sent
 *  Mail" and "Sent" are the same mailbox, but neither is a `MailCategory`
 *  or anything else code branches on). */
const GMAIL_DISPLAY_NAMES: Record<string, string> = {
  inbox: 'Inbox',
  sent: 'Sent',
  'sent mail': 'Sent',
  draft: 'Drafts',
  drafts: 'Drafts',
  important: 'Important',
  starred: 'Starred',
  spam: 'Spam',
  junk: 'Spam',
  trash: 'Trash',
  bin: 'Trash',
  'all mail': 'All Mail',
}

/**
 * The one name to show for a mailbox, however Gmail happened to spell it on
 * the wire: a `[Gmail]/`/`[Google Mail]/` folder prefix and IMAP's own
 * backslash escaping both stripped, then matched case-insensitively against
 * Gmail's own names. Anything that matches none of those -- a person's own
 * folder, a label, or a provider that is not Gmail at all -- is shown
 * exactly as sent, prefix and escaping aside.
 */
export function mailboxDisplayName(box: Pick<Mailbox, 'remoteName'>): string {
  const stripped = unescapeImapName(box.remoteName.replace(/^\[(Gmail|Google Mail)\]\//i, ''))
  return GMAIL_DISPLAY_NAMES[stripped.toLowerCase()] ?? stripped
}

/**
 * `accountMailboxes`, with Gmail's own `\Inbox` label promoted to serve as
 * the account's Inbox when nothing else already carries `role: 'inbox'` --
 * an old row, synced before the fix that should have given it that role
 * directly. Returns a fresh array; a mailbox that needed no change is
 * returned unchanged (`===` the original), so a caller that only wants to
 * know whether anything moved can ask cheaply.
 *
 * Every *other* Gmail system label (`\Sent`, `\Draft(s)`, `\Starred`,
 * `\Important`, `\Spam`, `\Trash`, `\All`) is left exactly as it arrived --
 * this only ever promotes the one role nothing else has already claimed.
 * `MailNav`'s own folders list is where the rest are read as duplicates and
 * left out, since leaving them as ordinary `role: 'other'` mailboxes is
 * also what lets a reader still find one by its real name if they go
 * looking, rather than this quietly renaming eight mailboxes behind them.
 */
export function promoteGmailInbox(accountMailboxes: readonly Mailbox[]): Mailbox[] {
  if (accountMailboxes.some((m) => m.role === 'inbox')) return accountMailboxes.slice()
  const at = accountMailboxes.findIndex((m) => gmailSystemLabel(m.remoteName) === 'inbox')
  if (at < 0) return accountMailboxes.slice()
  const next = accountMailboxes.slice()
  next[at] = { ...next[at]!, role: 'inbox' }
  return next
}

/**
 * Is this the "Snoozed" pseudo-mailbox `MailNav` builds a row for -- the one
 * place a mailbox listing needs to ask the backend *for* snoozed threads
 * (`ThreadFilter.snoozed: true`) rather than hide them (`false` everywhere
 * else, per `Thread.snoozedUntil`'s own docs: a snooze does not move a
 * thread out of the mailbox it otherwise belongs to, so leaving `snoozed`
 * unset there would show it in both places at once).
 *
 * Matched by `Mailbox.pseudo`, never by name. It is not a real IMAP mailbox
 * (see `mock-mail.ts`'s own note on why), and a real folder that happens to
 * be called "Snoozed" -- Spark makes one -- matched by name would list only
 * snoozed threads, which is to say nothing, with a zero unread badge.
 *
 * The "All accounts" Snoozed row (`unifiedMailboxes`) counts too, by its id:
 * it is every account's Snoozed view at once, and the list, the row menu's
 * Unsnooze and the "Until Tue 8:00" date column all want exactly what a
 * single account's Snoozed row gets.
 */
export function isSnoozedMailbox(
  mailbox: (Pick<Mailbox, 'pseudo'> & Partial<Pick<Mailbox, 'id'>>) | null | undefined,
): boolean {
  if (mailbox?.pseudo === 'unified') return mailbox.id === unifiedMailboxId('snoozed')
  return mailbox?.pseudo === 'snoozed'
}

/**
 * Does this account need `mail.svelte.ts`'s own stand-in Snoozed mailbox?
 *
 * True once the account has an Inbox (nothing to filter otherwise) and no
 * mailbox of its own already answering `pseudo: 'snoozed'` -- the mock seeds
 * one for each of its two accounts; no real backend sends one at all today.
 * `refreshMailboxes` asks this per account, once its mailboxes have loaded,
 * before deciding whether to synthesise a row.
 */
export function needsSyntheticSnoozedMailbox(
  accountMailboxes: readonly Pick<Mailbox, 'role' | 'pseudo'>[],
): boolean {
  return (
    accountMailboxes.some((m) => m.role === 'inbox') &&
    !accountMailboxes.some((m) => m.pseudo === 'snoozed')
  )
}

/** The id prefix every mailbox `needsSyntheticSnoozedMailbox` calls for
 *  carries. Never sent to the backend as a mailbox id in its own right --
 *  `listTarget` below is what redirects it before any command sees it. */
const SYNTHETIC_SNOOZED_PREFIX = 'synthetic-snoozed:'

/** The id `refreshMailboxes` gives the stand-in Snoozed row it builds for
 *  one account. A plain string, not a real id any backend minted -- see
 *  `listTarget`. */
export function syntheticSnoozedMailboxId(accountId: AccountId): MailboxId {
  return `${SYNTHETIC_SNOOZED_PREFIX}${accountId}`
}

// ── All accounts at once: the unified rows ─────────────────────────────
//
// With two or more accounts, `MailNav` draws an "All accounts" section over
// the per-account ones: every Inbox in one list, and the same for Snoozed,
// Drafts, Sent, Archive, Spam and Trash. Each is a pseudo-mailbox like the
// synthetic Snoozed row above -- never sent to the backend as an id in its
// own right; `listTarget` expands it into the real mailboxes it gathers,
// which `refresh` then hands to `list_threads_across` in one go.

/** The id prefix every unified row carries -- see `unifiedMailboxId`. */
export const UNIFIED_PREFIX = 'unified:'

/** What a unified row gathers. Every kind but `snoozed` is the `role` of the
 *  real mailboxes it lists; `snoozed` lists every Inbox, filtered to what is
 *  snoozed, the way a single account's synthetic Snoozed row does. */
export type UnifiedKind = 'inbox' | 'snoozed' | 'drafts' | 'sent' | 'archive' | 'spam' | 'trash'

/** In the order `MailNav` draws them -- the per-account order, Starred aside
 *  (a mock-only view with no real mailbox behind it to gather). */
const UNIFIED_KINDS: { kind: UnifiedKind; gathers: MailboxRole; name: string }[] = [
  { kind: 'inbox', gathers: 'inbox', name: 'All inboxes' },
  { kind: 'snoozed', gathers: 'inbox', name: 'Snoozed' },
  { kind: 'drafts', gathers: 'drafts', name: 'Drafts' },
  { kind: 'sent', gathers: 'sent', name: 'Sent' },
  { kind: 'archive', gathers: 'archive', name: 'Archive' },
  { kind: 'spam', gathers: 'spam', name: 'Spam' },
  { kind: 'trash', gathers: 'trash', name: 'Trash' },
]

export function unifiedMailboxId(kind: UnifiedKind): MailboxId {
  return `${UNIFIED_PREFIX}${kind}`
}

/** Is this one of the "All accounts" rows -- by `pseudo`, never by name or
 *  id alone, the same rule `isSnoozedMailbox` keeps. */
export function isUnifiedMailbox(mailbox: Pick<Mailbox, 'pseudo'> | null | undefined): boolean {
  return mailbox?.pseudo === 'unified'
}

function unifiedKindOf(id: MailboxId): (typeof UNIFIED_KINDS)[number] | null {
  if (!id.startsWith(UNIFIED_PREFIX)) return null
  const kind = id.slice(UNIFIED_PREFIX.length)
  return UNIFIED_KINDS.find((k) => k.kind === kind) ?? null
}

/** A mailbox that is a folder some server actually has: not a mock view,
 *  not a synthetic Snoozed stand-in, not a unified row. */
function isRealMailbox(m: Pick<Mailbox, 'pseudo'>): boolean {
  return !m.pseudo
}

/**
 * The "All accounts" rows for this set of mailboxes: one per kind that at
 * least one account actually has, in `UNIFIED_KINDS`'s order -- and none at
 * all unless two or more of `accountIds` have mailboxes loaded, since with
 * one account a unified Inbox would only be its Inbox drawn twice.
 *
 * Kept apart from the per-account list (`mail.svelte.ts` holds them in
 * `unifiedMailboxes`, not `mailboxes`): a great deal reads `mailboxes` as
 * "real folders, each in one account" -- "Move to…", the label rows, the
 * Gmail duplicate filter -- and a row with no account would confuse all of
 * it. `accountId` is the empty string for the same reason: it belongs to
 * none of them.
 */
export function unifiedMailboxes(
  mailboxes: readonly Mailbox[],
  accountIds: readonly AccountId[],
): Mailbox[] {
  const wanted = new Set(accountIds)
  const real = mailboxes.filter((m) => isRealMailbox(m) && wanted.has(m.accountId))
  if (new Set(real.map((m) => m.accountId)).size < 2) return []
  return UNIFIED_KINDS.filter((k) => real.some((m) => m.role === k.gathers)).map((k): Mailbox => ({
    id: unifiedMailboxId(k.kind),
    accountId: '',
    remoteName: k.name,
    // Snoozed is not an Inbox for anything that reads `role` -- the
    // category tabs, chiefly, which a single account's Snoozed row has
    // never drawn either -- so only the kinds that *are* their role say so.
    role: k.kind === 'snoozed' ? 'other' : k.gathers,
    pseudo: 'unified',
    uidvalidity: 0,
    uidnext: 0,
    highestModseq: 0,
  }))
}

/**
 * Where listing `mailbox` should actually go: the mailbox ids to ask, and
 * whether to ask for snoozed threads or hide them -- `isSnoozedMailbox`'s
 * answer, exactly as `refresh`/`loadMore`/`refreshUnreadCounts` asked it by
 * hand before this existed: `false` for an ordinary mailbox, `true` for a
 * real Snoozed pseudo-mailbox a backend (today, only the mock) sent itself.
 *
 * One id, ordinarily: the mailbox's own. Two exceptions:
 *
 *   - The *synthetic* row `refreshMailboxes` builds for an account whose
 *     backend sends no Snoozed mailbox at all: that id means nothing to
 *     `list_threads`, so it is swapped here for the account's own Inbox,
 *     `snoozed: true` -- "the account's Inbox, filtered," per the plan.
 *   - A unified row (`unifiedMailboxes`): every real mailbox of the role it
 *     gathers, across every account loaded -- every Inbox, `snoozed: true`,
 *     for the unified Snoozed. More than one id is what sends `refresh` to
 *     `list_threads_across` instead of `list_threads`.
 *
 * A backend-sent pseudo-mailbox is left exactly as it was: it lists under
 * its own id, because that id is real as far as whichever backend sent it
 * is concerned, and redirecting it too would mean asking the Inbox alone
 * rather than every mailbox the mock's own "Snoozed" row reads across
 * (`mock-mail.ts`'s `isPseudo`) -- doubling what the mock already answers
 * for itself rather than leaving it be.
 *
 * `null` when there is nothing to ask about at all: no mailbox, or a
 * unified row whose role no loaded account has any longer.
 */
export function listTarget(
  mailbox: Pick<Mailbox, 'id' | 'accountId' | 'pseudo'> | null | undefined,
  mailboxes: readonly Pick<Mailbox, 'id' | 'accountId' | 'role' | 'pseudo'>[],
): { mailboxIds: MailboxId[]; snoozed: boolean } | null {
  if (!mailbox) return null
  if (isUnifiedMailbox(mailbox)) {
    const kind = unifiedKindOf(mailbox.id)
    if (!kind) return null
    const mailboxIds = mailboxes
      .filter((m) => isRealMailbox(m) && m.role === kind.gathers)
      .map((m) => m.id)
    return mailboxIds.length > 0 ? { mailboxIds, snoozed: kind.kind === 'snoozed' } : null
  }
  if (!mailbox.id.startsWith(SYNTHETIC_SNOOZED_PREFIX)) {
    return { mailboxIds: [mailbox.id], snoozed: isSnoozedMailbox(mailbox) }
  }
  const inbox = mailboxes.find((m) => m.accountId === mailbox.accountId && m.role === 'inbox')
  return { mailboxIds: [inbox?.id ?? mailbox.id], snoozed: true }
}

/**
 * What `mail_unread_badges` is asked, one target per row the sidebar draws:
 * keyed by the row's id, reading the mailboxes `listTarget` says that row
 * lists -- so a unified row is its members and the synthetic Snoozed row its
 * account's Inbox, snoozed threads only. A row with nothing to list asks
 * nothing, and has no badge.
 */
export function unreadTargets(
  rows: readonly Pick<Mailbox, 'id' | 'accountId' | 'pseudo'>[],
  mailboxes: readonly Pick<Mailbox, 'id' | 'accountId' | 'role' | 'pseudo'>[],
): UnreadTarget[] {
  return rows.flatMap((row) => {
    const target = listTarget(row, mailboxes)
    return target ? [{ key: row.id, mailboxes: target.mailboxIds, snoozed: target.snoozed }] : []
  })
}

/**
 * Which accounts have mail, and how each stands -- what the mailbox list was
 * last read for. The sidebar reads the mailboxes again only when this moves:
 * an account added, removed or signed in again, not every visit.
 */
export function mailAccountKey(
  accounts: readonly Pick<Account, 'id' | 'services' | 'status'>[],
): string {
  return accounts
    .filter((a) => a.services.mail)
    .map((a) => `${a.id}:${a.status.type}`)
    .sort()
    .join(',')
}

/**
 * Do two values parsed from JSON say the same thing? What a reload compares
 * before it replaces what is on screen, so a list read again and found the
 * same draws nothing again. A key present on one side and missing on the
 * other counts as a difference, which only ever costs a redraw.
 */
export function sameJson(a: unknown, b: unknown): boolean {
  if (a === b) return true
  if (typeof a !== 'object' || typeof b !== 'object' || a === null || b === null) return false
  if (Array.isArray(a)) {
    if (!Array.isArray(b) || a.length !== b.length) return false
    return a.every((v, i) => sameJson(v, b[i]))
  }
  if (Array.isArray(b)) return false
  const x = a as Record<string, unknown>
  const y = b as Record<string, unknown>
  const keys = Object.keys(x)
  if (keys.length !== Object.keys(y).length) return false
  return keys.every((k) => k in y && sameJson(x[k], y[k]))
}

/**
 * `next`, with every row that says the same as the one already drawn under
 * its id replaced by that one -- and `prev` itself when nothing at all has
 * changed, order included. A keyed list then redraws only the rows that did.
 */
export function reuseRows<T extends HasId>(next: T[], prev: T[]): T[] {
  const byId = new Map(prev.map((row): [string, T] => [row.id, row]))
  let same = next.length === prev.length
  const rows = next.map((row, i) => {
    const old = byId.get(row.id)
    if (old !== undefined && sameJson(old, row)) {
      if (prev[i] !== old) same = false
      return old
    }
    same = false
    return row
  })
  return same ? prev : rows
}

/**
 * Several mailboxes' `category_counts` as one: each category's threads and
 * unread threads added up, in the order each category is first met. What
 * the unified Inbox's tab badges read, one count per account's Inbox.
 */
export function sumCategoryCounts(lists: readonly (readonly CategoryCount[])[]): CategoryCount[] {
  const sums = new Map<MailCategory | null, CategoryCount>()
  for (const count of lists.flat()) {
    const sum = sums.get(count.category) ?? { category: count.category, threads: 0, unread: 0 }
    sum.threads += count.threads
    sum.unread += count.unread
    sums.set(count.category, sum)
  }
  return [...sums.values()]
}

// ── Sync status ─────────────────────────────────────────────────────────

/** Is this account's task partway through a pass -- anything but resting,
 *  whether between passes (`idle`) or waiting on IMAP IDLE (`idling`). */
export function syncInProgress(progress: Pick<MailSyncProgress, 'phase'>): boolean {
  return progress.phase !== 'idle' && progress.phase !== 'idling'
}

/**
 * The newest "last synced" among `accountIds`: the session's own
 * `MailSyncProgress.lastSyncedAt` where it has one, the account record's
 * `lastSyncedAt` otherwise (a pass finished before this session began).
 * `null` when none of them has ever finished one.
 */
export function newestSyncedAt(
  accountIds: readonly AccountId[],
  statuses: readonly Pick<MailSyncProgress, 'accountId' | 'lastSyncedAt'>[],
  accounts: readonly Pick<Account, 'id' | 'lastSyncedAt'>[],
): string | null {
  let newest: string | null = null
  for (const id of accountIds) {
    const at =
      statuses.find((s) => s.accountId === id)?.lastSyncedAt ??
      accounts.find((a) => a.id === id)?.lastSyncedAt ??
      null
    if (at && (!newest || new Date(at).getTime() > new Date(newest).getTime())) newest = at
  }
  return newest
}

// ── Quick cleanup ───────────────────────────────────────────────────────

/** Is every word of `query` somewhere in this sender's address or name,
 *  ignoring case -- `InboxSender::matches`' rule in
 *  `jatayu_core::mail::cleanup`, applied to rows already on screen while
 *  `inbox_senders` is asked the same thing. A blank `query` matches all. */
export function senderMatches(sender: Pick<InboxSender, 'email' | 'name'>, query: string): boolean {
  const email = sender.email.toLowerCase()
  const name = sender.name.toLowerCase()
  return query
    .toLowerCase()
    .split(/\s+/)
    .filter(Boolean)
    .every((word) => email.includes(word) || name.includes(word))
}

// ── (i) Invitations ─────────────────────────────────────────────────

/** Is the current response to `invite` the one `choice` names -- what
 *  highlights Accept/Maybe/Decline on the invite card. */
export function isCurrentInviteResponse(
  invite: MailInvite,
  choice: 'accepted' | 'tentative' | 'declined',
): boolean {
  return invite.myResponse === choice
}

/** A cancellation is shown plainly -- no Accept/Maybe/Decline, per the
 *  plan -- because there is nothing left to RSVP to. */
export function inviteIsCancelled(invite: MailInvite): boolean {
  return invite.method === 'cancel'
}

/** The optimistic patch a click on Accept/Maybe/Decline applies before the
 *  round trip to `respond_to_invite` lands. Pure so the card's highlight
 *  updates the instant it is pressed, the same optimism every other mail
 *  action in this app already has. */
export function applyInviteResponse(
  invite: MailInvite,
  response: 'accepted' | 'tentative' | 'declined',
): MailInvite {
  return { ...invite, myResponse: response }
}

// ── Search: keyset paging ───────────────────────────────────────────

/** Append a search page to what is already on screen, without duplicating a
 *  thread a second page happens to repeat -- the index can return the same
 *  thread near a page boundary if it is written to between two requests. */
export function mergeSearchPage(existing: readonly Thread[], page: readonly Thread[]): Thread[] {
  const seen = new Set(existing.map((t) => t.id))
  const merged = existing.slice()
  for (const t of page) {
    if (seen.has(t.id)) continue
    seen.add(t.id)
    merged.push(t)
  }
  return merged
}

/**
 * Where a search result lives, when that is not the Inbox -- the word its row
 * shows, since a result otherwise looks like any Inbox row and one filed
 * elsewhere read as mail gone missing. `null` for the Inbox, or nothing known.
 */
export function searchPlace(roles: readonly MailboxRole[] | undefined): string | null {
  if (!roles || roles.length === 0 || roles.includes('inbox')) return null
  if (roles.includes('trash')) return 'Trash'
  if (roles.includes('spam')) return 'Spam'
  const only = (role: MailboxRole) =>
    roles.includes(role) && roles.every((r) => r === role || r === 'all')
  if (only('drafts')) return 'Draft'
  if (only('sent')) return 'Sent'
  if (roles.every((r) => r === 'archive' || r === 'all')) return 'Archived'
  return 'Not in Inbox'
}

// ── Refresh: covering what is already on screen ─────────────────────────

/**
 * How many rows `refresh` asks for -- ordinarily one page, but widened to
 * cover whatever is already loaded, so a live refresh mid-scroll cannot
 * shrink the list out from under a reader who has scrolled past page one
 * (finding 2). Capped well short of "the whole mailbox": a mailbox scrolled
 * deep into is exactly the case a live refresh has to stay cheap for, not
 * the case to make into a full requery.
 */
export function refreshLimit(loadedCount: number, page = 50): number {
  return Math.min(Math.max(page, loadedCount), page * 20)
}

// ── Whichever list is on screen ──────────────────────────────────────────

/**
 * The list `j`/`k` and prefetch should both read: search results while a
 * query is active -- `MailView.svelte`'s own condition for which one it
 * draws -- the mailbox's own threads otherwise. Finding 3: `#neighbour` read
 * `threads` unconditionally, so `j`/`k` moved through the mailbox behind a
 * search rather than through what was on screen.
 */
export function visibleThreadList<T>(
  query: string,
  threads: readonly T[],
  searchResults: readonly T[],
): readonly T[] {
  return query.trim() ? searchResults : threads
}

/**
 * Every thread from `fromId` to `toId` in `list`, both ends included and in
 * list order whichever way round they are given -- Shift+click's range.
 * Only `[toId]` when `fromId` is not in `list` (no anchor yet, or one left
 * behind on a list no longer showing), and nothing when `toId` is not.
 */
export function threadRange(
  list: readonly Pick<Thread, 'id'>[],
  fromId: string | null,
  toId: string,
): string[] {
  const to = list.findIndex((t) => t.id === toId)
  if (to < 0) return []
  const from = fromId === null ? -1 : list.findIndex((t) => t.id === fromId)
  if (from < 0) return [toId]
  const [lo, hi] = from <= to ? [from, to] : [to, from]
  return list.slice(lo, hi + 1).map((t) => t.id)
}

/** Which kind of mailbox `box` is, when its mail can be deleted for good --
 *  Trash or Spam, an account's own or the "All accounts" row gathering
 *  them -- and `null` for every other. What decides where "Empty" and
 *  "Delete forever" are offered; the backend refuses the rest regardless. */
export function emptiableRole(
  box: Pick<Mailbox, 'role'> | null | undefined,
): 'trash' | 'spam' | null {
  return box?.role === 'trash' || box?.role === 'spam' ? box.role : null
}

/** Which of a thread's messages start expanded when it is opened: the
 *  newest, and every one not yet read -- an unread reply in the middle of a
 *  long thread must not hide behind its one-line summary. */
export function openOnArrival(messages: readonly Pick<MailMessage, 'id' | 'flags'>[]): Set<string> {
  const open = new Set(messages.filter((m) => !m.flags.seen).map((m) => m.id))
  const newest = messages.at(-1)
  if (newest) open.add(newest.id)
  return open
}

/** The next or previous thread in `list`, `step` positions from
 *  `selectedId` -- `list[0]` when nothing is selected or the selection is
 *  not in `list` at all (a stale id left over from switching lists). */
export function neighbourThread(
  list: readonly Thread[],
  selectedId: string | null,
  step: 1 | -1,
): Thread | null {
  if (!selectedId) return list[0] ?? null
  const at = list.findIndex((t) => t.id === selectedId)
  if (at < 0) return list[0] ?? null
  return list[at + step] ?? null
}

// ── Remote images: allow-list matching ──────────────────────────────

/** Would the standing allow-list let this sender's remote images load --
 *  an exact address, or its domain? Mirrors `mailview::remote_images_allowed`
 *  in Rust; kept here too so the Settings → Accounts list can say "already
 *  allowed" without a round trip for every row. */
export function remoteImagesAllowed(settings: RemoteImageSettings, senderEmail: string): boolean {
  const email = senderEmail.trim().toLowerCase()
  if (settings.senders.some((s) => s.trim().toLowerCase() === email)) return true
  const domain = email.split('@')[1]
  if (!domain) return false
  return settings.domains.some((d) => d.trim().toLowerCase() === domain)
}
