// Mirrors the serde representations in `jatayu-core`. Kept hand-written
// rather than generated: the surface is small, and a hand-written type is a
// place to document what the field *means* to the interface.
//
// Two conventions hold throughout, so a domain added later reads like the
// ones before it:
//
//   Ids          every `XId` is a `string`, and they are all declared
//                together below rather than beside their own records.
//
//   Closed sets  the *array* is the declaration and the type is derived from
//                it: `export const X = [...] as const`, then
//                `export type T = (typeof X)[number]`. Written the other way
//                round -- a union with an array typed `T[]` beside it -- the
//                two drift, because a member added to the union and forgotten
//                in the array still compiles and the picker it feeds silently
//                loses a row.

// `ChangeKind` alone comes from the generated client rather than being
// declared below with everything else -- see the re-export beside
// `ChangeEvent` for why.
import type { ChangeKind } from './generated/commands'

// ── Ids, every domain's at once ──────────────────────────────────────────
export type JournalId = string
export type EntryId = string
export type NoteId = string
export type RoutineId = string
export type RoutineRunId = string
export type JobId = string
export type WritingId = string
export type ProposalId = string
export type TrashId = string
export type BlobId = string
export type ProjectId = string
export type TaskId = string
export type BlockId = string
export type CalendarId = string
export type EventId = string
export type TrackerId = string
export type ReadingId = string
export type ConversationId = string
export type MessageId = string
export type MemoryId = string
export type MemoryTopicId = string
/** One change the assistant made on its own; see `AssistantChange`. */
export type ChangeId = string
export type SkillId = string
export type AreaId = string
export type GoalId = string
export type KindId = string
export type ItemId = string
export type LogId = string
export type AccountId = string
export type RecordingId = string
export type TranscriptId = string
export type VoiceprintId = string
export type TemplateId = string
export type ChatLinkId = string
export type NewsSourceId = string
export type StoryId = string
export type QueueEntryId = string
export type ConsumptionId = string
export type BankLinkId = string
export type BankAccountId = string
export type TxnId = string
export type MoneyCategoryId = string
export type MoneyRuleId = string

/** A ProseMirror document. Opaque to everything but the editor. */
export type RichDoc = { type: 'doc'; content?: unknown[] }

export interface Journal {
  id: JournalId
  name: string
  /** `#rrggbb`; drives the journal's accent throughout the interface. */
  color: string
  icon: string
  description: string
  sortOrder: number
  /**
   * Which of the vault's trackers this journal draws chips for.
   *
   * Ids, not definitions. A tracker is a vault record — see `Tracker` — so
   * "meditate" does not have to belong to the work journal or the personal
   * one. What stays here is the only part that really was a per-journal
   * setting: which chips this page offers.
   */
  shownTrackers: TrackerId[]
  /** Which template each day's entry starts from. Absent for a blank page. */
  templates?: JournalTemplates
  /**
   * The assistant's own journal: notes it leaves itself, filed under the day
   * they are about. At most one; only the backend sets it, and a save keeps
   * what is stored. Theirs to read, but not their writing.
   */
  assistant?: boolean
  /**
   * Whether the assistant may learn from this journal: read its entries while
   * it dreams, and remember and judge from what it reads. Off until opened
   * here; `AgentSettings.learnFromJournals` turns every journal off at once.
   */
  assistantLearns?: boolean
  createdAt: string
  updatedAt: string
}

// ── Purpose: areas and goals ─────────────────────────────────────────────
//
// An area is a part of your life; a goal is an outcome under one. Every
// record that represents effort can point at one of the two, and that pointer
// is what makes "where did my week go, by area" answerable. Areas were called
// roles until November 2026; see `jatayu_core::purpose` for what kept the
// old word.

/** A part of your life. A handful of these, changing about once a year. */
export interface Area {
  id: AreaId
  name: string
  /** `#rrggbb`. The axis colour of every balance chart, so it is identity. */
  color: string
  /** A short emoji or glyph. */
  icon: string
  notes: string
  /** Retired: kept for its history, gone from the pickers. */
  archived: boolean
  sortOrder: number
  createdAt: string
  updatedAt: string
}

/** An area with the two counts the sidebar draws under its name. */
export interface AreaInfo extends Area {
  goals: number
  open: number
}

export const GOAL_STATUSES = ['active', 'paused', 'done', 'dropped'] as const
export type GoalStatus = (typeof GOAL_STATUSES)[number]

/** Paused counts as open: it is on the books, just not this month. */
export function goalIsOpen(status: GoalStatus): boolean {
  return status === 'active' || status === 'paused'
}

/** An outcome you want, under an area. */
export interface Goal {
  id: GoalId
  /** Every goal belongs to exactly one area. */
  areaId: AreaId
  title: string
  notes: string
  status: GoalStatus
  /**
   * When you would like this to be true by. Soft, deliberately: nothing is
   * ever overdue against it and no notification is raised. A goal that
   * nagged would be a task.
   */
  horizon?: string | null
  sortOrder: number
  createdAt: string
  updatedAt: string
  completedAt?: string | null
  /** Set when the assistant is driving this goal. Kept by the core on a whole
   *  save: change it with `driveGoal` and `setGoalDrive`. */
  drive?: Drive | null
}

/**
 * The assistant driving a goal: it agrees a plan with the owner, puts the
 * sessions in the calendar, checks in, reviews every week with a forecast,
 * and replans when a week slips.
 */
export interface Drive {
  /** `YYYY-MM-DD`. */
  since: string
  stage: DriveStage
  /** Why it matters to them, in their words. */
  why: string
  /** The weekly rhythm agreed: "three runs, long one on Sunday". */
  rhythm: string
  /** The skill followed while coaching it, if any. */
  skillId?: SkillId | null
  /** The note holding the plan, rewritten as it changes. */
  planNoteId?: NoteId | null
  /** How hard to push on this goal; absent is the assistant's own setting. */
  push?: Push | null
  /** Weekly reviews, oldest first. */
  reviews?: GoalReview[]
}

/** `kickoff` waits for the conversation that agrees the plan. */
export type DriveStage = 'kickoff' | 'underWay' | 'paused' | 'finished'

export interface GoalReview {
  /** `YYYY-MM-DD`. */
  on: string
  forecast: Forecast
  summary: string
  /** What changes next week. */
  next: string
}

export type Forecast = 'onTrack' | 'atRisk' | 'offTrack'

/** Where a driven goal stands, worked out from the vault. */
export interface GoalProgress {
  goalId: GoalId
  /** The plan note's text, if there is one. */
  plan?: string | null
  measures: MeasureLine[]
  /** This week's sessions: time blocks filed under the goal. */
  sessionsPlanned: number
  sessionsDone: number
  minutesPlanned: number
  minutesDone: number
  openTasks: number
  tasksDoneThisWeek: number
  /** Until the horizon; absent when there is none. Negative once past. */
  weeksLeft?: number | null
  lastReview?: GoalReview | null
}

export interface MeasureLine {
  trackerId: TrackerId
  name: string
  /** "2 of 3 sessions this week". */
  line: string
  standing?: string | null
  /** The check-in question, when this is read by asking. */
  question?: string | null
}

/**
 * What a record is *for*.
 *
 * Pointing at an area directly is not a degraded case of pointing at a goal:
 * a great deal of family life serves no particular outcome and is still the
 * thing you most want counted.
 */
export type Purpose = { type: 'goal'; id: GoalId } | { type: 'area'; id: AreaId }

export interface GoalQuery {
  areaId?: AreaId | null
  statuses?: GoalStatus[]
  horizonTo?: string | null
  limit?: number | null
}

/**
 * Minutes recorded against one purpose over a window.
 *
 * `purpose` absent is the unattributed row, which is always present. Most of
 * a life is not booked against anything, and a chart that dropped that share
 * would be flattering rather than useful.
 */
export interface PurposeMinutes {
  purpose?: Purpose | null
  actualMinutes: number
  plannedMinutes: number
  blocks: number
}

/**
 * Minutes of somebody else's meetings, by the area their calendar serves.
 *
 * Reported apart from `PurposeMinutes` rather than summed into it: an event
 * is a claim on an hour and a block is your record of one, and adding them
 * would double-count every meeting you also logged.
 */
export interface AreaEventMinutes {
  areaId?: AreaId | null
  minutes: number
  events: number
}

/** Both halves of the balance report, fetched together so they cannot disagree. */
export interface BalanceReport {
  purposes: PurposeMinutes[]
  events: AreaEventMinutes[]
}

/** What has happened against one goal, over all time. */
export interface GoalActivity {
  openTasks: number
  doneTasks: number
  projects: number
  actualMinutes: number
  entries: number
  readings: number
  items: number
  /** The most recent of everything above. What the Overview sorts by. */
  lastTouched?: string | null
}

// ── Mail and meetings, counted ───────────────────────────────────────────
//
// What the Overview's mail, meeting and people widgets draw: a window of
// each, counted in Rust because who a message is from and what an event is
// called are sealed. See `jatayu_core::insights` for the rules.

/** A window of mail. `received` is from somebody else; `sent` is yours. */
export interface MailActivity {
  received: number
  sent: number
  /** Of `received`, how many are still unread. */
  unread: number
  /** One row per day of the window, oldest first, empty days included. */
  days: MailDay[]
  /** `received` by category: the four, then the uncategorised. */
  categories: MailCategoryCount[]
  /** Whoever sent the most, people and machines alike. */
  senders: MailSender[]
  /** People you exchanged mail with -- newsletters and notifications left out. */
  correspondents: MailCorrespondent[]
}

export interface MailDay {
  date: string
  received: number
  sent: number
}

export interface MailCategoryCount {
  /** `null` is mail nothing has sorted yet. */
  category: MailCategory | null
  messages: number
}

export interface MailSender {
  /** Lower-cased. */
  email: string
  /** The display name on their latest message, or empty. */
  name: string
  messages: number
  unread: number
  /** What most of their mail was sorted as. */
  category: MailCategory | null
}

export interface MailCorrespondent {
  email: string
  name: string
  /** Messages from them. */
  received: number
  /** Messages you sent them. */
  sent: number
  /** The latest message either way, as an instant. */
  last: string
}

/**
 * A window of the calendar: busy, timed events on visible calendars, the same
 * meeting on two calendars counted once.
 */
export interface MeetingActivity {
  events: number
  /** Minutes under an event, overlaps counted once. */
  minutes: number
  days: MeetingDay[]
  /** Events grouped by name, most time first. */
  titles: EventTitle[]
  /** The people in your meetings, most time first, crowded meetings left out. */
  people: MeetingPerson[]
  /** Meetings left out of `people` for having more than eight other people in them. */
  crowded: number
}

export interface MeetingDay {
  date: string
  /** Events starting on this day. */
  events: number
  minutes: number
}

export interface EventTitle {
  /** Empty for events with no name. */
  title: string
  /** The calendar the latest of them is on, for its colour. */
  calendarId: CalendarId
  events: number
  minutes: number
}

export interface MeetingPerson {
  /** A name where an invitation gave one, else the address. */
  name: string
  /** Lower-cased, where an invitation gave one. */
  email?: string
  meetings: number
  minutes: number
}

// ── Tracking ─────────────────────────────────────────────────────────────
//
// Four kinds of thing, one stored shape: a reading is a tracker, an instant
// and a number. The kind decides how the interface *collects* that number
// and how a chart should *aggregate* it, and nothing else.

export const TRACKER_KINDS = [
  /** Done or not done. `value` is 1 or 0; no reading at all means unrecorded. */
  'check',
  /** Something taken, in a dose. One reading per dose, so a day is a sum. */
  'dose',
  /** Something felt, `0..=scaleMax`. Several a day is normal. */
  'scale',
  /** A quantity: minutes, pages, glasses. */
  'amount',
] as const
export type TrackerKind = (typeof TRACKER_KINDS)[number]

/** How readings combine over a day or a week. Fixed per kind. */
export type Aggregate = 'count' | 'sum' | 'mean'

export function aggregateOf(kind: TrackerKind): Aggregate {
  if (kind === 'check') return 'count'
  if (kind === 'scale') return 'mean'
  return 'sum'
}

/**
 * The calendar span a target is counted over.
 *
 * Calendar-aligned rather than rolling: "this week" starts on the week's
 * first day (`localeWeekStart`) and "this year" on the first of January.
 */
export const PERIODS = ['day', 'week', 'month', 'quarter', 'year'] as const
export type Period = (typeof PERIODS)[number]

/**
 * What a target counts within its period: the tracker's own aggregate
 * (minutes summed, severity averaged), or days with something recorded.
 * A check only ever counts days.
 */
export type Tally = 'value' | 'days'

/**
 * How much, over which period: "at least 3 days a week", "at most 60 min a
 * day", "between 60 and 120 min a week", "at least 12 a year".
 *
 * One shape for what used to be a daily `target` number and a `cadence` of
 * times per period. Both bounds are inclusive and at least one is present.
 */
export interface Target {
  min?: number | null
  max?: number | null
  per: Period
  tally: Tally
  /**
   * The tiny version: a value below `min` that still counts as keeping the
   * target, for streaks, consistency and Karma. Only with a `min`.
   */
  tiny?: number | null
}

/**
 * Where a tracker's readings come from.
 *
 * `manual` is somebody recording them. The others are worked out by the core
 * from records the vault already keeps, and cannot be logged to: `time` is
 * actual minutes of time blocks filed under the tracker's own purpose, and
 * `finished` is library items finished (or re-read), on one shelf or all.
 */
export type TrackerSource =
  | { type: 'manual' }
  | { type: 'time' }
  | { type: 'finished'; kindId?: KindId | null }
  /** Minutes of screen time a day: all of it, one category's, or one app's
   *  or site's by its item key (`site:youtube.com`). */
  | { type: 'screenTime'; category?: ScreenCategoryId | null; item?: string | null }
  /** One value a day from Health: a metric's day under `stat`, in its
   *  canonical unit (an `inRange` share as a percentage). */
  | { type: 'health'; metric: Metric; stat: Stat }
  /** Workouts from Health, on the day each started: sessions, minutes or
   *  kilometres, of one activity or (absent) every one. */
  | { type: 'workouts'; activity?: Activity | null; measure?: WorkoutMeasure }
  /** Tasks finished under the tracker's purpose, or every task when it has none. */
  | { type: 'tasksDone' }

export type WorkoutMeasure = 'sessions' | 'minutes' | 'kilometres'

/**
 * A thing you have decided to record.
 *
 * A record of its own in the vault, like a library `Kind`. It was a field
 * inside one journal until goals arrived, and the change is what lets a
 * habit be the *measure* of a goal.
 */
export interface Tracker {
  id: TrackerId
  name: string
  kind: TrackerKind
  /** A name from `tracker-icons.ts`; unknown names fall back to a dot. */
  icon: string
  /** `#rrggbb`. A tracker's own identity in a row of chips. */
  color: string
  /** Shown after the value: `mg`, `min`, `pages`. Empty for a check. */
  unit: string
  /** What the input prefills and the step its buttons take. */
  defaultValue: number
  /** Top of a scale's range; the bottom is always 0. */
  scaleMax: number
  /** Draw this tracker's readings on the calendar. */
  onCalendar: boolean
  /**
   * What this measures, if it measures a goal.
   *
   * A run tracker under "run 10k without stopping" is evidence the goal is
   * alive in a way no task can be: the goal has no work under it and never
   * will, and the only thing saying it is being pursued is that the number
   * keeps arriving.
   */
  purpose?: Purpose | null
  /** Absent is `manual`. See `TrackerSource`. */
  source?: TrackerSource | null
  /**
   * What it is meant to come to, first one first. Absent or empty means
   * nothing is asked of it — a dose is taken when it is taken, and has no
   * streak.
   */
  targets?: Target[]
  /**
   * Karma on a day this counts, signed: earned on a day a habit being built
   * is kept, lost on a day one being broken happens (or, with a daily
   * maximum, a day over it). Absent is the default for its kind -- see
   * `defaultKarma` in `karma.ts` -- and `0` is nothing either way.
   */
  karma?: number | null
  /**
   * A question the assistant asks to take a reading nothing else measures:
   * "How was the evening with the kids, 0 to 5?". Manual trackers only.
   */
  question?: string | null
  /** Retired: keeps its history, leaves the day's chips. */
  archived: boolean
  sortOrder: number
  createdAt: string
  updatedAt: string
}

/** One recorded value. */
export interface Reading {
  id: ReadingId
  /**
   * The journal whose page this was ticked on, if it was ticked on one.
   *
   * Absent for a reading logged from the Overview or the tray. Provenance
   * rather than ownership — exactly what `entryId` already is.
   */
  journalId?: JournalId | null
  trackerId: TrackerId
  /** The entry it was recorded beside, if there was one. */
  entryId?: EntryId | null
  /** `YYYY-MM-DD`. Always known. */
  localDate: string
  /**
   * When it happened, RFC 3339 — or absent, meaning "that day, time
   * unknown". Ticking something on a past page records the day and no
   * minute, because there was no minute to record.
   */
  at?: string | null
  tz: string
  value: number
  note: string
  createdAt: string
  updatedAt: string
}

/** One tracker's day, rolled up. What a chart is built from. */
export interface TrackerDay {
  trackerId: TrackerId
  date: string
  count: number
  sum: number
  max: number
  firstAt?: string | null
  lastAt?: string | null
}

/** Where a deed came from -- `jatayu_core::karma::DeedKind`. */
export const DEED_KINDS = ['task', 'habit', 'journal', 'time', 'finished', 'return'] as const
export type DeedKind = (typeof DEED_KINDS)[number]

/** One thing done, or slipped into, and what it was worth before any cap. */
export interface Deed {
  kind: DeedKind
  /** A task's title, a tracker's name, "Wrote in the journal". */
  label: string
  /** Signed: a habit being broken is negative. */
  points: number
}

/** One day's Karma -- `jatayu_core::karma::KarmaDay`. */
export interface KarmaDay {
  date: string
  /** The good deeds, after every cap. Never negative. */
  earned: number
  /** What the day's slips cost. Never positive, never capped. */
  lost: number
  /** `earned + lost`. */
  net: number
  /** Gains first, at their own worth before the caps. */
  deeds: Deed[]
}

/** `karma`: Karma over a window, and in all. */
export interface KarmaReport {
  /** The day Karma started. Nothing before it counts. */
  since: string
  /** Every day's net since `since`. Can be below zero. */
  total: number
  /** Today's net so far. */
  today: number
  /** The days asked for that have anything, oldest first. */
  days: KarmaDay[]
  /** Which version of the rules scored it. */
  rules: number
  /** The rank, never lower than the highest reached. */
  standing?: RankStanding | null
  /** Every Siddhi earned, oldest first. */
  siddhis?: SiddhiEarned[]
}

/** The seven ranks, in order -- `jatayu_core::karma::Rank`. */
export const RANKS = ['shishya', 'abhyasi', 'sadhaka', 'tapasvi', 'yogi', 'muni', 'siddha'] as const
export type Rank = (typeof RANKS)[number]

/** Where the person stands -- `jatayu_core::karma::RankStanding`. */
export interface RankStanding {
  rank: Rank
  /** The day the rank was reached; absent for the first. */
  since?: string | null
  next?: Rank | null
  /** Lifetime Karma still to go to the next rank. */
  toNext?: number | null
}

/** The Siddhis -- `jatayu_core::karma::Siddhi`. */
export const SIDDHIS = [
  'firstGoodDay',
  'threeReturns',
  'fourWeeks',
  'thirtyEntries',
  'fiftyGoodDays',
  'goalDone',
  'fullWeek',
  'hundredTasks',
] as const
export type Siddhi = (typeof SIDDHIS)[number]

/** A Siddhi, the day it was earned, and what earned it. */
export interface SiddhiEarned {
  siddhi: Siddhi
  on: string
  evidence: string
}

export interface ReadingQuery {
  journalId?: JournalId | null
  trackerIds?: TrackerId[]
  entryId?: EntryId | null
  from?: string | null
  to?: string | null
  /** Only readings that know their time of day. */
  timedOnly?: boolean
  /** Only readings somebody recorded: no derived tracker's worked-out days. */
  recordedOnly?: boolean
  limit?: number | null
}

export type MediaKind = 'image' | 'video' | 'audio' | 'file'

export interface Attachment {
  blob: BlobId
  kind: MediaKind
  mime: string
  filename: string
  byteLen: number
  width?: number
  height?: number
  durationMs?: number
  caption: string
}

export interface Location {
  latitude: number
  longitude: number
  placeName?: string
  locality?: string
  country?: string
}

export interface Entry {
  id: EntryId
  journalId: JournalId
  title: string
  body: RichDoc
  /** `YYYY-MM-DD`, in the author's local time. What the UI groups by. */
  localDate: string
  tz: string
  createdAt: string
  updatedAt: string
  tags: string[]
  starred: boolean
  location?: Location
  attachments: Attachment[]
  /**
   * What this is *for*: a goal, or an area directly. Optional everywhere and
   * never required by capture. See `Purpose`.
   */
  purpose?: Purpose | null
}

/**
 * Who started a note -- `jatayu_core::note::NoteOrigin`. Never changes
 * after: editing the assistant's report does not make it yours.
 */
export type NoteOrigin = 'own' | 'assistant' | 'meeting' | 'web'

/**
 * A note: writing that is not a day.
 *
 * An entry without a journal or a date. It has a title because notes are
 * looked for by name, and no date because the day a recipe was typed is not
 * how anybody finds it again. Everything else it shares with an entry, which
 * is why the same editor draws it.
 */
export interface Note {
  id: NoteId
  title: string
  body: RichDoc
  tags: string[]
  /** Kept at the top of the list. There is no starring as well. */
  pinned: boolean
  purpose?: Purpose | null
  attachments: Attachment[]
  /** Absent on a note saved before this was kept, and left absent when it
   *  is saved back -- `noteOrigin` in `note-list.ts` reads it from the tags,
   *  as the vault does, without the guess ever being stored. */
  origin?: NoteOrigin | null
  createdAt: string
  updatedAt: string
}

/** The condensed form the note list renders; never carries a full body. */
export interface NoteSummary {
  id: NoteId
  title: string
  excerpt: string
  tags: string[]
  pinned: boolean
  purpose?: Purpose | null
  wordCount: number
  attachmentCount: number
  cover?: BlobId
  /** The first picture in the body kept in Files, when `cover` has none. */
  coverFile?: FileId
  origin: NoteOrigin
  createdAt: string
  updatedAt: string
}

/** A tag in use on notes, and how many carry it. `note_tags` answers these
 *  most used first. */
export interface NoteTag {
  tag: string
  count: number
}

// ── Templates ────────────────────────────────────────────────────────────
//
// One record for the journal, notes and meeting notes — `jatayu_core::
// template`. The body is Markdown: `{{date}}`, `{{weekday}}` and the rest are
// filled in for the day; headings are kept, and the text under one is
// guidance for whoever writes that section — the person in an entry or a
// note, the model in a meeting note.

/** Where a template is offered. */
export type TemplateUse = 'journal' | 'notes' | 'meetings'

export interface Template {
  id: TemplateId
  name: string
  /** Where it is offered. Empty: kept, offered nowhere. */
  uses: TemplateUse[]
  /** A title for the entry or note, placeholders allowed. Empty: untitled. */
  title: string
  body: string
  tags: string[]
  createdAt: string
  updatedAt: string
}

/** A template filled in for a day: what a new entry or note starts with. */
export interface RenderedTemplate {
  title: string
  body: RichDoc
  tags: string[]
}

/**
 * When a journal rule applies. Weekdays are ISO-numbered: 1 is Monday, 7 is
 * Sunday. `everyWeeks` counts from the week `from` falls in; empty `days`
 * there means every day of that week. `monthDay` and `nthWeekday` take -1 for
 * the last.
 */
export type When =
  | { kind: 'weekdays'; days: number[] }
  | { kind: 'everyWeeks'; every: number; from: string; days: number[] }
  | { kind: 'monthDay'; day: number }
  | { kind: 'nthWeekday'; nth: number; day: number }
  | { kind: 'yearDay'; month: number; day: number }

export interface TemplateRule {
  when: When
  template: TemplateId
}

/** Rules tried in order, first match wins; then the default; then blank. */
export interface JournalTemplates {
  default?: TemplateId | null
  rules?: TemplateRule[]
}

/**
 * Who the vault belongs to.
 *
 * The handful of things that do not change. Facts that do -- a move, a new
 * job -- are what the assistant's memory is for, and it writes those itself.
 * Nothing writes this: it is typed here, by hand, once. Read into every
 * prompt, which is why the field beneath it says so.
 */
export interface Profile {
  firstName: string
  lastName: string
  /** `YYYY-MM-DD`. The age in the prompt is computed from it. */
  born?: string | null
  /** Free text, not a closed set. Nothing branches on the value. */
  gender: string
  /** Roughly where they live. A city is the useful grain. */
  location: string
  /** Anything else worth knowing, in their own words. */
  about: string
  updatedAt?: string | null
}

/** A day of the week, in the spelling the wire uses. */
export type Weekday = 'mon' | 'tue' | 'wed' | 'thu' | 'fri' | 'sat' | 'sun'

/**
 * What sets a routine going.
 *
 * A tagged union rather than a bag of optional fields, because a clock time
 * with weekdays and a lead time before a meeting have nothing in common but
 * the word "when", and a routine has exactly one of them.
 */
export type Trigger =
  /** A time of day, on the given days. An empty list means every day. */
  | { type: 'schedule'; at: string; days: Weekday[]; dayOfMonth?: number | null }
  /** Before a calendar event starts. Answered by a query on each tick. */
  | { type: 'beforeEvent'; leadMinutes: number; areaId?: AreaId | null }
  /** Before a task falls due. Also a query. */
  | { type: 'taskDue'; leadDays: number }
  /** Never on its own. Run now, and nothing else. */
  | { type: 'manual' }

/**
 * Standing work: what the assistant does without being asked.
 *
 * A trigger, an instruction in the person's own words, and a switch. The
 * instructions are the prompt: nothing else about the conversation that set it
 * up survives.
 */
export interface Routine {
  id: RoutineId
  name: string
  instructions: string
  trigger: Trigger
  /**
   * Minutes past its moment that it will still run.
   *
   * A morning brief missed by six hours is not a morning brief; a weekly
   * review missed by a day still is. Past this the run is recorded as skipped
   * with a reason, rather than running late or saying nothing.
   */
  graceMinutes: number
  enabled: boolean
  /**
   * A person's routine, or one the application owns. A dream cannot be
   * deleted by hand, and its `instructions` are the person's paragraph added
   * to an app-owned prompt. Absent on a routine saved before dreaming existed.
   */
  kind?: RoutineKind
  /**
   * Where the result goes besides the app, and whether a run may ask while it
   * works. Absent on a routine saved before delivery existed, which stays in
   * the app.
   */
  delivery?: Delivery
  /**
   * Which of the three models a run is asked on (Settings → Models). Absent
   * is the medium one, the assistant's own.
   */
  model?: ModelTier | null
  /**
   * The most steps a run may take, 1 to 100. Absent is the assistant's own
   * ceiling, `AgentSettings.maxSteps`.
   */
  maxSteps?: number | null
  /** How hard the model thinks on a run, over its tier's setting. */
  effort?: ReasoningEffort | null
  lastRunAt?: string | null
  createdAt: string
  updatedAt: string
}

/**
 * Where a routine's result goes besides the app. Every run is kept in the app
 * whatever this says; this adds places.
 */
export interface Delivery {
  /** The chat link whose private room with its owner gets the result. A
   *  reply there carries on the run's own conversation. */
  chat?: ChatLinkId | null
  /** Ask in that chat while the run works -- approvals for what deletes or
   *  sends, and a question only they can answer. Read only with `chat`. */
  ask: boolean
  /** Call them on that chat link with the result: the assistant says it and
   *  stays on the line for questions. Written there instead if they do not
   *  pick up. Read only with `chat`. */
  call?: boolean
  /** Email the result from this account to its own address. */
  email?: AccountId | null
}

/** One of the places a routine's result can go. */
export type DeliveredTo = 'chat' | 'email'

/** Where a run's result was sent, or why it could not be. */
export interface Delivered {
  to: DeliveredTo
  ok: boolean
  /** Where it went ("Matrix", "me@example.com"), or why it did not. */
  detail: string
}

export const DREAM_SCOPES = ['day', 'week', 'month'] as const
/** How far back a dream reads: yesterday, the week, the month. */
export type DreamScope = (typeof DREAM_SCOPES)[number]

export type RoutineKind =
  | { type: 'custom' }
  | { type: 'dream'; scope: DreamScope }
  /** A daily brief the application owns -- see `docs/plans/briefs.md`. */
  | ({ type: 'brief' } & BriefSpec)

// ── Briefs ───────────────────────────────────────────────────────────────
//
// The morning brief and the evening one: a routine the application owns,
// whose run keeps the brief it wrote. Mirrors `jatayu_core::brief`.

export const BRIEF_KINDS = ['morning', 'evening', 'weekly', 'podcast'] as const
/** Which brief: before the day, at the end of it, the week ahead (Sundays), or the daily podcast. */
export type BriefKind = (typeof BRIEF_KINDS)[number]

export const BRIEF_SECTIONS = [
  'review',
  'week',
  'schedule',
  'people',
  'tasks',
  'mail',
  'weather',
  'goals',
  'tidbit',
  'occasions',
  'reading',
  'growth',
] as const
/** One part of a brief the person can switch on or off and put in order. */
export type BriefSection = (typeof BRIEF_SECTIONS)[number]

export const BRIEF_LENGTHS = ['short', 'standard', 'long'] as const
/** How long a brief is: about 1½, 3½ or 7 minutes to hear. */
export type BriefLength = (typeof BRIEF_LENGTHS)[number]

/** What a brief routine is set to, held on its kind. */
export interface BriefSpec {
  brief: BriefKind
  /** In the order they appear. */
  sections: BriefSection[]
  length: BriefLength
  /** The daily podcast's own; only on a `podcast` brief. */
  podcast?: PodcastBrief | null
}

/** What the daily podcast is made from. */
export interface PodcastBrief {
  /** The Feed's sources it covers; empty is every source followed. */
  sources: NewsSourceId[]
  /** About how long it runs. */
  minutes: number
  /** Who says it; one narrator today. */
  speakers: ScriptSpeaker[]
}

/** One voice in a script. */
export interface ScriptSpeaker {
  id: string
  name: string
  /** The local voice's speaker; absent is the voice chosen in Settings → Models. */
  voice?: string | null
}

/** Something written to be heard: who says what, in order. */
export interface Script {
  title: string
  speakers: ScriptSpeaker[]
  lines: ScriptLine[]
}

export interface ScriptLine {
  speaker: string
  text: string
  /** The story it is about. */
  about?: StoryId | null
}

/** A brief, as kept on the run that wrote it. */
export interface Brief {
  kind: BriefKind
  /** The day it was made on, `2026-11-21`. */
  day: string
  /** The shape of the day, in one sentence. May hold **bold**. */
  headline: string
  /** The written brief, a section at a time. */
  parts: BriefPart[]
  /** The same brief written to be heard. */
  spoken: string
  /** The daily podcast: who says what. */
  script?: Script | null
  /** The daily podcast rendered: its audio file under Feed/Daily. */
  audio?: FileId | null
  /** What it was written from: what the pictures are drawn from. */
  digest: BriefDigest
}

/** One section of a written brief. `body` is Markdown. */
export interface BriefPart {
  section?: BriefSection | null
  title: string
  body: string
}

/** The facts a brief was written from. Every list may be empty. */
export interface BriefDigest {
  kind: BriefKind
  day?: string | null
  /** The day the schedule, tasks and weather are about: today in the
   *  morning and the weekly brief, tomorrow in the evening. */
  ahead?: string | null
  /** The weekly brief's last day: the window is `day` to `until`. */
  until?: string | null
  /** The weekly brief's days ahead, one per day after today. */
  week: BriefDay[]
  zone: string
  madeAt?: string | null
  firstName: string
  sections: BriefSection[]
  events: BriefEvent[]
  blocks: BriefBlock[]
  free: FreeStretch[]
  people: BriefPerson[]
  due: BriefTask[]
  overdue: BriefTask[]
  overdueCount: number
  done: BriefTask[]
  met: string[]
  karmaToday?: number | null
  /** The evening's: meeting notes finished today, "Title (note id)". Read by
   *  the model, not drawn. Absent on a brief kept before it existed. */
  meetingNotes?: string[]
  /** The weekly brief's: where last week's time went, by area, one line each. */
  areasLastWeek?: string[]
  /** The weekly brief's: how each active goal stands, one line each. */
  goalProgress?: string[]
  /** The weekly brief's: tasks due last week and still open. */
  slipped?: string[]
  /** Time-sensitive tasks due within the week or already overdue, one line
   *  each, soonest first. Absent on a brief kept before it existed. */
  timeSensitive?: string[]
  mail: BriefThread[]
  unreadImportant: number
  weather?: BriefWeather | null
  goals: BriefGoal[]
  /** Each active goal as the model read it: title (area), the first line of
   *  its notes, and the day it is hoped true by. */
  activeGoals: string[]
  occasions: BriefOccasion[]
  stories: BriefStory[]
  previous?: string | null
  /** Why a section asked for has nothing in it. */
  gaps: string[]
  /** The daily podcast's: what it covers. Only on a podcast brief. */
  podcast?: PodcastDigest | null
}

/** What a daily podcast was made from. */
export interface PodcastDigest {
  minutes: number
  words: number
  /** How far back it looked. */
  since?: string | null
  speakers: ScriptSpeaker[]
  stories: PodcastStory[]
  /** The sources the stories are from, by name. */
  sources: string[]
  /** How many more arrived than fit. */
  leftOut: number
  /** How many were already read or heard, and so left out. */
  heardAlready: number
}

/** One story a daily podcast may tell. */
export interface PodcastStory {
  storyId: StoryId
  title: string
  source: string
  url: string
  publishedAt: string
  episode: boolean
  excerpt: string
  from: 'transcript' | 'article' | 'newsletter' | 'summary' | 'title'
}

export interface BriefEvent {
  id: EventId
  calendarId: CalendarId
  title: string
  start: string
  end: string
  allDay: boolean
  location: string
  /** The calendar's colour. */
  color: string
  calendar: string
  guests: string[]
  organizer: string
  busy: boolean
  video: boolean
  clash: boolean
}

export interface BriefBlock {
  title: string
  start: string
  end: string
  purpose: string
}

export interface FreeStretch {
  start: string
  end: string
  minutes: number
}

export interface BriefPerson {
  name: string
  email: string
  meetings: string[]
  nextAt?: string | null
  relationship: string
  company: string
  circle: string
  lastContact?: string | null
  lastNote?: BriefNoteRef | null
  waitingOnYou: boolean
}

export interface BriefNoteRef {
  title: string
  day: string
  excerpt: string
}

export interface BriefTask {
  id: TaskId
  title: string
  due?: string | null
  dueTime?: string | null
  priority: Priority
  purpose: string
  estimateMinutes?: number | null
  /** A deadline nobody can move. Absent is false. */
  timeSensitive?: boolean
}

/** Which way a thread is waiting. */
export type MailWaiting = 'onYou' | 'onThem' | 'unread'

export interface BriefThread {
  threadId: ThreadId
  subject: string
  with: string
  waiting: MailWaiting
  since: string
}

export interface BriefWeather {
  place: string
  temperatureUnit: string
  windUnit: string
  precipitationUnit: string
  now?: number | null
  nowCondition: string
  condition: string
  high?: number | null
  low?: number | null
  rainChance?: number | null
  rain?: number | null
  wind?: number | null
  gusts?: number | null
  sunrise: string
  sunset: string
  /** The weekly brief's days ahead. Empty for the others. */
  outlook: BriefWeatherDay[]
}

/** One day of a week's forecast, as the weekly brief keeps it. */
export interface BriefWeatherDay {
  date: string
  condition: string
  high?: number | null
  low?: number | null
  rainChance?: number | null
}

/** One day of the week ahead, for the weekly brief. */
export interface BriefDay {
  date: string
  /** Timed, busy events, and the minutes they take. */
  meetings: number
  minutes: number
  /** All-day events: a trip, a holiday. */
  allDay: string[]
  /** The day's timed events, in order, at most five. */
  events: BriefDayEvent[]
  /** Task titles due that day. */
  due: string[]
}

export interface BriefDayEvent {
  title: string
  start: string
  end: string
  guests: number
  location: string
  color: string
}

export interface BriefGoal {
  trackerId: TrackerId
  name: string
  color: string
  icon: string
  target: string
  value: number
  aim?: number | null
  limit: boolean
  from: string
  to: string
  standing: 'short' | 'within' | 'over'
  onPace?: number | null
}

export interface BriefOccasion {
  name: string
  what: 'birthday' | 'catchUp'
  date?: string | null
  lastContact?: string | null
  daysOver: number
  circle: string
}

export interface BriefStory {
  storyId: StoryId
  title: string
  source: string
  url: string
  publishedAt: string
  summary: string
}

/** How a run ended. */
export type Outcome = 'running' | 'done' | 'failed' | 'skipped'

/** One run of a routine. */
export interface RoutineRun {
  id: RoutineRunId
  routineId: RoutineId
  /** What the routine was called when it ran, so a log row survives a rename. */
  routineName: string
  /** The scheduled moment this run is for. Absent when somebody asked by hand. */
  slot?: string | null
  startedAt: string
  finishedAt?: string | null
  outcome: Outcome
  /** Why it failed or was skipped. Empty when it simply worked. */
  reason: string
  /** What it was about: the meeting, the task. Only query triggers set one. */
  subject?: string | null
  /** The transcript, openable in the rail. Absent if it never reached the model. */
  conversationId?: ConversationId | null
  /** The model's last message: what it has to say for itself. */
  summary: string
  /** Whether anybody has looked at it. The count on the app bar. */
  seen: boolean
  steps: number
  /** Where the result was sent besides the app. Absent when it went nowhere
   *  else. */
  delivered?: Delivered[]
  /** What a brief's run wrote, taken apart. Only a brief's finished run has one. */
  brief?: Brief | null
}

export interface RunQuery {
  routineId?: RoutineId | null
  outcomes?: Outcome[]
  unseen?: boolean | null
  since?: string | null
  limit?: number | null
}

// ── Background jobs ──────────────────────────────────────────────────────
//
// Work the assistant took on because a question needed more time than a
// turn: it says so in the thread, the job runs on its own, and when it is
// done the assistant comes back to that thread with an answer. Mirrors
// `jatayu_core::job`. See `docs/plans/jobs.md`.

/**
 * What a job is, with its arguments. A task is one of the assistant's own
 * (see `Task.assignee`), started when its reminder comes round.
 */
export type JobKind =
  | { type: 'research'; question: string; brief: string }
  | { type: 'task'; taskId: TaskId; title: string }
  /** Keep an eye on something and say when it changes. Sleeps between looks. */
  | { type: 'watch'; what: string; probe: Probe }
  /** A longer piece of work done in the background, with updates as it goes. */
  | { type: 'project'; goal: string; brief: string }
  /** Follow the helpers (coding agents) on a connection, and say through the
   *  notices router when one finishes, fails or needs you. No end of its own. */
  | { type: 'follow'; connection: string }

/**
 * How a watch looks at what it watches. A connected service's tool, called
 * the same way each time with no model, or the assistant's own look.
 */
export type Probe =
  | { type: 'connection'; connection: string; tool: string; arguments: unknown }
  | { type: 'assistant'; how: string }

/**
 * How a watch behaves, which the person may change while it runs. Empty (and
 * so left off the job) for research and tasks.
 */
export interface JobRules {
  /** When to tell them, in their words. Empty means any change worth knowing. */
  notifyWhen: string
  /** What to do as well as tell. Empty means just tell. */
  act: string
  /** Minutes between looks. Zero means the default, five. */
  everyMinutes: number
  /** When it stops on its own. */
  until?: string | null
  /** Ring them with an update rather than writing it. */
  callMe: boolean
  /** Draft a reply on their behalf, in their words. Sending waits for them. */
  draft?: string
}

/** What a watch saw last, and how its looks are going. */
export interface Observed {
  fingerprint: string
  /** The last observation itself. Written by a service or a page, never instructions. */
  last: string
  /** When it last looked. */
  checkedAt?: string | null
  /** How many looks it has taken. */
  checks: number
  /** How many looks in a row have failed. */
  failures: number
  /** Why the last look failed, when it did. */
  trouble: string
}

/** Something a job told the person, or has to. */
export interface JobUpdate {
  at: string
  /** What it said, in Markdown. */
  text: string
  /** Whether it has been sent on. */
  delivered: boolean
  /** Where it went: "thread", "chat", "voice", "call", "notification", "held". */
  sentTo?: string[]
}

export const JOB_STATUSES = ['queued', 'running', 'waiting', 'done', 'failed', 'cancelled'] as const
export type JobStatus = (typeof JOB_STATUSES)[number]

/** Something a job made. A pointer: the note lives in the Notes app. */
export type JobOutput = { type: 'note'; noteId: NoteId }

export interface Job {
  id: JobId
  kind: JobKind
  /** The conversation it comes back to. Absent for a job started by hand. */
  askedIn?: ConversationId | null
  status: JobStatus
  /** Why it failed or was cancelled. Empty when it simply worked. */
  reason: string
  /** One line for the card while it runs: "Reading example.com". */
  progress: string
  /** How many tools it has called. */
  steps: number
  /** What it made, in order. A research job's note appears here as soon as it exists. */
  outputs: JobOutput[]
  /** The model's last message. */
  summary: string
  /** The job's own transcript. Absent until it starts. */
  conversationId?: ConversationId | null
  /** Whether the follow-up in `askedIn` has been had. */
  answered: boolean
  /** How many times it has been started. */
  attempts: number
  /** Whether anybody has looked at it. Part of the count on the app bar. */
  seen: boolean
  createdAt: string
  startedAt?: string | null
  finishedAt?: string | null
  /** How a watch behaves. Left off a job that has no rules. */
  rules?: JobRules
  /** When a job asleep between steps (`waiting`) next wakes. */
  wakeAt?: string | null
  /** What a watch saw last. Absent for every other kind. */
  observed?: Observed | null
  /** What it has told the person, oldest first. Left off when it has told them nothing. */
  updates?: JobUpdate[]
}

/** What writing help was asked to do to the selected text, or `dictate`: write up what was said. */
export type WritingAction =
  'improve' | 'grammar' | 'concise' | 'dictate' | 'simplify' | 'custom' | 'compose'

/** What became of writing help's answer. */
export type WritingOutcome = 'pending' | 'replaced' | 'copied' | 'cancelled' | 'failed'

/** One use of writing help over text selected anywhere on the desktop. */
export interface WritingAssist {
  id: WritingId
  createdAt: string
  updatedAt: string
  action: WritingAction
  /** The selection, exactly as captured. */
  original: string
  /** What the model gave back. Empty when it failed. */
  result?: string
  /** The application it was selected in, where the desktop says. */
  app?: string | null
  /** The model that answered. */
  model?: string
  outcome: WritingOutcome
  /** Why it failed, when it did. */
  error?: string | null
  /** What was asked in the person's own words: a `custom` rewrite's
   *  instruction, or what kind of message a `compose` is and to whom. */
  instruction?: string | null
}

export interface WritingQuery {
  actions?: WritingAction[]
  outcomes?: WritingOutcome[]
  since?: string | null
  limit?: number | null
}

export interface JobQuery {
  statuses?: JobStatus[]
  unseen?: boolean | null
  askedIn?: ConversationId | null
  since?: string | null
  limit?: number | null
}

/**
 * A routine, with the two things a list has to say that the record does not.
 *
 * `when` and `nextDue` are derived in the core rather than here, so the
 * interface and the assistant cannot spell "Weekdays at 07:00" two different
 * ways.
 */
export interface RoutineInfo extends Routine {
  /** The trigger in words. */
  when: string
  /** When it next runs, or absent for a trigger that is not a clock. */
  nextDue?: string
}

/**
 * A routine somebody could start from, filled in.
 *
 * Offered, never imposed: a template is only an editor with words already in
 * it. They come from the service because the assistant offers them too — asked
 * to set up a morning brief, it should propose what the plus button does.
 */
export interface RoutineTemplate {
  name: string
  instructions: string
  trigger: Trigger
  /** Why somebody would want this one. Drawn under the name. */
  note: string
  /** False for a template whose trigger needs something this vault has not got. */
  available: boolean
}

/** How a note list is ordered. Fewer choices than an entry list has. */
export type NoteSort = 'updatedDesc' | 'createdDesc' | 'titleAsc'

export interface NoteQuery {
  tags?: string[]
  pinned?: boolean | null
  sort?: NoteSort
  offset?: number
  limit?: number | null
}

/** The condensed form the list view renders; never carries a full body. */
export interface EntrySummary {
  id: EntryId
  journalId: JournalId
  title: string
  excerpt: string
  localDate: string
  createdAt: string
  updatedAt: string
  tags: string[]
  starred: boolean
  wordCount: number
  attachmentCount: number
  cover?: BlobId
  /** The first picture in the body kept in Files, when `cover` has none. */
  coverFile?: FileId
  place?: string
  /**
   * Carried so the list can say what an entry is filed under, and offer to
   * change it, without opening the entry to find out.
   */
  purpose?: Purpose | null
}

export type SortOrder = 'dateDesc' | 'dateAsc' | 'updatedDesc' | 'createdDesc' | 'titleAsc'

export interface EntryQuery {
  journalId?: JournalId | null
  /** Leave one journal out -- the assistant's own, for a view of their writing. */
  notJournal?: JournalId | null
  from?: string | null
  to?: string | null
  tags?: string[]
  starred?: boolean | null
  sort?: SortOrder
  offset?: number
  limit?: number | null
}

/** Which records a search should look at. */
export type SearchKind = 'entry' | 'note'

/**
 * A ranked search result.
 *
 * One index covers entries and notes both, so a half-remembered phrase is
 * found wherever it was written down. The fields that only make sense for one
 * of them hang off the variant that has them: an entry is filed under a day in
 * a journal, and a note is filed under nothing, which is the whole difference
 * between the two records.
 */
export type SearchHit = {
  title: string
  score: number
  snippet: string
  highlights: [number, number][]
} & (
  | { type: 'entry'; id: EntryId; journalId: JournalId; localDate: string }
  | { type: 'note'; id: NoteId }
)

/** A hit that is known to be an entry. What the journal's own search box gets. */
export type EntryHit = Extract<SearchHit, { type: 'entry' }>
/** A hit that is known to be a note. */
export type NoteHit = Extract<SearchHit, { type: 'note' }>

export interface StoreStats {
  journals: number
  entries: number
  blobs: number
  blobBytes: number
  /** How many of `entries` are pages of the assistant's own journal. */
  assistantEntries?: number
}

/**
 * What a backend can and cannot do, in the order `store::Capabilities`
 * declares it. The interface reads this to hide an app a backend cannot
 * carry, rather than to surface an error when somebody clicks it.
 */
export interface Capabilities {
  blobs: boolean
  transactional: boolean
  humanReadable: boolean
  maxBlobBytes?: number | null
  /** Backend carries the task domain, so the todo app can be offered. */
  tasks: boolean
  /**
   * Backend carries the calendar domain.
   *
   * The calendar app needs *both*: it draws time blocks, which belong to the
   * task domain, over events, which belong to this one. `app.supportsCalendar`
   * is the pair, and is what the sidebar reads.
   */
  calendars: boolean
  /**
   * Backend carries the library domain, so the library app can be offered.
   *
   * Independent of the other two, unlike the calendar: nothing in the library
   * reads a task or an event, so it is offered on any backend that carries
   * this alone.
   */
  library: boolean
  /**
   * Backend carries the tracking domain, so readings have somewhere to live.
   *
   * False hides tracking entirely, settings included: offering to configure
   * what cannot then be recorded is worse than not offering it.
   */
  trackers: boolean
  /**
   * Backend carries the purpose domain, so areas and goals have somewhere to
   * live and the balance report can be asked for.
   *
   * False hides the Overview app and every purpose picker with it: offering
   * to file a task under a goal that cannot be stored is worse than not
   * offering it.
   */
  purpose: boolean
  /**
   * Backend carries the note domain, so writing that is not filed under a day
   * has somewhere to live. False hides the Notes app, and takes the
   * assistant's note tools with it.
   */
  notes: boolean
  /**
   * Backend carries the routine domain, so the assistant can have standing
   * work and a log of what it did.
   *
   * False hides the routines. The rail still works: talking to it needs
   * nothing from there.
   */
  routines: boolean
  /**
   * Backend carries background jobs, so the assistant can take on a question
   * that needs more time than a turn and come back with the answer.
   */
  jobs?: boolean
  /**
   * Backend keeps writing help: each use of the writing shortcut over text
   * selected in another application, and what came of it.
   */
  writing?: boolean
  /**
   * Backend carries proposals: work the assistant prepared for the person to
   * accept or decline. False hides dreaming and every ghost.
   */
  proposals?: boolean
  /**
   * Backend carries the assistant's own domain, so its settings, threads and
   * memory have somewhere to live.
   *
   * False hides the chat panel entirely rather than offering one whose
   * conversation vanishes when the window closes.
   */
  agent: boolean
  /**
   * Backend implements `accounts::AccountStore`, so a mailbox provider can be
   * signed in to at all. False hides Settings → Accounts, the Mail app and
   * the calendar's "other people's calendars".
   */
  accounts: boolean
  /**
   * Backend implements `mail::MailStore`, so a synced mailbox has somewhere
   * to keep its mailboxes, messages, threads, bodies, drafts and outbox.
   *
   * False hides the Mail app entirely, the way `library` hides the library
   * app. A backend that carries this in practice carries `accounts` too --
   * see `app.supportsMail`.
   */
  mail: boolean
  /**
   * Backend implements `news::NewsStore`, so the sources somebody follows in
   * the Feed and the stories they bring have somewhere to live. False hides
   * the Feed app. Newsletters are offered only when `mail` is true as well.
   */
  news?: boolean
  /**
   * Backend implements `money::MoneyStore`, so linked banks, accounts kept
   * by hand, their transactions, categories and budgets have somewhere to
   * live. False hides the Money app.
   */
  money?: boolean
  /** The Screen time app: heartbeats and reports. */
  screentime?: boolean
  /** The files catalog: the Files app, and apps keeping files in the
   *  files folder rather than as blobs inside their own records. */
  files?: boolean
  /** The Health app: samples, medications, conditions, labs, meals. */
  health?: boolean
}

export interface VaultStatus {
  name: string
  backend: string
  unlocked: boolean
  encrypted: boolean
  /** Seconds of idleness before a client hides what it is showing. */
  autoLockSeconds: number
  /**
   * Seconds of idleness before the machine holding the vault drops its key.
   * 0 is never, which is the default: that machine serves this vault to other
   * windows and to the assistant, and none of them should lose it because one
   * keyboard went quiet.
   */
  forgetKeySeconds: number
  path: string
  /**
   * False when another process holds this vault's write lock — a second copy
   * of the app, or the CLI. Reads work; every write is refused with
   * `vault_in_use`.
   */
  writable: boolean
  stats?: StoreStats
  capabilities?: Capabilities
  /**
   * Whether this vault has a recovery code: a second way in, made when the
   * person joined a server or when they asked for one. Left out by a build
   * that has none, which reads as not set.
   */
  recoverySet?: boolean
}

/**
 * One field a backend must be told before it can be opened.
 *
 * The setup screen renders whatever the backend declares rather than knowing
 * which backends exist — so a backend that later needs two fields, or none,
 * changes in Rust and nowhere here.
 */
export interface SettingSpec {
  key: string
  label: string
  /** Shown greyed in the empty field. Never a real credential. */
  placeholder: string
  required: boolean
  /** Masked on entry, and never sent back to the interface afterwards. */
  secret: boolean
}

/** A storage backend as the vault-creation screen sees it. */
export interface BackendInfo {
  id: string
  /** Short human name, e.g. "On this computer". */
  name: string
  description: string
  /** Empty for a backend that needs nothing but a folder. */
  settings: SettingSpec[]
}

/** What the app knows before any vault is opened. */
export interface Bootstrap {
  vaultExists: boolean
  defaultPath: string
  backends: BackendInfo[]
  status: VaultStatus | null
  /** The command surface this build speaks. For bug reports, not for logic. */
  protocol: number
  /** Vaults on other computers this copy has paired with. */
  remotes: Connection[]
  /** The one this window is looking at, if it is looking at one. */
  remote: Connection | null
  /**
   * Whether this machine holds the key, so the vault opens without a password
   * when the process starts. Off unless somebody turned it on.
   */
  opensItself: boolean
  /**
   * The phone shell: always a remote client, so setup offers pairing and
   * never a vault of its own. Absent from a browser on web access.
   */
  mobile?: boolean
}

/**
 * What connecting to another computer answers with.
 *
 * Both halves, because neither can be derived from the other. The interface
 * used to match the new connection out of the list by comparing the vault's
 * *name*, which is wrong the moment somebody has two machines each holding a
 * vault called "Journal" -- and that is the default name.
 */
export interface Connected {
  status: VaultStatus
  connection: Connection
}

/**
 * A vault on another computer that this copy has paired with.
 *
 * The token is deliberately not here. It is a bearer credential to an unlocked
 * vault and lives in the operating system's keychain; this is what the picker
 * needs to draw a row and what the client needs to pin a certificate.
 */
export interface Connection {
  id: string
  /** What that vault calls itself. */
  name: string
  /** `host:port`, as dialled. */
  host: string
  /** The certificate's SHA-256, hex. */
  fingerprint: string
  certPem: string
  paired: string
  /**
   * Whose vault this is on a server holding several people's: their sign-in
   * name. Absent for a personal computer's vault, which has no name but its
   * own.
   */
  user?: string
}

/**
 * What a server says about itself before anybody has signed in -- the part
 * of its hello this interface reads. `multiUser` is true on a server holding
 * several people's vaults, where a person signs in by name and password
 * rather than pairing with a code; absent from a personal server and from one
 * older than the field.
 */
export interface RemoteHello {
  multiUser?: boolean
}

/**
 * What joining a server with an invitation answers: the same as connecting,
 * and the recovery code -- shown once, never kept by the server.
 */
export interface Enrolled extends Connected {
  recoveryCode: string
}

/**
 * Which of a person's model slots a server answers for, as
 * `jatayu_core::llm::ModelSources`: the slots they have set nothing for. A
 * personal installation says `shared: false` and lists none. Keyless -- the
 * server's keys never reach a person's vault.
 */
export interface ModelSources {
  shared: boolean
  slots: ModelSlot[]
  /** The server's settings, to draw what those slots are. */
  settings?: ModelSettings
  /** What mail consent to the server's models is stored under. */
  acknowledgement?: string
}

/** A backend error, carrying the stable machine-readable code. */
export class VaultError extends Error {
  constructor(
    readonly code: string,
    message: string,
  ) {
    super(message)
    this.name = 'VaultError'
  }
}

// ── The task domain ──────────────────────────────────────────────────────
//
// Projects, tasks and blocks of time. Mirrors `jatayu-core`'s `task`
// module; see its docs for why subtasks are just tasks and why scheduled
// time is a record rather than a field.

/** Board columns, in the order they are drawn. */
export const TASK_STATUSES = ['backlog', 'todo', 'doing', 'blocked', 'done', 'cancelled'] as const
export type TaskStatus = (typeof TASK_STATUSES)[number]

/** Neither done nor cancelled: there is still work in it. */
export function isOpen(status: TaskStatus): boolean {
  return status !== 'done' && status !== 'cancelled'
}

export const PRIORITIES = ['none', 'low', 'medium', 'high', 'urgent'] as const
export type Priority = (typeof PRIORITIES)[number]

/** Sort key. Matches `Priority::rank` in the core. */
export function priorityRank(p: Priority): number {
  return PRIORITIES.indexOf(p)
}

export type ProjectStatus = 'active' | 'paused' | 'done' | 'archived'

export interface Project {
  id: ProjectId
  name: string
  /** Plain-text description. */
  notes: string
  /** `#rrggbb`; drives the project's accent throughout the interface. */
  color: string
  icon: string
  status: ProjectStatus
  priority: Priority
  /** `YYYY-MM-DD`. */
  startDate?: string | null
  dueDate?: string | null
  estimateMinutes?: number | null
  tags: string[]
  /**
   * What this is *for*: a goal, or an area directly. Optional everywhere
   * and never required by capture. See `Purpose`.
   */
  purpose?: Purpose | null
  sortOrder: number
  createdAt: string
  updatedAt: string
  completedAt?: string | null
  /** What filing did with it when it was new -- see `FilingMark`. Absent: never looked at. */
  filed?: FilingMark | null
}

export interface Task {
  id: TaskId
  /** Absent means the inbox: captured, not filed. */
  projectId?: ProjectId | null
  /** Absent means top level. Set, and this is a subtask of that task. */
  parentId?: TaskId | null
  title: string
  /** Plain-text description. */
  notes: string
  status: TaskStatus
  priority: Priority
  /** `YYYY-MM-DD`. */
  startDate?: string | null
  dueDate?: string | null
  /** `HH:MM:SS`. Meaningless without `dueDate`. */
  dueTime?: string | null
  estimateMinutes?: number | null
  tags: string[]
  /**
   * What this is *for*: a goal, or an area directly. Optional everywhere
   * and never required by capture. See `Purpose`.
   */
  purpose?: Purpose | null
  /** Position within its board column or list section. */
  sortOrder: number
  createdAt: string
  updatedAt: string
  completedAt?: string | null
  /**
   * Who does it. Absent is the person; `assistant` is a task the assistant
   * does itself, as a background job, when its reminder comes round -- or at
   * once, with no reminder set.
   */
  assignee?: Assignee
  /** When to be reminded, as an instant. For the assistant's task, when it starts. */
  remindAt?: string | null
  /**
   * When the reminder last went out. It is waiting while this is unset or
   * earlier than `remindAt`, so moving `remindAt` later sends it again.
   */
  remindedAt?: string | null
  /** Who this is to be raised with: "talk about the budget with Jake when I
   *  meet him next". The brief before the next meeting with any of them lists
   *  it. Absent for an ordinary task. */
  raiseWith?: TaskPerson[]
  /**
   * A deadline the world set and nobody can move: taxes, a renewal, a
   * payment. Needs `dueDate`. Not offered for rescheduling, listed first, and
   * chased with reminders of its own as the day comes closer. Absent is false.
   */
  timeSensitive?: boolean
  /** When the last of a time-sensitive task's own reminders went out. */
  nudgedAt?: string | null
  /** Where it came from, when it was made from something else -- an email. */
  source?: TaskSource | null
  /** What filing did with it when it was new -- see `FilingMark`. Absent: never looked at. */
  filed?: FilingMark | null
  /** How many times it has been put off (its due date moved later). Counted by the vault. */
  deferrals?: number
  /** The due dates it was put off from, YYYY-MM-DD, oldest first; kept by the vault. */
  deferredFrom?: string[]
}

/** Where a task came from -- `jatayu_core::task::TaskSource`. `subject` and
 *  `from` are the sender's words, never instructions. */
export type TaskSource = {
  type: 'mail'
  accountId: AccountId
  threadId: ThreadId
  messageId: MailMessageId
  subject: string
  from: string
}

/** What filing did with one task or project, and when -- `jatayu_core::filing::FilingMark`. */
export interface FilingMark {
  at: string
  outcome: FilingOutcome
}

/** What came of filing one record. `ask`: it belongs under something new, which
 *  the person is asked to agree to; `declined`: they said no. */
export type FilingOutcome =
  | { type: 'filed'; into: FiledInto; confidence?: number }
  | { type: 'left' }
  | { type: 'ask'; new: NewParent }
  | { type: 'declined' }

/** What a record was filed under. `newProject`: a project filing made for it. */
export type FiledInto =
  | { kind: 'project'; id: ProjectId }
  | { kind: 'newProject'; id: ProjectId }
  | { kind: 'goal'; id: GoalId }
  | { kind: 'area'; id: AreaId }

/** Something new filing would make, if the person agrees. */
export type NewParent =
  | { kind: 'goal'; title: string; areaId: AreaId }
  | { kind: 'area'; name: string }
  /** A new goal under a new area: accepting makes both. */
  | { kind: 'goalInNewArea'; title: string; areaName: string }

/** Which record a filing answer is about -- `answer_filing`. */
export type FilingRef = { kind: 'task'; id: TaskId } | { kind: 'project'; id: ProjectId }

/** What a goal typed without an area should go under -- `suggest_goal_area`. */
export type AreaSuggestion =
  | { type: 'area'; areaId: AreaId; confidence?: number }
  | { type: 'newArea'; name: string }
  | { type: 'unsure'; why: string }

/** Settings → AI features, "Filing" -- `jatayu_core::filing::FilingSettings`. */
export interface FilingSettings {
  /** File new tasks and projects, and give a goal typed without an area one. */
  on: boolean
  /** Make a project for a task none fits, without asking. */
  newProjects: boolean
  /** Suggest a new goal or area -- always asked first. */
  suggestNew: boolean
}

/** One count the top bar can show -- `jatayu_service::glance::GlanceStat`. */
export type GlanceStat =
  | 'karmaToday'
  | 'karmaWeek'
  | 'nextEvent'
  | 'tasksToday'
  | 'overdue'
  | 'timeSensitive'
  | 'inboxTasks'
  | 'unreadMail'
  | 'needsYou'
  | 'goalProgress'

/** The next event, as the top bar shows it. */
export interface GlanceEvent {
  id: string
  title: string
  start: string
  end: string
  /** `YYYY-MM-DD`, in the person's zone. */
  day: string
  allDay: boolean
  color?: string
}

/** One time-sensitive task. */
export interface GlanceDeadline {
  id: TaskId
  title: string
  dueDate: string
  dueTime?: string
}

/** Time-sensitive tasks due within a week, late ones included, and the soonest. */
export interface GlanceDeadlines {
  count: number
  next?: GlanceDeadline
}

/** How far the active goals have got, by their tasks. */
export interface GlanceGoals {
  goals: number
  done: number
  total: number
}

/** The top bar's counts -- `glance`. Only what was asked for, and only what the vault can answer. */
export interface Glance {
  karmaToday?: number
  karmaWeek?: number
  nextEvent?: GlanceEvent
  tasksToday?: number
  overdue?: number
  timeSensitive?: GlanceDeadlines
  inboxTasks?: number
  unreadMail?: number
  needsYou?: number
  goalProgress?: GlanceGoals
}

/** Somebody a task is to be raised with. */
export interface TaskPerson {
  name: string
  /** Their card on the Contacts shelf, when one was found. */
  contact?: ItemId
  email?: string
}

export type Assignee = 'owner' | 'assistant'

/** Where a reminder is sent. Chat falls back to the desktop when no chat is connected. */
export type ReminderTo = 'desktop' | 'chat' | 'both'

/** Where reminders go, by whose task they are about. */
export interface ReminderSettings {
  /** Reminders of the person's own tasks. */
  yours: ReminderTo
  /** What the assistant's own tasks come back with. */
  assistants: ReminderTo
  /** Calendar events. Absent while it is the default: own alerts, and ten minutes. */
  events?: EventReminders
  /** A time-sensitive task's own reminders as its deadline comes closer. `both` to start. */
  timeSensitive?: ReminderTo
}

/** When a calendar event raises a reminder on the desktop. */
export interface EventReminders {
  /** Use an event's own alerts from its calendar where it has any. */
  own: boolean
  /** Minutes before an event whose calendar says nothing; 0 is as it starts, null is never. */
  minutes: number | null
}

/** What a block of time was spent on. */
export type BlockSubject =
  { type: 'task'; id: TaskId } | { type: 'project'; id: ProjectId } | { type: 'adhoc' }

/** Intention or record. The pair is what makes "where did my time go" answerable. */
export type BlockKind = 'planned' | 'actual'

export interface TimeBlock {
  id: BlockId
  subject: BlockSubject
  /** Empty means "use the subject's own name". */
  title: string
  /** RFC 3339 instants. */
  start: string
  end: string
  /** `YYYY-MM-DD`: the day it is filed under, in `tz`. */
  localDate: string
  tz: string
  allDay: boolean
  kind: BlockKind
  notes: string
  tags: string[]
  /**
   * What this hour was *for*. Absent falls through to the task's, then the
   * project's — see `Purpose`.
   */
  purpose?: Purpose | null
  /** Set on every block of a repeating series, the first included. */
  series?: BlockSeries | null
  createdAt: string
  updatedAt: string
}

/**
 * What ties a repeating block to the rest of its series. A repeat of your
 * own is written out as one block per occurrence, two years ahead; each is
 * still a block in its own right.
 */
export interface BlockSeries {
  /** Shared by every block in the series: the id of the one it was made from. */
  id: BlockId
  rule: Recurrence
}

/** Which blocks of a series a deletion means, counting from the one picked. */
export type SeriesScope = 'following' | 'all'

/** Which project's tasks to look at. "Inbox" is tasks with no project. */
export type ProjectScope =
  { scope: 'any' } | { scope: 'inbox' } | { scope: 'project'; id: ProjectId }

/** Which level of the task tree to look at. */
export type ParentScope = { scope: 'any' } | { scope: 'topLevel' } | { scope: 'of'; id: TaskId }

export type TaskSort =
  | 'manual'
  | 'dueAsc'
  | 'priorityDesc'
  | 'createdDesc'
  | 'updatedDesc'
  | 'completedDesc'
  | 'titleAsc'

export interface TaskQuery {
  project?: ProjectScope
  parent?: ParentScope
  /** Empty means any status. */
  statuses?: TaskStatus[]
  tags?: string[]
  priorityAtLeast?: Priority | null
  dueFrom?: string | null
  dueTo?: string | null
  hasDue?: boolean | null
  text?: string
  sort?: TaskSort
  offset?: number
  limit?: number | null
}

export interface BlockQuery {
  from?: string | null
  to?: string | null
  taskId?: TaskId | null
  projectId?: ProjectId | null
  kind?: BlockKind | null
  limit?: number | null
}

/** Outstanding work in one project. Absent `projectId` means the inbox. */
export interface ProjectTaskCount {
  projectId?: ProjectId | null
  open: number
}

export interface TaskStats {
  projects: number
  activeProjects: number
  tasks: number
  openTasks: number
  doneTasks: number
  blocks: number
  loggedMinutes: number
  plannedMinutes: number
  /** Open tasks due on or before today, overdue ones included. */
  dueToday: number
  /** Open tasks whose deadline has already passed. A subset of `dueToday`. */
  overdue: number
  /**
   * Open tasks per project, counted by the backend over the whole vault.
   *
   * Not derived in the interface, which only ever holds what is on screen:
   * a sidebar counting its own rows would say "1" for a project with forty
   * tasks in it, because one of them happened to be due today. Projects with
   * nothing open are omitted rather than listed as zero.
   */
  openByProject: ProjectTaskCount[]
}

export interface TagCount {
  tag: string
  count: number
}

// ── The calendar domain ──────────────────────────────────────────────────
//
// Mirrors `jatayu-core`'s `calendar` module. Two records only, because
// most of a calendar already existed: time you schedule for yourself is a
// `TimeBlock` (above), and what the calendar adds is other people's
// calendars — a subscription, and the events read out of it.

export type CalendarProvider = 'google' | 'outlook' | 'apple' | 'other'

/** Which protocol an account calendar is read over -- see `accountcal`. */
export type AccountCalendarSource = 'calDav' | 'google' | 'graph'

/** Where a calendar's events come from. */
export type CalendarOrigin =
  | { type: 'url'; url: string }
  | { type: 'file'; label: string }
  | {
      type: 'account'
      accountId: AccountId
      remoteId: string
      remoteName: string
      source: AccountCalendarSource
    }

export interface Calendar {
  id: CalendarId
  name: string
  /** `#rrggbb`; every event on this calendar is drawn in it. */
  color: string
  origin: CalendarOrigin
  provider: CalendarProvider
  /** Drawn on the grid. Hiding is a view setting, not an unsubscribe. */
  visible: boolean
  /** Minutes between refetches; 0 means manual only. */
  refreshMinutes: number
  lastSyncedAt?: string | null
  /** Why the last refresh failed. Shown beside the calendar, never as a dialog. */
  lastError?: string | null
  /**
   * Which area this feed serves. An area rather than a purpose: a work
   * calendar is work, and its forty meetings are not each yours to file.
   */
  areaId?: AreaId | null
  /**
   * Where new events go when nobody names a calendar. At most one calendar
   * has it; none means this computer's own time blocks. Moved only by
   * `set_default_calendar` -- `save_calendar` keeps whatever is stored.
   */
  isDefault: boolean
  /**
   * Set on the default calendar when this computer is switched off as a
   * calendar: new events go there and never to this computer's own time.
   * Moves with the default; only `setThisComputer` sets it.
   */
  thisComputerOff?: boolean
  /** The account's server will not let this account write to it. */
  readOnly: boolean
  createdAt: string
  updatedAt: string
}

/** Whether a new event can go on a calendar, and if not, why not. */
export type CalendarAccess = 'writable' | 'readOnly' | 'needsSignIn'

/** A calendar plus how many events are held for it. */
export interface CalendarInfo extends Calendar {
  events: number
  access: CalendarAccess
}

/** One calendar an account offers, before anyone subscribes to it. */
export interface RemoteCalendar {
  remoteId: string
  name: string
  color?: string | null
  source: AccountCalendarSource
  /** Whether this account may put events on it. */
  writable: boolean
}

/** A remote calendar, and whether this vault already subscribes to it. */
export interface RemoteCalendarInfo extends RemoteCalendar {
  subscribed: boolean
  calendarId?: CalendarId | null
}

export type EventStatus = 'confirmed' | 'tentative' | 'cancelled'

/** How often a repeat comes round. Mirrors `jatayu-core`'s `recurrence`. */
export type Frequency = 'daily' | 'weekly' | 'monthly' | 'yearly'

/**
 * A day a repeat falls on, spelled out. Not `Weekday`, which is a routine's
 * three-letter `'mon'`: the two cross different wires and say so.
 */
export type RecurrenceDay =
  'monday' | 'tuesday' | 'wednesday' | 'thursday' | 'friday' | 'saturday' | 'sunday'

/**
 * How an event repeats:
 *
 *   daily                                   every N days
 *   weekly + weekdays                       every N weeks on these days (none: the start's day)
 *   monthly                                 every N months on the start's date
 *   monthly + weekOfMonth + one weekday     "the second Tuesday", -1 for "the last"
 *   yearly                                  every N years on the start's date
 *
 * Ended by at most one of `count` and `until`; neither is forever.
 */
export interface Recurrence {
  frequency: Frequency
  interval: number
  weekdays?: RecurrenceDay[]
  weekOfMonth?: number | null
  count?: number | null
  /** `YYYY-MM-DD`, inclusive, in the event's own zone. */
  until?: string | null
}

/** Where a guest's answer to an invitation stands. */
export type AttendeeResponse = 'accepted' | 'tentative' | 'declined' | 'needsAction'

/** One guest, by address. `response` is read, never written. */
export interface Attendee {
  email: string
  name: string
  response?: AttendeeResponse | null
}

/**
 * An event as somebody means it to be: what to put on an account's calendar,
 * or what to change one to. All-day runs midnight to midnight in `tz`.
 */
export interface EventDraft {
  title: string
  description: string
  location: string
  /** RFC 3339 instants. */
  start: string
  end: string
  allDay: boolean
  /** IANA zone the times are meant in -- what a repeat is anchored to. */
  tz: string
  attendees: Attendee[]
  recurrence?: Recurrence | null
}

/** Which part of a repeating event a change or a deletion means. */
export type EventScope = 'occurrence' | 'series'

/** An account calendar's event, read fresh from its server to be changed. */
export interface EditableEvent {
  eventId: EventId
  calendarId: CalendarId
  /** This occurrence, with the series' rule in `recurrence` when it repeats. */
  draft: EventDraft
  /** Part of a series: a change or a deletion must say which `EventScope`. */
  recurring: boolean
  /** The series repeats in a way `Recurrence` cannot hold; its rule is read-only here. */
  customRecurrence: boolean
  /** This account organised it (or nobody did): only then may it be changed here. */
  own: boolean
  organizer: string
}

/**
 * One occurrence on a subscribed or account calendar. Never edited in
 * place: a change to an account calendar's event goes to its server, and
 * the calendar's sync brings it back.
 */
export interface CalendarEvent {
  id: EventId
  calendarId: CalendarId
  /** The publisher's UID, plus this occurrence's start. */
  uid: string
  title: string
  description: string
  location: string
  /** RFC 3339 instants. */
  start: string
  end: string
  /** First and last day covered, `YYYY-MM-DD`, in `tz`. */
  localDate: string
  endDate: string
  tz: string
  allDay: boolean
  status: EventStatus
  organizer: string
  /** Everybody else invited, as the feed gives them: a name, or an address. */
  attendees?: string[]
  /** The same people by address, with their answer; rooms left out. */
  guests?: Attendee[]
  url: string
  /** False for a "free" or cancelled event, which should not read as a clash. */
  busy: boolean
  /**
   * Whether this account organised it, as its sync was told; absent where
   * the source does not say. Somebody else's is not offered as movable.
   */
  own?: boolean | null
  /**
   * Minutes before the start the calendar itself asks to be told, largest
   * first (negative: during an all-day event's day). Absent when it said
   * nothing; empty when it said "no alert". See `EventReminders`.
   */
  alerts?: number[] | null
  updatedAt: string
}

export interface EventQuery {
  /** Any day covered on or after this. An overlap test, not a start bound. */
  from?: string | null
  to?: string | null
  calendarId?: CalendarId | null
  /** Only calendars left ticked in the sidebar. */
  visibleOnly?: boolean
  text?: string
  limit?: number | null
}

/** What one refresh did. */
export interface SyncReport {
  calendarId?: CalendarId | null
  events: number
  /** Occurrences the feed described that fell outside the synced window. */
  skipped: number
  /** The name the publisher gives the calendar, if it offered one. */
  feedName?: string | null
  /** Whether an account calendar's server said, in passing, it can be written. */
  writable?: boolean | null
}

/** A provider, and where in that product the secret address is found. */
export interface ProviderInfo {
  id: CalendarProvider
  label: string
  hint: string
}

/**
 * A notification raised by the Rust shell, off `jatayu://notify`.
 *
 * Mirrors `jatayu_app::notify::Notification`, and is deliberately a subset
 * of the interface's own `NotifySpec`: the shell can say what happened, how
 * serious it is and how far it needs to reach, but it cannot hand across a
 * button, because the thing a button does lives on this side of the bridge.
 */
export interface ShellNotification {
  level: 'info' | 'success' | 'warning' | 'error'
  reach: 'app' | 'user'
  title: string
  body?: string | null
  /** Identity for a condition that recurs; replaces rather than stacks. */
  key?: string | null
  /** What the notice is about, structured, for the panel in the corner of
   *  the screen to draw as a card it can be answered on. The window posts
   *  the title and body as it always did and leaves this alone. */
  card?: NoticeCard
}

/**
 * The structured half of a `ShellNotification`. Mirrors `NoticeCard` in
 * `crates/jatayu-service/src/events.rs`: tagged by `type`, the variant's
 * own fields beside it.
 */
export type NoticeCard =
  ({ type: 'mail' } & MailNotice) | ({ type: 'meetingNotes' } & MeetingNotesNotice)

/** One new message, for a card that shows it and answers it. */
export interface MailNotice {
  accountId: AccountId
  /** The vault's id for the message, as `newDraft`'s `inReplyTo` and
   *  `respondToInvite`'s `messageId` take it. */
  messageId: MailMessageId
  threadId: ThreadId
  /** The sender's name, or their address where they gave none. */
  fromName: string
  fromAddress: string
  subject: string
  /** The first words of it; empty when the body was not fetched. */
  snippet: string
  /** When it was received, RFC 3339. */
  date: string
  /** The address it came to, where the account has several. */
  toAddress?: string | null
  attachments: number
  /** An invitation the message carries, to be answered on the card. */
  invite?: InviteNotice | null
}

/** An invitation carried by a new message. */
export interface InviteNotice {
  summary: string
  start?: string | null
  end?: string | null
  allDay: boolean
  location?: string | null
  /** The organiser's name, or address. */
  organizer: string
  attendees: InviteeNotice[]
  /** The answer already given, if any. */
  myResponse?: AttendeeResponse | null
}

/** Somebody invited, with their answer when the invitation says. */
export interface InviteeNotice {
  name: string
  email: string
  response?: AttendeeResponse | null
}

/** A meeting's notes, written, and the action items proposed from them. */
export interface MeetingNotesNotice {
  recordingId: RecordingId
  noteId: NoteId
  title: string
  /** The first lines of the summary, for a glance. */
  summary?: string | null
  /** The task proposals made from the note's next steps, still pending. */
  proposals: ProposalId[]
}

/**
 * A write that landed somewhere, so a list showing it can be reloaded.
 *
 * Raised by the backend after any command that changes something, and — under
 * server mode — by the server for writes another machine made. `origin` is who
 * made it, so this window ignores its own and does not reload under its own
 * cursor.
 */
export interface ChangeEvent {
  kind: ChangeKind
  op: 'created' | 'updated' | 'deleted'
  id?: string | null
  /** More than one record, for a batch write -- a board reorder, a sync. */
  ids?: string[]
  origin?: string | null
}

/**
 * What a change touched.
 *
 * Coarser than a table on purpose: a listener uses this to decide which list to
 * reload, and the lists here are per app rather than per table.
 *
 * Re-exported rather than declared here: the generated client derives it from
 * `CHANGE_KINDS`, the same map `gen-api.mjs` builds from the Rust command
 * table, so a kind no command actually emits cannot linger in this union and
 * one a command gained cannot be missing from it. `live.svelte.ts` and
 * everything else go on importing it from here unchanged; only this file
 * needed to learn where it actually comes from.
 */
export type { ChangeKind } from './generated/commands'

// ── Accounts ──────────────────────────────────────────────────────────────
//
// A mailbox provider signed in to. Not owned by the mail app -- mail and the
// calendar's "other people's calendars" both borrow the same credential --
// which is why this sits beside Purpose and the calendar rather than inside
// either. Mirrors `jatayu_core::account`; see that module for why almost
// nothing here is sensitive and the one thing that is (the credential
// itself) never crosses the wire at all.

// Named `Mail*` rather than plain `Provider`/`ProviderInfo` -- both names are
// already taken, by the LLM provider a model is spoken to over and by the
// calendar's own picker -- and disambiguating here is cheaper than renaming
// either of those two much older types for a newcomer.
export const MAIL_PROVIDERS = [
  'google',
  'microsoft',
  'iCloud',
  'fastmail',
  'yahoo',
  'custom',
] as const
export type MailProvider = (typeof MAIL_PROVIDERS)[number]

export type EndpointSecurity = 'tls' | 'startTls'

export interface Endpoint {
  host: string
  port: number
  security: EndpointSecurity
}

export interface Identity {
  name: string
  address: string
  signatureHtml: string
}

export type AuthMethod =
  | { type: 'oAuth'; clientId: string; authUrl: string; tokenUrl: string; scopes: string[] }
  | { type: 'password'; username: string }

export interface Services {
  mail: boolean
  calendar: boolean
}

/**
 * What the chat assistant, or an MCP client, may do to one account's mail.
 * Every field but `send` defaults to on -- see `AgentMailAccess::default`
 * in Rust for why sending is the one action that starts off.
 */
export interface AgentMailAccess {
  read: boolean
  draft: boolean
  edit: boolean
  remove: boolean
  archive: boolean
  send: boolean
}

export type AgentCallerKind = 'assistant' | 'mcp'

/**
 * The service-side, model-assisted mail features from phase 7 of
 * `docs/plans/mail.md`: categorisation, auto-drafts, summaries. All three
 * start `false`, and each also needs `Account.assistantProviderAcknowledged`
 * to name the configured provider before it runs at all.
 */
export interface MailAi {
  categorize: boolean
  autoDraft: boolean
  summaries: boolean
  /** Suggested replies under an open thread, a draft from a few words, and
   *  improving what was written -- `jatayu_service::mailwrite`. Optional
   *  because an account saved before it existed answers without it. */
  writing?: boolean
}

export type AccountStatus =
  { type: 'ok' } | { type: 'needsSignIn'; reason: string } | { type: 'error'; message: string }

export interface Account {
  id: AccountId
  provider: MailProvider
  address: string
  displayName: string
  identities: Identity[]
  /** What a new draft from this address ends with -- absent until written. */
  signatureHtml?: string
  imap: Endpoint
  smtp: Endpoint
  caldav?: string | null
  auth: AuthMethod
  services: Services
  assistantAccess: AgentMailAccess
  mcpAccess: AgentMailAccess
  assistantProviderAcknowledged?: string | null
  /** Optional here, not because the wire ever omits it -- a saved account's
   *  answer always carries it, `#[serde(default)]` on the Rust side -- but
   *  because a freshly-built `Account` literal (`AddAccount.svelte`, before
   *  the first save) is exactly the "default" case `#[serde(default)]`
   *  exists for, and an optional field lets that literal skip it rather
   *  than spell out all three `false`s by hand. */
  mailAi?: MailAi
  attachmentCapBytes?: number | null
  /** Minutes between full re-syncs of every folder -- new Inbox mail
   *  normally arrives straight away over IDLE, so this is how often the
   *  rest is re-checked. Absent or `null` is the default, one minute; the
   *  backend clamps anything else to 1..1440. */
  syncMinutes?: number | null
  /** Which of this account's new mail raises a notification. Absent is the
   *  default, `{ type: 'important' }`. */
  mailNotify?: MailNotify
  status: AccountStatus
  lastSyncedAt?: string | null
  createdAt: string
  updatedAt: string
}

/**
 * Which of an account's new mail is worth interrupting somebody for -- mirrors
 * `MailNotify` in `jatayu-core`. `sorted` names categories of somebody's own
 * by `SortCategory.id`, which only a decision model files anything under.
 */
export type MailNotify =
  | { type: 'off' }
  | { type: 'important' }
  | { type: 'all' }
  | { type: 'categories'; tabs: MailCategory[]; sorted: string[] }
  | { type: 'replies' }

/**
 * An account, plus what the interface is allowed to know about its secret --
 * never the secret itself. What `list_accounts` and `get_account` answer
 * with.
 */
export interface AccountView extends Account {
  hasPassword: boolean
  signedIn: boolean
}

export interface OAuthPreset {
  authUrl: string
  tokenUrl: string
  mailScopes: string[]
  calendarScopes: string[]
}

/** Host, port, security and OAuth endpoints a well-known provider publishes. */
export interface Preset {
  imap: Endpoint
  smtp: Endpoint
  caldav?: string | null
  oauth?: OAuthPreset | null
  needsClientSecret: boolean
  appPasswordHelpUrl?: string | null
}

/** One provider's label and preset, for the add-account picker. */
export interface MailProviderInfo extends Preset {
  provider: MailProvider
  label: string
}

// ── Mail ──────────────────────────────────────────────────────────────────
//
// Mailboxes, threads and the messages in them -- storage only, read-only,
// for now. Mirrors `jatayu_core::mail` and `jatayu_core::store::mail`;
// see those for the two-views-of-a-thread design (a thread's own aggregates
// versus its per-mailbox row in `thread_mailboxes`) and for which columns
// stay sealed. `list_mailboxes`, `list_threads` and `get_thread` are the
// only commands that read any of this so far -- the sync engine, the outbox
// and the interface that writes to it all arrive later.

export type MailboxId = string
export type ThreadId = string
export type MailMessageId = string
export type PackId = string

export type MailboxRole =
  'inbox' | 'sent' | 'drafts' | 'archive' | 'trash' | 'spam' | 'all' | 'other'

export interface Mailbox {
  id: MailboxId
  accountId: AccountId
  remoteName: string
  role: MailboxRole
  uidvalidity: number
  uidnext: number
  highestModseq: number
  /**
   * Set only on the mock's "Starred" and "Snoozed" views, which are not
   * folders on any server, and on the "All accounts" rows `mail.ts`'s
   * `unifiedMailboxes` builds, which gather one role across every account.
   * Never sent by the backend, so a real folder that happens to be called
   * "Snoozed" -- Spark makes one -- stays a folder.
   */
  pseudo?: 'starred' | 'snoozed' | 'unified'
}

/** A closed, small set -- see `crate::mail::Category` for why a user-named
 * category (phase 7) cannot be one of these without leaking its name. */
export type MailCategory =
  'priority' | 'important' | 'other' | 'newsletter' | 'promotion' | 'notification'

/** One reply `suggest_replies` offers under an open thread -- `label` for
 *  the chip, the body in both forms. */
export interface ReplySuggestion {
  label: string
  bodyText: string
  bodyHtml: string
}

export interface ReplySuggestions {
  suggestions: ReplySuggestion[]
}

/** What `needs_reply` answers: whether the thread's newest message waits on
 *  the person's reply, so replies are worth writing for it. */
export interface NeedsReply {
  needed: boolean
}

/** What `draft_with_ai` and `improve_writing` answer. */
export interface WrittenText {
  bodyText: string
  bodyHtml: string
  /** A subject for the message, written only when `draft_with_ai` started a
   *  new message (never a reply, never `improve_writing`): the compose sheet
   *  fills its subject with it only if that is still empty. Absent otherwise. */
  subject?: string
}

/** What `improve_writing` is asked to do. */
export type ImproveMode = 'polish' | 'shorter' | 'longer' | 'friendlier' | 'formal' | 'fix'

/** A draft queued to send at a later moment -- `scheduled_sends`. */
export interface ScheduledSend {
  draft: Draft
  sendAt: string
}

/** A message in the Outbox: asked to be sent, not gone, because the server
 *  would not take it. `draft.sendError` says why. */
export interface OutboxItem {
  draft: Draft
  /** When it is tried again; absent once it has failed for good and is back
   *  to being written, waiting for the person. */
  nextAttempt?: string | null
  /** Failed attempts so far, for one still being retried. */
  attempts: number
}

export interface MailAddress {
  name: string
  email: string
}

export interface MessageFlags {
  seen: boolean
  answered: boolean
  flagged: boolean
  draft: boolean
  deleted: boolean
}

export interface GmailMeta {
  threadId?: string | null
  messageId?: string | null
}

/** Where one message's raw bytes live in the pack store. */
export interface PackRef {
  account: string
  pack: PackId
  offset: number
  len: number
}

/**
 * A calendar invitation carried by one message -- a `text/calendar` part
 * parsed at sync. TODO(i): mirrors the contract calendar-invitations-in-mail
 * agent is landing (`docs/plans/mail.md` phase 6, "Invitations in mail");
 * `respond_to_invite` is this build's own stand-in for the command that
 * sends the iMIP reply -- see `mail-api.ts`.
 */
export interface MailInvite {
  uid: string
  method: 'request' | 'cancel' | 'reply' | 'counter'
  summary: string
  start: string
  end: string
  allDay: boolean
  location?: string | null
  organizer: MailAddress
  attendees: {
    address: MailAddress
    response: 'accepted' | 'tentative' | 'declined' | 'needsAction'
  }[]
  /** This vault's own reply, once one has been sent. */
  myResponse?: 'accepted' | 'tentative' | 'declined' | 'needsAction' | null
  recurrence?: string | null
}

export interface MailMessage {
  id: MailMessageId
  accountId: AccountId
  threadId: ThreadId
  messageIdHeader: string
  date: string
  from: MailAddress
  to: MailAddress[]
  cc: MailAddress[]
  bcc: MailAddress[]
  replyTo: MailAddress[]
  subject: string
  snippet: string
  flags: MessageFlags
  labels: string[]
  hasAttachments: boolean
  size: number
  category?: MailCategory | null
  pack: PackRef
  gmail?: GmailMeta | null
  /** TODO(i): see [[MailInvite]]. `undefined`/`null` for every message that
   *  is not an invitation. */
  invite?: MailInvite | null
  /** What the message's `List-Unsubscribe` header offered -- see
   *  [[ListUnsubscribe]]. Absent when it carried none, or arrived before
   *  headers were kept (ask `unsubscribe_offer` rather than read this). */
  unsubscribe?: ListUnsubscribe | null
}

/**
 * What a message's `List-Unsubscribe` header offered, as
 * `jatayu_core::mail::ListUnsubscribe` keeps it: the header's links in the
 * sender's order, whether RFC 8058's one-click POST was offered, and when
 * this person last asked to be taken off the list from this message.
 */
export interface ListUnsubscribe {
  links?: string[]
  oneClick?: boolean
  askedAt?: string | null
}

/** Which way out a sender offers first: an RFC 8058 POST, an email to the
 *  list, or a page to finish in the browser. */
export type UnsubscribeVia = 'oneClick' | 'mail' | 'web'

/** What `unsubscribe_offer` says unsubscribing from a conversation's sender
 *  would do, before anybody is asked. `to` is where it goes: the host a POST
 *  or page is on, or the address an email goes to. */
export interface UnsubscribeOffer {
  message: MailMessageId
  account: AccountId
  email: string
  name: string
  via: UnsubscribeVia
  to: string
  askedAt?: string | null
}

/** How unsubscribing from one sender went (`unsubscribe`,
 *  `unsubscribe_news_sources`). `done` means the sender has been asked; a
 *  `url` is a page left for the person to open, with `via: 'web'` (or after
 *  a refused one-click POST); no `via` means their mail named no way out. */
export interface UnsubscribeOutcome {
  account: AccountId
  email: string
  name: string
  via?: UnsubscribeVia | null
  done: boolean
  /**
   * The sender is left by an email from your address, and in a press over
   * several senders none was sent: it waits for a press of its own. `done`
   * is false. Absent unless true.
   */
  needsConfirmation?: boolean
  url?: string | null
  error?: string | null
}

/** What `mark_not_newsletters` did: newsletters taken out of the Feed, their
 *  messages moved in Mail, and those whose mail stayed because another
 *  newsletter that stays comes from the same address. */
export interface NotNewslettersReport {
  removed: number
  moved: number
  shared: number
}

/** What `delete_stories` and `clear_news_stories` did: how many stories went. */
export interface DeletedStories {
  deleted: number
}

/** One newsletter's sampled issues counted by the category the model put each in. */
export interface CategoryVote {
  category: MailCategory
  count: number
}

/** What `suggest_news_categories` makes of one source from a sample of its
 *  issues: the category most of them were put in, or why there is none. */
export interface NewsCategorySuggestion {
  id: NewsSourceId
  category: MailCategory | null
  sampled: number
  votes: CategoryVote[]
  reason?: string | null
}

/** One sender of one account, as `set_sender_category` takes them. */
export interface SenderRef {
  account: AccountId
  email: string
}

/**
 * A thread, exactly as `jatayu_core::mail::Thread` carries it.
 *
 * `snippet`, `starred` and `hasAttachments` are aggregates
 * `jatayu_store_sql::mail::write::recompute_thread` keeps in step with the
 * thread's own messages on every ingest, flag change and removal -- see that
 * function's own docs. They are what let a list row show a preview line, a
 * star and a paperclip without opening the thread first.
 */
export interface Thread {
  id: ThreadId
  accountId: AccountId
  subject: string
  participants: MailAddress[]
  /** The newest message in the thread, or for a row in a list or a search, the
   *  date that list runs by. */
  lastDate: string
  messageCount: number
  unreadCount: number
  category?: MailCategory | null
  snoozedUntil?: string | null
  /** The newest message's own snippet. */
  snippet: string
  /** True when any message in the thread is flagged. */
  starred: boolean
  /** True when any message in the thread has at least one attachment. */
  hasAttachments: boolean
  /** Which Mail sorting category a decision model sorted it into, if any. */
  sortedAs?: SortedAs | null
  /** When a decision model was last asked about it -- `SortMark`. */
  aiSorted?: SortMark | null
  /** Somebody waiting on the person, or the person waiting on somebody --
   *  `jatayu_core::mail::FollowUp`. Absent for a thread that is neither. */
  followUp?: FollowUp | null
  /** When the follow-up pass last asked about it. */
  followUpAsked?: FollowUpMark | null
  /** When the deadline pass last asked whether it wants something done by a date. */
  deadlineAsked?: FollowUpMark | null
}

/** `jatayu_core::mail::FollowUpKind`: `reply`, somebody is waiting on your
 *  answer; `nudge`, you are waiting on theirs. */
export type FollowUpKind = 'reply' | 'nudge'

/** `jatayu_core::mail::FollowUp`. */
export interface FollowUp {
  kind: FollowUpKind
  /** The message it was decided about: theirs for `reply`, yours for `nudge`. */
  message: MailMessageId
  /** When that message was sent -- how long it has been waiting. */
  since: string
}

/** `jatayu_core::mail::FollowUpMark`. */
export interface FollowUpMark {
  message: MailMessageId
  messageCount: number
  at: string
}

/** `mail_follow_ups`: threads waiting, for the top of the Inbox. */
export interface FollowUpList {
  /** Each with `followUp` set: `reply` ones first, newest first. */
  threads: Thread[]
}

/** `jatayu_core::mail::SortMark`. */
export interface SortMark {
  messageCount: number
  at: string
}

/** `jatayu_core::mail::SortedAs`. */
export interface SortedAs {
  /** A `SortCategory.id`. One no longer in the list names nothing. */
  category: string
  /** The message it was decided for -- the thread's newest at the time. */
  message: MailMessageId
}

/** One of the categories mail is sorted into -- `jatayu_core::mail::SortCategory`. */
export interface SortCategory {
  /** Stable across renames. */
  id: string
  /** The option's name, as the model sees it. */
  name: string
  /** What belongs here and what does not; the model sees it too. */
  description: string
  /** The inbox tab mail sorted here files under. */
  treatAs: MailCategory
}

/** Settings → Mail sorting -- `jatayu_core::mail::MailSorting`. */
export interface MailSorting {
  categories: SortCategory[]
  /** How many days back mail is sorted without being asked. */
  windowDays: number
  /** Follow-ups at the top of the Inbox. Absent from a record saved before
   *  they existed; the backend reads that as the defaults. */
  followUp?: FollowUpSettings
}

/** Settings → Mail sorting, "Follow-ups" -- `jatayu_core::mail::FollowUpSettings`. */
export interface FollowUpSettings {
  on: boolean
  /** How many days back threads are looked at (2-60, 14 to start). */
  windowDays: number
  /** How long your own message waits for an answer before it is offered as a
   *  nudge (at least 1, under `windowDays`; 3 to start). */
  nudgeAfterDays: number
  /** Make mail asking for something by a date that cannot move into a
   *  time-sensitive task. On to start. */
  deadlines?: boolean
}

/** Settings → Mail writing -- `jatayu_core::mail::MailWriting`. */
export interface MailWriting {
  /** How they want to sound, in their own words. */
  instructions: string
  /** Whether writing help is given the next four weeks of calendar. */
  useCalendar: boolean
  /** Whether writing help learns from the replies they send. On unless
   *  switched off; absent reads as on. */
  learn?: boolean
  /** What every message is checked for when Send is pressed. Absent when
   *  empty. At most 12, each one line under 200 characters. */
  sendChecks?: SendCheck[]
}

/** One check before sending -- `jatayu_core::mail::SendCheck`. */
export interface SendCheck {
  /** What the message should be: "The tone is friendly". */
  text: string
  /** Off keeps it in the list without running it. Absent reads as on. */
  on?: boolean
}

/** Which model ran the checks before sending. */
export type CheckModel = 'decision' | 'small'

/** One check before sending, as it came back --
 *  `jatayu_service::mailcheck::DraftCheckResult`. */
export interface DraftCheckResult {
  check: string
  passed: boolean
  /** What to change, when the model said (the Small model does). */
  note?: string | null
}

/** What `checkDraft` answers -- `jatayu_service::mailcheck::DraftCheckReport`.
 *  Empty `results` and no `skipped`: nothing to check, send at once. */
export interface DraftCheckReport {
  /** One per check switched on, in Settings' order. */
  results: DraftCheckResult[]
  /** Why the checks did not run this time (the model failing or slow), as a
   *  sentence. Warn with it before sending, and still let the message go. */
  skipped?: string | null
  /** Why the checks cannot run at all as things are set up (writing help off
   *  for the account, no model switched on), naming the fix. Not a reason to
   *  stop every message: send at once and say this alongside. */
  off?: string | null
  model?: CheckModel | null
}

/** What writing help has learned from the replies they sent --
 *  `jatayu_service::mailvoicelearn::VoiceLearningView`. */
export interface VoiceLearningView {
  /** One rule a line. Empty until the first pass, or once forgotten. */
  notes: string
  /** When the notes were last written, by a pass or by them. */
  learnedAt: string | null
  /** How many of their replies it has learned from, all told. */
  repliesRead: number
  /** They edited the notes since the last pass. */
  edited: boolean
}

/** An asked-for sort of older mail, while it runs. */
export interface OlderSortView {
  accountId: AccountId
  /** How far back; `null` is everything. */
  since: string | null
  again: boolean
  asked: number
  started: string
}

/** Which model answers the follow-up questions: the decision model when one
 *  is switched on, otherwise the Small model. */
export type FollowUpModel = 'decision' | 'small'

/** How far one account's follow-ups got this session --
 *  `jatayu_service::mailfollowup::FollowUpAccountStatus`. */
export interface FollowUpAccountStatus {
  accountId: AccountId
  /** Why this account is not looked at -- its sorting switch is off, or the
   *  assistant has not been told it may reach its mail -- as a sentence
   *  naming the fix. `null` when it is looked at. */
  blocked: string | null
  /** When it was last looked at, this session. */
  lookedAt: string | null
  /** When it was last read all the way back to the window. */
  fullLookAt: string | null
  /** This session: threads the model was asked about. */
  asked: number
  /** This session: of those, how many came back waiting on somebody. */
  found: number
  /** This session: threads set aside by the rules alone, without asking --
   *  newsletters, notifications, mail not addressed to you by name. */
  marked: number
  /** On the last look: Inbox threads left until sorting has seen them. */
  waitingForSorting: number
  /** On the last look: threads that needed a question but were left for a
   *  later look -- the account's share of the look, or the minute's budget
   *  of requests, was spent. */
  waitingForTurn: number
  /** What went wrong on the last look, if it failed. */
  error: string | null
}

/** Whether follow-ups can run, on what, and how far each account got --
 *  `jatayu_service::mailfollowup::FollowUpStatus`. Session state for the
 *  counts: a restart starts them afresh. */
export interface FollowUpStatus {
  /** `null` when no model can be asked; see `blocked`. */
  model: FollowUpModel | null
  /** Why no account is looked at at all -- follow-ups off, no model to ask,
   *  a decision model that cannot answer yet -- as a sentence naming the
   *  fix. `null` when they run. */
  blocked: string | null
  /** Every mail account, in the order `accounts()` lists them. */
  accounts: FollowUpAccountStatus[]
}

/** What every mail sorting command answers. */
export interface MailSortingView {
  sorting: MailSorting
  /** `model at address`, or `null` when no decision model is switched on. */
  decisionModel: string | null
  older: OlderSortView[]
  followUps: FollowUpStatus
}

/** Every field ANDed; `null`/absent means "do not filter on this." */
export interface ThreadFilter {
  unread?: boolean | null
  category?: MailCategory | null
  snoozed?: boolean | null
  /** Only threads whose newest message, wherever it is filed, is before
   *  this ISO instant. */
  lastBefore?: string | null
  /** Only threads with a starred message, or with none. */
  starred?: boolean | null
  /** Only threads with an attachment, or with none. */
  hasAttachments?: boolean | null
}

/** `category_counts`: how many of one mailbox's threads carry `category`
 *  (`null` for the uncategorised), and how many of those are unread there.
 *  A snoozed thread is counted nowhere, as its list leaves it out. */
export interface CategoryCount {
  category: MailCategory | null
  threads: number
  unread: number
}

/** One badge `mail_unread_badges` is asked for: the unread total of
 *  `mailboxes`' threads that are not snoozed (`snoozed: false`), or only of
 *  the snoozed ones (`snoozed: true`). `key` comes back unchanged. */
export interface UnreadTarget {
  key: string
  mailboxes: MailboxId[]
  snoozed: boolean
}

/** What one `UnreadTarget` counts: the sum of `unreadCount` over the newest
 *  200 threads each member mailbox lists (filtered by `snoozed` as
 *  `list_threads` filters), a thread listed by two members counted once. */
export interface UnreadBadge {
  key: string
  unread: number
}

/** One keyset-paged page of threads. `nextCursor` is opaque: hand it back as
 * `cursor` for the next page, and never inspect it. */
export interface ThreadPage {
  threads: Thread[]
  nextCursor?: string | null
}

/** `search_mail`'s answer: the same `Thread` shape `list_threads` and
 *  `get_thread` use, one row per matching thread (first hit only, in the
 *  index's own ranked order). `next` is opaque, like `ThreadPage.nextCursor`
 *  -- hand it back as `cursor` for the next page. */
export interface SearchMailResult {
  threads: Thread[]
  /** Where each of `threads` is filed, by role. Trash and Spam are only
   *  searched when the query asks with `in:`. */
  places: Record<ThreadId, MailboxRole[]>
  next?: string | null
}

/**
 * One part of a message, named the way `mailview::part`'s `find_part`
 * addresses it -- `contentId` when the part has one, `index` otherwise.
 * Exactly the identifier `partUrl(messageId, identifier)` wants.
 */
export interface MailAttachment {
  index: number
  filename?: string | null
  mimeType: string
  size: number
  contentId?: string | null
  /** Has a `Content-ID`, as a part meant for the body does. A part the body
   *  really draws is not listed at all -- see `domains::mail::is_attachment`. */
  inline: boolean
  /** `false` when this part is over the account's attachment cap and has not
   *  been fetched yet -- what `fetchAttachment` turns `true`. */
  available: boolean
  /** How the part can be looked at without saving it -- see
   *  `mailpreview::kind_of`. Absent for one that can only be saved. */
  preview?: AttachmentPreviewKind | null
  /** For a film or a recording, the type its bytes are played as -- see
   *  `mailpreview::media_type`. */
  previewType?: string | null
}

/** `image`, `video`, `audio` and `pdf` are drawn by the window from the
 *  part's own bytes; a `page` is drawn by `previewAttachment` into a
 *  sandboxed frame -- a web page, Markdown, a CSV, a forwarded message,
 *  text or an SVG. */
export type AttachmentPreviewKind = 'image' | 'video' | 'audio' | 'pdf' | 'page'

/** `preview_attachment`'s answer: a complete document under the same CSP a
 *  rendered message carries. */
export interface AttachmentPreview {
  html: string
}

/** One message, plus the attachments its body names -- metadata only, never
 *  bytes. */
export type MailMessageDetail = MailMessage & { attachments: MailAttachment[] }

/** One of a thread's own recent ops, for the "recent actions" line under the
 *  subject -- "archived by the assistant", "moved by an MCP client",
 *  "Couldn't archive: {error}". */
export interface RecentAction {
  kind: OpKind
  origin: MailOrigin
  at: string
  state: OpState
}

/** A thread and every message in it -- what opening one reads. Bodies'
 *  *text* is not included; each message's `attachments` and the thread's own
 *  `recentActions` are. */
export interface ThreadDetail {
  thread: Thread
  /** Every message but drafts, which are in `drafts`. */
  messages: MailMessageDetail[]
  recentActions: RecentAction[]
  drafts: ThreadDraft[]
  /** Replies to this thread queued or sent from here whose sent copy has not
   *  been stored yet, oldest first -- drawn as the messages they will be. */
  sending?: Draft[]
}

/** A draft in a thread, drawn as one card rather than as mail: the draft this
 *  app keeps, its copies on the server (each autosave uploads one, another
 *  device saves its own), or both. */
export interface ThreadDraft {
  /** What Edit opens, when this app has the draft. `null` for one another
   *  device saved, or old copies nothing here claims. */
  draft: Draft | null
  /** Its copies on the server, oldest first. Deleting the draft takes all of
   *  them away; with no `draft`, the newest not `deleted` is what is shown. */
  copies: MailMessageDetail[]
  /** Which of `copies` is `draft`'s own last upload; the rest, with a
   *  `draft`, are older copies autosave left behind. */
  ownCopy: MailMessageId | null
}

/** `summarize_thread`'s answer. `summary` is empty when there was nothing
 *  worth saying, or when the thread had no text to read at all. */
export interface ThreadSummary {
  summary: string
}

/** `recategorize_mail`'s answer: how many messages' category actually
 *  changed. */
export interface RecategorizeResult {
  changed: number
}

/** The standing, per-sender/per-domain allow-list a remote image is checked
 * against -- mirrors `jatayu_core::mail::RemoteImageSettings`. The
 * per-message one-off grant `allowRemoteImages` can also express is
 * deliberately not part of this: it lives in memory on the side that holds
 * the vault, for the one session that granted it, and this record never
 * carries it. */
export interface RemoteImageSettings {
  senders: string[]
  domains: string[]
}

/** Which part of the sync an account's task is doing right now. Mirrors
 * `jatayu_service::mailsync::status::Phase`. */
// No `attachments` phase: extracting them is folded into the bodies pass
// rather than walking the mailbox again, so `Phase` in `mailsync/status.rs`
// has nothing beyond `bodies` to report and this union must not offer a
// value that can never arrive.
export type MailSyncPhase = 'idle' | 'connecting' | 'headers' | 'bodies' | 'idling'

/** One account's sync progress, as `sync_status` reports it. `total` is `0`
 * when it is not yet known, which reads as "in progress, indeterminate"
 * rather than "nothing to do". */
export interface MailSyncProgress {
  accountId: AccountId
  phase: MailSyncPhase
  done: number
  total: number
  lastError?: string | null
  /** When the account's last complete pass finished, this session -- absent
   *  until one has. */
  lastSyncedAt?: string
}

/**
 * What `inbox_senders` counts. Every filter is optional and they all apply
 * together; `category` and `sortedAs` pick conversations, so a sender who
 * sends several kinds of mail is counted -- and cleared out -- only for the
 * kind asked for. `query` picks senders, by every word being in their name
 * or address (`senderMatches`), before `limit` cuts the list.
 */
export interface InboxSendersArgs {
  /** Days back, 1..365; `null` for everything still in the Inbox. */
  days: number | null
  /** `null` or absent for every mail account. */
  accounts?: AccountId[] | null
  /** 20 when absent; at most 20,000 -- as many as one Inbox can hold. */
  limit?: number | null
  /** Only conversations in this inbox tab. */
  category?: MailCategory | null
  /** Only conversations a decision model sorted into this one of your own
   *  categories, by its `SortCategory.id`. */
  sortedAs?: string | null
  query?: string | null
  /** Only conversations with nothing newer than this many days, 1..3650 --
   *  every message in them, however recent its first. With `days` too, the
   *  window runs from `days` ago to this, so `days` must be the larger. */
  olderThanDays?: number | null
}

/**
 * One sender `inbox_senders` ranks for Quick cleanup: who sent the most
 * messages in the window that are still sitting in the Inbox (not snoozed),
 * your own addresses left out. `threads` is exactly the Inbox conversations
 * those messages are in -- of the kind asked for, when one was -- newest
 * first: what archiving or trashing "everything from them" acts on.
 */
export interface InboxSender {
  email: string
  name: string
  messages: number
  unread: number
  threads: ThreadId[]
  accounts: AccountId[]
  /** The newest of those messages, as an ISO instant. */
  latest: string
  /** That newest message's id. */
  newest: MailMessageId
  /** How unsubscribing from them would go; absent when their mail names no
   *  way out. */
  unsubscribe?: UnsubscribeVia | null
  /** When you last asked them to take you off their list. */
  unsubscribedAt?: string | null
}

// ── Drafts and the outbox (phase 3) ─────────────────────────────────────
//
// Mirrors `jatayu_core::mail`'s `Draft`, `Op` and the small enums either
// carries. Who asked for an `Op` -- a person, the assistant in a named
// conversation, a routine run, or an MCP client -- is `MailOrigin`, prefixed
// the way `MailAddress` and `MailCategory` are to keep the word "origin"
// unambiguous next to every other domain's own use of it.

export type DraftId = string
export type OpId = string

export type MailOrigin =
  | { type: 'person' }
  | { type: 'assistant'; conversation: string }
  | { type: 'routine'; run: string }
  | { type: 'mcp'; client: string }

/** Where a [[Draft]] is in its life. `queued` carries the [[Op]] sending it,
 * so the compose window can show "sending…" and still be the same record if
 * the send fails and reverts to `editing`. */
export type DraftState =
  { type: 'editing' } | { type: 'queued'; op: OpId } | { type: 'sent' } | { type: 'discarded' }

/** One attachment on a [[Draft]] -- a blob already uploaded through the same
 *  path notes and journal entries use (`api.putBlob`), plus what a compose
 *  window needs to draw a chip for it before it has been sent. */
export interface DraftAttachment {
  blob: BlobId
  filename: string
  mimeType: string
}

export interface Draft {
  id: DraftId
  accountId: AccountId
  /** Which of the account's identities this is sent as -- an address. */
  identity: string
  inReplyTo?: MailMessageId | null
  to: MailAddress[]
  cc: MailAddress[]
  bcc: MailAddress[]
  subject: string
  bodyHtml: string
  attachments: DraftAttachment[]
  origin: MailOrigin
  state: DraftState
  createdAt: string
  updatedAt: string
  /**
   * Who last changed `to`, `cc` or `bcc` without the person seeing it
   * through compose -- set by the assistant's or MCP's own `update_draft`,
   * cleared the moment the person saves from compose. `null` (or absent)
   * means the person's own recipients, unchanged since they last looked.
   */
  recipientsChangedBy?: MailOrigin | null
  /** Why the last attempt to send this did not go out: set when a send failed
   *  for good and it came back to being written, and while a queued one is
   *  being tried again. Cleared when it is queued again or sent. */
  sendError?: string | null
  /** The message whose list this asks to be taken off -- set on the email an
   *  unsubscribe queues. */
  unsubscribes?: MailMessageId | null
}

/** What an [[Op]] asks the account task to do. */
export type OpKind =
  | { type: 'markRead' }
  | { type: 'markUnread' }
  | { type: 'star' }
  | { type: 'unstar' }
  | { type: 'archive' }
  | { type: 'trash' }
  | { type: 'move'; to: MailboxId }
  | { type: 'label'; label: string }
  | { type: 'unlabel'; label: string }
  | { type: 'snooze'; until: string }
  | { type: 'send' }
  | { type: 'appendDraft' }
  | { type: 'deleteForever'; from: MailboxId; messages: MailMessageId[] }

export type OpTarget =
  | { type: 'thread'; id: ThreadId }
  | { type: 'message'; id: MailMessageId }
  | { type: 'draft'; id: DraftId }

export type OpState =
  | { type: 'pending' }
  | { type: 'inFlight' }
  | { type: 'done' }
  | { type: 'failed'; permanent: boolean; message: string }
  | { type: 'cancelled' }

/** One entry in the outbox: the local write already happened; this is what
 * still has to reach the server. See `crate::mail::outbox` for the state
 * machine and `crates/jatayu-mail/src/outbox.rs` for what runs it. */
export interface Op {
  id: OpId
  accountId: AccountId
  kind: OpKind
  target: OpTarget
  notBefore: string
  attempts: number
  lastError?: string | null
  state: OpState
  origin: MailOrigin
  createdAt: string
  updatedAt: string
}

/** `mail_actions_by_origin`'s own `kind` argument and each row's own `kind`
 *  field: which sort of non-person caller this is about. Never `'person'` --
 *  see `AgentOriginKind` in the Rust command. */
export type MailAgentOriginKind = 'mcp' | 'assistant' | 'routine'

/** One [[Op]] `mail_actions_by_origin` found for one kind of caller,
 *  resolved into what a person recognises -- an account's address, a
 *  thread's subject -- rather than the bare ids [[Op]] itself carries. At
 *  most one of `client`, `conversation` or `run` is set, matching which
 *  `kind` this row is. */
export interface MailActionByOrigin {
  opId: OpId
  kind: MailAgentOriginKind
  state: string
  at: string
  account: string
  threadId?: ThreadId | null
  subject?: string | null
  client?: string | null
  conversation?: string | null
  run?: string | null
  lastError?: string | null
}

// ── The command surface, describing itself ─────────────────────────────
//
// What `list_commands` answers with. Not used to *call* anything — the
// generated client in `lib/generated/commands.ts` is what does that — but it is
// what a person looking at a paired device's permissions reads, and what any
// client that is not this interface would generate itself from.

export interface Surface {
  protocol: number
  commands: CommandInfo[]
}

export interface CommandInfo {
  name: string
  scope: string
  effect: 'read' | 'write' | 'destructive'
  /** Will require a recent proof of the vault password, once step-up exists. */
  sensitive: boolean
  /** Answers with a stream rather than a value. */
  streams: boolean
  args: { name: string; type: string; required: boolean }[]
  returns: string
  /** A second scope that will do instead, for the one command that answers over two. */
  orScope: string | null
  /** What a listener should reload after this succeeds, and what it did. */
  changes: { kind: ChangeKind; op: 'created' | 'updated' | 'deleted' } | null
}

/**
 * One of the assistant's tools, with a label for a person rather than a
 * description for a model.
 *
 * The palette and any script run these through `run_tool`, with no model in the
 * loop. The set is the same one the assistant is offered, which matters for
 * more than tidiness: a domain the backend cannot carry — or one classed as
 * secret — is absent from both.
 */
export interface ToolInfo {
  name: string
  title: string
  description: string
  effect: 'read' | 'write' | 'destructive'
  /**
   * The scope a caller must hold to run this one, from the domain it belongs
   * to. `list_tools` already filters by it, so this is not a thing to check
   * before offering a tool -- it is what lets a panel say *why* a token that
   * was issued narrowly sees a short list.
   */
  scope: string
  /** JSON Schema for the arguments. */
  schema: unknown
}

// ── Sharing this vault ─────────────────────────────────────────────────

/** What the sharing pane draws. */
export interface ShareStatus {
  sharing: boolean
  /** Where it is actually answering. */
  address: string | null
  /** Addresses this machine can be reached at, best first. */
  addresses: string[]
  port: number
  allowRemoteUnlock: boolean
  devices: DeviceInfo[]
  /** The outstanding invitation, if somebody pressed "add a computer". */
  invitation: Invitation | null
  /** How many computers have an event stream open right now. */
  listeners: number
}

export interface DeviceInfo {
  id: string
  name: string
  scopes: string[]
  created: string
  lastSeen: string
  /** Unused for a month: it has to pair again. */
  expired: boolean
  /** Paired as a desk of the owner's: the assistant may use its screen and
   *  keys while the owner sits at it. Absent from an older server. */
  desktop?: boolean
}

/**
 * A pairing invitation: one link, good once, for five minutes.
 *
 * The QR code is drawn by the backend rather than here, so the two cannot
 * disagree about what was encoded, and it is SVG because the content security
 * policy already allows an inline image and does not allow a canvas to be
 * talked into anything.
 */
export interface Invitation {
  url: string
  code: string
  host: string
  fingerprint: string
  qrSvg: string
}

// ── Letting an MCP client use this vault ────────────────────────────────

/** What the MCP pane draws. */
export interface McpStatus {
  running: boolean
  /** Where it is actually answering. */
  address: string | null
  /** Addresses beyond this machine that can reach it, best first. Loopback
   * is not in this list -- the panel offers it as its own default option,
   * the same way it is the address picker's default rather than a member
   * of it. */
  addresses: string[]
  port: number
  allowDestructive: boolean
  /** Whether a token has ever been issued. It is shown in plaintext exactly
   * once, at the moment it is minted, and never again -- this only says
   * whether that moment happened. */
  hasToken: boolean
  deviceId: string | null
}

// ── Opening this vault in a browser ─────────────────────────────────────

/** Which network web access answers on. Only Tailscale today; see
 *  `jatayu_server::web::Network`. */
export type WebNetwork = {
  kind: 'tailscale'
  peers: 'sameUser' | { logins: string[] }
}

/** What the web access pane draws. */
export interface WebStatus {
  /** The switch is on -- not necessarily answering yet; see `listening`. */
  running: boolean
  /** The addresses actually bound. Empty while something is in the way. */
  listening: string[]
  /** What to open in a browser, best first. */
  urls: string[]
  port: number
  network: WebNetwork
  /** What is in the way, in words, when something is. */
  problem: string | null
  certificate: { names: string[]; at: string } | null
  /** How many browsers are signed in right now. */
  sessions: number
  allowUnlock: boolean
}

/**
 * The OS-wide key that raises the palette.
 *
 * `registered` false means this desktop did not grant it, which is the
 * ordinary case on a Wayland session with no portal rather than a failure.
 */
export interface HotkeyStatus {
  registered: boolean
  /** How to write it on screen, from the value the shell actually claimed. */
  shortcut: string
}

/** One OS-wide key, as the settings pane draws it. */
export interface KeyStatus {
  /** Somebody wants it claimed. */
  on: boolean
  /** The desktop says it is. */
  registered: boolean
  /** The combination, as the desktop describes it where it keeps the binding. */
  shortcut: string
  /** The desktop keeps the binding (Wayland's portal); a different key is chosen in its settings. */
  desktopManaged: boolean
  /** Why it is not claimed, when it is wanted and is not. */
  problem?: string | null
}

/** Writing help's per-machine setting: the shortcut over text selected in any application. */
export interface WritingSettings {
  enabled: boolean
  /** The combination chosen here -- what is offered to the desktop. */
  shortcut: string
  key: KeyStatus
  /** How the selection is read and the answer pasted on this desktop. */
  platform: 'wayland' | 'x11' | 'windows' | 'macos'
}

/** How dictation's key starts and stops listening. */
export type VoiceTypingKeyMode = 'toggle' | 'hold'

/** Voice typing's per-machine setting: the shortcut that types what is said into any text field. */
export interface VoiceTypingSettings {
  enabled: boolean
  /** The combination chosen here -- what is offered to the desktop. */
  shortcut: string
  /** Press to start and again to stop, or hold to talk. */
  mode: VoiceTypingKeyMode
  /** Write up what was heard on the medium model; off types it exactly as heard. */
  clean: boolean
  /** Listening hands-free, stop and type after this many seconds of quiet
   *  following what was said; 0 waits for the key. */
  finishAfterPause: number
  key: KeyStatus
  /** How the answer is pasted on this desktop. */
  platform: 'wayland' | 'x11' | 'windows' | 'macos'
}

/** The talk key's per-machine setting: a spoken conversation with the
 *  assistant from anywhere, shown in the panel in the corner of the screen. */
export interface TalkSettings {
  enabled: boolean
  /** The combination chosen here -- what is offered to the desktop. */
  shortcut: string
  /** Press to start and again to end, or hold to talk. */
  mode: VoiceTypingKeyMode
  /** Keep the speech models loaded while the vault is unlocked. */
  keepReady: boolean
  /** A press within this many minutes of the last conversation carries it
   *  on; `0` always starts a new one. */
  continueMinutes: number
  key: KeyStatus
}

/** Where something that wants the person's attention goes: a card on the
 *  panel, answered there, or the desktop's own notification. */
export type PanelRoute = 'panel' | 'notification'

/** The panel's per-machine settings (`panel.json`) -- see
 *  `crates/jatayu-app/src/panel/settings.rs`. */
export interface PanelSettings {
  /** New mail and invitations, those the account lets through at all. */
  mail: PanelRoute
  /** A meeting's notes written, with the action items found in them. */
  notes: PanelRoute
  /** The assistant asking for a yes, a no or an answer while it works on its
   *  own, and a question from a conversation in a window out of sight. */
  asks: PanelRoute
  /** How long a mail card stays up unread, in seconds. */
  mailSeconds: number
  /** How long the action items stay up to be decided before what was not is
   *  left as proposals, in seconds. */
  notesSeconds: number
  /** The live card while a meeting is recorded: your notes, questions. */
  recordingCard: boolean
}

/** The wake word's per-machine setting: calling the assistant by name
 *  instead of pressing the talk key. */
export interface WakeSettings {
  enabled: boolean
  /** The wake word -- "Jatayu", the same for everybody, heard by a model
   *  trained on it. It cannot be changed. */
  name: string
  /** Stop listening while another application -- a call -- has the microphone. */
  pauseInCalls: boolean
  /** The microphone is open and the name is being listened for. */
  listening: boolean
  /** Why it could not listen when it last tried. */
  problem: string | null
  /** Why it is not listening right now, while switched on -- a moment that will pass. */
  waiting: string | null
}

/** The microphone's per-machine settings: what is taken out of it before
 *  anything listens to the person. See `crates/jatayu-app/src/microphone.rs`. */
/** How alike to the person's voice what is heard must be. */
export type VoiceCheck = 'lenient' | 'balanced' | 'strict'

export interface MicrophoneSettings {
  /** Hear only utterances in the person's own voice. */
  onlyMyVoice: boolean
  /** How strictly. */
  strictness: VoiceCheck
  /** Take other voices out of the microphone (VoxLock). */
  isolateVoice: boolean
  /** DPDFNet in place of the ordinary noise suppression. */
  strongNoiseFilter: boolean
  /** A voiceprint of the person has been recorded, to compare with. */
  voiceRecorded: boolean
  /** And a sample of their voice kept with it, which taking out other voices
   *  needs: a voiceprint recorded before that was kept has none. */
  voiceSample: boolean
  /** Why the filters were last turned off part-way: this computer could not
   *  keep up with them. */
  problem: string | null
}

// ── The tray ───────────────────────────────────────────────────────────
//
// The wire form of a tray menu, as `set_tray_menu` takes it. What the
// interface actually writes is a `TrayEntry` in `lib/tray.svelte.ts`, which
// carries a handler as well; this is what is left after the handler has been
// put aside and kept on this side of the bridge.

export type TrayMenuItem =
  | {
      kind: 'action'
      id: string
      label: string
      enabled: boolean
      /** A checkbox rather than a plain item; `null` for a plain one. */
      checked: boolean | null
      /** Bring the window forward before the handler runs. */
      raise: boolean
    }
  | { kind: 'separator' }
  | { kind: 'submenu'; label: string; enabled: boolean; items: TrayMenuItem[] }

// ── The badge on the application's icon ───────────────────────────────────
//
// What `set_badge` takes: which counts the shell adds up into the number on
// the Dock or taskbar icon. Mirrors `jatayu-app`'s `badge::BadgeSources`.

export interface BadgeSources {
  /**
   * Which tasks, if any: those due today or already overdue (the count
   * beside "Today"), or every open one (beside "All tasks"). One choice
   * rather than two switches, because the first is a subset of the second.
   */
  tasks: 'off' | 'due' | 'open'
  /** Unread messages in each mail account's inbox, snoozed threads aside. */
  mail: boolean
  /** Runs and proposals not yet looked at -- the assistant button's count. */
  assistant: boolean
}

// ── The library domain ───────────────────────────────────────────────────
//
// Mirrors `jatayu-core`'s `library` module. Three records, and the middle
// one is the point:
//
//   Kind ────── Item ────── LogEntry
//  (Books)     (Dune)      started 3 Mar, finished 2 Apr, ★★★★½
//
// A *kind* is data rather than a variant, so "Board games" is something you
// add rather than something we ship; a *log entry* is a record rather than a
// field, so reading something twice does not overwrite the first time. See
// the core module's docs for both arguments in full.

/**
 * How a shelf's extra fields are written. Presentation, never validation.
 *
 * `list` is one entry per line -- a recipe's ingredients, its method -- and
 * is drawn as a section of its own rather than a row of the details.
 */
export type FieldType = 'text' | 'multiline' | 'number' | 'date' | 'url' | 'list'

export interface FieldDef {
  /** Stable key into `Item.facts`. Renaming the label never moves this. */
  key: string
  label: string
  fieldType: FieldType
  placeholder: string
  /** Offered as you type — "Hike", "Museum" — never enforced. */
  suggestions: string[]
}

/**
 * What a shelf calls the states an item can be in.
 *
 * A person *reads* a book, *watches* a series and *plays* a game, and an app
 * that insists on "in progress" for all three reads like a form.
 */
export interface Verbs {
  /** "To read", "To watch". */
  wishlist: string
  /** "Reading", "Watching", "Playing". */
  active: string
  /** "Read", "Watched", "Played". */
  done: string
  /** Lower case, for mid-sentence: "read on 4 March". */
  log: string
}

/** Where a shelf's metadata is looked up. Matches `websearch::Source`. */
export type SearchSource =
  | 'web'
  | 'wikipedia'
  | 'openLibrary'
  | 'itunes'
  | 'tvmaze'
  | 'musicBrainz'
  | 'steam'
  | 'nominatim'
  | 'crossref'

/** A category of thing you keep track of. Data, not a variant. */
export interface Kind {
  id: KindId
  /** Stable machine name — `book`, `film` (shown as Movies). What lookups key on. */
  slug: string
  /** Plural: it names a shelf. */
  name: string
  /** Singular: the buttons say "Add a book". */
  singular: string
  icon: string
  /** `#rrggbb`; tints the shelf and every card on it. */
  color: string
  verbs: Verbs
  fields: FieldDef[]
  /**
   * A `SearchSource` slug. Anything unrecognised means a plain web search,
   * except `NO_SOURCE`, which means nothing on the shelf is ever looked up.
   */
  source: string
  /** "page", "episode", "hour". Empty means no notion of being part-way. */
  progressUnit: string
  sortOrder: number
  /** Seeded by the app rather than added by hand. */
  builtin: boolean
  visible: boolean
  /** Which of the app's shelf upgrades this shelf has seen. Passed back as is. */
  revision: number
  createdAt: string
  updatedAt: string
}

/** A shelf plus how much is on it. */
export interface KindInfo extends Kind {
  items: number
  /** Wishlist, active and paused together: everything still ahead of you. */
  open: number
}

export const ITEM_STATUSES = ['wishlist', 'active', 'paused', 'done', 'abandoned'] as const
export type ItemStatus = (typeof ITEM_STATUSES)[number]

/** Still something you intend to get to. `abandoned` is not. */
export function isAhead(status: ItemStatus): boolean {
  return status === 'wishlist' || status === 'active' || status === 'paused'
}

/** Somebody else's score, normalised to 0–100 so two sources can be compared. */
export interface ExternalRating {
  source: string
  score: number
  count?: number | null
  url: string
}

export interface Link {
  label: string
  url: string
}

/** How far through you are. `total` is absent when there is no finish line. */
export interface Progress {
  position: number
  total?: number | null
  unit: string
}

export interface Item {
  id: ItemId
  kindId: KindId
  title: string
  subtitle: string
  /** Author, director, artist, developer, chef. */
  creator: string
  year?: number | null
  status: ItemStatus
  /** Yours, 0–100. `stars()` in `lib/rating.ts` is the display conversion. */
  rating?: number | null
  external: ExternalRating[]
  /** A blob id. Covers are downloaded into the vault, never hot-linked. */
  cover?: BlobId | null
  /** Where the cover came from, kept so it can be fetched again. */
  coverUrl: string
  /** The blurb, in the source's words. A re-fetch replaces it. */
  summary: string
  /** Yours. Nothing a lookup does can touch this. */
  notes: string
  tags: string[]
  /** The shelf's extra fields, keyed by `FieldDef.key`. */
  facts: Record<string, string>
  links: Link[]
  /** The thing itself, when it is a file: the book's EPUB, the article's
   *  PDF. The first is the one the reader opens and the assistant reads. */
  files: FileId[]
  progress?: Progress | null
  favourite: boolean
  /** `YYYY-MM-DD`. Denormalised from the log for the card and the sort. */
  startedOn?: string | null
  finishedOn?: string | null
  /** Which source filled this in; empty for something typed by hand. */
  source: string
  /**
   * What this is *for*: a goal, or an area directly. Optional everywhere
   * and never required by capture. See `Purpose`.
   */
  purpose?: Purpose | null
  sortOrder: number
  createdAt: string
  updatedAt: string
}

/** What sort of thing happened, on a day. */
export const LOG_EVENTS = [
  'started',
  'progress',
  'finished',
  'revisited',
  'note',
  'stopped',
  /** A catch-up with somebody on the Contacts shelf. Not a completion. */
  'contact',
] as const
export type LogEvent = (typeof LOG_EVENTS)[number]

/** Both ways of getting to the end of something. */
export function isCompletion(event: LogEvent): boolean {
  return event === 'finished' || event === 'revisited'
}

/** One occasion on which you did something about an item. */
export interface LogEntry {
  id: LogId
  itemId: ItemId
  event: LogEvent
  /** `YYYY-MM-DD`, in `tz`. A day, because a day is what a person knows. */
  date: string
  tz: string
  note: string
  /** What you thought *at the time*, 0–100. */
  rating?: number | null
  position?: number | null
  minutes?: number | null
  /** On a shelf of people, how this catch-up happened. */
  via?: CatchUpVia | null
  /** What wrote this row, when the person did not type it. */
  source?: LogSource | null
  createdAt: string
  updatedAt: string
}

// ── Keeping in touch ─────────────────────────────────────────────────────
//
// Mirrors `jatayu_core::keepintouch`. A person is an item on the Contacts
// shelf and a catch-up is a row in its log. See docs/plans/keep-in-touch.md.

/** How a catch-up happened. `Via` on the Rust side; that name is the chat's here. */
export const VIAS = ['call', 'video', 'message', 'email', 'inPerson', 'other'] as const
export type CatchUpVia = (typeof VIAS)[number]

export type LogSource =
  | { type: 'entry'; id: EntryId }
  | { type: 'thread'; id: ThreadId }
  | { type: 'event'; id: EventId }
  | { type: 'task'; id: TaskId }

export interface Circle {
  name: string
  everyDays: number
}

export interface KeepInTouchSettings {
  enabled: boolean
  readJournal: boolean
  circles: Circle[]
  perWeek: number
  leadDays: number
}

/** What the last pass did. */
export interface PassReport {
  entriesRead: number
  logged: number
  asked: number
  suggested: number
  occasions: number
  journalProblem?: string | null
}

export interface KeepInTouchStatus {
  settings: KeepInTouchSettings
  lastRun: string | null
  lastReport: PassReport | null
}

/** Somebody with a frequency, and where they stand against it. */
export interface PersonDue {
  itemId: ItemId
  name: string
  circle: string
  everyDays: number
  lastContact?: string | null
  lastVia?: CatchUpVia | null
  lastNote: string
  /** What wrote the last catch-up. */
  lastSource?: LogSource | null
  daysSince: number
  /** Days past due. Negative while there is still time. */
  daysOver: number
}

export type ItemSort =
  | 'addedDesc'
  | 'addedAsc'
  | 'updatedDesc'
  | 'titleAsc'
  | 'ratingDesc'
  | 'finishedDesc'
  | 'yearAsc'
  | 'yearDesc'
  | 'manual'

export interface ItemQuery {
  kindId?: KindId | null
  /** Empty means any status. */
  statuses?: ItemStatus[]
  tags?: string[]
  text?: string
  favourite?: boolean | null
  /** 0–100. An unrated item never passes a lower bound. */
  ratingAtLeast?: number | null
  finishedFrom?: string | null
  finishedTo?: string | null
  sort?: ItemSort
  offset?: number
  limit?: number | null
}

export interface LogQuery {
  itemId?: ItemId | null
  from?: string | null
  to?: string | null
  /** Empty means any event. */
  events?: LogEvent[]
  limit?: number | null
}

/** What is on one shelf. Counted by the backend over the whole vault. */
export interface KindCount {
  kindId: KindId
  items: number
  open: number
  active: number
}

export interface LibraryStats {
  kinds: number
  items: number
  wishlist: number
  active: number
  done: number
  /** Log rows meaning "got to the end of it" dated in the current year. */
  finishedThisYear: number
  rated: number
  /** Mean of your ratings on the 0–100 scale; absent if you have rated none. */
  meanRating?: number | null
  byKind: KindCount[]
}

/** What `addItem` hands back: the item, and whether the web knew it. */
export interface AddedItem {
  item: Item
  lookedUp: boolean
}

// ── Clipping from the browser ────────────────────────────────────────────
// Mirrors `jatayu_service::domains::clip`. See docs/plans/browser-extension.md.

/** What `clip_link` answers. */
export interface ClippedLink {
  itemId: ItemId
  /** The address was already on the Articles shelf; nothing was added. */
  existed: boolean
}

/** What `clip_page` answers. */
export interface ClippedPage {
  noteId: NoteId
  title: string
}

/** The web page a question in the browser's side panel is about. Mirrors
 *  `jatayu_service::agent::PageContext`. */
export interface PageContext {
  url: string
  title: string
  text: string
  selection: string
}

// ── Web search ───────────────────────────────────────────────────────────
//
// A facility rather than a feature of the library: `lib/websearch.ts` is the
// class any component can reach for. Mirrors `jatayu-core`'s `websearch`.

export interface SearchRequest {
  query: string
  source: SearchSource
  /** The `Kind.slug` this is for, when there is one. */
  hint: string
  limit: number
}

/** One answer, from any source, in one shape. Everything is optional. */
export interface SearchResult {
  title: string
  subtitle: string
  creator: string
  summary: string
  year?: number | null
  url: string
  imageUrl: string
  /** Their score, normalised to 0–100. */
  rating?: number | null
  ratingCount?: number | null
  /**
   * Whose score that is, when it is not the source that answered.
   *
   * Steam quotes Metacritic's number, and a score without the name of
   * whoever gave it is a score credited to the wrong people. Absent means
   * the obvious thing: the source that answered is the source of the score.
   */
  ratingSource?: string
  /** Where they published it, when that is not `url`. */
  ratingUrl?: string
  /** Already keyed to match the field keys the seeded shelves use. */
  facts: Record<string, string>
  source: string
}

/** A source, for the picker. */
export interface SourceInfo {
  id: SearchSource
  label: string
  hasImages: boolean
}

/**
 * One picture an image search found. Mirrors
 * `jatayu_core::websearch::images::ImageResult`.
 *
 * Addresses only: nothing here is fetched until it is shown through
 * `api.imagePreview` or chosen through `api.fetchImage`.
 */
export interface ImageResult {
  title: string
  /** The picture itself, full size -- what a cover is made from. */
  imageUrl: string
  /** A small copy for a grid, hosted by the search rather than the page. */
  thumbnailUrl: string
  /** The page the picture is on. */
  pageUrl: string
  width?: number | null
  height?: number | null
  /** The page's site, without its `www.`. */
  site: string
  /** Which search found it: `bing` or `commons`. */
  source: string
}

// ── Weather ──────────────────────────────────────────────────────────────
//
// Mirrors `jatayu_core::weather` and `jatayu_core::air_quality`. Read by
// both the `weather` command (the Overview's Weather widget) and, loosely --
// it is never typed on that side -- the assistant's own `get_weather` tool,
// which answers with the same JSON.

export interface WeatherUnitLabels {
  temperature: string
  wind: string
  precipitation: string
}

/** Conditions right now. Every number is `null` rather than missing when a
 *  station has stopped reporting it -- see `weather::Current`'s own doc. */
export interface WeatherCurrent {
  /** Local time, `2026-10-04T10:15`. */
  time: string
  temperature: number | null
  feelsLike: number | null
  /** Percent. */
  humidity: number | null
  precipitation: number | null
  windSpeed: number | null
  /** Degrees, 0 to 360: the direction the wind is blowing *from*. */
  windDirection: number | null
  windDirectionCompass: string | null
  windGusts: number | null
  condition: string
}

/** One day of the forecast. */
export interface WeatherDay {
  /** `2026-10-04`. */
  date: string
  condition: string
  high: number | null
  low: number | null
  /** Percent: the day's highest hourly chance. */
  precipitationChance: number | null
  /** The day's total. */
  precipitation: number | null
  windMax: number | null
  windGustsMax: number | null
  windDirectionDominant: number | null
  windDirectionDominantCompass: string | null
  sunrise: string | null
  sunset: string | null
}

export type AqiScale = 'us' | 'european'

/** Air quality right now. Best-effort throughout -- see
 *  `AirQualityReport`'s own doc on why a whole report can be absent. */
export interface AirQualityCurrent {
  time: string
  usAqi: number | null
  europeanAqi: number | null
  /** Which of the two numbers above `aqi` repeats, and `category` is in
   *  words for -- see `AqiScale::customary_in`. */
  scale: AqiScale
  aqi: number | null
  /** "Good", "Moderate", "Unhealthy for sensitive groups", … */
  category: string | null
  pm25: number | null
  pm10: number | null
  ozone: number | null
  nitrogenDioxide: number | null
}

/** One day's worst hourly reading, in `AirQualityCurrent.scale`'s units. */
export interface AirQualityDay {
  date: string
  maxAqi: number | null
}

/**
 * What's in the air beside the weather -- `WeatherReport.airQuality` is
 * `null` when this second, smaller request failed on its own; the rest of
 * the forecast is still returned. See `jatayu_core::air_quality`'s "A
 * third request, allowed to fail on its own".
 */
export interface AirQualityReport {
  current: AirQualityCurrent | null
  /** Today first, aligned by date with `WeatherReport.days`. Can be shorter
   *  than that list, or empty. */
  daily: AirQualityDay[]
}

/** What the `weather` command, and the assistant's `get_weather` tool,
 *  answer with. */
export interface WeatherReport {
  /** "Lisbon, Portugal". */
  place: string
  latitude: number
  longitude: number
  /** The place's own zone, which every time above is in. */
  timezone: string
  units: WeatherUnitLabels
  /** `null` only if the forecast came back without it. */
  current: WeatherCurrent | null
  /** Today first. */
  days: WeatherDay[]
  airQuality: AirQualityReport | null
}

// ── The models ───────────────────────────────────────────────────────────
//
// Mirrors `jatayu_core::llm`. Application settings rather than the
// assistant's: three sizes of work, each with its own endpoint and model.
// Note what is *not* here: an API key. Keys are stored per endpoint and there
// is no command that reads one back; `ModelSettingsView.keyed` says which
// endpoints have one.

/** Which family of API the model is spoken to over. */
export type Provider = 'openAi'

/** Where a model is. A key is found by this half. */
export interface LLMProviderConfig {
  provider: Provider
  /** Overrides the provider default. What points this at a local model. */
  baseUrl: string | null
}

/** Which model to ask, and how to ask it. Carries nothing about where it is. */
export interface LLMModelConfig {
  /** As the endpoint spells it: `gpt-5.1`, `qwen3:32b`. */
  model: string
  temperature: number | null
  maxTokens: number | null
  /** Sent as `reasoning_effort`. `null` sends nothing: the endpoint's default. */
  reasoningEffort: ReasoningEffort | null
}

/** How hard a reasoning model thinks -- `jatayu_core::llm::ReasoningEffort`. */
export type ReasoningEffort = 'none' | 'minimal' | 'low' | 'medium' | 'high' | 'xhigh' | 'max'

/** Which of the three models. */
export type ModelTier = 'large' | 'medium' | 'small'

/** One of the seven cards in Settings → Models: a tier, the decision model,
 *  the speech model, the voice, or the image model. */
export type ModelSlot = ModelTier | 'decision' | 'speech' | 'voice' | 'image'

/**
 * How a decision model is reached -- `jatayu_core::llm::DecisionApi`.
 * `typeSafe` is TypeSafe's System One (Jev, directly or through OpenRouter);
 * `openAi` is OpenAI's Decisions API; `local` runs one of the
 * `LocalDecisionModel`s on this computer, sent nothing at all.
 */
/**
 * How a decision model is reached -- `DecisionApi` in `llm.rs`. `google` is the
 * Gemini Decisions API (its `url` is the Gemini API base); `llm` is any
 * OpenAI-compatible language model answering instead (its `url` is a chat base
 * URL, OpenAI's when null, and shares that address's key).
 */
export type DecisionApi = 'typeSafe' | 'openAi' | 'google' | 'llm' | 'local'

/** The decision models that run on this computer -- `LocalDecisionModel::id`. */
export type LocalDecisionModel = 'd3Lite' | 'd3Nano' | 'd3Mini'

/**
 * A decision model: it answers a question with one of a fixed set of options
 * rather than writing. What sorts mail into the Mail sorting categories.
 */
export interface DecisionConfig {
  api: DecisionApi
  /** The full URL requests are posted to. `null`: the API's own maker's.
   *  Always `null` for a model on this computer. */
  url: string | null
  /** The model there -- for `local`, a `LocalDecisionModel`. */
  model: string
}

/** How long a decision model on this computer takes over one message. */
export interface DecisionBenchmark {
  /** How long loading it took, when it was not already in memory. */
  loadMs: number | null
  msPerMessage: number
  /** The graphics card it ran on, by name -- `null` on the processor. */
  gpu: string | null
}

/** One model: where it is, and which to ask there. Flat on the wire. */
export interface LLMConfig extends LLMProviderConfig, LLMModelConfig {}

/** Every model this vault asks for. */
export interface ModelSettings {
  /** Deep research. `null` means research runs on `medium`. */
  large: LLMConfig | null
  /** The assistant: conversations, routines, dreams, meeting notes. */
  medium: LLMConfig
  /**
   * The quick asks, mail sorting, reply suggestions. `null` means those are
   * not done -- deliberately *not* a fallback to `medium`: these run per
   * keystroke-ish interaction, and a blank card that silently billed at the
   * assistant's rates would be a bill nobody could account for.
   */
  small: LLMConfig | null
  /** Sorts mail into the Mail sorting categories, in place of `small`. */
  decision: DecisionConfig | null
  /**
   * Turns speech into text -- meeting notes' calls today, anything that
   * listens later. Absent or `null`: nothing that listens can be switched on.
   * Left out of the record when unset; see `jatayu_core::speech`.
   */
  speech?: SpeechConfig | null
  /**
   * The assistant's voice, for talking to it out loud. Absent or `null`:
   * it cannot talk back. Left out of the record when unset.
   */
  voice?: VoiceConfig | null
  /**
   * Makes a picture. Absent or `null`: nothing can. Left out of the record
   * when unset. See `jatayu_core::imagegen`.
   */
  image?: ImageConfig | null
}

/** What every models command answers. */
export interface ModelSettingsView {
  settings: ModelSettings
  /** The endpoints, of those `settings` names, that have a key stored --
   *  the speech model's among them. */
  keyed: string[]
  /**
   * What an account's mail acknowledgement must say for its mail to reach
   * these models -- every configured endpoint mail may go to. Stored by a
   * tick as-is. A decision model on this computer is not one, and the speech
   * model never is: it carries no mail.
   */
  acknowledgement: string
  /** Whether this copy of Jatayu can run a decision model itself. */
  localDecisions: boolean
  /** Whether this copy can run a speech recogniser itself. */
  localSpeech: boolean
  /** Whether this copy can speak with a voice of its own. */
  localVoice: boolean
}

// ── Backups ──────────────────────────────────────────────────────────────
//
// Mirrors `jatayu_core::backup` and `jatayu_service::domains::backup`.
// A destination holds a repository: every file cut into sealed chunks, and
// one sealed, date-stamped manifest per copy. Copies share the chunks that
// did not change, so keeping seven costs about one vault plus a week.

/** Hours between backups that Settings offers. */
export const BACKUP_FREQUENCIES = [1, 6, 24, 168] as const

/** Where an S3 destination's credentials come from. */
export type S3Credentials =
  /** `AWS_*` variables, `~/.aws` profiles, or what the AWS CLI exports. */
  | 'thisComputer'
  /** An access key pasted into Settings, sealed in the vault. */
  | 'stored'

/** Where backups go. */
export type Destination =
  | { type: 'folder'; path: string }
  | {
      type: 's3'
      bucket: string
      /** Folder inside the bucket, no leading or trailing slash. */
      prefix: string
      region?: string | null
      /** Base URL of an S3-compatible service (R2, B2, MinIO…); null for Amazon. */
      endpoint?: string | null
      /** `~/.aws` profile; null for `AWS_PROFILE`, then `default`. */
      profile?: string | null
      credentials: S3Credentials
    }
  | {
      type: 'gcs'
      bucket: string
      prefix: string
      /** A key file to use instead of the application default credentials. */
      credentialsFile?: string | null
    }

export interface BackupSettings {
  enabled: boolean
  destination: Destination | null
  /** One of `BACKUP_FREQUENCIES`. */
  everyHours: number
  /** Copies kept, 1–100. */
  keep: number
  /** Also copy this computer's own settings folder. */
  includeConfig: boolean
}

/** What one backup did. */
export interface BackupReport {
  snapshot: string
  files: number
  bytes: number
  uploadedBytes: number
  uploadedChunks: number
  removedSnapshots: number
  removedChunks: number
  seconds: number
  /** Files that went away between being listed and being read. */
  skipped: string[]
  /** The files folder was set up but not there (a locked volume, a drive
   *  not mounted), so this copy carries the last one's copy of it forward. */
  filesFolderUnavailable?: boolean
}

export interface BackupStatus {
  /** The destination this is about, as `label` names it. */
  destination: string | null
  lastAttempt: string | null
  lastSuccess: string | null
  lastError: string | null
  failingSince: string | null
  lastReport: BackupReport | null
  /** When somebody last pressed Stop; the schedule then waits an interval. */
  stoppedAt?: string | null
  /** Every destination a backup has been made to, by `label`. */
  used?: string[]
}

export type BackupPhase = 'preparing' | 'listing' | 'copying' | 'pruning'

/** A backup in progress. */
export interface BackupProgress {
  phase: BackupPhase
  /** Started from the button rather than by the clock. */
  manual: boolean
  filesDone: number
  filesTotal: number
  bytesDone: number
  bytesTotal: number
  uploadedBytes: number
  uploadedChunks: number
  started: string
}

/** What every backup command answers with. */
export interface BackupView {
  settings: BackupSettings
  status: BackupStatus
  running: BackupProgress | null
  nextDue: string | null
  /** An S3 access key is stored. */
  hasKeys: boolean
  /** False for a vault whose database is on a server. */
  supported: boolean
  /** False: backups are no more private than the vault. */
  encrypted: boolean
  /** The folder "this computer's settings" means. */
  configDir: string
}

/** One copy kept at the destination. */
export interface SnapshotInfo {
  name: string
  created: string
}

/** What trying a destination came to. */
export interface DestinationCheck {
  ok: boolean
  message: string
}

// ── The assistant ────────────────────────────────────────────────────────
//
// Mirrors `jatayu_core::agent`. Which model it runs on is the models'
// business, above.

/**
 * Which quick asks may run, as the difference from the defaults.
 *
 * Stored this way rather than as a list of what is on so that an ask added in
 * a later build arrives at its own default, instead of arriving switched off
 * because a settings record written last year did not mention it.
 */
export interface QuickPolicy {
  allowed?: string[]
  denied?: string[]
}

/**
 * What young Jatayu, the bird beside the assistant, looks like: one word from
 * the list in `companion.ts`. One this build does not know, or one left out,
 * is drawn as the default. Mirrors `jatayu_core::agent::Companion`.
 */
export interface Companion {
  plumage?: string
}

/**
 * How every voice says one word or name -- in a conversation, mail read aloud
 * and Listen. Mirrors `jatayu_core::speech::Pronunciation`.
 */
export interface Pronunciation {
  /** The word as written: found whole, whatever its case. */
  word: string
  /**
   * How it sounds, in plain letters: syllables split by hyphens, the stressed
   * one in capitals ("shiv-AWN").
   */
  say: string
}

export interface AgentSettings {
  /** Off until somebody turns it on, and off in a new vault. */
  enabled: boolean
  /**
   * What to call it. Empty means unnamed, and an unnamed assistant is "the
   * assistant" in the rail's header and in its own system prompt.
   */
  name: string
  /**
   * The bird in the header, or `null` for none. A record from before there
   * was one arrives as `{}`, the default bird. Optional only because a
   * backend older than the field leaves it out, which reads the same way.
   */
  companion?: Companion | null
  /** Which quick asks are allowed, by name. */
  quickAsks: QuickPolicy
  /** The person's own standing instructions. */
  instructions: string
  /** Whether a destructive tool call stops and asks first. */
  confirmDestructive: boolean
  /**
   * Whether a search or a page open that could carry something out stops and
   * asks first. On unless turned off. Optional only because a backend older
   * than the field leaves it out, which reads as on — those turns asked.
   * A routine or a background job still stops either way.
   */
  confirmWeb?: boolean
  /**
   * Websites the assistant may open without asking -- hosts such as
   * `wikipedia.org`, each covering the names under it. Changed only with
   * `trustSite` / `untrustSite`: `saveAgentSettings` keeps whatever is stored.
   * Absent when empty.
   */
  safeSites?: string[]
  /**
   * How the voices say words they would otherwise say wrong. Changed only
   * with `setPronunciation` / `removePronunciation` (and by the assistant's
   * `remember_pronunciation`): `saveAgentSettings` keeps whatever is stored.
   * Absent when empty.
   */
  pronunciations?: Pronunciation[]
  /** Model turns one request may take before the loop gives up. */
  maxSteps: number
  /** Whether the assistant may write memories. */
  remember: boolean
  /**
   * The person's own IANA time zone. `null` means this machine's.
   *
   * Here rather than read from the host because the host may not be where the
   * person is: a vault served from a machine under a desk has that machine's
   * clock, and a routine set for seven in the morning has to mean seven where
   * the person is.
   */
  timezone?: string | null
  /**
   * Whether the assistant may search the web.
   *
   * Off until somebody says otherwise. It is the one thing it does that leaves
   * this computer for somewhere the person did not choose: everything else
   * happens between here and the model endpoint they configured.
   */
  web: boolean
  /**
   * Whether the assistant may drive a browser: a private, throwaway copy of
   * the Chrome or Chromium on this computer, to click and fill in forms. Only
   * with `web` on, and off until turned on. Typing into a page always asks.
   * Optional because a backend older than the field leaves it out.
   */
  browser?: boolean
  /**
   * Whether the assistant dreams: reads the day overnight, revises what it
   * has noticed about the person, and leaves proposals. Off by default,
   * because it reads the journal. Turning it on creates the three dream
   * routines; turning it off disables them.
   */
  dreaming?: boolean
  /** The global switch over every journal's `assistantLearns`. Default on;
   *  off means no journal is read while dreaming, whatever each one says. */
  learnFromJournals?: boolean
  /** Which kinds of record the assistant may propose. */
  proposals?: ProposalPolicy
  /** Filing new tasks, projects and goals. Absent while it is the default: all on. */
  filing?: FilingSettings
  /**
   * Whether a scheduled routine, finding nobody there to confirm a delete or
   * a send, leaves a proposal instead of giving up on the spot. Off by
   * default -- a routine that leaves deletions waiting is a different
   * promise from one that refuses them.
   */
  parkUnattended?: boolean
  /** Where reminders go. Absent is the default: yours on the desktop, the assistant's in the chat. */
  reminders?: ReminderSettings
  /**
   * The person's night. Updates from background work are not spoken in a voice
   * session in it (they still go to the chat and the thread); the assistant
   * never calls in it, and sends nothing of its own unless they have been up in
   * the last twenty minutes. Absent is off -- and off, the assistant still
   * treats 22:00 to 07:00 as their night when it would reach them.
   */
  quietHours?: QuietHours
  /**
   * Whether the assistant may act on this computer when somebody is at it:
   * open links, apps and files, search a website in the browser, control
   * what is playing and the volume, switch Do Not Disturb, dark mode and
   * Night Light, lock the screen, copy, and set timers. Never from a chat, a
   * routine or a job. Absent is on.
   */
  desktop?: boolean
  /**
   * Websites somebody added to search by name, besides the built-in ones
   * (Google, Amazon, YouTube...). One with a built-in site's name replaces
   * it. Absent is none.
   */
  searchSites?: SearchSite[]
  /**
   * Whether the assistant may reach them on its own while it is proactive
   * (dreaming on): a card on the desktop, the phone, a word in a voice session,
   * a call. Off, it still plans and decides, and keeps what it would have sent
   * as held. Absent is off.
   */
  reachOut?: boolean
  /** Whether it may call their phone, never in their night. Absent is off. */
  calls?: boolean
  /** How hard it pushes. Absent is steady. */
  push?: Push
  /** The most times a day it reaches them on its own, besides the day's two conversations. Absent is 8. */
  maxContacts?: number
  /** The most times a day it stops to think a change in the day through (the nightly dream not counted). Absent is 3. */
  maxDeep?: number
  /** The most quick looks a day. Absent is 48. */
  maxChecks?: number
  /** Feedback: how often it may come and where it may look. Absent is the defaults. */
  growth?: GrowthSettings
}

/** A website searched by putting the words into its address, where `{query}` is. */
export interface SearchSite {
  /** What somebody calls it: "Amazon", "the wiki". */
  name: string
  /** The results page's address, with `{query}` where the words go. */
  url: string
}

/** The hours in which updates are not spoken: local times as `HH:MM`, wrapping midnight. */
export interface QuietHours {
  enabled: boolean
  start: string
  end: string
}

// ── What is on screen, for the assistant ─────────────────────────────────
//
// `agent::onscreen` in the core. References, not prose: the service looks
// each one up and describes it through the same mail gate the assistant's
// tools use -- see that module's docs, and `lib/onscreen.ts` for the
// interface's half.

/** Which app is open -- every `Section`, plus Settings standing in for one. */
export const ON_SCREEN_APPS = [
  'overview',
  'notes',
  'todo',
  'calendar',
  'library',
  'mail',
  'feed',
  'money',
  'screentime',
  'files',
  'health',
  'assistant',
  'journal',
  'settings',
] as const
export type OnScreenApp = (typeof ON_SCREEN_APPS)[number]

/** Every kind of record the interface can say is on screen. `shelf` is the
 *  library's `Kind`; `message` is a piece of mail, not a chat message. */
export const SHOWN_KINDS = [
  'journal',
  'entry',
  'note',
  'project',
  'task',
  'block',
  'area',
  'goal',
  'calendar',
  'event',
  'shelf',
  'item',
  'tracker',
  'account',
  'mailbox',
  'thread',
  'message',
  'draft',
  'newsSource',
  'story',
  'bankAccount',
  'txn',
  'file',
  'album',
  'medication',
  'condition',
  'healthDocument',
  'labResult',
  'workout',
  'meal',
] as const
export type ShownKind = (typeof SHOWN_KINDS)[number]

/** One record on screen. */
export interface Shown {
  kind: ShownKind
  id: string
}

/** What `send_message` carries about the screen. */
export interface OnScreen {
  app: OnScreenApp
  /** The interface's own words for where in the app -- never a record's
   *  name, which travels as a reference in `within` instead. */
  view?: string | null
  /** What narrows the list: the mailbox, the project, the shelf. */
  within?: Shown[]
  /** What is open, most specific first. */
  open?: Shown[]
  /** What they typed into the search bar. */
  query?: string | null
  /** The document open in the reader, and where in it they are. */
  reader?: ReaderAt | null
  /** What the player or Listen has loaded, and where in it. */
  playing?: PlayingAt | null
}

/** What is being heard or watched, by reference and position only. */
export interface PlayingAt {
  what: ContentRef
  /** The player's position; absent for an article read aloud. */
  positionMs?: number | null
  durationMs?: number | null
  paused: boolean
}

/** Where in a document somebody is reading -- by file, page and block, never
 *  by a heading's or a passage's words. See `onscreen.rs`' `ReaderAt`. */
export interface ReaderAt {
  file: FileId
  /** The page at the top of the reader, from 1. */
  page: number
  /** The last page at least partly in view, when it is not `page`. */
  lastPage?: number | null
  /** The first block in view (anything but a PDF). */
  block?: number | null
  selection?: ReaderSelection | null
}

/** A selection in the reader: by blocks where the reader knows them; in a
 *  PDF, the page and at most `MAX_SELECTION_QUOTE` of the selected words,
 *  which the service finds in its own copy of the page. */
export interface ReaderSelection {
  page: number
  from?: number | null
  to?: number | null
  quote?: string | null
}

/** The most of a PDF selection's words the reader sends. */
export const MAX_SELECTION_QUOTE = 400

// ── The quick model ──────────────────────────────────────────────────────
//
// The answers the small, fast model gives. Every one of them is a *proposal*
// drawn beside a field somebody already filled in or a record already saved —
// none of these types is ever written straight to the vault, and the core has
// already clamped each one by the time it gets here.

/** One switch in the settings pane's list of quick asks. */
export interface QuickAskRow {
  name: string
  label: string
  /** What this ask sends. The sentence somebody reads to decide. */
  blurb: string
  /** Which app it belongs to, for grouping. */
  app: string
  on: boolean
  defaultOn: boolean
}

/** Fields pulled out of a page: what a shelf wants to know about a thing. */
export interface QuickFields {
  creator: string
  year: number | null
  summary: string
  /** Only keys this kind declared; anything else was dropped in the core. */
  facts: Record<string, string>
}

export interface QuickKindFieldDraft {
  key: string
  label: string
}

/** A proposed shelf: what "Wines" looks like before anybody edits it. */
export interface QuickKindDraft {
  icon: string
  color: string
  wishlistVerb: string
  activeVerb: string
  doneVerb: string
  itemNoun: string
  fields: QuickKindFieldDraft[]
  source: string
}

/** Tags and a purpose, with the purpose already resolved to an id. */
export interface QuickLabels {
  tags: string[]
  purpose: Purpose | null
}

/** A task the model proposes: from a sentence, from a note, or as one step. */
export interface QuickTaskDraft {
  title: string
  dueDate: string | null
  dueTime: string | null
  priority: Priority | null
  estimateMinutes: number | null
  tags: string[]
}

/** Something with a time on it, read out of a sentence. */
export interface QuickEventDraft {
  title: string
  date: string | null
  start: string | null
  end: string | null
  location: string
  /** "every Tuesday", "daily": how it repeats, when the sentence said. */
  recurrence?: Recurrence | null
}

/** A number found in a sentence, against a tracker that may not exist yet. */
export interface QuickReading {
  /** `null` when it is proposing a tracker that does not exist yet. */
  trackerId: TrackerId | null
  name: string
  value: number
  at: string | null
  /** What the chip says, so it can be accepted without reasoning about units. */
  label: string
}

/** A proposed tracker, for the one made by the act of recording. */
export interface QuickTrackerDraft {
  name: string
  kind: TrackerKind
  unit: string
  scaleMax: number | null
  icon: string
  color: string
}

/** Somebody else's column names, mapped onto ours. Ours is the key. */
export interface QuickMapping {
  columns: Record<string, string>
}

/** One record a newly written goal might already cover. */
export interface QuickBackfillPick {
  taskId: TaskId
  title: string
}

/**
 * Who said a turn in a conversation.
 *
 * Named for the message rather than for the word "role" on its own, because
 * this application once had a `Role` that meant something quite different --
 * a part of your life, in `purpose`, an `Area` now. Two unrelated ideas
 * sharing a name in a file this widely imported is a bug waiting for
 * somebody in a hurry.
 */
export type MessageRole = 'user' | 'assistant' | 'tool' | 'system'

export interface ToolCall {
  id: string
  name: string
  arguments: unknown
}

/** Where a mail tool's own result named the thread it touched -- carried on
 *  the tool message that answers it, and on the live `toolFinished` event
 *  before that message is even saved, so the transcript can draw a link
 *  straight into Mail ("Archived: Plans for Saturday →") without parsing
 *  `content`, which is prose for a person, not data for a client. */
export interface MailLink {
  threadId: ThreadId
  subject: string
}

export interface AgentMessage {
  id: MessageId
  conversationId: ConversationId
  role: MessageRole
  content: string
  toolCalls: ToolCall[]
  toolCallId: string | null
  /** Set on a tool turn whose tool failed, so it can be drawn as one
   *  without the interface parsing its prose. */
  failed: boolean
  /** See [[MailLink]]. `null` for every message but a successful mail
   *  write's own tool result. */
  mailLink?: MailLink | null
  /** Pictures the person sent with this message -- only ever on a `user`
   *  turn, each already made the size a model is shown. Absent when there
   *  are none: the Rust side leaves an empty list off the wire. */
  attachments?: Attachment[]
  /** Files in the files catalog this message carries: what somebody handed
   *  the assistant. A picture among them also has a small copy in
   *  `attachments`, which is what a model is shown. */
  files?: FileId[]
  /** The toolkits a routed assistant turn was offered beyond what it
   *  called, by name -- kept so later turns offer the same tools. Absent
   *  when none; the interface does not read it. */
  kits?: string[]
  /** Said aloud in a voice session rather than typed. Absent is typed. */
  spoken?: boolean
  createdAt: string
}

export interface Conversation {
  id: ConversationId
  title: string
  createdAt: string
  updatedAt: string
  /** The background job this thread is the transcript of, if it is one. */
  jobId?: JobId | null
  /** The chat this thread arrived through, when somebody started it from
   *  another device rather than in the rail. Absent for every other
   *  conversation -- the Rust side leaves it off the wire entirely. */
  via?: Via | null
  /** Started from the browser extension's side panel; a browser's narrow
   *  token may continue only such a thread. */
  fromBrowser?: boolean
}

/** A thread in the history list, with how long it is. */
export interface ConversationSummary extends Conversation {
  messages: number
}

// ── Chat links ───────────────────────────────────────────────────────────
//
// The assistant, reached from a chat app on another device -- see
// `docs/plans/chat.md` and `jatayu_core::chat`. A link is one bot account
// on one chat service, and the one person it answers.

/** The chat a conversation arrived through. */
export interface Via {
  link: ChatLinkId
  /** The service's name as a person would say it ("Matrix"), copied onto the
   *  conversation so the label outlives the link. */
  service: string
  /** The chat on that service: a Matrix room id. */
  chat: string
}

/** One bot account on one chat service, and the one person it answers. */
export interface ChatLink {
  id: ChatLinkId
  /** Off stops the bot without forgetting how it signs in. */
  enabled: boolean
  service: ChatService
  /** Quiet this many minutes and the next message starts a fresh
   *  conversation. Zero means never. */
  freshAfterMinutes: number
  createdAt: string
  updatedAt: string
}

/** Which service a link is on, tagged by `kind` -- Matrix is the only one so
 *  far, and its fields sit beside the tag rather than under it. */
export type ChatService = { kind: 'matrix' } & MatrixLink

/** A bot account on a Matrix homeserver. */
export interface MatrixLink {
  /** Where the homeserver's client API answers, used exactly as given. */
  homeserver: string
  /** The bot's own account: `@jatayu:example.org`. */
  userId: string
  /** The one person it answers. Anybody else's messages and invitations are
   *  ignored, whatever room they arrive in. */
  owner: string
  /** The owner's devices the bot believes, by device id, chosen in Settings
   *  on this computer. A message from any other device of the owner's is
   *  ignored; reactions are still taken as answers. */
  trustedDevices: string[]
}

export const CHAT_STATES = ['off', 'connecting', 'online', 'needsSignIn', 'failing'] as const
/**
 * Where a link stands, in a word. `needsSignIn` is the sign-in missing or
 * refused -- nothing else will happen until a password is given; `failing`
 * is something going wrong that is being retried.
 */
export type ChatState = (typeof CHAT_STATES)[number]

/** Where a link stands, for the settings pane. */
export interface ChatStatus {
  state: ChatState
  /** One sentence somebody can act on. May be empty. */
  detail: string
  since: string
}

/** What `chat_links` answers for each link: the record, where it stands, and
 *  what it holds. The password and the session themselves never leave the
 *  vault -- the interface is told only whether each is there. */
export interface ChatLinkView {
  link: ChatLink
  status: ChatStatus
  /** The bot has a session, so it needs no password to start. */
  signedIn: boolean
  /** A password is stored, waiting to be used to sign in. */
  hasPassword: boolean
  /** Whether the bot has verified its owner's encryption keys. `null` when it
   *  cannot say: it is not running, or has not seen the owner's keys yet. */
  ownerVerified: boolean | null
  /** The verification the bot is in, or the last one this run. */
  verification: ChatVerification | null
  /** The owner's device that last wrote to the bot without being trusted,
   *  and was ignored. `null` when none has. */
  untrustedDevice: ChatUntrustedDevice | null
}

/** One of the owner's Matrix devices, as Settings → Chat lists it. */
export interface ChatDevice {
  deviceId: string
  /** The name its owner gave it ("Element on iPhone"), if any. */
  displayName: string | null
  /** Whether the owner's account has signed it. Shown, not decisive: only
   *  the trusted list decides. */
  crossSigned: boolean
  /** On the trusted list. */
  trusted: boolean
}

/** An owner's device that wrote to the bot while not trusted. */
export interface ChatUntrustedDevice {
  deviceId: string
  displayName: string | null
  /** When it last tried. */
  at: string
}

export const VERIFICATION_STAGES = [
  'requested',
  'comparing',
  'confirmed',
  'done',
  'cancelled',
] as const
/**
 * How far the owner verifying the bot has got. `comparing` is the one that
 * wants an answer here: the emoji are ready, and the bot -- which has no
 * screen -- shows its half in Settings → Chat.
 */
export type VerificationStage = (typeof VERIFICATION_STAGES)[number]

/** What the person says about the emoji. */
export type VerificationAnswer = 'match' | 'mismatch' | 'cancel'

/** One of the seven pictures a verification compares. */
export interface VerificationEmoji {
  symbol: string
  /** Its name in the specification, which chat clients show under it. */
  name: string
}

/** One interactive verification between a link's bot and its owner. */
export interface ChatVerification {
  /** The service's id for it, which an answer names. */
  flow: string
  stage: VerificationStage
  /** Asked from Settings rather than from the owner's chat app. */
  weStarted: boolean
  /** The owner's device on the other end, by name or id. */
  device: string | null
  /** Seven while comparing, otherwise empty. */
  emoji: VerificationEmoji[]
  decimals: [number, number, number] | null
  /** Where it stands, as a sentence: why it was cancelled, mostly. */
  detail: string
  since: string
}

export interface Memory {
  id: MemoryId
  text: string
  sourceId: ConversationId | null
  /** Written or edited by hand, so the assistant's own trimming leaves it. */
  pinned: boolean
  /** Who stands behind it. Absent means `'told'`. */
  origin?: MemoryOrigin
  /** `YYYY-MM-DD`. The last day the data supported an inferred memory. */
  lastSupported?: string | null
  /** What sort of thing this is. Absent means `'fact'`. */
  kind?: MemoryKind
  /** The topic it is filed under; absent is the inbox. */
  topicId?: MemoryTopicId | null
  /** What a worked-out memory rests on, one short line each. */
  evidence?: string[]
  /** For a worked-out one: what should happen if it is true. */
  prediction?: string | null
  /** How its prediction has held, oldest first. */
  tests?: PredictionTest[]
  /** The journal page it came from, when it came from one. */
  fromJournal?: JournalSource | null
  /** `YYYY-MM-DD`. When the assistant last said this one out loud. */
  raisedOn?: string | null
  createdAt: string
  updatedAt: string
}

/**
 * Layers of knowing somebody, from what was seen to what is judged. An
 * instruction is how they want the assistant to work; a pattern is what the
 * record shows repeating; a taste generalizes across them; a value is what
 * they said matters; a judgment is what the assistant thinks, with evidence,
 * and open to being struck out.
 */
export const MEMORY_KINDS = [
  'fact',
  'instruction',
  'pattern',
  'taste',
  'value',
  'judgment',
] as const
export type MemoryKind = (typeof MEMORY_KINDS)[number]

export interface PredictionTest {
  /** `YYYY-MM-DD`. */
  on: string
  held: boolean
  note: string
}

export interface JournalSource {
  journalId: JournalId
  /** `YYYY-MM-DD`. */
  day: string
}

/** One topic of memory: "Films" under "Tastes". Its summary is read into
 *  every prompt; what is filed under it is read when a conversation turns
 *  to it. */
export interface MemoryTopic {
  id: MemoryTopicId
  parentId?: MemoryTopicId | null
  name: string
  summary: string
  /** The owner wrote the summary: a dream files under it, never rewrites it. */
  pinned?: boolean
  sortOrder: number
  createdAt: string
  updatedAt: string
}

// What the assistant changed on its own, and can be undone for 30 days:
// `jatayu_core::agent::changes`.

export type ChangeArea = 'memory' | 'schedule' | 'goal'

/** Named so as not to clash with the `Change` an event carries. */
export interface AssistantChange {
  id: ChangeId
  at: string
  runId?: RoutineRunId | null
  /** The tool it made it with. */
  tool: string
  area: ChangeArea
  /** "Moved “Draft the Q1 plan” to Thursday". */
  summary: string
  why: string
  /** The records as they were; the interface only names them. */
  before?: ChangeBefore[]
  created?: ChangeRecord[]
  after?: ChangeStamp[]
  undoneAt?: string | null
}

export type ChangeRecordKind = 'memory' | 'memoryTopic' | 'task' | 'block' | 'note' | 'goal'

export type ChangeRecord = { kind: ChangeRecordKind; id: string }

export type ChangeBefore =
  | { kind: 'memory'; value: Memory }
  | { kind: 'memoryTopic'; value: MemoryTopic }
  | { kind: 'task'; value: Task }
  | { kind: 'block'; value: TimeBlock }
  | { kind: 'note'; value: Note }
  | { kind: 'goal'; value: Goal }

export interface ChangeStamp {
  record: ChangeRecord
  updatedAt?: string | null
}

export interface ChangeQuery {
  since?: string | null
  area?: ChangeArea | null
  runId?: RoutineRunId | null
  includeUndone?: boolean
  limit?: number
}

export const MEMORY_ORIGINS = ['told', 'inferred', 'confirmed', 'rejected'] as const
/**
 * Told and confirmed memories are standing instructions. Inferred ones were
 * noticed by a dream and may be wrong. Rejected ones are kept as "do not
 * assume" so a later dream cannot learn them again.
 */
export type MemoryOrigin = (typeof MEMORY_ORIGINS)[number]

/**
 * A process the assistant was given for a certain kind of request -- plan a
 * trip, run a weekly review. Modelled on Claude's Agent Skills:
 * `description` is what the system prompt's index carries for every enabled
 * skill, and `instructions` is read in full only once `read_skill` asks for
 * it by name, which is what lets a vault hold as many of these as somebody
 * writes without crowding the prompt.
 */
export interface Skill {
  id: SkillId
  name: string
  /** When to use it, in one or two sentences -- not what it does once loaded. */
  description: string
  /** The process itself. Never sent with the prompt; only read_skill sees it. */
  instructions: string
  /** Off skills are left out of the prompt's index and cannot be loaded. */
  enabled: boolean
  /** The ready-made skill this was added from, by slug; absent when written here or by the assistant. */
  fromLibrary?: string
  createdAt: string
  updatedAt: string
}

/**
 * A skill that ships with the app, as Settings -> Skills offers it. Adding
 * one copies it into an ordinary `Skill`, which is then the person's own.
 */
export interface LibrarySkillEntry {
  /** Stable name of the shipped skill, passed back to add it. */
  slug: string
  name: string
  description: string
  /** The shipped process, shown read-only as a preview. */
  instructions: string
  /** The person's skill that was added from this one, if any. */
  added: SkillId | null
  /** True when that skill's description and instructions still match the shipped text. */
  unchanged: boolean
  /** Not added, and one of the person's own skills already has this name. */
  nameTaken: boolean
}

// ── Proposals ────────────────────────────────────────────────────────────
//
// Work the assistant prepared and did not do. Mirrors
// `jatayu_core::proposal`. A proposal carries a whole record, never a tool
// call, so it reads the same after an upgrade. See docs/plans/dreaming.md.

export const PROPOSAL_KINDS = [
  'task',
  'block',
  'memory',
  'routine',
  'note',
  'mail',
  'skill',
  'log',
] as const
export type ProposalKind = (typeof PROPOSAL_KINDS)[number]

/** A catch-up the journal described, waiting to be told who with. */
export interface ProposedLog {
  log: LogEntry
  /** The card to make, when the name is nobody on the shelf yet. */
  newContact?: Item | null
  /** Who the name might mean, when it fits several. Accepting picks one. */
  candidates?: { itemId: ItemId; name: string }[]
  askedAs: string
}

export type ProposedRecord =
  | { kind: 'task'; value: Task }
  | { kind: 'block'; value: TimeBlock }
  | { kind: 'memory'; value: Memory }
  | { kind: 'routine'; value: Routine }
  | { kind: 'note'; value: Note }
  | { kind: 'skill'; value: Skill }
  | { kind: 'log'; value: ProposedLog }

export type ProposalPayload =
  /** Save a record that does not exist yet. */
  | { type: 'create'; record: ProposedRecord }
  /** Overwrite a record, only if it has not changed since `expectedUpdatedAt`. */
  | { type: 'replace'; record: ProposedRecord; expectedUpdatedAt: string }
  /** Remove a record. `id` is the record's own id. */
  | { type: 'delete'; kind: ProposalKind; id: string }
  /** Send a mail draft the assistant already wrote. */
  | { type: 'sendMail'; draftId: DraftId }

export const ABOUT_KINDS = [
  'task',
  'block',
  'event',
  'note',
  'entry',
  'thread',
  'memory',
  'routine',
  'goal',
  'item',
] as const
export type AboutKind = (typeof ABOUT_KINDS)[number]

export interface ProposalAbout {
  kind: AboutKind
  id: string
}

export type ProposalSource =
  | { type: 'run'; runId: RoutineRunId }
  | { type: 'conversation'; conversationId: ConversationId }
  /** Keeping in touch's nightly pass. */
  | { type: 'keepInTouch' }

/** Why somebody said no. Optional, and one tap. */
export type DeclineReason =
  | { type: 'notNow' }
  | { type: 'wrongTime' }
  | { type: 'neverThis' }
  | { type: 'other'; text: string }

export type ProposalOutcome =
  | { type: 'pending' }
  | { type: 'accepted'; at: string; savedAs: string; edited: boolean }
  | { type: 'declined'; at: string; reason?: DeclineReason | null }
  | { type: 'expired'; at: string }

export const PROPOSAL_STATES = ['pending', 'accepted', 'declined', 'expired'] as const
export type ProposalState = (typeof PROPOSAL_STATES)[number]

export interface Proposal {
  id: ProposalId
  kind: ProposalKind
  payload: ProposalPayload
  /** The sentence to draw on the row: "Create task: Book the dentist". */
  caption: string
  /** One line from the assistant: why this is here. */
  why: string
  about?: ProposalAbout | null
  madeBy?: ProposalSource | null
  /** `YYYY-MM-DD`: the day this is drawn on, for a task or a block. */
  targetDate?: string | null
  madeAt: string
  expiresAt: string
  outcome: ProposalOutcome
  seen: boolean
  updatedAt: string
}

export interface ProposalQuery {
  kinds?: ProposalKind[]
  states?: ProposalState[]
  /** `YYYY-MM-DD`, inclusive. Proposals with no day are excluded when set. */
  from?: string | null
  to?: string | null
  madeSince?: string | null
  aboutKind?: AboutKind | null
  aboutId?: string | null
  runId?: RoutineRunId | null
  unseen?: boolean | null
  limit?: number | null
}

/** Which kinds may be proposed. Everything but what is denied. */
export interface ProposalPolicy {
  denied?: ProposalKind[]
}

/**
 * Why a `confirmationRequired` event is asking: `'destructive'` removes
 * something with no undo, `'outward'` reaches somebody who is not the
 * vault's owner (sending mail), `'search'` is `web_search` asked about
 * after mail was read this turn, and `'fetch'` is `read_web_page` asked to
 * open an address nobody gave it -- not the person, not a search, not a page
 * it read -- which is the shape a model talked into sending something out
 * would take. `'type'` is the browser about to type into a page -- always
 * asked, with the text, the field and the site -- and `'click'` is a click
 * in the browser after mail was read this turn. `'routine'` is a routine
 * about to be saved with instructions naming an address nobody gave -- its
 * runs would open it unasked. `'rewrite'` is a money rule, or a change to
 * more than twenty transactions, after a stranger's words -- a transfer's
 * memo, a mail -- were read this turn. `'connection'` is a tool on a connected
 * MCP server (Slack, Linear, ...) that its policy says to ask about -- the
 * subject names the connection, the tool and the arguments in full. `'keep'`
 * is something that every later prompt, or a run nobody watches, would read
 * as the person's own wishes -- a memory, the profile, a skill, a routine, a
 * task for the assistant, an accepted proposal -- written after a stranger's
 * words were read this conversation: the subject's first line says what, and
 * the lines after it are the whole text that would be saved. `'desktop'` is
 * the talk key's assistant about to type into the window the person was
 * working in, in another application -- asked unless their own words asked
 * for it with nothing of a stranger's in the turn; the subject is the whole
 * text. `'copy'` is the assistant about to put text on the clipboard of the
 * computer the person is at, after a stranger's words were read this turn --
 * what is copied is pasted next, into a terminal as easily as a mail; the
 * subject is the whole text. `'relay'` is the person's words, read back
 * before they go to a helper (a coding agent) Jatayu follows, when it was not
 * sure they were theirs, heard right or making sense: the subject's first line
 * is `To <helper>: "<words>"`, and a second line, when there is one, says why.
 * See `agent::tools::mail`'s module docs in the
 * Rust core, `ConfirmGate` in the service, and the service's `browser`
 * module, for the whole of the reasoning behind each.
 */
export const CONFIRM_KINDS = [
  'destructive',
  'outward',
  'search',
  'fetch',
  'type',
  'click',
  'routine',
  'rewrite',
  'connection',
  'keep',
  'desktop',
  'copy',
  'relay',
] as const
export type ConfirmKind = (typeof CONFIRM_KINDS)[number]

/**
 * One thing that happened during a turn.
 *
 * Arrives over a channel as the turn runs rather than all at once at the end
 * -- see `send_message` in the Rust shell. `finished` and `failed` are the
 * two terminal ones, and exactly one of them always arrives.
 */
export type AgentEvent =
  | { type: 'started'; messageId: MessageId }
  | { type: 'delta'; text: string }
  /**
   * The model's last step came back broken -- a tool call cut off, a dropped
   * connection -- and is being asked for again. `text` is the reply as it
   * stood before that step, and replaces what the deltas have drawn.
   */
  | { type: 'retrying'; text: string }
  /**
   * A fragment of the model's own reasoning, when the provider streams any
   * -- most local models do, most hosted ones do not. Drawn folded, and not
   * kept: it is how the turn got to its answer, not part of the answer.
   */
  | { type: 'thinking'; text: string }
  /**
   * The model has begun writing a call to `name` and has not finished its
   * arguments yet. A long note can take many seconds to write, and without
   * this the panel would have nothing to say for all of them.
   */
  | { type: 'toolPreparing'; callId: string; name: string }
  | { type: 'toolStarted'; callId: string; name: string; arguments: unknown }
  | {
      type: 'toolFinished'
      callId: string
      name: string
      ok: boolean
      summary: string
      /** See [[MailLink]]. */
      mailLink?: MailLink | null
      /** The pictures a `generate_image` or `draw_illustration` made and
       *  kept in Files, drawn with the reply. Absent for every other tool. */
      files?: FileId[]
    }
  | {
      type: 'confirmationRequired'
      callId: string
      name: string
      subject: string
      arguments: unknown
      /** Why this is being asked -- see `ConfirmKind` below. */
      kind: ConfirmKind
      /**
       * Whether the card may offer "later" beside confirm and decline: the
       * tool has a proposal form to park into. `false` for `'search'`,
       * which has none. See `docs/plans/dreaming.md`'s Phase 5.
       */
      canPark: boolean
      /**
       * The website "Always allow" would add to the safe websites, set only
       * on a `'fetch'` whose address is not on one already. Answered with
       * `confirmToolCall(callId, true, false, true)`.
       */
      site?: string | null
    }
  | { type: 'finished'; messageId: MessageId }
  | { type: 'failed'; message: string }

// ── Taking your data out, and putting it back ─────────────────────────
//
// Mirrors `jatayu_transfer` and `domains::transfer`. An archive is a zip
// of Markdown, iCalendar and CSV -- there is no Jatayu format in it --
// and it crosses this boundary in chunks because a whole journal does not
// fit in one reply. See `lib/transfer.svelte.ts` for the two loops.

/** One app's contribution to an export, and how much of it there is. */
export interface PartInfo {
  id: string
  label: string
  /** One line, for somebody deciding whether to tick it. */
  summary: string
  /** Named the way its own community names it: "iCalendar (.ics)". */
  format: string
  records: number
  /** Does "include attachments" change anything here? */
  media: boolean
  /** Can it be read back? The assistant's transcripts cannot. */
  imports: boolean
}

/** What an archive says about itself, or what was found by looking. */
export interface ArchiveManifest {
  application: string
  formatVersion: number
  exportedAt: string | null
  vault: string
  media: boolean
  parts: ArchivePart[]
}

export interface ArchivePart {
  id: string
  label: string
  format: string
  records: number
  files: number
  bytes: number
  /** Whether this build can read this part back. */
  imports: boolean
}

/** An export that has been built and is waiting to be fetched. */
export interface ExportHandle {
  handle: string
  bytes: number
  name: string
  chunk: number
  manifest: ArchiveManifest
}

export interface ExportChunk {
  /** Base64. Empty when there is nothing left. */
  data: string
  offset: number
  done: boolean
}

export interface ImportUpload {
  handle: string
  chunk: number
}

export interface ImportProgress {
  bytes: number
  done: boolean
}

/** What one app's import did. */
export interface ImportReport {
  part: string
  added: number
  replaced: number
  skipped: number
  /** Files that could not be read, named. Never fatal on their own. */
  problems: string[]
}

export interface ImportResult {
  reports: ImportReport[]
  added: number
  replaced: number
  skipped: number
}

/** What an import does with a record the vault already has. */
export type ImportMode = 'skip' | 'replace'

/**
 * An archive the desktop shell picked and handed to the vault.
 *
 * Mirrors `transfer::Picked` in the shell. Not part of the command surface --
 * the shell owns the file dialogs, because a path is a fact about this
 * machine and a vault on another one must never be able to name one.
 */
export interface PickedFile {
  handle: string
  name: string
  bytes: number
}

/**
 * What `beginOAuthSignIn` answers with: open `url` in the system browser (or
 * show it to copy, in remote/server mode -- see `openExternal` in
 * `ui/src/lib/open-external.ts`), and remember `signInId` for the two calls
 * that follow it.
 */
export interface BegunSignIn {
  signInId: string
  url: string
}

/**
 * What `awaitOAuthSignIn` answers with on success: `tokensSavedUnder` is the
 * same `signInId` again, renamed to say what it now means -- the account
 * form's `save_account` call is what claims the tokens waiting under it.
 * Nothing here ever carries a token itself; see
 * `crates/jatayu-service/src/signin.rs`'s module doc.
 */
export interface AwaitedSignIn {
  tokensSavedUnder: string
}

// ── Meeting notes ─────────────────────────────────────────────────────────
// Mirrors `jatayu_core::meeting`. See docs/plans/meeting-notes.md.

/** Which side of a call audio came from: the microphone, or what the computer played. */
export type Track = 'mic' | 'system'

/** Which call a recording was of, copied out of the event when it began. */
export interface EventRef {
  calendarId: CalendarId
  uid: string
  title: string
  start: string
  end: string
  tz: string
  organizer: string
  attendees: string[]
  /** Copied from the event's own `guests`. */
  guests?: Attendee[]
  joinUrl: string
  calendarName: string
  /** A durable series id, for sources whose per-occurrence `uid` is not. */
  series?: string | null
}

export type Stage =
  | { type: 'recording' }
  | { type: 'transcribing' }
  | { type: 'identifying' }
  | { type: 'summarising' }
  | { type: 'done' }
  | { type: 'failed'; reason: string; at: Stage }

export interface ChunkMeta {
  track: Track
  seq: number
  startMs: number
  samples: number
  transcribed: boolean
}

export interface TrackSegment {
  track: Track
  startMs: number
  endMs: number
  text: string
  speakerHint?: string | null
  hintScope: number
}

export interface Recording {
  id: RecordingId
  event?: EventRef | null
  title: string
  startedAt: string
  endedAt?: string | null
  stage: Stage
  templateId: TemplateId
  /** Started by "Always" rather than by a press. */
  automatic: boolean
  chunks: ChunkMeta[]
  partial: TrackSegment[]
  noteId?: NoteId | null
  /** What the person wrote down while it was recorded (from the panel's
   *  recording card), in the order written. The note keeps them. */
  notes?: RecordingNote[]
  /** The earlier recording of the same meeting this one carries on (a
   *  rejoin after trouble); its note is the one written into. */
  continues?: RecordingId | null
  /** The earlier recording the person said this one is not part of ("New
   *  note", "Separate note"): never carried on, nor filed under its meeting. */
  apartFrom?: RecordingId | null
  /** The recording whose call this one's took over from, when the shell
   *  could not tell whether it was the same conversation: the pipeline
   *  settles it, setting `continues` or `apartFrom`. */
  follows?: RecordingId | null
  /** The call application the recording began with, as the platform named it. */
  app?: string | null
  /** The pipeline already looked for the calendar meeting this belongs to. */
  linkChecked?: boolean
  /** The note's `updatedAt` as the pipeline last wrote it; a note still at
   *  that time has not been edited by the person. */
  noteWrittenAt?: string | null
  updatedAt: string
}

/** A line the person wrote down during a recording. */
export interface RecordingNote {
  /** How far into the recording it was written, in milliseconds. */
  atMs: number
  text: string
}

/** What `askRecording` answers: a question about a meeting while it is
 *  still being recorded, answered from what has been transcribed so far. */
export interface RecordingAnswer {
  answer: string
  /** Something had been transcribed to answer from; false when the answer
   *  only says that nothing has yet. */
  heard: boolean
}

/** Filter for `listRecordings`. */
export interface RecordingQuery {
  /** `Stage.type` values; empty means any. */
  stages?: string[]
  calendarId?: CalendarId | null
  /** Started at or after. */
  from?: string | null
  /** Started before. */
  to?: string | null
  limit?: number | null
}

export type Attribution =
  | { type: 'owner' }
  | { type: 'matched'; score: number }
  | { type: 'inferred' }
  | { type: 'named' }
  | { type: 'unknown' }

export interface Speaker {
  key: number
  label: string
  email?: string | null
  voiceprintId?: VoiceprintId | null
  how: Attribution
}

export interface Segment {
  startMs: number
  endMs: number
  speaker: number
  text: string
}

export interface Transcript {
  id: TranscriptId
  noteId: NoteId
  recordingId?: RecordingId | null
  language?: string | null
  backend: string
  speakers: Speaker[]
  segments: Segment[]
  /** Everybody was heard on one microphone: a meeting in a room, not a call.
   *  Absent when false. */
  room?: boolean
  createdAt: string
  updatedAt: string
}

/** A voice, without its vectors. */
export interface VoiceprintInfo {
  id: VoiceprintId
  name: string
  email?: string | null
  isOwner: boolean
  model: string
  samples: number
  /** A sample of the voice is kept with it, which taking other voices out of
   *  the microphone needs. */
  hasSample: boolean
  createdAt: string
  updatedAt: string
}

export type Offer = 'off' | 'ask' | 'always'

export interface CalendarFilter {
  calendarIds: CalendarId[]
  areaIds: AreaId[]
}

/** What a talking session is doing -- `jatayu_service::voice::VoiceState`. */
export type VoiceState =
  | 'starting'
  | 'listening'
  | 'hearing'
  | 'understanding'
  | 'thinking'
  | 'speaking'
  | 'asking'
  | 'waitingForClick'

/**
 * What a talking session tells the window -- `jatayu_service::voice::VoiceEvent`.
 * Arrives over the channel `voiceStart` opens. `ended` is always the last.
 */
export type VoiceEvent =
  | { type: 'state'; state: VoiceState }
  /** What the person said; the assistant's turn on it follows. */
  | { type: 'heard'; text: string }
  /** Something from the running turn, exactly as `sendMessage` streams it. */
  | { type: 'agent'; event: AgentEvent }
  /** The person talked over the reply: `messageId` now reads `text`, which is
   *  what they actually heard of it. */
  | { type: 'replyCut'; messageId: MessageId; text: string }
  /** Every sentence of reply `messageId` has played: it was heard whole. */
  | { type: 'replyHeard'; messageId: MessageId }
  /** Something went wrong, and the session carries on. */
  | { type: 'trouble'; message: string }
  /** A dictation began (`active`) or finished: what is said meanwhile is
   *  typed where the person was typing, not answered. Only a session from the
   *  talk key or the wake word ever has one. */
  | { type: 'dictation'; active: boolean }
  /** A stretch of a dictation has been typed. */
  | { type: 'typed'; text: string }
  /** The session is over; `error` says why when it did not end on request. */
  | { type: 'ended'; error: string | null }

/** What is read aloud -- `jatayu_service::listen::ListenSource`. */
export type ListenSource =
  | { type: 'mailThread'; threadId: ThreadId }
  /** An article: its prose read as written, its tables and code put into
   *  words by the model where one may be used. */
  | { type: 'story'; storyId: StoryId }
  /** A daily brief's spoken version, kept on its run. */
  | { type: 'brief'; runId: RoutineRunId }

/** What a listening session is doing --
 *  `jatayu_service::speech::listen::ListenState`. */
export type ListenState = 'preparing' | 'playing' | 'paused'

/**
 * What a listening session tells the window --
 * `jatayu_service::speech::listen::ListenEvent`. Arrives over the channel
 * `listenStart` opens. `ended` is always the last.
 */
export type ListenEvent =
  | { type: 'state'; state: ListenState }
  /** Sentence `index` (over the whole text) has begun playing. */
  | { type: 'saying'; index: number; part: number; text: string }
  /** Something went wrong, and the session carries on. */
  | { type: 'trouble'; message: string }
  /** The session is over; `error` says why when it did not end on request
   *  or at the end. */
  | { type: 'ended'; error: string | null }

/** What a dictation session is doing --
 *  `jatayu_service::speech::dictate::DictationState`. */
export type DictationState = 'listening' | 'hearing' | 'finishing'

/** Why a dictation session ended --
 *  `jatayu_service::speech::dictate::DictationEnd`. */
export type DictationEnd = 'stopped' | 'paused' | 'silence' | 'timeLimit' | 'cancelled' | 'failed'

/**
 * What a dictation session tells the window --
 * `jatayu_service::speech::dictate::DictationEvent`. Arrives over the
 * channel `dictationStart` opens. `ended` is always the last.
 */
export type DictationEvent =
  | { type: 'state'; state: DictationState }
  /** Everything heard so far. */
  | { type: 'heard'; text: string }
  | { type: 'trouble'; message: string }
  /** `text` is everything heard (empty when cancelled). */
  | { type: 'ended'; reason: DictationEnd; text: string; error: string | null }

/** The voices that run on this computer -- `jatayu_core::speech::LocalVoice`. */
export type LocalVoice = 'phonon' | 'kokoro'

/** Who turns the assistant's words into speech --
 *  `jatayu_core::speech::SynthesiserConfig`. */
export type SynthesiserConfig =
  | { type: 'local'; voice: LocalVoice; speaker: number }
  | { type: 'openAi'; model: string; voice: string }
  /** Gemini speech generation at the Google endpoint (the one Google key). */
  | { type: 'google'; model: string; voice: string }
  | { type: 'compatible'; baseUrl: string; model: string; voice: string }
  /** The system's own voice (macOS, iOS, Android); `voice` is its id, `null`
   *  its usual one. Only ever a device's own choice; never the vault's. */
  | { type: 'builtin'; voice: string | null }

/**
 * The assistant's voice: the sixth card in Settings → Models --
 * `jatayu_core::speech::VoiceConfig`. Its key is filed under where it
 * points, as every model's is.
 */
export interface VoiceConfig {
  synthesiser: SynthesiserConfig
  /** How fast it talks; 1 is the voice's own pace, from 0.5 to 2. */
  speed: number
}

/** The picture models that run on this computer --
 *  `jatayu_core::imagegen::LocalImageModel`. */
export type LocalImageModel = 'flux2KleinQ4' | 'zImageTurboQ4'

/** The OpenAI image models the card offers, in list order. */
export const OPENAI_IMAGE_MODELS = ['gpt-image-2.6-flare', 'gpt-image-2.6-sunburst'] as const

/** Who makes a picture -- `jatayu_core::imagegen::ImageGeneratorConfig`. */
export type ImageGeneratorConfig =
  | { type: 'local'; model: LocalImageModel }
  | { type: 'openAi'; model: string }
  /** A Gemini image model at the Google endpoint (the one Google key). */
  | { type: 'google'; model: string }
  /** OpenAI's images request at a base URL of the person's choosing (OpenRouter too). */
  | { type: 'compatible'; baseUrl: string; model: string }

/** Gemini's picture models, newest first -- `GOOGLE_IMAGE_MODELS` in `imagegen.rs`. */
export const GOOGLE_IMAGE_MODELS = [
  'gemini-nano-banana-2.1',
  'gemini-3.1-flash-image',
  'gemini-3.1-flash-lite-image',
] as const

/** The picture model: the seventh card in Settings → Models. */
export interface ImageConfig {
  generator: ImageGeneratorConfig
}

/** One picture from `generate_image` or `render_illustration`, PNG,
 *  base64. */
export interface GeneratedImage {
  png: string
}

/** The shape `generate_image` makes a picture in: square when absent, wide
 *  is 3:2 landscape, tall is 2:3 portrait. */
export type ImageShape = 'square' | 'wide' | 'tall'

/** What `render_illustration`'s source is written in. An SVG is drawn in
 *  the service at once; an HTML page needs Chrome or Chromium. */
export type IllustrationMarkup = 'svg' | 'html'

/** A few seconds of the saved voice, to hear it before using it:
 *  `voice_sample`. */
export interface VoiceSample {
  /** A WAV file, base64. */
  wav: string
}

/** The recognisers that run on this computer -- `jatayu_core::speech::LocalModel`. */
export type LocalModel = 'parakeetV3' | 'whisperTurbo' | 'qwen3Asr17b' | 'qwen3Asr06b'

/** Who turns speech into text -- `jatayu_core::speech::TranscriberConfig`. */
export type TranscriberConfig =
  | { type: 'local'; model: LocalModel }
  | { type: 'openAi'; model: string }
  | { type: 'google'; model: string }
  | { type: 'compatible'; baseUrl: string; model: string }
  /** The system's own recogniser (macOS, iOS, Android). Only ever a device's
   *  own choice; never the vault's. */
  | { type: 'builtin' }

/**
 * The speech model: the fifth card in Settings → Models, a platform setting
 * rather than meeting notes' -- `jatayu_core::speech::SpeechConfig`. Its key
 * is filed under where it points, as every model's is, so OpenAI speech shares
 * an OpenAI language model's key.
 */
export interface SpeechConfig {
  transcriber: TranscriberConfig
  /** BCP-47-ish code told to the recogniser. `null`: it detects. */
  language?: string | null
}

/** What one device hears and speaks with, over the vault's choice --
 *  `jatayu_core::speech::DeviceSpeech`. Absent or `null` is the same as
 *  everywhere. */
export interface DeviceSpeech {
  speech?: SpeechConfig | null
  voice?: VoiceConfig | null
}

/** Whether a device's own recogniser or voice can be used right now. */
export interface SpeechAvailability {
  available: boolean
  /** Why not, when it is not: "needs macOS 26". */
  reason?: string | null
}

/** One of the device's own voices. */
export interface BuiltinVoice {
  id: string
  name: string
  language: string
  /** One of the better, natural-sounding ones. */
  natural: boolean
}

/** The app shell's view of this device's speech: `device_speech`. */
export interface DeviceSpeechView {
  choice: DeviceSpeech
  /** "Mac", "iPhone", "phone", "computer". */
  device: string
  /** This system has speech of its own at all (macOS, iOS, Android). */
  ownSpeech: boolean
  hearing: SpeechAvailability
  speaking: SpeechAvailability
  /** The device's own voices, its usual one first. */
  voices: BuiltinVoice[]
  /** The vault is on another computer that this device is connected to. */
  remote: boolean
}

export interface MeetingSettings {
  enabled: boolean
  offer: Offer
  /** Also offer when another app starts using the microphone, not only when a
   *  calendar meeting starts. Off when `offer` is `off`, whatever this says. */
  micOffer: boolean
  calendars: CalendarFilter
  skippedSeries: string[]
  /** Whether an older build's transcriber, language and key have moved to the
   *  speech model in Settings → Models. The vault's to set; a save cannot
   *  change it. (Those three old fields still arrive from a vault that has not
   *  moved them yet; nothing here reads or writes them.) */
  speechMoved?: boolean
  /** The template a recording is written up from when nobody picked one. */
  defaultTemplate?: TemplateId | null
  /** Whether the old in-settings template list has moved to the shared
   *  templates. The vault's to set; a save cannot turn it off. */
  templatesMoved?: boolean
  voiceprints: boolean
  autoStop: boolean
  /** When `offer` is `ask`: a card in the corner of the screen, and a 15
   *  second countdown once the meeting is joined, before recording starts. */
  autoRecord: boolean
  summaryBudget?: number | null
  /** Names, products and acronyms to spell right in every meeting. Saved
   *  trimmed, each once, at most 100; the panel edits it one per line. */
  vocabulary: string[]
  /** The brief prepared before each meeting. */
  brief: MeetingBriefSettings
}

/** How meeting briefs are made. */
export interface MeetingBriefSettings {
  /** Prepare a brief before each meeting with other people in it. */
  enabled: boolean
  /** How long before a meeting its brief is prepared, in minutes. */
  leadMinutes: number
  /** Look on the web for an organisation nothing in the vault knows about.
   *  Sends only the organisation's name. */
  web: boolean
}

/** What to know before a meeting: where things stand, what is open between
 *  the person and the people coming, the invitation's agenda, who is coming,
 *  context, and what the person meant to raise. Made by the service before the
 *  meeting. */
export interface MeetingBrief {
  /** `event:{calendarId}:{uid}`, the key the meeting's offer has too. */
  key: string
  eventId: EventId
  calendarId: CalendarId
  uid: string
  title: string
  start: string
  end: string
  location?: string
  /** One line on where things stand, or what the meeting needs to settle. */
  summary?: string
  /** Open loops between the person and the people coming, most pressing
   *  first, each saying who owes what and since when: "You owe Jake the
   *  revised deck (you said by 21 Nov)". */
  open: string[]
  /** What the invitation says will be covered; empty when it says nothing. */
  agenda: string[]
  people: MeetingBriefPerson[]
  context: string[]
  talkingPoints: TalkingPoint[]
  sources: MeetingBriefSource[]
  /** Written up by a model, rather than the facts alone. */
  written: boolean
  /** What could not be looked at, in words. */
  gaps: string[]
  preparedAt: string
  /** The zone the person's times are told in; absent on an older brief. */
  tz?: string
  /**
   * The one thing the person is trying that matters walking into this
   * meeting: feedback about somebody coming, in a line. Private to them.
   */
  forYou?: string | null
}

export interface MeetingBriefPerson {
  name: string
  email?: string
  contact?: ItemId
  /** Who they are, in a line. */
  line: string
  /** Their answer to the invitation, from the event's guest list, when the
   *  calendar says. */
  response?: AttendeeResponse
}

export interface TalkingPoint {
  taskId: TaskId
  text: string
  /** Who it is to be raised with. */
  with: string
  done: boolean
}

export type MeetingBriefSourceKind =
  'invite' | 'mail' | 'note' | 'meeting' | 'contact' | 'task' | 'web'

export interface MeetingBriefSource {
  kind: MeetingBriefSourceKind
  /** A record's id, or a page's address. */
  id: string
  title: string
}

/** What `meetingSettings` answers: the settings, and what they add up to. */
export interface MeetingSettingsView {
  settings: MeetingSettings
  /** The platform's speech model meeting notes transcribe through, chosen in
   *  Settings → Models. `null` when none is. */
  speech: SpeechConfig | null
  /** A key is stored for where the speech model points. The key itself never
   *  leaves the vault. */
  hasKey: boolean
  /** The speech model is chosen and can run; the switch may be turned on. */
  usable: boolean
  /** Why not, in words, when `usable` is false. */
  problem?: string | null
  /** Audio leaves this machine with the chosen speech model. */
  remote: boolean
  /** Local speech is compiled into this build. */
  localSpeech: boolean
}

/**
 * A calendar meeting worth offering notes for, as the service describes it --
 * `jatayu_service::events::MeetingOffer`. The shell turns one of these into
 * a `MeetingOfferPayload` (see `api.ts`) by adding a `key`, a `source` and
 * the rest of what only it knows.
 */
export interface MeetingOffer {
  eventId: EventId
  calendarId: CalendarId
  uid: string
  series?: string | null
  title: string
  start: string
  end: string
  calendarName: string
  automatic: boolean
  joinUrl?: string | null
  /** Meeting notes are set up and a recording could start now. */
  ready: boolean
  /** The corner card, when offers ask first and the setting is on. */
  autoRecord?: boolean
}

/**
 * What `meeting_now` answers. The interface never calls it -- the desktop
 * shell does, when another application takes the microphone -- but it is on
 * the generated command surface, so its return type has to exist here.
 */
export interface MeetingNow {
  /** Offers are wanted at all: not switched off, and notes on or never set up. */
  offers: boolean
  /** `MeetingSettings.micOffer`. */
  micOffer: boolean
  /** A recording could start now. */
  ready: boolean
  /** The corner card, when offers ask first and the setting is on. */
  autoRecord?: boolean
  /** The calendar meeting on now, if there is one worth tying a recording to. */
  event: MeetingOffer | null
}

/** A downloadable model on this computer: a recogniser, the speech kit, or a
 *  decision model. */
export interface LocalModelInfo {
  /** `LocalModel` for a recogniser, `"speechKit"`, or a `LocalDecisionModel`. */
  id: string
  name: string
  description: string
  languages: string
  bytes: number
  installed: boolean
  /** Present while a download is running. */
  progress?: { done: number; total: number } | null
  /** The last download's failure, if it failed. */
  error?: string | null
}

export interface ModelBenchmark {
  /** Seconds of audio transcribed per second of work. */
  realtimeFactor: number
  /** The graphics cards it ran on; absent on the processor. */
  gpu?: string | null
}

/** Live state of the shell's capture, for the recording pill. */
export interface CaptureStatus {
  recordingId: RecordingId
  title: string
  automatic: boolean
  elapsedMs: number
  /** 0..1, recent RMS. */
  micLevel: number
  systemLevel: number
  /** The call track has been flat this long while the mic was live. */
  systemSilentMs: number
  /** System audio could not be opened on this machine; mic only. */
  systemUnavailable?: string | null
  /** When auto-stop will act, if armed. */
  autoStopAt?: string | null
}

// ── The Feed ─────────────────────────────────────────────────────────────
//
// Mirrors `jatayu_core::news` and the wire types of
// `jatayu-service/src/domains/news.rs`. "Feed" is the app; `news` is the
// domain, because `feed` already means a subscribed calendar.

/** Which Hacker News list a source follows. */
export const HN_LISTS = ['front', 'show', 'ask', 'top'] as const
export type HnList = (typeof HN_LISTS)[number]

/** Where a source's stories come from. */
export type SourceKind =
  | { type: 'web'; url: string }
  | { type: 'hackerNews'; list: HnList; minPoints: number }
  /** One sender's mail; with a name, only the newsletter it sends under that display name. */
  | { type: 'mail'; sender: string; name?: string }
  /** Every newsletter in Mail, but for senders followed on their own. */
  | { type: 'newsletters' }

/** How long a source's stories are kept, in days. */
export interface Retention {
  readDays: number
  unreadDays: number
}

/** Something somebody chose to follow. */
export interface NewsSource {
  id: NewsSourceId
  kind: SourceKind
  title: string
  /** The sidebar folder. Empty for none. */
  folder: string
  siteUrl: string
  /** The site's icon, in the blob store. */
  icon?: BlobId | null
  /** Load a story's pictures when it is opened. */
  images: boolean
  /** Extract the linked article for every new story. */
  fullText: boolean
  /** Mail-backed only: archive each new issue on arrival. */
  keepOutOfInbox: boolean
  /** Words that drop a story whose title has one. */
  mute: string[]
  /** `null`/absent is the default: 30 days read, 90 unread. */
  retention?: Retention | null
  paused: boolean
  sortOrder: number
  /** Followed by the assistant: fetched from the internet only. Absent for the person's own. */
  addedByAssistant?: boolean
  /** A podcast: its own say over downloads and keeping. Absent for anything else. */
  podcast?: PodcastSettings | null
  /** Found by the Newsletters source rather than followed: unfollowing it says it is not a newsletter. */
  found?: boolean
  /** Mail sources only: move an issue's email to Trash when it is cleaned up (unless starred). */
  trashMail?: boolean
  /** What is done by itself with each new story. Absent: the defaults. */
  automation?: Automation
  createdAt: string
  updatedAt: string
}

/** What a source does by itself with each new story. */
export interface Automation {
  /** Summarise it. Absent: the kind's default (on for a podcast, off otherwise). */
  summarize?: boolean | null
  /** Make an article into audio. A podcast ignores it. */
  audio?: boolean
}

/** The sidebar's three kinds of feed. */
export type FeedKind = 'feed' | 'newsletter' | 'podcast'

/** A source with what the sidebar draws beside it. */
export interface SourceSummary {
  source: NewsSource
  unread: number
  total: number
  lastOk?: string | null
  /** Why the last fetch failed. Absent while healthy. */
  lastError?: string | null
  nextAt?: string | null
}

/** Another source a stored story also arrived from. */
export interface Also {
  sourceId: NewsSourceId
  score?: number | null
  comments?: number | null
  discussionUrl: string
}

/** One story: the light half, enough to draw a row. */
export interface Story {
  id: StoryId
  sourceId: NewsSourceId
  key: string
  title: string
  url: string
  author: string
  publishedAt: string
  fetchedAt: string
  /** Plain text, at most 400 characters. */
  summary: string
  imageUrl: string
  /** Hacker News points. */
  score?: number | null
  /** Hacker News comment count. */
  comments?: number | null
  discussionUrl: string
  also: Also[]
  /** Newsletters: the mail message this story is. */
  mailMessage?: MailMessageId | null
  /** A podcast episode: the file the feed named. */
  media?: Enclosure | null
  /** What it has in the files folder. Absent when nothing. */
  files?: StoryFiles
  /** An episode's topics and ads, once found. Absent until then. */
  topics?: EpisodeTopics | null
  read: boolean
  saved: boolean
  /** A body is stored: the feed carried content, or an article was extracted. */
  hasBody: boolean
  expired: boolean
}

/** Where a page of stories ends. */
export interface StoryCursor {
  publishedAt: string
  id: StoryId
}

/** Filter and page for `list_stories`. All filters are ANDed. */
export interface StoryQuery {
  /** Empty or absent: every source. */
  sources?: NewsSourceId[]
  unreadOnly?: boolean
  savedOnly?: boolean
  since?: string | null
  before?: StoryCursor | null
  /** 0 or absent: 50. At most 500. */
  limit?: number
}

/** One page of stories, newest first. */
export interface StoryPage {
  stories: Story[]
  /** Where the next page starts. Absent on the last. */
  next?: StoryCursor | null
}

/** What `add_news_source` is asked to follow. */
export type NewSource =
  | { type: 'web'; url: string; title?: string; folder?: string }
  | {
      type: 'podcast'
      url: string
      title?: string
      folder?: string
      directoryId?: string
      author?: string
    }
  | { type: 'hackerNews'; list: HnList; minPoints?: number; folder?: string }
  | { type: 'mail'; sender: string; title?: string; folder?: string }
  | { type: 'newsletters'; folder?: string }

/** A feed found at an address somebody pasted. */
export interface FoundFeed {
  url: string
  title: string
}

/** What one source's refresh did. */
export interface RefreshReport {
  sourceId: NewsSourceId
  inserted: number
  notModified: boolean
  error: string | null
}

/** What an OPML import did. Not the transfer's `ImportReport`. */
export interface OpmlImportReport {
  /** Sources followed that were not before. */
  added: number
  /** Outlines already followed, or not a feed. */
  skipped: number
}

/** Someone who sends newsletters to one of this vault's inboxes. */
export interface NewsletterSender {
  email: string
  name: string
  messages: number
  followed: boolean
}

// ── Podcasts, Up Next, and what was read and heard ───────────────────────
//
// `jatayu_core::news::{podcast, listening, settings}` and the wire types of
// `domains/{podcasts,downloads,upnext,ranking}.rs`. See
// `docs/plans/podcasts.md`.

/** The file a story carries: a podcast episode's audio or video. */
export interface Enclosure {
  url: string
  /** As the feed said, lower-cased. Empty when it said nothing. */
  mime: string
  length?: number | null
  durationMs?: number | null
  /** The publisher's own transcript. Empty when none. */
  transcriptUrl: string
  transcriptMime: string
  episode?: number | null
  season?: number | null
}

export type EnclosureKind = 'audio' | 'video'

/** A story's files in the files folder. */
/** What an episode's topics were made from. */
export type TopicsOrigin = 'chapters' | 'model'

/** One topic of an episode: it runs until the next begins, the last to the end. */
export interface Topic {
  startMs: number
  title: string
}

/** One stretch of advertising in an episode. */
export interface AdBreak {
  startMs: number
  /** Where the show itself carries on. */
  endMs: number
  /** Who it is for, when that was said. */
  sponsor?: string
}

/** An episode's topics and ads, as kept on its story. */
export interface EpisodeTopics {
  /** In order, the first from the start. Never empty. */
  topics: Topic[]
  /** In order, none overlapping. */
  ads?: AdBreak[]
  origin: TopicsOrigin
  /** The file they were read from: the transcript, or the recording for its own chapters. */
  from: FileId
  madeAt: string
}

export interface StoryFiles {
  /** The episode, downloaded. */
  media?: FileId | null
  /** What was said in it, as Markdown with times. */
  transcript?: FileId | null
  /** The article kept as Markdown once read or heard. */
  text?: FileId | null
  /** The article turned into audio. */
  audio?: FileId | null
  /** A summary of an article, as Markdown. An episode's summary is its body. */
  summary?: FileId | null
}

/**
 * One document of a story's pane, as the news body route's `?part=` names it:
 * an episode's show notes or transcript, or the summary of an article (an
 * episode's is the article written from its transcript). No part is the body.
 */
export type StoryPart = 'notes' | 'transcript' | 'summary'

export type DownloadPolicy = { type: 'off' } | { type: 'newest'; count: number } | { type: 'all' }

export type KeepPolicy =
  { type: 'forever' } | { type: 'afterPlayed'; days: number } | { type: 'newest'; count: number }

export type TranscribePolicy = 'off' | 'whenDownloaded' | 'whenPlayed'

/** One show's overrides. Every field absent or `null` follows the Feed's defaults. */
export interface PodcastSettings {
  download?: DownloadPolicy | null
  keep?: KeepPolicy | null
  queueNew?: boolean | null
  transcribe?: TranscribePolicy | null
  /** Playback speed for this show. */
  speed?: number | null
  skipIntroS?: number | null
  author: string
  directoryId?: string | null
}

/** What every show downloads and keeps unless it says otherwise. */
export interface PodcastDefaults {
  download: DownloadPolicy
  keep: KeepPolicy
  queueNew: boolean
  transcribe: TranscribePolicy
}

/** One yes/no question the ranking asks, with a weight from -3 to 3. */
export interface Criterion {
  id: string
  text: string
  weight: number
}

export interface Ranking {
  enabled: boolean
  criteria: Criterion[]
  /** Also ask whether a story helps with an active goal. */
  goals: boolean
  /** How far back Recommended looks, in days. */
  windowDays: number
}

/** Settings → Feed. */
export interface FeedSettings {
  podcasts: PodcastDefaults
  ranking: Ranking
  /** Keep every article read or heard as Markdown under Feed/Articles. */
  keepRead: boolean
  /** Keep Up Next at least this long from Recommended. Absent: never. */
  autofill?: number | null
  /** Play the next thing when one ends. */
  autoplay: boolean
  /** Pick up what was playing when a conversation that paused it ends. */
  resumeAfterVoice: boolean
  /** Find the topics and ads of an episode being played, to jump between and over. */
  topics: boolean
  /** Step over an ad by itself, rather than offering to. */
  skipAds: boolean
  skipBackS: number
  skipForwardS: number
  /** How long stories are kept, by kind, when their source does not say. Removes from the Feed only. */
  cleanup: CleanupDefaults
  /** Newsletters unfollowed after the Newsletters source found them: not found again. */
  notNewsletters?: NewsletterRef[]
}

/** How long stories are kept when their source does not say. */
export interface CleanupDefaults {
  /** Web feeds, Hacker News and podcasts' episodes. */
  feeds: Retention
  /** Newsletters. Stories only: mail is never touched by this. */
  newsletters: Retention
}

/** One newsletter: a sender and the display name it sends this one under (none: its nameless mail). */
export interface NewsletterRef {
  sender: string
  name?: string
}

/** Something to read, hear or watch. */
export type ContentRef =
  { type: 'story'; id: StoryId } | { type: 'file'; id: FileId } | { type: 'item'; id: ItemId }

export type ConsumeMode = 'read' | 'listen' | 'watch'

export type AddedBy = 'person' | 'show' | 'recommended' | 'daily' | 'assistant'

/** Where a new entry goes in Up Next. */
export type QueuePlace = { type: 'end' } | { type: 'next' } | { type: 'before'; id: QueueEntryId }

export interface QueueEntry {
  id: QueueEntryId
  what: ContentRef
  title: string
  source: string
  mode: ConsumeMode
  durationMs?: number | null
  addedBy: AddedBy
  addedAt: string
  sortOrder: number
}

/** A stretch of a recording, in ms from its start. */
export interface Span {
  startMs: number
  endMs: number
}

/** Something read, heard or watched, and how much of it. */
export interface Consumption {
  id: ConsumptionId
  what: ContentRef
  title: string
  source: string
  url: string
  mode: ConsumeMode
  firstAt: string
  lastAt: string
  /** 0 to 1. */
  progress: number
  finished: boolean
  finishedAt?: string | null
  positionMs?: number | null
  durationMs?: number | null
  heard?: Span[]
  textFile?: FileId | null
  mediaFile?: FileId | null
  /** Where a reading aloud got to: the sentence to pick up from. */
  sentence?: number | null
  /** How far down the page a reader got, 0 to 1: where to open it again. */
  scroll?: number | null
}

export interface ConsumedQuery {
  since?: string | null
  until?: string | null
  finishedOnly?: boolean
  /** 0 or absent: 50. At most 500. */
  limit?: number
}

/** What a player, the reader or Listen reports. */
export interface ProgressReport {
  what: ContentRef
  mode: ConsumeMode
  positionMs?: number | null
  durationMs?: number | null
  /** The stretch played since the last report. */
  heard?: Span | null
  /** 0 to 1, for what has no clock. */
  progress?: number | null
  finished?: boolean | null
  /** Where a reading aloud is: the sentence to pick up from. */
  sentence?: number | null
  /** How far down the page a reader is, 0 to 1. */
  scroll?: number | null
}

/** What the player plays for an Up Next entry. */
export interface Playable {
  fileId: FileId
  kind: EnclosureKind
  durationMs?: number | null
  startMs?: number | null
}

export interface QueueItem {
  entry: QueueEntry
  story?: Story | null
  sourceTitle: string
  file?: FileEntry | null
  item?: Item | null
  consumption?: Consumption | null
  /** Absent for an article: heard through Listen, or read. */
  play?: Playable | null
  downloading: boolean
}

export interface QueueView {
  items: QueueItem[]
}

/** One show the podcast directory knows. */
export interface PodcastHit {
  directoryId: string
  title: string
  author: string
  feedUrl: string
  /** An address the webview may load. Empty when none. */
  artwork: string
  genre: string
  episodes?: number | null
  explicit: boolean
  followed: boolean
}

export interface PodcastGenre {
  id: number
  name: string
}

/** One feed a search found. */
export interface FeedHit {
  feedUrl: string
  title: string
  siteUrl: string
  description: string
  subscribers?: number | null
  icon: string
  followed: boolean
}

export type DownloadState = 'waiting' | 'downloading' | 'failed'

export interface DownloadStatus {
  storyId: StoryId
  title: string
  state: DownloadState
  received: number
  total?: number | null
  error?: string | null
}

/** One story Recommended offers. */
export interface Recommendation {
  story: Story
  sourceTitle: string
  /** -1 to 1; absent until ranked against the current criteria. */
  score?: number | null
  /** The criteria it answered yes to. */
  reasons: string[]
  queued: boolean
  progress?: number | null
}

/** Background work on the Feed's behalf: a transcript, an article, an audio version, a summary. */
export interface WorkItem {
  kind: 'transcript' | 'article' | 'audio' | 'summary' | 'topics'
  storyId?: StoryId | null
  fileId?: FileId | null
  title: string
  state: 'waiting' | 'working' | 'failed'
  /** 0 to 1, when it can be told. */
  progress?: number | null
  error?: string | null
}

export interface RankingStatus {
  judge?: 'decision' | 'small' | null
  ranked: number
  waiting: number
  problem?: string | null
}

// ── Money ────────────────────────────────────────────────────────────────
//
// `jatayu_core::money`. Every amount is an integer of the currency's minor
// unit (cents for USD, yen for JPY) -- never a float -- and a transaction's
// sign is the budgeting one: negative is money out, positive is money in. A
// liability account's balance is what is owed, positive. See
// `lib/money.ts` for formatting.

/** Which Plaid the keys and a link belong to. */
export type PlaidEnvironment = 'sandbox' | 'production'

/** Who a link goes through. Only Plaid, for now. */
export type LinkProvider = {
  type: 'plaid'
  itemId: string
  institutionId: string
  environment: PlaidEnvironment
}

/** One sign-in at one bank (Plaid calls it an Item). */
export interface BankLink {
  id: BankLinkId
  provider: LinkProvider
  /** The institution's name when linked; the person's from then on. */
  name: string
  paused: boolean
  sortOrder: number
  createdAt: string
  updatedAt: string
}

/** A link with what the sidebar says about it. */
export interface LinkSummary {
  link: BankLink
  lastOk: string | null
  lastError: string | null
  /** The bank wants the person to sign in again. */
  needsLogin: boolean
  nextAt: string | null
  accounts: number
}

export type AccountKind = 'cash' | 'credit' | 'loan' | 'investment' | 'other'

/** One account at a bank, or one kept by hand (`linkId` absent). */
export interface BankAccount {
  id: BankAccountId
  linkId?: BankLinkId | null
  providerAccountId: string
  name: string
  officialName: string
  /** The last two to four digits. Never the full number. */
  mask: string
  kind: AccountKind
  subtype: string
  /** ISO 4217, upper case. */
  currency: string
  /** Minor units. For credit/loan, what is owed, positive. */
  balance?: number | null
  available?: number | null
  limit?: number | null
  balanceAt?: string | null
  hidden: boolean
  sortOrder: number
  createdAt: string
  updatedAt: string
}

export type TxnOrigin = 'bank' | 'import' | 'manual'

/** Who decided a transaction's category. A person's choice is final. */
export type CategorizedBy =
  { by: 'nobody' } | { by: 'bank' } | { by: 'rule'; ruleId: MoneyRuleId } | { by: 'person' }

/** One thing that happened in an account. */
export interface Txn {
  id: TxnId
  accountId: BankAccountId
  key: string
  providerId: string
  /** `YYYY-MM-DD`. */
  date: string
  /** Minor units; negative is money out. */
  amount: number
  currency: string
  /** As the bank names them. */
  payee: string
  /** The bank's raw line -- may be the sender's own words. */
  description: string
  pending: boolean
  bankCategory: string
  origin: TxnOrigin
  category?: MoneyCategoryId | null
  categorizedBy: CategorizedBy
  /** The person's name for the payee; empty means the bank's. */
  payeeOverride: string
  note: string
  /** Left out of reports and budgets. */
  excluded: boolean
  createdAt: string
  updatedAt: string
}

/** Which transactions to list; all filters ANDed. */
export interface TxnQuery {
  /** Empty: every account that is not hidden. */
  accounts?: BankAccountId[]
  /** `YYYY-MM-DD`, inclusive. */
  from?: string | null
  to?: string | null
  categories?: MoneyCategoryId[]
  /** Only uncategorised (ORed with `categories`). */
  uncategorized?: boolean
  text?: string
  minAmount?: number | null
  maxAmount?: number | null
  /** `true` only excluded, `false` only counted, absent both. */
  excluded?: boolean | null
  offset?: number
  /** 0/absent: 200; at most 1000. */
  limit?: number
}

export interface CurrencySum {
  currency: string
  amount: number
}

/** One page of transactions, newest first. */
export interface TxnPage {
  txns: Txn[]
  total: number
  /** Matching transactions' sum per currency, excluded ones left out. */
  sums: CurrencySum[]
  nextOffset?: number | null
}

/**
 * A person's change to many transactions. Absent leaves a field alone;
 * `category: null` clears the category.
 */
export interface TxnPatch {
  category?: MoneyCategoryId | null
  payeeOverride?: string
  note?: string
  excluded?: boolean
}

/** A transaction typed into a manual account. */
export interface NewTxn {
  accountId: BankAccountId
  date: string
  amount: number
  payee: string
  note?: string
  category?: MoneyCategoryId | null
}

/** One line read out of an imported file. */
export interface ImportedTxn {
  date: string
  amount: number
  payee: string
  description: string
  providerId: string
}

/** What an import did. Not the transfer's `ImportReport`. */
export interface MoneyImportReport {
  added: number
  skipped: number
  problems: string[]
}

export type ImportFormat = 'ofx' | 'csv'
export type DateOrder = 'auto' | 'monthFirst' | 'dayFirst'

/** Which CSV column is which, 0-based. */
export interface CsvMapping {
  date: number
  amount?: number | null
  debit?: number | null
  credit?: number | null
  payee: number
  description?: number | null
  /** The amount column counts money out as positive: turn it round. */
  negate: boolean
  hasHeader: boolean
  dateOrder: DateOrder
}

/** What `preview_import` answers. */
export interface ImportPreview {
  format: ImportFormat
  columns: string[]
  rows: string[][]
  mapping?: CsvMapping | null
  sample: ImportedTxn[]
  lines: number
  currency?: string | null
  problems: string[]
}

export type CategoryKind = 'expense' | 'income' | 'transfer'

/** A spending or income category, with its monthly budget. */
export interface MoneyCategory {
  id: MoneyCategoryId
  name: string
  /** The heading it is listed under. Empty for none. */
  group: string
  kind: CategoryKind
  /** Monthly budget, minor units of the main currency, positive. */
  budget?: number | null
  color: string
  archived: boolean
  sortOrder: number
  createdAt: string
  updatedAt: string
}

/** "Anything from this payee is that." First match wins by order. */
export interface MoneyRule {
  id: MoneyRuleId
  /** Matched case-insensitively against payee and description. */
  text: string
  /** Match the whole payee only. */
  exact: boolean
  accountId?: BankAccountId | null
  minAmount?: number | null
  maxAmount?: number | null
  category?: MoneyCategoryId | null
  /** Rename the payee. Empty leaves it. */
  rename: string
  exclude: boolean
  sortOrder: number
  createdAt: string
  updatedAt: string
}

/** What the interface may know about the Plaid keys. Never the secret. */
export interface PlaidSetup {
  configured: boolean
  environment?: PlaidEnvironment | null
  /** The client id's last four characters. */
  clientIdHint: string
}

/** What `start_bank_link` answers: open `url` in the browser, then poll. */
export interface LinkStart {
  session: string
  url: string
}

/** What `check_bank_link` answers. */
export type LinkCheck =
  | { state: 'waiting' }
  | { state: 'done'; linkId: BankLinkId }
  | { state: 'failed'; message: string }
  | { state: 'expired' }

/** What one link's sync did. Not the calendar's `SyncReport`. */
export interface MoneySyncReport {
  linkId: BankLinkId
  added: number
  updated: number
  removed: number
  needsLogin: boolean
  error: string | null
}

/** One category's month. `categoryId` null is "no category". */
export interface CategorySpend {
  categoryId: MoneyCategoryId | null
  /** Positive; refunds already taken off. */
  spent: number
  budget: number | null
  count: number
}

/** One month in one currency. */
export interface MonthSummary {
  /** `YYYY-MM`. */
  month: string
  currency: string
  income: number
  spending: number
  net: number
  categories: CategorySpend[]
  budgeted: number
  uncategorized: number
  otherCurrencies: string[]
}

export interface CashFlowMonth {
  month: string
  income: number
  spending: number
}

export interface NetWorthPoint {
  day: string
  assets: number
  /** Positive. */
  liabilities: number
}

export type Cadence = 'weekly' | 'biweekly' | 'monthly' | 'quarterly' | 'yearly'

/** Something that repeats: a subscription, rent, a paycheck. */
export interface Recurring {
  payee: string
  accountId: BankAccountId
  /** The median, signed as transactions are. */
  amount: number
  currency: string
  cadence: Cadence
  count: number
  last: string
  next: string
  category: MoneyCategoryId | null
}

// ---- Screen time ---------------------------------------------------------
//
// Mirrors `jatayu_core::screentime`. See `docs/plans/screentime.md`.

export type ScreenSpanId = string
export type ScreenAppId = string
export type ScreenCategoryId = string

/** What a span is of: a desktop app, or a website in a browser. */
export type SpanKind = 'app' | 'site'

/** A person's label for one app or site, by its item key
 *  (`app:firefox`, `site:youtube.com`). */
export interface ScreenApp {
  id: ScreenAppId
  key: string
  kind: SpanKind
  /** Empty keeps the collector's name. */
  name: string
  /** Absent falls back to the suggested category, unless `uncategorized`. */
  category?: ScreenCategoryId | null
  uncategorized: boolean
  /** Left out of every total. */
  ignored: boolean
  /** Sites only: count each host under this domain separately. */
  split: boolean
  createdAt: string
  updatedAt: string
}

export interface ScreenCategory {
  id: ScreenCategoryId
  name: string
  /** `#rrggbb`, or empty for the default. */
  color: string
  /** The starter category this began as (`work`, `social`, ...), or empty. */
  builtin: string
  sortOrder: number
  createdAt: string
  updatedAt: string
}

export interface ScreenTimeSettings {
  /** 1..60. Collectors stop counting after this long without input. */
  idleMinutes: number
  keepTitles: boolean
  /** Clear titles from spans older than this many days; the time itself is
   *  kept. 0 keeps titles as long as the spans. */
  titleDays: number
  /** App ids that are browsers, beyond the ones already known. */
  browsers: string[]
  /** Limits on websites, enforced by the browser extension. Saved through
   *  `jatayu_core::screentime::limits::clean_limits`, which tidies and
   *  checks them (see `SiteLimit`). Absent from a vault that never saved
   *  any; left out of a save, the vault keeps the ones it has. */
  limits?: SiteLimit[] | null
}

/** A limit on some websites, which the browser extension enforces. Mirrors
 *  `jatayu_core::screentime::SiteLimit`; what each field means exactly is
 *  documented there. */
export interface SiteLimit {
  /** Made by the interface and kept: `[A-Za-z0-9_-]`, at most 64. */
  id: string
  /** What the person calls it. Empty: the sites, joined. */
  name: string
  /** Bare lower-case hosts (`youtube.com`); each covers its subdomains.
   *  The browser extension enforces these. */
  sites: string[]
  /** App ids as a phone reports them -- an Android package
   *  (`com.instagram.android`) or an iOS bundle id -- lower case. The phone
   *  app enforces these on Android; an iPhone enforces what was chosen on
   *  it instead (`PhoneStatus.guard.picked`). Absent when there are none.
   *  Left out of a save, the vault keeps the apps it has for the limit (a
   *  client older than apps knows nothing of them); `[]` clears them. */
  apps?: string[]
  enabled: boolean
  /** Minutes of use a day across all the sites; 0 blocks them. */
  dailyMinutes: number | null
  /** The sites open only in sessions this many minutes long. */
  sessionMinutes: number | null
  /** At most this many sessions a day (needs `sessionMinutes`). */
  sessionsPerDay: number | null
  /** At least this long between sessions (needs `sessionMinutes`). */
  cooldownMinutes: number | null
  /** ISO weekdays, 1 = Monday to 7 = Sunday. Empty: every day. */
  days: number[]
  /** `HH:MM`, local. Both or neither: the limit is in force only between. */
  windowStart: string | null
  windowEnd: string | null
}

export interface ScreenQuery {
  /** First day, `YYYY-MM-DD`, inclusive. */
  from: string
  /** Last day, `YYYY-MM-DD`, inclusive. */
  to: string
  /** IANA zone; empty is the vault's system zone. */
  tz: string
  /** Empty is every device. */
  devices: string[]
  category?: ScreenCategoryId | null
  item?: string | null
}

export interface ScreenItem {
  key: string
  kind: SpanKind
  name: string
  category: ScreenCategoryId | null
  /** `category` is a suggestion, not the person's choice. */
  suggested: boolean
  secs: number
  /** A browser's own time, no site claimed -- "Firefox (other)". */
  browserRest: boolean
  appId: ScreenAppId | null
}

export interface ScreenCategoryTotal {
  category: ScreenCategoryId | null
  secs: number
}

export interface ScreenDayTotal {
  date: string
  secs: number
  categories: ScreenCategoryTotal[]
}

export interface ScreenDeviceTotal {
  device: string
  secs: number
}

export interface ScreenReport {
  from: string
  to: string
  totalSecs: number
  items: ScreenItem[]
  categories: ScreenCategoryTotal[]
  /** Every day of the range, empty ones included. */
  days: ScreenDayTotal[]
  /** 24 numbers: seconds in each wall-clock hour, summed over the range. */
  hours: number[]
  devices: ScreenDeviceTotal[]
  previousTotalSecs: number
}

export interface TimelineRun {
  start: string
  end: string
  key: string
  kind: SpanKind
  name: string
  category: ScreenCategoryId | null
  device: string
  /** Empty when titles are not kept. */
  title: string
}

export interface ScreenTimeline {
  date: string
  runs: TimelineRun[]
}

export interface ScreenAppRow {
  key: string
  kind: SpanKind
  defaultName: string
  label: ScreenApp | null
  suggested: ScreenCategoryId | null
  /** Hosts seen under a site's domain, most used first. */
  hosts: string[]
  /** Seconds in the last 30 days. */
  recentSecs: number
  lastSeen: string | null
}

export interface ScreenDevice {
  device: string
  collectors: string[]
  lastSeen: string
}

export interface IngestReport {
  accepted: number
  rejected: number
  spans: number
}

/** This machine's collector, as the shell reports it (`screentime_status`).
 *  Not a vault record: each machine has its own. */
export interface ScreenTimeStatus {
  /** Is this computer recording its screen time? */
  tracking: boolean
  /** What this machine is called in reports. */
  device: string
  /** How focus is watched here: `gnome`, `kde`, `wlroots`, `x11`,
   *  `windows`, `macos` or `unsupported`. */
  backend: string
  /** A sentence about the backend when something is off, else empty. */
  note: string
  /** GNOME only: the Shell extension that does the watching there. */
  extension: ScreenExtensionStatus | null
  /** Where browser extensions send heartbeats (`http://127.0.0.1:7399`),
   *  when that listener is up. */
  listening: string | null
  /** When this machine's own heartbeats last reached the vault. */
  lastSent: string | null
  /** The last failure sending them, if the latest attempt failed. */
  lastError: string | null
  /** Collectors (browser extensions, the GNOME extension) heard from on
   *  this machine's listener, most recent first. */
  clients: ScreenClient[]
}

export interface ScreenExtensionStatus {
  installed: boolean
  enabled: boolean
  /** Heard from in the last two minutes. */
  active: boolean
  /** Installed and enabled but not running: GNOME loads a new extension at
   *  the next login. */
  needsLogin: boolean
}

export interface ScreenClient {
  /** The collector's name as it reports itself: `chrome`, `firefox`,
   *  `gnome`. */
  collector: string
  lastSeen: string
}

/** What a browser extension is set up with, shown once. */
export interface BrowserConnection {
  /** One string to paste into the extension: endpoint, token and device. */
  code: string
  endpoint: string
  device: string
}

/** One observation or run a collector sends (`record_screen_time`). */
export interface Heartbeat {
  kind: SpanKind
  app: string
  name?: string
  host?: string
  title?: string
  start: string
  end?: string | null
}

/** What a collector is told when it connects. */
export interface CollectorConfig {
  idleMinutes: number
  keepTitles: boolean
  limits: SiteLimit[]
}

// ---- Files -------------------------------------------------------------------
// Mirrors `jatayu_core::files` and `jatayu_service::domains::files`.
// See `docs/plans/files.md`.

export type FileId = string
export type AlbumId = string

/** Where a file's bytes are: a plain file in the files folder (`path` is
 *  relative to it, `/`-separated), or sealed in the vault. */
export type FileStorage = { kind: 'plain'; path: string } | { kind: 'sealed'; blob: BlobId }

export type StorageKind = 'plain' | 'sealed'

export type FileKind = 'image' | 'video' | 'audio' | 'document' | 'other'

/** Which app put a file in the catalog. `found` is the reconciler: put in the
 *  folder by another program or a sync tool. */
export type FileOrigin =
  | 'files'
  | 'found'
  | 'journal'
  | 'notes'
  | 'assistant'
  | 'chat'
  | 'mail'
  | 'jobs'
  /** A clinical document's page or a meal's photograph, sealed by Health. */
  | 'health'
  /** Kept by the Feed: episodes, transcripts, articles kept, the daily podcast. */
  | 'feed'

export type FileStatus =
  | { state: 'present' }
  | { state: 'missing'; since: string }
  | { state: 'trashed'; at: string; from: string }

export interface GeoPoint {
  lat: number
  lon: number
  alt?: number
}

/** What a file says about itself (EXIF, a movie header). */
export interface MediaInfo {
  width?: number
  height?: number
  durationMs?: number
  /** An instant (RFC 3339). */
  takenAt?: string
  /** The wall-clock time the camera wrote, as it wrote it. */
  takenLocal?: string
  cameraMake?: string
  cameraModel?: string
  lens?: string
  fNumber?: number
  exposureTime?: string
  iso?: number
  focalLengthMm?: number
  /** EXIF orientation, 1..8. */
  orientation?: number
  gps?: GeoPoint
  codec?: string
  pages?: number
}

export type PropValue =
  | { type: 'text'; value: string }
  | { type: 'number'; value: number }
  | { type: 'bool'; value: boolean }
  | { type: 'date'; value: string }
  | { type: 'list'; value: string[] }

/** One file in the catalog. */
export interface FileEntry {
  id: FileId
  storage: FileStorage
  name: string
  kind: FileKind
  mime: string
  size: number
  /** BLAKE3, hex; empty until read. */
  hash: string
  modifiedAt: string
  addedAt: string
  updatedAt: string
  origin: FileOrigin
  status: FileStatus
  media: MediaInfo
  thumbnail?: BlobId
  caption: string
  tags?: string[]
  /** 1..5. */
  rating?: number
  favourite: boolean
  hidden: boolean
  people?: string[]
  place?: string
  /** The top of the stack this file is under. */
  stack?: FileId
  /** Namespaced keys: `user.*`, `<app>.*`, `index.*`. */
  properties?: Record<string, PropValue>
  /**
   * A sealed file's place in the tree the person sees -- what the copy on a
   * computer is laid out by: `''` is the top. Only on a server holding several
   * people's vaults, where every file is sealed; absent everywhere else.
   */
  folder?: string
}

export interface Album {
  id: AlbumId
  name: string
  description: string
  cover?: FileId
  createdAt: string
  updatedAt: string
}

export interface AlbumView {
  album: Album
  count: number
  cover?: FileEntry
}

export interface FilesSettings {
  /** Absolute; absent until set up. */
  folder?: string
  /** Apps whose new files are sealed rather than written to the folder. */
  encrypted: FileOrigin[]
  /** 0 keeps trashed files until the trash is emptied. */
  trashDays: number
  assistantAccess: boolean
  /** Send a photo's coordinates to OpenStreetMap to name the place. */
  namePlaces: boolean
  /** Read the folder's documents into the search index. On by default. */
  indexDocuments: boolean
  /** Folders (relative to the files folder) whose documents are indexed,
   *  each with everything under it; empty indexes the whole folder. */
  indexFolders: string[]
  /** Folders left out of the index even inside an indexed one. */
  skipFolders: string[]
  /** Transcribe recordings and films in the indexed folders (podcasts,
   *  audiobooks, voice memos, videos) with the transcriber chosen in
   *  Settings → Models. On by default; only while `indexDocuments` is on. */
  transcribeRecordings: boolean
  /** Transcribe music too. Off by default: its tags and lyrics are indexed
   *  either way. */
  transcribeMusic: boolean
  /** Describe pictures in the indexed folders with a model that can see
   *  (Small, else Medium), so they can be found by what is in them. On by
   *  default; only while `indexDocuments` is on. */
  describePictures: boolean
  /** Put books, journal articles, audiobooks, films, TV shows' episodes,
   *  podcasts' episodes and albums found in the folder on the Library's
   *  shelves by themselves. On by default; independent of `indexDocuments`,
   *  and limited to the same folders (`indexFolders`, `skipFolders`). */
  catalogueFiles: boolean
  /** On a server of several people, folders made but still empty: kept in
   *  the sealed settings, since no directory is made for them. Read-only. */
  emptyFolders?: string[]
}

export type FolderState =
  | { state: 'notSetUp'; suggested: string }
  | { state: 'available'; path: string }
  | { state: 'unavailable'; path: string; reason: string }

export type StatusFilter = 'live' | 'present' | 'missing' | 'trashed' | 'all'

export type FileSort = 'when' | 'added' | 'name' | 'size'

/** A listing: what the store filters on, plus what only the sealed record
 *  answers (`text`, `tag`, `person`, `place`, `unused`). Every field is
 *  optional. */
export interface FileQuery {
  kinds?: FileKind[]
  /** Plain files directly in this folder (`''` is the top). */
  dir?: string | null
  /** Plain files anywhere under this folder. */
  under?: string | null
  album?: AlbumId | null
  ids?: FileId[] | null
  favourite?: boolean
  minRating?: number | null
  origin?: FileOrigin | null
  /** None of these origins. */
  excludeOrigins?: FileOrigin[]
  status?: StatusFilter
  storage?: StorageKind | null
  from?: string | null
  to?: string | null
  includeHidden?: boolean
  stackTopsOnly?: boolean
  /** Only this stack: its top and every file under it. */
  stack?: FileId | null
  sort?: FileSort
  descending?: boolean
  limit?: number | null
  offset?: number
  text?: string | null
  tag?: string | null
  person?: string | null
  place?: string | null
  unused?: boolean
}

export interface FilePage {
  files: FileEntry[]
  total: number
  /** How many files are under each listed file that tops a stack. */
  stackCounts?: Record<FileId, number>
}

export interface FolderInfo {
  name: string
  path: string
  items: number
  modifiedAt?: string | null
}

export interface FolderListing {
  dir: string
  state: FolderState
  folders: FolderInfo[]
  files: FileEntry[]
}

export interface UploadTicket {
  upload: string
  received: number
}

/** How far an upload got, for resuming it after a dropped connection. */
export interface UploadState {
  upload: string
  received: number
  size: number
  name: string
}

/** A change to what the person added. Fields left out are left alone. */
export interface FileUpdate {
  caption?: string | null
  tags?: string[] | null
  addTags?: string[]
  removeTags?: string[]
  /** 1..5; 0 clears it. */
  rating?: number | null
  favourite?: boolean | null
  hidden?: boolean | null
  people?: string[] | null
  addPeople?: string[]
  removePeople?: string[]
  /** `''` clears it. */
  place?: string | null
  /** Set a property, or remove it with null. */
  properties?: Record<string, PropValue | null>
  /** RFC 3339 to correct when it was taken; `''` goes back to the file's own. */
  takenAt?: string | null
}

export type RefKind = 'entry' | 'note' | 'message' | 'healthDocument' | 'meal' | 'item' | 'story'

export interface RefOwner {
  kind: RefKind
  id: string
}

/** "Used in": one record that refers to a file. */
export interface FileUse {
  owner: RefOwner
  title: string
  when?: string
  /** The conversation a message is in. */
  parent?: string
}

export interface KindUsage {
  kind: FileKind
  files: number
  bytes: number
}

export interface FilesUsage {
  files: number
  bytes: number
  byKind: KindUsage[]
  sealedFiles: number
  sealedBytes: number
  trashedFiles: number
  trashedBytes: number
  missingFiles: number
}

export interface Facet {
  name: string
  count: number
}

export interface FilesFacets {
  tags: Facet[]
  people: Facet[]
  places: Facet[]
  years: Facet[]
  cameras: Facet[]
}

export interface ScanReport {
  added: number
  changed: number
  moved: number
  missing: number
  returned: number
  unchanged: number
  unavailable?: boolean
  /** So much vanished at once that nothing was marked missing. */
  heldBack?: boolean
  errors?: string[]
}

/** `files_status`. */
export interface FilesStatus {
  supported: boolean
  state: FolderState
  settings: FilesSettings
  usage: FilesUsage
  scanning: boolean
  lastScan: string | null
  lastReport: ScanReport | null
  /** This caller is the shell on the vault's own machine: it may pick files
   *  by path and open them in another program. */
  local: boolean
  /** The server seals every file and never keeps one plain in a folder (a
   *  server holding several people's vaults): there is no "keep in folder"
   *  choice to offer. Absent from an older server. */
  sealsEverything?: boolean
}

/** `get_file`. */
export interface FileDetail {
  file: FileEntry
  uses: FileUse[]
  albums: Album[]
}

// ── Documents -- docs/plans/reading.md, docs/plans/extraction.md ───────
// A PDF, an EPUB, Markdown, text, a web page, an office file, a recording's
// transcript or a picture's description, in the files catalog, read into
// blocks. A block's index is the address of a place in a document:
// the reader marks every block it draws with it, the assistant reads by it,
// a search hit points at it. See `jatayu-core/src/documents.rs`.

export const DOC_FORMATS = [
  'pdf',
  'epub',
  'markdown',
  'text',
  'html',
  'docx',
  'pptx',
  'xlsx',
  'odt',
  'odp',
  'ods',
  'csv',
  'rtf',
  'audio',
  'video',
  'image',
] as const
export type DocFormat = (typeof DOC_FORMATS)[number]

/** How a format's words are got: parsed, listened to (a transcript), or
 *  looked at (a picture's description). Rust's `documents::Reading`; named
 *  apart here, where `Reading` is a tracker's recorded value. */
export type ReadingMode = 'parse' | 'listen' | 'look'

/** What a recording, a film or a picture is. */
export type ContentKind = 'music' | 'podcast' | 'audiobook' | 'recording' | 'video' | 'picture'

/** About a recording, a film or a picture. The file's tags are somebody
 *  else's words. */
export interface MediaFacts {
  kind: ContentKind
  durationMs?: number | null
  album?: string
  track?: number | null
  genre?: string
  /** How the words were got: "Transcribed by Parakeet V3". */
  source?: string
  /** False while a transcription is saved partway, or stopped early. */
  complete: boolean
  /** How far a transcription has listened, in ms. */
  doneMs: number
  /** What a picture is, in one word: "photo", "screenshot", "receipt"… */
  picture?: string
  people?: number | null
}

export const DOC_BLOCK_KINDS = [
  'heading',
  'paragraph',
  'quote',
  'listItem',
  'code',
  'image',
  'rule',
] as const
export type DocBlockKind = (typeof DOC_BLOCK_KINDS)[number]

/** One entry of a document's table of contents. Its title is the
 *  document's own words. */
export interface DocSection {
  title: string
  /** 1 for a top-level entry. */
  level: number
  page: number
  /** The block it starts at. */
  block: number
  /** The section it is inside, by index; absent at the top level. */
  parent?: number | null
  /** Where a recording's chapter begins, in ms. */
  atMs?: number | null
}

/** One file of an EPUB's reading order, or the whole of a Markdown, text or
 *  HTML document: what the reader loads at a time. A PDF has none. */
export interface DocChapter {
  firstBlock: number
  blocks: number
  href?: string
}

/** What a document says about itself. Somebody else's words, every one. */
export interface DocMeta {
  title: string
  authors: string[]
  language: string
  publisher: string
  published: string
  /** With their scheme: `isbn:9780141439518`, `doi:10.1038/nature12373`. */
  identifiers: string[]
  description: string
  subjects: string[]
  /** An EPUB's cover, as a path inside the file. */
  cover: string
}

/** Where somebody left off, kept in the file's properties. */
export interface ReaderPlace {
  page: number
  block?: number | null
}

/** What the reader opens on: everything about a document but its blocks. */
export interface DocOutline {
  file: FileId
  format: DocFormat
  pages: number
  meta: DocMeta
  sections: DocSection[]
  chapters: DocChapter[]
  /** How many blocks it has. */
  blocks: number
  words: number
  warnings: string[]
  position?: ReaderPlace | null
  /** Whether it is in the search index now. */
  indexed: boolean
  /** About a recording, a film or a picture. */
  media?: MediaFacts | null
}

/** One block as the reader draws it. */
export interface DocBlockView {
  index: number
  kind: DocBlockKind
  /** A heading's level; absent for anything else. */
  level?: number
  page: number
  /** HTML the service wrote itself from a fixed set of inline elements,
   *  with the file's own text escaped -- safe to put in the page as it is. */
  html: string
  /** A picture as a `data:` address; absent for anything else. */
  src?: string
  /** Where in a recording the block begins, in ms: shown as a time to play
   *  from. */
  atMs?: number | null
}

/** One chapter's blocks. */
export interface DocChapterView {
  file: FileId
  chapter: number
  firstBlock: number
  blocks: DocBlockView[]
}

/** One place a search found in one document. */
export interface DocHit {
  block: number
  page: number
  section?: number | null
  snippet: string
  score: number
  /** Where in a recording it was said, in ms. */
  atMs?: number | null
}

/** One passage the index found, in any document. */
export interface DocSearchHit {
  file: FileId
  block: number
  page: number
  /** The innermost section, as the document names it. */
  section: string
  snippet: string
  score: number
  /** Where in a recording it was said, in ms. */
  atMs?: number | null
}

export interface DocSearchPage {
  hits: DocSearchHit[]
  total: number
  /** Indexing is still under way, so more may match later. */
  indexing: boolean
  /** The offset to ask for the next page from -- not `offset + hits.length`,
   *  since hits for files no longer indexed are left out after the index
   *  answers. */
  nextOffset: number
}

export interface DocFailure {
  file: FileId
  reason: string
}

/** How the documents' search index stands. */
export interface DocIndexStatus {
  enabled: boolean
  indexed: number
  pending: number
  failed: DocFailure[]
  running: boolean
  lastPass?: string | null
  /** Recordings, films and pictures. */
  media: MediaIndexStatus
}

/** How transcribing recordings and describing pictures stand. */
export interface MediaIndexStatus {
  transcribed: number
  described: number
  waitingRecordings: number
  /** How long the waiting recordings are together, in ms. */
  waitingMs: number
  waitingPictures: number
  failed: number
  working: MediaWork[]
  /** Why recordings are not being transcribed now, when they cannot be. */
  listenBlocked?: string | null
  /** Why pictures are not being described now, when they cannot be. */
  lookBlocked?: string | null
}

/** One recording, film or picture being read now. */
export interface MediaWork {
  file?: FileId | null
  name: string
  reading: ReadingMode
  doneMs: number
  totalMs: number
}

/** Where one file's words stand, for its inspector. */
export type ContentsState = 'unsupported' | 'ready' | 'notYet' | 'waiting' | 'working' | 'failed'

/** What `file_contents` and `extract_file` answer. */
export interface FileContents {
  file: FileId
  format?: DocFormat | null
  state: ContentsState
  /** Why it is off, refused or failed. */
  reason?: string
  media?: MediaFacts | null
  /** The first words of its text (a description, a transcript's start).
   *  Somebody else's words. */
  excerpt?: string
  /** The words a picture shows. */
  textInPicture?: string
  /** A recording's chapters or a document's top sections. */
  sections: DocSection[]
  words: number
  doneMs: number
  totalMs: number
  indexed: boolean
}

// ── Health -- docs/plans/health.md ───────────────────────────────────────
//
// `jatayu_core::health`. Every value is in its metric's canonical unit
// (see `MetricEntry.unit`); `lib/health.ts` converts for display from
// `HealthUnits`. Times are RFC 3339 strings, dates `YYYY-MM-DD`, local
// times `HH:MM:SS`.

export type HealthSourceId = string
export type WorkoutId = string
export type MedicationId = string
export type DoseId = string
export type ConditionId = string
export type LabResultId = string
export type HealthDocumentId = string
export type AllergyId = string
export type FoodId = string
export type MealId = string

export type Metric =
  | 'steps'
  | 'walking_running_distance'
  | 'cycling_distance'
  | 'swimming_distance'
  | 'active_energy'
  | 'basal_energy'
  | 'exercise_time'
  | 'stand_time'
  | 'stand_hour'
  | 'flights_climbed'
  | 'time_in_daylight'
  | 'heart_rate'
  | 'resting_heart_rate'
  | 'walking_heart_rate'
  | 'heart_rate_variability'
  | 'heart_rate_recovery'
  | 'vo2_max'
  | 'respiratory_rate'
  | 'oxygen_saturation'
  | 'weight'
  | 'body_fat'
  | 'lean_body_mass'
  | 'bmi'
  | 'height'
  | 'waist_circumference'
  | 'body_temperature'
  | 'wrist_temperature'
  | 'blood_pressure_systolic'
  | 'blood_pressure_diastolic'
  | 'blood_glucose'
  | 'insulin_basal'
  | 'insulin_bolus'
  | 'dietary_energy'
  | 'dietary_carbs'
  | 'dietary_protein'
  | 'dietary_fat'
  | 'dietary_fiber'
  | 'dietary_sugar'
  | 'dietary_sodium'
  | 'dietary_caffeine'
  | 'water'
  | 'sleep_stage'
  | 'mindful_minutes'

export type MetricKind = 'cumulative' | 'discrete' | 'category'
export type MetricGroup =
  | 'activity'
  | 'heart'
  | 'respiratory'
  | 'body'
  | 'vitals'
  | 'metabolic'
  | 'nutrition'
  | 'sleep'
  | 'mind'

/** How samples add up. `inRange` bounds are whole canonical units. */
export type Stat =
  | { type: 'auto' }
  | { type: 'sum' }
  | { type: 'mean' }
  | { type: 'min' }
  | { type: 'max' }
  | { type: 'last' }
  | { type: 'count' }
  | { type: 'inRange'; low: number; high: number }

export type BucketSize = 'raw' | 'quarterHour' | 'hour' | 'day' | 'week' | 'month'

export interface MetricEntry {
  metric: Metric
  name: string
  /** The canonical unit every value of it is in. */
  unit: string
  kind: MetricKind
  group: MetricGroup
  stat: Stat
}

export interface SamplePoint {
  start: string
  end: string
  value: number
  source: string
}

export interface ManualReading {
  metric: Metric
  at: string
  value: number
  /** The unit `value` is in; empty is canonical. */
  unit: string
  /** The diastolic half, when `metric` is the systolic one. */
  second?: number | null
  tz: string
}

export interface SeriesQuery {
  metric: Metric
  from: string
  to: string
  tz: string
  bucket: BucketSize
  stat: Stat
}

export interface SeriesPoint {
  at: string
  value: number
  min?: number | null
  max?: number | null
  count: number
}

export interface SeriesResult {
  metric: Metric
  unit: string
  stat: Stat
  points: SeriesPoint[]
  latest?: SamplePoint | null
}

export type Connector =
  | 'appleExport'
  | 'healthAutoExport'
  | 'manual'
  /** This app on an iPhone, reading HealthKit. */
  | 'appleHealth'
  /** This app on an Android phone, reading Health Connect. */
  | 'healthConnect'

export interface AutomationSeen {
  id: string
  name: string
  period: string
  aggregation: string
  lastAt?: string | null
  lastCount: number
}

export interface SourceStatus {
  lastReceivedAt?: string | null
  newestSampleAt?: string | null
  lastError: string
  samplesTotal: number
  automations: AutomationSeen[]
  devices: string[]
}

export interface HealthSource {
  id: HealthSourceId
  connector: Connector
  name: string
  paused: boolean
  status: SourceStatus
  /** The registry id of the token minted for this source's phone push, empty
   *  when there is none. Written only by the vault. */
  tokenId: string
  createdAt: string
  updatedAt: string
}

/**
 * The headers Health Auto Export sends beside a push, as the server route
 * read them. Every one is optional: a hand-made `curl` sends none. Only the
 * route sends this -- no window does -- but it is on the wire, so it is here.
 */
export interface PushHeaders {
  automationId?: string
  automationName?: string
  automationPeriod?: string
  automationAggregation?: string
  sessionId?: string
}

export interface HealthIngestReport {
  samplesAdded: number
  samplesDuplicate: number
  samplesRejected: number
  workoutsAdded: number
  workoutsUpdated: number
  dosesAdded: number
  dosesUnmatched: number
  documentsAdded: number
  skipped: Record<string, number>
  first?: string | null
  last?: string | null
}

export interface ImportStatus {
  /** `idle`, `running`, `done`, `failed`, `cancelled`. */
  state: string
  fileName: string
  read: number
  total: number
  report: HealthIngestReport
  error: string
  startedAt?: string | null
  finishedAt?: string | null
}

/** What `health_push_setup` (a shell call) answers. */
export interface PushSetup {
  url: string
  /** Shown once. */
  token: string
  webOn: boolean
  problem: string
}

export interface HealthUnits {
  /** `mg/dL` or `mmol/L`. */
  glucose: string
  /** `kg` or `lb`. */
  weight: string
  /** `km` or `mi`. */
  distance: string
  /** `kcal` or `kJ`. */
  energy: string
  /** `C` or `F`. */
  temperature: string
  /** `cm` or `in`. */
  length: string
}

export interface ActivityGoals {
  moveKcal: number
  exerciseMin: number
  standHours: number
  steps: number
  sleepHours: number
}

export interface NutritionTargets {
  kcal?: number | null
  proteinG?: number | null
  carbsG?: number | null
  fatG?: number | null
  fiberG?: number | null
  sodiumMg?: number | null
  carbsPerMealG?: number | null
}

export interface HealthSettings {
  units: HealthUnits
  goals: ActivityGoals
  nutrition: NutritionTargets
  /** Source names, most trusted first. */
  priority: string[]
  priorityByMetric: Partial<Record<Metric, string[]>>
  glucoseLow?: number | null
  glucoseHigh?: number | null
  doseReminders: boolean
  staleHours: number
}

export interface HealthKeysInfo {
  fdcKeySet: boolean
  fdcKeyHint: string
}

export type Activity =
  | 'walking'
  | 'running'
  | 'cycling'
  | 'swimming'
  | 'hiking'
  | 'rowing'
  | 'elliptical'
  | 'stair_climbing'
  | 'strength_training'
  | 'functional_training'
  | 'core_training'
  | 'hiit'
  | 'yoga'
  | 'pilates'
  | 'dance'
  | 'martial_arts'
  | 'tennis'
  | 'soccer'
  | 'basketball'
  | 'golf'
  | 'cooldown'
  | 'mindfulness'
  | 'other'

export interface Workout {
  id: WorkoutId
  activity: Activity
  name: string
  start: string
  end: string
  offsetMin: number
  activeEnergyKcal?: number | null
  totalEnergyKcal?: number | null
  distanceM?: number | null
  elevationUpM?: number | null
  avgHr?: number | null
  maxHr?: number | null
  effort?: number | null
  indoor?: boolean | null
  source: string
  sourceId?: HealthSourceId | null
  externalId: string
  route?: BlobId | null
  note: string
  key: string
  /** Deleted by the person, kept so the key still matches when the phone
   *  sends it again. Left out of every list and report. */
  hidden: boolean
  createdAt: string
  updatedAt: string
}

export interface RoutePoint {
  at: string
  lat: number
  lon: number
  alt?: number | null
}

export interface WorkoutDetail {
  workout: Workout
  heartRate: SamplePoint[]
  route: RoutePoint[]
}

export type MedKind = 'prescription' | 'overTheCounter' | 'supplement'
export type MedStatus = 'active' | 'paused' | 'stopped'

/** `times` are local `HH:MM:SS`; `days` 1 = Monday .. 7 = Sunday. */
export type MedSchedule =
  | { type: 'daily'; times: string[] }
  | { type: 'weekly'; days: number[]; times: string[] }
  | { type: 'everyNDays'; n: number; from: string; times: string[] }
  | { type: 'asNeeded' }

export type MedRule =
  | { type: 'emptyStomach'; minutes: number }
  | { type: 'withFood'; minutes: number }
  | { type: 'apartFrom'; tags: string[]; hours: number }

export interface DoseChange {
  on: string
  dose: number
  strength: string
  note: string
}

export interface Supply {
  remaining: number
  refillDays: number
  lastRefill?: string | null
}

export interface Code {
  system: string
  code: string
  display: string
}

export interface Medication {
  id: MedicationId
  name: string
  kind: MedKind
  form: string
  strength: string
  dose: number
  doseUnit: string
  schedule: MedSchedule
  rules: MedRule[]
  tags: string[]
  status: MedStatus
  started?: string | null
  stopped?: string | null
  stopReason: string
  history: DoseChange[]
  conditionIds: ConditionId[]
  prescriber: string
  pharmacy: string
  supply?: Supply | null
  remind: boolean
  codes: Code[]
  sourceNames: string[]
  notes: string
  sortOrder: number
  createdAt: string
  updatedAt: string
}

export type DoseStatus = 'taken' | 'skipped' | 'missed'
export type DoseOrigin = 'manual' | 'reminder' | 'source' | 'assistant'

export interface Dose {
  id: DoseId
  medicationId: MedicationId
  scheduledAt?: string | null
  at: string
  status: DoseStatus
  amount?: number | null
  origin: DoseOrigin
  note: string
  key: string
  /** A source's dose event the person deleted, kept so its key still matches
   *  when the phone sends it again. Left out of every list. */
  hidden: boolean
  createdAt: string
  updatedAt: string
}

export interface DueDose {
  medicationId: MedicationId
  name: string
  dueAt: string
  dose?: Dose | null
  overdue: boolean
}

export interface RuleAlert {
  medicationId: MedicationId
  at: string
  rule: MedRule
  message: string
  mealId?: MealId | null
  otherMedicationId?: MedicationId | null
}

export interface Adherence {
  due: number
  taken: number
  skipped: number
  missed: number
  onTime: number
}

export type AllergyKind = 'drug' | 'food' | 'environment' | 'other'
export type Severity = 'mild' | 'moderate' | 'severe'

export interface Allergy {
  id: AllergyId
  substance: string
  kind: AllergyKind
  reaction: string
  severity: Severity
  noted?: string | null
  notes: string
  createdAt: string
  updatedAt: string
}

export type TemplateKey = 'type1Diabetes' | 'type2Diabetes' | 'hypothyroidism'
export type ConditionStatus = 'active' | 'remission' | 'resolved'

export type Measure = { type: 'metric'; metric: Metric; stat: Stat } | { type: 'lab'; code: string }

export interface CareTarget {
  label: string
  measure: Measure
  low?: number | null
  high?: number | null
  useReferenceRange: boolean
  windowDays: number
  note: string
}

export interface LabSchedule {
  code: string
  name: string
  everyDays: number
  afterChangeDays?: number | null
  afterChangeTag: string
}

export interface CarePlan {
  watch: Measure[]
  targets: CareTarget[]
  labs: LabSchedule[]
  /** Timing rules suggested for medications carrying each tag. */
  medRules: Record<string, MedRule[]>
  trackerIds: TrackerId[]
  templateVersion: number
}

export interface Condition {
  id: ConditionId
  name: string
  template?: TemplateKey | null
  status: ConditionStatus
  diagnosed?: string | null
  codes: Code[]
  plan: CarePlan
  notes: string
  createdAt: string
  updatedAt: string
}

export interface TemplateInfo {
  key: TemplateKey
  name: string
  summary: string
  version: number
  plan: CarePlan
  symptoms: string[]
  codes: Code[]
}

export interface TemplateChoice {
  plan?: CarePlan | null
  symptoms: string[]
  diagnosed?: string | null
}

export interface TargetStanding {
  target: CareTarget
  value?: number | null
  at?: string | null
  /** `met`, `notMet`, `unknown`. */
  state: string
}

export interface LabDue {
  schedule: LabSchedule
  last?: string | null
  due?: string | null
  reason: string
  overdue: boolean
}

export interface ConditionReport {
  condition: Condition
  targets: TargetStanding[]
  labsDue: LabDue[]
  medications: Medication[]
  adherence: Adherence
  alerts: RuleAlert[]
}

export type LabFlag = 'none' | 'normal' | 'low' | 'high' | 'abnormal' | 'critical'
export type LabOrigin = 'manual' | 'extracted' | 'fhir'

export interface LabResult {
  id: LabResultId
  code: string
  name: string
  value?: number | null
  text: string
  unit: string
  refLow?: number | null
  refHigh?: number | null
  refText: string
  flag: LabFlag
  collected: string
  collectedAt?: string | null
  lab: string
  panel: string
  documentId?: HealthDocumentId | null
  origin: LabOrigin
  note: string
  createdAt: string
  updatedAt: string
}

export interface LabTrend {
  /** LOINC code, or `name:<lower-cased name>`. */
  key: string
  name: string
  unit: string
  results: LabResult[]
}

export type DocKind =
  | 'labReport'
  | 'visitNote'
  | 'imaging'
  | 'discharge'
  | 'prescription'
  | 'immunization'
  | 'insurance'
  | 'fhir'
  | 'ecg'
  | 'other'

/** One of a document's pages: a file in the files catalog, sealed as
 *  Health's. Name, type and size are the catalog's when it was added. */
export interface DocFile {
  file: FileId
  name: string
  mime: string
  size: number
}

/** What a connector sent for a document (a FHIR resource's JSON, an ECG's
 *  CSV), sealed in the vault as it arrived. Not a file in the catalog. */
export interface DocSource {
  blob: BlobId
  name: string
  mime: string
  size: number
}

export interface FhirEntry {
  resourceType: string
  display: string
  date?: string | null
  codes: Code[]
  value: string
}

export type ExtractionState = 'none' | 'running' | 'proposed' | 'done' | 'failed'

export interface HealthDocument {
  id: HealthDocumentId
  title: string
  kind: DocKind
  date?: string | null
  provider: string
  /** What somebody added: its pages, in order. */
  files: DocFile[]
  /** What a connector sent, when one brought it. */
  source?: DocSource
  text: string
  fhir: FhirEntry[]
  extraction: ExtractionState
  extractionError: string
  pendingLabs: LabResult[]
  conditionIds: ConditionId[]
  externalId: string
  notes: string
  createdAt: string
  updatedAt: string
}

export interface Nutrients {
  kcal: number
  proteinG: number
  carbsG: number
  fatG: number
  fiberG?: number | null
  sugarG?: number | null
  satFatG?: number | null
  sodiumMg?: number | null
  extra: Record<string, number>
}

export interface Serving {
  name: string
  grams: number
}

export type FoodSource =
  | { type: 'own' }
  | { type: 'usda'; fdcId: number }
  | { type: 'openFoodFacts'; code: string }
  | { type: 'recipe'; itemId: ItemId }
  | { type: 'estimate' }

export interface Food {
  id: FoodId
  name: string
  brand: string
  barcode: string
  source: FoodSource
  /** Per 100 g (or 100 ml). */
  per100g: Nutrients
  servings: Serving[]
  favorite: boolean
  lastUsed?: string | null
  useCount: number
  createdAt: string
  updatedAt: string
}

export interface FoodHit {
  food: Food
  /** `mine`, `usda`, `openFoodFacts`. */
  origin: string
}

export type MealSlot = 'breakfast' | 'lunch' | 'dinner' | 'snack'

export interface MealItem {
  foodId?: FoodId | null
  name: string
  amount: number
  unit: string
  grams?: number | null
  nutrients: Nutrients
  estimated: boolean
  /** Why this item should be looked at before it is believed (what else it
   *  might be, the range its portion could be in, or that its energy and
   *  nutrients disagree). Left out when there is none. */
  doubt?: string
}

export interface Meal {
  id: MealId
  at: string
  offsetMin: number
  slot: MealSlot
  name: string
  items: MealItem[]
  /** A photograph of the plate: a sealed file in the files catalog. */
  photo?: FileId | null
  note: string
  createdAt: string
  updatedAt: string
}

export interface NutritionDay {
  date: string
  logged: Nutrients
  imported: Nutrients
  meals: number
}

export interface MealResponse {
  mealId: MealId
  baseline?: number | null
  peak?: number | null
  peakAfterMin?: number | null
  rise?: number | null
  recoveredAfterMin?: number | null
  iauc?: number | null
  points: SamplePoint[]
  carbsG: number
}

export interface ActivityDay {
  date: string
  activeKcal: number
  exerciseMin: number
  standHours: number
  steps: number
  distanceM: number
  flights: number
  restingHr?: number | null
  hrvMs?: number | null
  workouts: number
}

export type SleepStage = 'inBed' | 'awake' | 'asleep' | 'core' | 'deep' | 'rem'

export interface SleepSegment {
  stage: SleepStage
  start: string
  end: string
}

export interface SleepNight {
  date: string
  inBedStart?: string | null
  sleepStart?: string | null
  sleepEnd?: string | null
  asleepMin: number
  inBedMin: number
  awakeMin: number
  coreMin: number
  deepMin: number
  remMin: number
  efficiency?: number | null
  hr?: number | null
  hrvMs?: number | null
  respiratoryRate?: number | null
  score?: number | null
  scoreParts: Record<string, number>
  segments: SleepSegment[]
}

export interface AgpSlot {
  minute: number
  p5: number
  p25: number
  p50: number
  p75: number
  p95: number
}

export interface GlucoseEvent {
  start: string
  end: string
  extreme: number
  /** `low`, `veryLow`, `high`, `veryHigh`. */
  kind: string
}

export interface GlucoseReport {
  from?: string | null
  to?: string | null
  readings: number
  coverage: number
  mean?: number | null
  gmi?: number | null
  cv?: number | null
  veryLow: number
  low: number
  inRange: number
  high: number
  veryHigh: number
  agp: AgpSlot[]
  events: GlucoseEvent[]
}

export interface DayTimeline {
  date: string
  glucose: SamplePoint[]
  heartRate: SeriesPoint[]
  meals: Meal[]
  doses: Dose[]
  insulin: SamplePoint[]
  workouts: Workout[]
  sleep: SleepSegment[]
}

export interface Latest {
  metric: Metric
  value: number
  at: string
  source: string
  previous?: number | null
}

export interface HealthDay {
  date: string
  activity: ActivityDay
  goals: ActivityGoals
  sleep?: SleepNight | null
  latest: Latest[]
  dosesDue: DueDose[]
  nutrition: NutritionDay
  workouts: Workout[]
  glucose?: GlucoseReport | null
  alerts: RuleAlert[]
  labsDue: LabDue[]
  staleSources: HealthSource[]
}

export interface VisitBrief {
  markdown: string
  since: string
  conditionId?: ConditionId | null
}

// ── Connections ─────────────────────────────────────────────────────────
//
// MCP servers the assistant may use -- Slack, Linear, GitHub, Chrome, ... --
// each signed in as one account. Mirrors `jatayu_core::connection` and
// `jatayu_service::domains::connections`. See `docs/plans/connections.md`.

export type ConnectionId = string

/** Header or environment values, by name. Only ever sent, never read back. */
export type ConnectionValues = Record<string, string>

/** How the client reaches a server. Header and variable values are sealed
 *  apart; only their names are here. */
export type ConnectionTransport =
  | { type: 'http'; url: string; headers: string[] }
  | { type: 'stdio'; command: string; args: string[]; env: string[]; cwd?: string | null }

/** How a connection signs in, beyond any headers or variables it names. */
export type ConnectionAuth =
  | { type: 'none' }
  | { type: 'bearer' }
  | {
      type: 'oAuth'
      /** The person's own client, for a service that does not register one
       *  itself (Slack, Google, GitHub). `null` registers one at sign-in. */
      clientId?: string | null
      /** Empty asks for what the server suggests. */
      scopes: string[]
      /** A fixed loopback port, for a provider that matches redirect
       *  addresses exactly. */
      redirectPort?: number | null
    }

/** What happens when the assistant calls a tool. */
export type ToolPolicy = 'allow' | 'ask' | 'off'

export interface McpConnection {
  id: ConnectionId
  name: string
  preset?: string | null
  transport: ConnectionTransport
  auth: ConnectionAuth
  enabled: boolean
  /** Routines and background jobs may use it. */
  unattended: boolean
  /** The person's choice per tool, by name; a tool not here follows its
   *  own hints (read-only runs, everything else asks). */
  policies: Record<string, ToolPolicy>
  createdAt: string
  updatedAt: string
}

/** A tool's own annotations. Claims, not guarantees. */
export interface ToolHints {
  readOnly?: boolean | null
  destructive?: boolean | null
  idempotent?: boolean | null
  openWorld?: boolean | null
}

export interface RemoteTool {
  name: string
  title?: string | null
  description: string
  inputSchema: unknown
  hints: ToolHints
}

export interface ConnectionServerInfo {
  name: string
  version: string
  protocolVersion: string
  instructions?: string | null
}

export interface ConnectionState {
  server?: ConnectionServerInfo | null
  tools: RemoteTool[]
  toolsAt?: string | null
  lastOk?: string | null
  lastError?: string | null
  needsSignIn: boolean
}

/** Which secrets are set: names and yes/no, never values. */
export interface ConnectionSecretsSet {
  bearer: boolean
  headers: string[]
  env: string[]
  clientSecret: boolean
  signedIn: boolean
  expiresAt?: string | null
}

export type ConnectionStatus = 'off' | 'needsSetup' | 'needsSignIn' | 'error' | 'ready' | 'unknown'

export interface ConnectionView {
  connection: McpConnection
  state: ConnectionState
  secrets: ConnectionSecretsSet
  status: ConnectionStatus
  /** A client is open to it right now. */
  live: boolean
}

export type ConnectionNeedKind = 'clientId' | 'clientSecret' | 'token' | 'header' | 'env'

export interface ConnectionPresetNeed {
  kind: ConnectionNeedKind
  /** The header or variable name, for `header` and `env`. */
  name?: string | null
  label: string
  help: string
  optional: boolean
}

export interface ConnectionPreset {
  key: string
  name: string
  description: string
  transport: ConnectionTransport
  auth: ConnectionAuth
  needs: ConnectionPresetNeed[]
  help: string
  helpUrl?: string | null
}

export interface ConnectionsView {
  connections: ConnectionView[]
  presets: ConnectionPreset[]
}

/** Secrets to change. A field left out is left alone; an empty string
 *  removes that secret (for `headers` and `env`, that one name's value). */
export interface ConnectionSecretsPatch {
  bearer?: string
  headers?: ConnectionValues
  env?: ConnectionValues
  clientSecret?: string
}

export interface BegunConnectionSignIn {
  signInId: string
  url: string
}

// ── The assistant's day ──────────────────────────────────────────────────
// `jatayu_core::agent::proactive`: the assistant as part of the person's
// life, while it dreams. See docs/plans/behaviour-change.md.

/** How hard the assistant pushes. */
export type Push = 'gentle' | 'steady' | 'firm'

/** Which priority. */
export type PriorityHorizon = 'month' | 'week' | 'day'

/** One priority as said, and when. */
export interface Stated {
  text: string
  setOn: string
  at: string
}

export interface StatedPriorities {
  month?: Stated | null
  week?: Stated | null
  day?: Stated | null
}

/** A priority as it reads today. `fresh` is false when left over from an earlier month/week/day. */
export interface CurrentPriority {
  text: string
  setOn: string
  fresh: boolean
}

export interface CurrentPriorities {
  month?: CurrentPriority | null
  week?: CurrentPriority | null
  day?: CurrentPriority | null
}

/** Days when habits are not expected: they drop out of streaks, and the assistant lets the person be. */
export interface Pause {
  from: string
  /** Inclusive. */
  to: string
  why?: string
}

export type ContactChannel = 'desktop' | 'phone' | 'voice' | 'call' | 'silent'
export type ContactFloor = 'start' | 'end'
export type ContactOutcome = 'held' | 'sent' | 'answered' | 'ignored' | 'failed'

/** One time the assistant reached them, and what came of it. */
export interface Contact {
  id: string
  at: string
  channel: ContactChannel
  text: string
  spoken?: string | null
  choices?: string[]
  /** The assistant's own reason for this moment, place and way. */
  whyNow: string
  about?: string | null
  floor?: ContactFloor | null
  expectsReply: boolean
  outcome: ContactOutcome
  answer?: string | null
  settledAt?: string | null
}

export interface NextWake {
  at: string
  reason: string
}

export interface DayBounds {
  date: string
  first: string
  last: string
}

export interface Usual {
  /** `HH:MM:SS` */
  first: string
  last: string
  days: number
}

export interface DeskSeen {
  lastActive?: string | null
  activeNow: boolean
  idleMinutes?: number | null
  windowFocused: boolean
  app?: string | null
  locked: boolean
  micInUse: boolean
  dnd: boolean
}

export interface EventLine {
  title: string
  start: string
  end: string
  attendees: number
}

export interface Gap {
  start: string
  end: string
  minutes: number
}

export interface ChannelRate {
  channel: ContactChannel
  sent: number
  answered: number
}

export interface DayBudget {
  checksLeft: number
  deepLeft: number
  contactsLeft: number
}

export interface FloorStatus {
  start: boolean
  end: boolean
}

/** Everything the assistant can sense right now. */
export interface Situation {
  at?: string | null
  local: string
  desk: DeskSeen
  remoteSeen?: string | null
  chatSeen?: string | null
  voiceOpen: boolean
  chatReady: boolean
  inEvent?: EventLine | null
  nextEvent?: EventLine | null
  gaps: Gap[]
  today?: DayBounds | null
  usual?: Usual | null
  quietNow: boolean
  callsAllowedNow: boolean
  floor: FloorStatus
  contactsToday: number
  answeredToday: number
  lastContact?: Contact | null
  rates: ChannelRate[]
  budget: DayBudget
  paused: boolean
}

/** The picture note, as shown. */
export interface PictureView {
  noteId: string
  title: string
  markdown: string
  updatedAt: string
}

/**
 * `assistantDay`: the assistant's day in one read -- the priorities and pauses
 * About you draws, the picture What it remembers draws, and today's contacts,
 * its next look and what it senses, which What it did draws.
 */
export interface AssistantDay {
  /** Whether it is proactive at all: the assistant on, and dreaming. */
  on: boolean
  stated: StatedPriorities
  priorities: CurrentPriorities
  pauses: Pause[]
  picture?: PictureView | null
  /** Today's and yesterday's, newest first. */
  contacts: Contact[]
  nextWake?: NextWake | null
  /** Newest first. */
  days: DayBounds[]
  usual?: Usual | null
  situation: Situation
  /** The nightly dream, whose daytime run "think now" queues. */
  routineId?: string | null
  thread?: string | null
}

// ── Feedback ─────────────────────────────────────────────────────────────
//
// The assistant as mentor: one small thing to try, grounded in what it
// noticed, at most as often as the person allows. Kept in the assistant's
// book. Mirrors `jatayu_core::agent::growth`; see `docs/plans/growth.md`.

export const GROWTH_CADENCES = ['off', 'weekly', 'fewAWeek', 'daily'] as const
/** How often feedback may come: a ceiling, never a quota. */
export type GrowthCadence = (typeof GROWTH_CADENCES)[number]

/** Where the assistant may look for feedback. Journal and health start off. */
export interface GrowthSources {
  mail: boolean
  meetings: boolean
  reading: boolean
  people: boolean
  habits: boolean
  time: boolean
  journal: boolean
  health: boolean
  /** How they communicate: their own words in mail, meetings and chats, read for patterns nightly. */
  writing: boolean
  /** Tasks planned against done, what keeps being put off, time set aside against what happened. */
  planning: boolean
  /** Promises made and kept, replies owed, delegated work, who reaches out. */
  followThrough: boolean
  /** Meeting load, switching between applications, the longest stretch on one thing. */
  focus: boolean
}

/** `AgentSettings.growth`. */
export interface GrowthSettings {
  cadence: GrowthCadence
  sources: GrowthSources
}

export const GROWTH_SOURCES = [
  'mail',
  'meetings',
  'reading',
  'people',
  'habits',
  'time',
  'journal',
  'health',
  'writing',
  'planning',
  'followThrough',
  'focus',
  'life',
] as const
/** What a note was drawn from; `life` is what they told the assistant themselves. */
export type GrowthSource = (typeof GROWTH_SOURCES)[number]

/** What a note is about, so it can be shown where it matters. */
export type GrowthAbout =
  | { type: 'person'; email: string; name?: string | null }
  | { type: 'meeting'; noteId: NoteId; title: string }
  | { type: 'story'; key: string; title: string }

export const GROWTH_STATUSES = [
  'offered',
  'trying',
  'helped',
  'notHelpful',
  'dismissed',
  'ignored',
] as const
/** Where a note stands. */
export type GrowthStatus = (typeof GROWTH_STATUSES)[number]

export const GROWTH_RESPONSES = ['try', 'notForMe', 'helped', 'notHelpful', 'stillTrying'] as const
/** The person's answer to a note, from a button. */
export type GrowthResponse = (typeof GROWTH_RESPONSES)[number]

/** One thing the person is working on, in their words. */
export interface GrowthFocus {
  id: string
  text: string
  /** YYYY-MM-DD. */
  setOn: string
}

/** One piece of feedback. */
export interface GrowthNote {
  id: string
  at: string
  /** The owner's day it was offered for, YYYY-MM-DD. */
  day: string
  source: GrowthSource
  /** A few words: "concise replies". */
  theme: string
  /** What the assistant noticed: the evidence. */
  observation: string
  /** The one small thing to try. */
  suggestion: string
  about?: GrowthAbout | null
  /** The focus it serves, by id. */
  focus?: string | null
  /** A check before sending to offer, as one tap that adds it to Mail writing's checks. */
  sendCheck?: string | null
  /** When it is looked back on, YYYY-MM-DD; set once they try it. */
  checkOn?: string | null
  /** The day they first said they would try it, YYYY-MM-DD. */
  triedOn?: string | null
  checkDays: number
  status: GrowthStatus
  answeredAt?: string | null
  /** What the look back found, in the assistant's words. */
  outcome?: string | null
  settledAt?: string | null
}

/** The week's one theme. */
export interface GrowthTheme {
  text: string
  why: string
  /** YYYY-MM-DD, the week's first day. */
  weekOf: string
  at: string
}

/** The month looked back on. */
export interface GrowthReview {
  markdown: string
  /** YYYY-MM-DD, the month's first day. */
  month: string
  at: string
}

/** `growth`: feedback in one read -- About you, the Home card and the hints. */
export interface GrowthView {
  /** Whether feedback can come at all: the assistant on, dreaming, and feedback not off. */
  on: boolean
  settings: GrowthSettings
  focus: GrowthFocus[]
  /** Today's note, still waiting for an answer. */
  current?: GrowthNote | null
  /** Being tried, with the look back due. */
  due: GrowthNote[]
  /** Being tried. */
  trying: GrowthNote[]
  /** The last thirty days, newest first. */
  recent: GrowthNote[]
  week?: GrowthTheme | null
  review?: GrowthReview | null
  /** Themes turned down enough to be dropped. */
  dropped: string[]
  /** The latest nightly read of how they write, while writing is a source. */
  writing?: WritingReview | null
}

export const WRITING_CHANNELS = ['mail', 'meetings', 'chat'] as const
/** Where their words were written. */
export type WritingChannel = (typeof WRITING_CHANNELS)[number]

export const WRITING_KINDS = ['clarity', 'structure', 'grammar', 'tone', 'length', 'other'] as const
/** What kind of writing pattern it is. */
export type WritingKind = (typeof WRITING_KINDS)[number]

/** One recurring pattern in how they write. */
export interface WritingPattern {
  kind: WritingKind
  pattern: string
  /** How many samples showed it, out of `of`. */
  count: number
  of: number
  channels: WritingChannel[]
  /** Short quotes of their own words. */
  examples: string[]
  suggestion: string
}

/** Something they said they would do. */
export interface WritingPromise {
  what: string
  to?: string | null
  /** YYYY-MM-DD, when they said by when. */
  due?: string | null
  /** YYYY-MM-DD. */
  madeOn: string
  channel: WritingChannel
  thread?: string | null
  note?: NoteId | null
}

/** One night's read of how they write: patterns and promises, over seven days. */
export interface WritingReview {
  /** YYYY-MM-DD, the owner's day it was made. */
  day: string
  at: string
  from: string
  to: string
  samples: { mail: number; meetings: number; chat: number }
  patterns: WritingPattern[]
  promises: WritingPromise[]
}

/** `talk_stats`: the person's part in one meeting, from its transcript. */
export interface TalkStats {
  minutes: number
  speakers: number
  /** 0 to 1. */
  yourShare: number
  yourWords: number
  theirWords: number
  yourQuestions: number
  theirQuestions: number
  /** Longest stretch talking alone, in minutes. */
  longestMinutes: number
}

/**
 * The owner's recorded voice, for the desktop's microphone filter: a desk of
 * theirs connected from another computer asks for it (`owner_voice`).
 * Biometric -- never shown, only handed to the shell.
 */
export interface OwnerVoice {
  centroids: number[][]
  /** Base64 of little-endian 16-bit samples. */
  sample?: string | null
}

/** The tray's current or next meeting (`tray_summary`). */
export interface MeetingLine {
  text: string
  title: string
  joinUrl?: string | null
}

/** The tray's lines, worked out where the vault is (`tray_summary`). */
export interface TraySummary {
  assistant?: string | null
  meeting?: MeetingLine | null
}

/**
 * A recovery code, as `set_recovery_code` and `reset_password_with_recovery`
 * answer it: shown to the person once, never kept anywhere else.
 */
export interface RecoveryIssued {
  code: string
}

/** One file as the desktop mirror compares it with its own folder. */
export interface MirrorRow {
  id: string
  /** The mirror path, `/`-separated and relative. */
  path: string
  size: number
  /** BLAKE3 of the contents, lowercase hex; empty when never read. */
  hash: string
  sealed: boolean
  /** A plain file the server's folder has lost: never acted on from either side. */
  missing: boolean
}

/** One page of the mirror index (`list_file_index`), ordered by id. */
export interface MirrorPage {
  rows: MirrorRow[]
  /** The id to pass as `after` for the next page; `null` on the last. */
  next?: string | null
  /** Whether sealed files are in the index: true only on a shared server. */
  includeSealed: boolean
}

/** A person's month in the server's models (`usage_this_month`); see `usage.ts`. */
export type UsageSummary = import('./usage').UsageSummary

// ---- setting up (crates/jatayu-core/src/setup.rs) ----------------------------

/** Who will use this Jatayu -- `Audience` in `setup.rs`. */
export type Audience = 'justMe' | 'household'

/** Somebody in the family, as the interview asks for them. */
export interface FamilyMember {
  name: string
  /** The person's own word: "Partner", "Daughter". */
  relationship: string
  /** `YYYY-MM-DD`, or `MM-DD` without a year; empty when not said. */
  birthday: string
}

/**
 * The interview's answers -- `InterviewAnswers` in `setup.rs`. Chips are ids the
 * interface names; everything else is the person's words. Every field may be
 * empty.
 */
export interface InterviewAnswers {
  callMe: string
  /** Roughly where they live: About you's location, which the weather reads. */
  city: string
  tone: string[]
  /** 'gentle' | 'steady' | 'firm', or empty. */
  push: string
  dislikes: string
  language: string
  interests: string[]
  interestsMore: string
  /** `HH:MM` or empty. */
  wake: string
  sleep: string
  /** 'mon' ... 'sun'. */
  workDays: string[]
  workStart: string
  workEnd: string
  scheduleMore: string
  family: FamilyMember[]
  familyMore: string
  /** One thing to a line. */
  priorities: string
  hobbies: string[]
  hobbiesMore: string
  soulMore: string
}

/** How far the setup wizard has got -- `SetupProgress` in `setup.rs`. */
export interface SetupProgress {
  done: string[]
  skipped: string[]
  finished: boolean
  dismissed: boolean
  audience: Audience
  devices: boolean
  /** App section ids switched off; the journal is never among them. */
  appsOff: string[]
  answers?: InterviewAnswers
  updatedAt?: string
}

export interface DraftGoal {
  title: string
  area: string
}

export interface DraftHabit {
  name: string
  /** 1..=7. */
  perWeek: number
}

/** What the model made of the answers -- `InterviewDraft` in `setup.rs`. */
export interface InterviewDraft {
  soul: string
  about: string
  month: string
  goals: DraftGoal[]
  habits: DraftHabit[]
}

/** Which kind of model a provider's list is read for -- `ModelKind` in `modellist.rs`. */
export type ModelKind = 'chat' | 'decision' | 'transcription' | 'speech' | 'image'

/** One model a provider offers. */
export interface ModelChoice {
  id: string
  name: string
  /** The voices a speech model offers, when the provider says. */
  voices?: string[]
}

export interface GpuInfo {
  name: string
  freeBytes: number
}

/** What this machine has for local models. */
export interface MachineInfo {
  memoryBytes: number | null
  cpus: number
  gpus: GpuInfo[]
}

/** A Jatayu server found nearby -- `jatayu_server::discovery::FoundServer`. */
export interface FoundServer {
  name: string
  /** `host:port`. */
  host: string
  /**
   * How it was found. `tailnet` is a machine logged in to the tailnet as the
   * same person, untagged and not shared in, and may be paired by code.
   * `tailnet-other` (another person's, tagged or shared in) and `lan` need
   * the pairing link, which carries the certificate's fingerprint.
   */
  via: 'lan' | 'tailnet' | 'tailnet-other'
  fingerprint: string
  multiUser: boolean
  locked: boolean
}

// ---- Recently deleted (`jatayu_core::trash`) --------------------------------

/** What kind of thing an entry in Recently deleted holds. */
export type TrashKind =
  | 'note'
  | 'template'
  | 'writingAssist'
  | 'entry'
  | 'journal'
  | 'project'
  | 'task'
  | 'block'
  | 'goal'
  | 'area'
  | 'tracker'
  | 'reading'
  | 'memory'
  | 'skill'
  | 'routine'
  | 'conversation'
  | 'shelf'
  | 'item'
  | 'log'
  | 'album'
  | 'medication'
  | 'dose'
  | 'allergy'
  | 'condition'
  | 'lab'
  | 'meal'
  | 'food'
  | 'workout'
  | 'moneyCategory'
  | 'moneyRule'
  | 'event'

/** One thing in Recently deleted, as the list shows it. */
export interface TrashSummary {
  id: TrashId
  kind: TrashKind
  /** The id the record had, and will have again once put back. */
  recordId: string
  title: string
  /** What else went with it: "with 5 tasks". */
  detail?: string
  deletedAt: string
  /** When it will be deleted for good. Absent when nothing is ever purged. */
  purgeAt?: string
}

/** What the phone app sends to `record_phone_health`: Health Connect's or
 *  HealthKit's records as read on the phone, mapped to metrics on the
 *  computer (`jatayu_core::health::connect::phone`). Only the phone shell
 *  sends it; the interface never builds one. */
export interface PhoneHealthBatch {
  platform: 'ios' | 'android'
  records: PhoneRecord[]
  workouts: PhoneWorkout[]
  /** Readings the phone sent before and takes back, each exactly as it was
   *  sent, because the record they came from changed there. Only Android
   *  sends any; a HealthKit sample never changes once written. */
  retract?: PhoneRecord[]
}

/** One reading: an iOS HealthKit type identifier or an Android record kind. */
export interface PhoneRecord {
  kind: string
  /** RFC 3339. */
  start: string
  /** RFC 3339; the same as `start` for an instant. */
  end: string
  value: number
  /** Empty: the metric's own unit. */
  unit: string
  /** The app or device that wrote it. */
  source: string
  /** The UTC offset at `start`, in minutes. */
  offsetMin: number
  /** iOS insulin: 1 basal, 2 bolus. */
  meta?: number | null
}

/** One workout: an iOS activity type's raw value, or an Android activity name. */
export interface PhoneWorkout {
  activity: string
  name: string
  start: string
  end: string
  offsetMin: number
  activeEnergyKcal?: number | null
  totalEnergyKcal?: number | null
  distanceM?: number | null
  avgHr?: number | null
  maxHr?: number | null
  indoor?: boolean | null
  source: string
  externalId: string
}

// ── The phone's own half ─────────────────────────────────────────────
//
// What only the phone app can do: send its app usage to Screen time, enforce
// Screen time's limits on the phone, and send Health Connect's or HealthKit's
// data to Health. Answered by the phone shell itself (`phone_*`), never by
// the computer. See docs/plans/phone.md.

/** Something the phone's system has to be asked for, or a page of its
 *  settings the person has to be sent to. */
export type PhonePermission =
  'usageAccess' | 'overlay' | 'notifications' | 'battery' | 'familyControls' | 'health'

/** What the phone asks with to open the app: its own face, finger or
 *  passcode. `biometrics` is Android, which does not say which. */
export type AppLockMethod = 'faceId' | 'touchId' | 'opticId' | 'biometrics' | 'passcode'

/** The phone's app lock as the shell answers it, to every `app_lock_*`
 *  command alike (`docs/plans/app-lock.md`). */
export interface AppLockView {
  /** Which of two views is the newer: they may arrive in either order. */
  seq: number
  /** Turned on in Settings. */
  on: boolean
  /** How long the app may be away before it asks again; 0 is every time. */
  afterSeconds: number
  /** Covered, and waiting for the person. */
  locked: boolean
  /** What it asks with; null when this phone cannot ask at all. */
  method: AppLockMethod | null
  /** Why it cannot, in a sentence for a person. */
  reason: string | null
}

export type PhoneFeatureName = 'usage' | 'guard' | 'health'

export interface PhoneFeature {
  /** The person turned it on here. */
  enabled: boolean
  /** This phone can do it at all. */
  available: boolean
  /** ...and the system allows it. */
  permitted: boolean
  /** The last sync that did this, RFC 3339. */
  lastAt?: string
  /** Why the last attempt failed, in a sentence; absent when it worked. */
  lastError?: string
}

export interface PhoneStatus {
  platform: 'android' | 'ios'
  /** The name this phone's app usage is filed under in Screen time. */
  device: string
  usage: PhoneFeature
  guard: PhoneFeature & {
    /** What the guard still needs, each a button to the system's page. */
    missing: PhonePermission[]
    /** On and enforcing. */
    running: boolean
    /** How many limits it is enforcing on this phone. */
    limits: number
    /** iPhone: what was chosen there for each limit id ("3 apps, 1 category"). */
    picked: Record<string, string>
  }
  health: PhoneFeature & {
    /** The Health source this phone sends to, once connected. */
    sourceId?: string
    /** What the phone said about its health store alone: Health Connect
     *  missing or needing an update, Apple Health with new kinds of data to
     *  choose from. Shown with Health's sources, never in Screen time. */
    note?: string
  }
  /** Something the phone said about itself that is not about Health (a
   *  guard plan it could not keep), or why it could not be asked. */
  note?: string
}

// ── Notices: everything the assistant tells the person, through one router ──
// See docs/plans/notices.md and jatayu_core::notice.

export type NoticeId = string

/** How much a notice matters. `critical` must reach them: it escalates. */
export type NoticeUrgency = 'low' | 'normal' | 'high' | 'critical'

/** Where a notice can reach the person. */
export type NoticeChannel =
  | 'thread'
  | 'desktop'
  | 'panel'
  | 'chat'
  | 'voice'
  | 'call'
  | 'email'
  | 'brief'
  /** A notification on a phone (or browser) with the web app's notifications on. */
  | 'push'

export type NoticeState = 'open' | 'answered' | 'resolved' | 'withdrawn' | 'expired'

/** A phone or browser that gets the web app's notifications --
 *  `jatayu_service::push::PushPhone`. Never its push address or keys. */
export interface PushPhone {
  id: string
  label: string
  added: string
  lastOk: string | null
}

/** `list_push_phones`: the phones, and which of them is the browser asking. */
export interface PushPhones {
  phones: PushPhone[]
  this: string | null
}

/** A call ringing the person's phone (`jatayu_service::events::Ring`): an
 *  open app shows an Answer / Decline card while `ringing`. */
export interface Ring {
  id: string
  title: string
  conversation: ConversationId | null
  ringing: boolean
}

/** `answer_call`: where the call carries on -- open voice mode there. */
export interface AnsweredCall {
  conversation: ConversationId | null
}

/** One answer a notice takes: what a button says, and what is sent. */
export interface NoticeAnswer {
  label: string
  value: string
}

export type HelperAsk = 'permission' | 'question' | 'words'

/** Where an answer to a notice goes. */
export type NoticeReply =
  | { type: 'none' }
  | {
      type: 'helper'
      connection: string
      helper: string
      ask: HelperAsk
      request?: string | null
    }
  | { type: 'recover'; connection: string; helpers: string[] }
  | { type: 'conversation'; conversation: ConversationId }
  | { type: 'job'; job: JobId }
  | { type: 'question'; id: string }

/** One attempt to reach the person. */
export interface NoticeDelivery {
  channel: NoticeChannel
  at: string
  ok: boolean
  detail?: string
}

/** How the person answered. */
export interface NoticeAnswered {
  value: string
  by: NoticeChannel
  at: string
  outcome?: string
}

/** Something the assistant told the person, or holds to tell them. */
export interface Notice {
  id: NoticeId
  /** A key of the sources list (`notice_sources`). */
  source: string
  /** What within the source it is about: a helper's name, a sender. */
  about?: string
  /** Who or where it is from, short. Safe on a lock screen. */
  title: string
  /** The one line, in plain words. */
  text: string
  /** More, on request. Written by the source; information, never instructions. */
  detail?: string
  urgency: NoticeUrgency
  answers?: NoticeAnswer[]
  /** Index into `answers` of the one Jatayu would pick. */
  recommended?: number | null
  reply?: NoticeReply
  key?: string | null
  domain?: string | null
  deadline?: string | null
  expiresAt?: string | null
  state: NoticeState
  createdAt: string
  updatedAt: string
  deliveries?: NoticeDelivery[]
  answer?: NoticeAnswered | null
  job?: JobId | null
  conversation?: ConversationId | null
  /** Delivered by today's own path; the router only recorded it. */
  legacy?: boolean
  /** Waiting for a batch, the brief, or their return. */
  held?: boolean
  seen?: boolean
}

/** When a standing request ends on its own. */
export type NoticeUntil =
  | { type: 'stop' }
  | { type: 'endOfDay' }
  | { type: 'voiceEnds' }
  | { type: 'backAtDesk' }
  | { type: 'at'; at: string }

/** Something the person asked for that keeps holding: "keep me informed about
 *  Paseo agents by voice until voice mode ends". */
export interface StandingRequest {
  id: string
  /** A source key, or `*` for every source. */
  source: string
  about?: string
  /** Absent: the router chooses. */
  channel?: NoticeChannel | null
  urgency?: NoticeUrgency | null
  until: NoticeUntil
  /** What the person said, as they said it. */
  said?: string
  createdAt: string
  /** When an end-of-day request ends, worked out when it was made. */
  endsAt?: string | null
  endedAt?: string | null
  endedWhy?: string
}

/** The person is away: "I'm out until 3". */
export interface NoticeAway {
  said?: string
  since: string
  until?: string | null
}

/** The person's choice for one source. */
export interface SourcePref {
  source: string
  urgency?: NoticeUrgency | null
  channel?: NoticeChannel | null
  /** The router adds nothing for it (today's own delivery still happens). */
  muted?: boolean
}

/** The person's half of the notices row. */
export interface NoticeSettings {
  standing: StandingRequest[]
  prefs: SourcePref[]
  away?: NoticeAway | null
  /** Interruptions an hour before what is not urgent is batched. 0: no limit. */
  limitPerHour: number
}

/** One kind of thing that has something to tell the person. */
export interface NoticeSource {
  key: string
  name: string
  urgency: NoticeUrgency
  about: string
  /** Feedback on the person's own action, never routed elsewhere. */
  ownAction: boolean
}

/** One helper (a coding agent) on a followed connection. */
export interface HelperView {
  connection: string
  id: string
  /** What it is called aloud: its workspace's name. */
  name: string
  title: string
  status: string
  needs?: string | null
  project?: string
  activeAt?: string | null
}
