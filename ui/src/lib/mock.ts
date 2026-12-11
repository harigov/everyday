// An in-memory stand-in for the Rust backend.
//
// This is not a toy: it implements every command the interface calls, so the
// whole app -- lock screen, journals, editor, search, media -- runs in a
// plain browser. It exists so the interface can be designed and reviewed
// without a native build, and so a broken Rust build never blocks UI work.
//
// It is reachable only from a development build. `api.ts` gates the import
// on `import.meta.env.DEV`, so this module is eliminated at build time and
// never reaches a released application.

import type {
  AddedItem,
  FileId,
  Deed,
  KarmaReport,
  SiddhiEarned,
  Glance,
  GlanceStat,
  AreaSuggestion,
  FilingRef,
  QuickAskRow,
  Account,
  AccountView,
  AgentMailAccess,
  AirQualityCurrent,
  AirQualityDay,
  AirQualityReport,
  AqiScale,
  BlockKind,
  BlockQuery,
  BlockSubject,
  Bootstrap,
  Connection,
  Calendar,
  CalendarAccess,
  CalendarEvent,
  CalendarInfo,
  EditableEvent,
  EventDraft,
  EventScope,
  Recurrence,
  BalanceReport,
  MeetingActivity,
  MailAgentOriginKind,
  MailProviderInfo,
  MailSyncProgress,
  MeetingSettings,
  NewSource,
  NewsSource,
  RecordingQuery,
  EventQuery,
  Goal,
  GoalActivity,
  GoalQuery,
  GoalStatus,
  Item,
  ItemQuery,
  ItemStatus,
  Kind,
  KeepInTouchSettings,
  KeepInTouchStatus,
  KindInfo,
  LibraryStats,
  LogEntry,
  LogEvent,
  LogQuery,
  ProviderInfo,
  RemoteCalendarInfo,
  RemoteImageSettings,
  Purpose,
  PurposeMinutes,
  Area,
  AreaEventMinutes,
  SearchRequest,
  SearchResult,
  SourceInfo,
  ImageResult,
  SyncReport,
  Entry,
  Note,
  Profile,
  BriefKind,
  Routine,
  RoutineInfo,
  RoutineRun,
  RunQuery,
  RoutineTemplate,
  Template,
  TemplateUse,
  Trigger,
  Weekday,
  NoteQuery,
  NoteSummary,
  EntryQuery,
  EntrySummary,
  Journal,
  Project,
  Reading,
  ReadingQuery,
  SearchHit,
  StoryPart,
  StoryQuery,
  Task,
  TaskQuery,
  TaskStats,
  TaskStatus,
  ThreadFilter,
  UnreadTarget,
  TimeBlock,
  Tracker,
  TrackerDay,
  TrackerKind,
  VaultStatus,
  WeatherCurrent,
  WeatherDay,
  WeatherReport,
  OnScreen,
  Shown,
  ConsumedQuery,
  ContentRef,
  FeedSettings,
  ProgressReport,
  QueuePlace,
  PanelSettings,
} from './types'
import { TASK_STATUSES, VaultError, goalIsOpen, isAhead, isOpen, priorityRank } from './types'
import type {
  AgentEvent,
  AgentMessage,
  AgentSettings,
  GrowthSettings,
  Attachment,
  Conversation,
  DecisionConfig,
  DeclineReason,
  DreamScope,
  LLMConfig,
  MailSorting,
  MailWriting,
  MailSortingView,
  FollowUpStatus,
  Memory,
  MemoryOrigin,
  ModelSettings,
  ModelSettingsView,
  ModelSlot,
  PassReport,
  PersonDue,
  Proposal,
  ProposalQuery,
  ProposedRecord,
  Skill,
  LibrarySkillEntry,
} from './types'
import type { MeetingOfferAnswer } from './api'
import { DEFAULT_COLORS } from './colors'
import { addDays, blockKindFor, isoDate, minutesBetween } from './time'
import { WEEKDAYS, expandDays, weekdayOf } from './recurrence'
import { DIGEST_MARKER, ordinal } from './dream'
import { sitesCover } from './agent'
import { noteOrigin } from './note-list'
import type {
  DeviceSpeech,
  DeviceSpeechView,
  Draft,
  ImproveMode,
  MailCategory,
  SenderRef,
} from './types'
import type {
  ChatDevice,
  ChatLink,
  ChatLinkView,
  ChatState,
  ChatStatus,
  ChatVerification,
  VerificationAnswer,
} from './types'
import { sameAccount, validateLink } from './chat'
import { signatureFor } from './mailwrite'
import { imageEndpointOf, speechEndpointOf, voiceEndpointOf } from './accounts'
import {
  mockCheckDraft,
  mockDraftWithAi,
  mockImproveWriting,
  mockLearnFromReplies,
  mockSaveVoiceLearning,
  mockNeedsReply,
  mockSuggestReplies,
  mockVoiceLearning,
} from './mock-mailwrite'
import {
  mockAnswerJob,
  mockCancelJob,
  mockDeleteJob,
  mockGetJob,
  mockJobsInit,
  mockListJobs,
  mockMarkJobsSeen,
  mockOnChange,
  mockStartResearch,
  mockUnseenJobs,
} from './mock-jobs'
import {
  mockAddNewsSource,
  mockAddToQueue,
  mockCancelDownload,
  mockDeleteNewsSource,
  mockClearNewsStories,
  mockDeleteNewsSources,
  mockDeleteStories,
  mockMarkNotNewsletters,
  mockSuggestNewsCategories,
  mockUnsubscribeNewsSources,
  mockDiscoverFeeds,
  mockDownloadEpisode,
  mockExportOpml,
  mockFeedSettings,
  mockFetchFullArticle,
  mockForgetConsumption,
  mockGetConsumption,
  mockGetStory,
  mockImportOpml,
  mockListConsumed,
  mockListDownloads,
  mockListNewsSources,
  mockListQueue,
  mockListStories,
  mockMarkAllStoriesRead,
  mockMarkStoriesRead,
  mockMoveInQueue,
  mockNewsletterSenders,
  mockPodcastGenres,
  mockRankingStatus,
  mockRecommended,
  mockRecordProgress,
  mockRefreshNews,
  mockRemoveEpisodeDownload,
  mockRemoveFromQueue,
  mockRerank,
  mockSaveFeedSettings,
  mockSaveNewsSource,
  mockSaveStories,
  mockSearchFeeds,
  mockSearchPodcasts,
  mockSetItemLookup,
  mockStoryBody,
  mockStoryForLibrary,
  mockSummarizeStory,
  mockTopPodcasts,
  mockTranscribeEpisode,
  mockTranscribeFile,
  mockWriteArticle,
  mockFindTopics,
  mockRenderStoryAudio,
  mockListeningWork,
  mockFeedFile,
} from './mock-feed'
import {
  FINISHED_POINTS,
  JOURNAL_POINTS,
  RETURN_POINTS,
  habitPoints,
  scoreDay,
  standingFor,
  taskPoints,
} from './karma'
import { bindAssistantOn } from './mock-assistant-day'
import { bindGrowthSettings } from './mock-growth'
import { MOCK_SECTIONS, mockBrief, mockBriefRoutine, mockBriefRun } from './mock-brief'
import { isMockDocumentsCommand, mockDocumentFields, mockDocumentsInvoke } from './mock-documents'
import { mockDomainFor } from './mock-registry'
import { attachMockMemories, mockMemoryTopics } from './mock-memory-topics'
import { connectMockGoals, mockMeasureDays } from './mock-drive'
import { mockFreshVault } from './mock-setup'
import { mockScreenMinutes } from './mock-screentime'
import { isMockFilesCommand, mockFilesInvoke, mockMadePicture } from './mock-files'
import { mockHealthDaily } from './mock-health'
import {
  mockAllowRemoteImagesOnce,
  mockArchive,
  mockCategoryCounts,
  mockUnreadBadges,
  mockDiscardDraft,
  mockDeleteThreadDraft,
  mockDismissFollowUp,
  mockEditThreadDraft,
  mockFollowUps,
  mockRestoreDraft,
  mockFetchAttachment,
  mockPreviewAttachment,
  mockGetThread,
  mockInboxSenders,
  mockSetSenderCategory,
  mockUnsubscribe,
  mockUnsubscribeOffer,
  mockLabel,
  mockListDrafts,
  mockListMailboxes,
  mockListThreads,
  mockListThreadsAcross,
  mockThreadsListed,
  mockMailActionsByOrigin,
  mockMailActivity,
  mockMarkRead,
  mockMarkUnread,
  mockMoveToMailbox,
  mockNewDraft,
  mockMailSorting,
  mockMailWriting,
  mockOlderSortViews,
  mockRecategorizeMail,
  mockRespondToInvite,
  mockSaveMailSorting,
  mockSaveMailWriting,
  mockSortOlderMail,
  mockStopSortingOlderMail,
  mockSaveDraft,
  mockMoveDraft,
  mockOutbox,
  mockSearchMail,
  mockSendDraft,
  mockSetThreadCategory,
  mockSnooze,
  mockStar,
  mockSuggestAddresses,
  mockSummarizeThread,
  mockSetThreadPriority,
  mockScheduledSends,
  mockTrash,
  mockDeleteForever,
  mockEmptyMailbox,
  mockUndoSend,
  mockUnlabel,
  mockUnsnooze,
  mockUnstar,
} from './mock-mail'
import {
  mockActiveRecording,
  mockAddRecordingNote,
  mockSeparateRecording,
  mockAskRecording,
  mockBenchmarkDecisionModel,
  mockBenchmarkSpeechModel,
  mockCancelSpeechModelDownload,
  mockDeleteAllVoiceprints,
  mockDeleteRecording,
  mockDeleteSpeechModel,
  mockDeleteVoiceprint,
  mockDecisionModels,
  mockDiscardRecording,
  mockDismissMeetingOffer,
  mockDownloadSpeechModel,
  mockEnrolVoice,
  mockMicrophoneSettings,
  mockSetMicrophoneSettings,
  mockGetRecording,
  mockGetTranscript,
  mockListRecordings,
  mockListVoiceprints,
  mockMeetingOfferAnswer,
  mockMeetingOffers,
  mockMeetingSettings,
  mockMeetingsInit,
  mockMeetingsSeedNotes,
  mockMeetingStart,
  mockMeetingStatus,
  mockMeetingStop,
  mockNameSpeaker,
  mockOnMeetingCountdown,
  mockOnMeetingOffer,
  mockOnMeetingOfferFailed,
  mockOnMeetingOfferSetup,
  mockOnMeetingOfferSettled,
  mockOnMeetingStatus,
  mockOnMeetingStillOn,
  mockPreviewMeetingTemplate,
  mockRetryRecording,
  mockRewriteMeetingNote,
  mockSaveMeetingSettings,
  mockSpeechModels,
  mockTestTranscriber,
  mockMeetingsReadSpeechFrom,
  type MockSpeech,
  mockTriggerMeetingOffer,
  mockTriggerMicOffer,
  mockTriggerStillOn,
  mockTriggerSystemSilent,
} from './mock-meetings'
import { mockMeetingBrief, mockPrepareMeetingBrief } from './mock-meeting-brief'
import {
  mockCancelVoiceModelDownload,
  mockDeleteVoiceModel,
  mockDownloadVoiceModel,
  mockVoiceModels,
  mockVoiceSample,
  mockVoiceSetMuted,
  mockVoiceSetScreen,
  mockVoiceStop,
} from './mock-voice'
import {
  mockCancelImageModelDownload,
  mockDeleteImageModel,
  mockDownloadImageModel,
  mockGenerateImage,
  mockImageModels,
} from './mock-images'
import {
  mockDeleteTemplate,
  mockLintTemplate,
  mockNewTemplate,
  mockRenderTemplate,
  mockSaveTemplate,
  mockStartEntry,
  mockTemplate,
  mockTemplates,
} from './mock-templates'

const PASSWORD = 'jatayu'

/**
 * A string argument off the command bridge.
 *
 * Arguments arrive as `unknown`, because this file stands in for a process
 * that receives JSON. `String(x)` on an object does not fail -- it yields
 * "[object Object]" -- which in a fake backend is a silent wrong answer
 * rather than a loud one. Narrow, and fall back when the shape is not what
 * was expected.
 */
/** A copy of `b` with its kind set by the clock, as the vault does on save. */
function settled(b: TimeBlock): TimeBlock {
  const copy = structuredClone(b)
  copy.kind = blockKindFor(copy.start, minutesBetween(copy.start, copy.end))
  return copy
}

function str(v: unknown, fallback = ''): string {
  return typeof v === 'string' ? v : fallback
}

/** The same narrowing as `str`, for the batch mail commands' own
 *  `threads: ThreadId[]` -- everything from `mark_read` to `snooze` takes a
 *  list rather than a single id, per `crates/jatayu-service/src/domains
 *  /mail.rs`. */
function strArray(v: unknown): string[] {
  return Array.isArray(v) ? v.filter((x): x is string => typeof x === 'string') : []
}

function iso(daysAgo: number): string {
  const d = new Date()
  d.setDate(d.getDate() - daysAgo)
  return d.toISOString()
}

function day(daysAgo: number): string {
  // Local, not `toISOString()`: that is UTC, so an evening west of Greenwich
  // would stamp today's entry with tomorrow's date.
  const d = new Date()
  d.setDate(d.getDate() - daysAgo)
  const p = (n: number) => String(n).padStart(2, '0')
  return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())}`
}

function para(...lines: string[]) {
  return lines.map((text) => ({
    type: 'paragraph',
    content: text ? [{ type: 'text', text }] : [],
  }))
}

/** A soft gradient standing in for a photograph. */
function swatch(a: string, b: string, label: string): string {
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="1200" height="800">
    <defs><linearGradient id="g" x1="0" y1="0" x2="1" y2="1">
      <stop offset="0%" stop-color="${a}"/><stop offset="100%" stop-color="${b}"/>
    </linearGradient></defs>
    <rect width="1200" height="800" fill="url(#g)"/>
    <text x="60" y="740" font-family="system-ui,sans-serif" font-size="34"
          fill="rgba(255,255,255,.72)">${label}</text>
  </svg>`
  return `data:image/svg+xml,${encodeURIComponent(svg)}`
}

const BLOBS: Record<string, string> = {
  ['a'.repeat(64)]: swatch('#f0a35e', '#b8434f', 'the harbour at dusk'),
  ['b'.repeat(64)]: swatch('#4a7fb5', '#1c2f4a', 'the train window'),
  ['c'.repeat(64)]: swatch('#7ba05b', '#2f4a2f', 'first frost'),
}

function tracker(
  id: string,
  name: string,
  kind: TrackerKind,
  icon: string,
  color: string,
  rest: Partial<Tracker> = {},
): Tracker {
  return {
    id,
    name,
    kind,
    icon,
    color,
    unit: '',
    defaultValue: 1,
    targets: [],
    scaleMax: 10,
    onCalendar: false,
    archived: false,
    sortOrder: 0,
    createdAt: iso(400),
    updatedAt: iso(400),
    ...rest,
  }
}

// ── The library domain ───────────────────────────────────────────────────
//
// Enough of a shelf to design against: covers in four ratios, every status,
// rated and unrated items side by side, and a history with more than one
// line in it. The metadata lookup is faked further down -- see `web_search`
// -- so the add sheet can be exercised in a browser with no network.

/** A portrait "cover", so the grid has something to be a grid of. */
function jacket(a: string, b: string, label: string): string {
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="600" height="900">
    <defs><linearGradient id="g" x1="0" y1="0" x2="1" y2="1">
      <stop offset="0%" stop-color="${a}"/><stop offset="100%" stop-color="${b}"/>
    </linearGradient></defs>
    <rect width="600" height="900" fill="url(#g)"/>
    <text x="48" y="820" font-family="Georgia,serif" font-size="46"
          fill="rgba(255,255,255,.86)">${label}</text>
  </svg>`
  return `data:image/svg+xml;base64,${btoa(unescape(encodeURIComponent(svg)))}`
}

const COVERS: Record<string, string> = {
  ['1'.repeat(64)]: jacket('#c98a3a', '#5b3410', 'Dune'),
  ['2'.repeat(64)]: jacket('#3f6f8f', '#16283a', 'Arrival'),
  ['3'.repeat(64)]: jacket('#7a5aa8', '#2c1b46', 'Pnin'),
  ['4'.repeat(64)]: jacket('#4d7c4a', '#1e3320', 'Outer Wilds'),
  ['5'.repeat(64)]: jacket('#a6455e', '#3d1522', 'Kind of Blue'),
}

function verbs(wishlist: string, active: string, done: string, log: string) {
  return { wishlist, active, done, log }
}

function field(
  key: string,
  label: string,
  fieldType: Kind['fields'][number]['fieldType'],
  suggestions: string[] = [],
) {
  return { key, label, fieldType, placeholder: '', suggestions }
}

const kinds: KindInfo[] = [
  {
    id: 'k-book',
    slug: 'book',
    name: 'Books',
    singular: 'Book',
    icon: '\u{1f4d9}',
    color: '#b4530f',
    verbs: verbs('To read', 'Reading', 'Read', 'read'),
    fields: [
      field('author', 'Author', 'text'),
      field('pages', 'Pages', 'number'),
      field('publisher', 'Publisher', 'text'),
      field('isbn', 'ISBN', 'text'),
    ],
    source: 'openLibrary',
    progressUnit: 'page',
    sortOrder: 0,
    builtin: true,
    visible: true,
    revision: 1,
    createdAt: iso(300),
    updatedAt: iso(300),
    items: 0,
    open: 0,
  },
  {
    id: 'k-film',
    slug: 'film',
    name: 'Movies',
    singular: 'Movie',
    icon: '\u{1f3ac}',
    color: '#0f766e',
    verbs: verbs('To watch', 'Watching', 'Watched', 'watched'),
    fields: [field('director', 'Director', 'text'), field('runtime', 'Runtime (min)', 'number')],
    source: 'itunes',
    progressUnit: 'minute',
    sortOrder: 1,
    builtin: true,
    visible: true,
    revision: 1,
    createdAt: iso(300),
    updatedAt: iso(300),
    items: 0,
    open: 0,
  },
  {
    id: 'k-game',
    slug: 'game',
    name: 'Games',
    singular: 'Game',
    icon: '\u{1f3ae}',
    color: '#7c3aed',
    verbs: verbs('To play', 'Playing', 'Played', 'played'),
    fields: [field('developer', 'Developer', 'text'), field('platform', 'Platform', 'text')],
    source: 'wikipedia',
    progressUnit: 'hour',
    sortOrder: 2,
    builtin: true,
    visible: true,
    revision: 1,
    createdAt: iso(300),
    updatedAt: iso(300),
    items: 0,
    open: 0,
  },
  {
    id: 'k-music',
    slug: 'music',
    name: 'Music',
    singular: 'Album',
    icon: '\u{1f3b5}',
    color: '#b91c5c',
    verbs: verbs('To hear', 'Listening', 'Heard', 'listened to'),
    fields: [field('artist', 'Artist', 'text'), field('label', 'Label', 'text')],
    source: 'itunes',
    progressUnit: '',
    sortOrder: 3,
    builtin: true,
    visible: true,
    revision: 1,
    createdAt: iso(300),
    updatedAt: iso(300),
    items: 0,
    open: 0,
  },
  {
    id: 'k-restaurant',
    slug: 'restaurant',
    name: 'Restaurants',
    singular: 'Restaurant',
    icon: '\u{1f37d}\u{fe0f}',
    color: '#1d4ed8',
    verbs: verbs('To try', 'Booked', 'Been', 'ate at'),
    fields: [
      field('cuisine', 'Cuisine', 'text'),
      field('address', 'Address', 'multiline'),
      field('url', 'Website', 'url'),
    ],
    source: 'nominatim',
    progressUnit: '',
    sortOrder: 4,
    builtin: true,
    visible: true,
    revision: 1,
    createdAt: iso(300),
    updatedAt: iso(300),
    items: 0,
    open: 0,
  },
  {
    id: 'k-recipe',
    slug: 'recipe',
    name: 'Recipes',
    singular: 'Recipe',
    icon: '\u{1f957}',
    color: '#4d7c0f',
    verbs: verbs('To cook', 'Cooking', 'Cooked', 'cooked'),
    fields: [
      field('course', 'Course', 'text', ['Main', 'Side', 'Dessert', 'Baking']),
      field('cuisine', 'Cuisine', 'text'),
      field('serves', 'Serves', 'number'),
      field('time', 'Time (min)', 'number'),
      field('source', 'From', 'text'),
      field('url', 'Address', 'url'),
      { ...field('ingredients', 'Ingredients', 'list'), placeholder: '200g spaghetti\n2 eggs' },
      { ...field('method', 'Method', 'list'), placeholder: 'One step to a line' },
    ],
    source: 'web',
    progressUnit: '',
    sortOrder: 5,
    builtin: true,
    visible: true,
    revision: 2,
    createdAt: iso(300),
    updatedAt: iso(300),
    items: 0,
    open: 0,
  },
  {
    id: 'k-drink',
    slug: 'drink',
    name: 'Drinks',
    singular: 'Drink',
    icon: '\u{1f379}',
    color: '#0e7490',
    verbs: verbs('To try', 'On hand', 'Tried', 'tried'),
    fields: [
      field('type', 'Type', 'text', ['Beer', 'Wine', 'Whiskey', 'Gin', 'Cocktail', 'Mocktail']),
      field('style', 'Style', 'text'),
      field('abv', 'ABV (%)', 'number'),
      field('origin', 'Origin', 'text'),
      { ...field('ingredients', 'Ingredients', 'list'), placeholder: '50ml gin\n25ml lemon juice' },
      { ...field('method', 'Method', 'list'), placeholder: 'One step to a line' },
    ],
    source: 'wikipedia',
    progressUnit: '',
    sortOrder: 6,
    builtin: true,
    visible: true,
    revision: 2,
    createdAt: iso(300),
    updatedAt: iso(300),
    items: 0,
    open: 0,
  },
  {
    id: 'k-place',
    slug: 'place',
    name: 'Places',
    singular: 'Place',
    icon: '\u{1f5fa}\u{fe0f}',
    color: '#7c3aed',
    verbs: verbs('To visit', 'Planning', 'Visited', 'visited'),
    fields: [
      field('type', 'Type', 'text', ['Beach', 'Hike', 'Museum', 'Park', 'Play area', 'Zoo']),
      field('country', 'Country', 'text'),
      field('address', 'Address', 'multiline'),
    ],
    source: 'nominatim',
    progressUnit: '',
    sortOrder: 7,
    builtin: true,
    visible: true,
    revision: 1,
    createdAt: iso(300),
    updatedAt: iso(300),
    items: 0,
    open: 0,
  },
  {
    id: 'k-contact',
    slug: 'contact',
    name: 'Contacts',
    singular: 'Contact',
    icon: '\u{1f464}',
    color: '#be185d',
    verbs: verbs('To meet', 'In touch', 'Met', 'met'),
    fields: [
      field('relationship', 'How you know them', 'text', ['Family', 'Friend', 'Colleague']),
      field('circle', 'Circle', 'text', ['Inner circle', 'Close', 'Occasional']),
      field('every_days', 'Or every (days)', 'number'),
      field('email', 'Email', 'text'),
      field('phone', 'Telephone', 'text'),
      field('birthday', 'Birthday', 'date'),
      field('aliases', 'Also known as', 'list'),
      field('celebrates', 'Celebrates', 'list'),
      field('key_dates', 'Dates to remember', 'list'),
    ],
    source: 'none',
    progressUnit: '',
    sortOrder: 8,
    builtin: true,
    visible: true,
    revision: 3,
    createdAt: iso(300),
    updatedAt: iso(300),
    items: 0,
    open: 0,
  },
]

function seedItem(partial: Partial<Item> & { kindId: string; title: string }): Item {
  return {
    id: `i-${Math.random().toString(36).slice(2, 10)}`,
    subtitle: '',
    creator: '',
    year: null,
    status: 'wishlist',
    rating: null,
    external: [],
    cover: null,
    coverUrl: '',
    summary: '',
    notes: '',
    tags: [],
    facts: {},
    links: [],
    files: [],
    progress: null,
    favourite: false,
    startedOn: null,
    finishedOn: null,
    source: '',
    sortOrder: 0,
    createdAt: iso(30),
    updatedAt: iso(30),
    ...partial,
  }
}

const items: Item[] = [
  seedItem({
    id: 'i-dune',
    kindId: 'k-book',
    title: 'Dune',
    creator: 'Frank Herbert',
    year: 1965,
    status: 'done',
    rating: 90,
    external: [{ source: 'Open Library', score: 84, count: 1204, url: 'https://openlibrary.org' }],
    cover: '1'.repeat(64),
    summary: 'A desert planet, the spice that comes from it, and the empire that wants it.',
    notes: 'Better than I remembered. The ecology holds up; the politics more so.',
    tags: ['sci-fi', 'reread'],
    facts: { author: 'Frank Herbert', pages: '412', publisher: 'Chilton Books' },
    progress: { position: 412, total: 412, unit: 'page' },
    favourite: true,
    startedOn: day(58),
    finishedOn: day(24),
    source: 'openLibrary',
    createdAt: iso(60),
  }),
  seedItem({
    id: 'i-pnin',
    kindId: 'k-book',
    title: 'Pnin',
    creator: 'Vladimir Nabokov',
    year: 1957,
    status: 'active',
    cover: '3'.repeat(64),
    facts: { author: 'Vladimir Nabokov', pages: '191' },
    progress: { position: 84, total: 191, unit: 'page' },
    startedOn: day(9),
    tags: ['novel'],
    createdAt: iso(12),
  }),
  seedItem({
    id: 'i-cloud',
    kindId: 'k-book',
    title: 'The Cloud Atlas',
    creator: 'David Mitchell',
    year: 2004,
    status: 'wishlist',
    createdAt: iso(3),
  }),
  seedItem({
    id: 'i-arrival',
    kindId: 'k-film',
    title: 'Arrival',
    creator: 'Denis Villeneuve',
    year: 2016,
    status: 'done',
    rating: 95,
    external: [{ source: 'iTunes', score: 88, count: 4310, url: 'https://itunes.apple.com' }],
    cover: '2'.repeat(64),
    summary: 'A linguist is asked to talk to something that does not experience time as we do.',
    facts: { director: 'Denis Villeneuve', runtime: '116' },
    finishedOn: day(140),
    startedOn: day(140),
    source: 'itunes',
    createdAt: iso(150),
  }),
  seedItem({
    id: 'i-past-lives',
    kindId: 'k-film',
    title: 'Past Lives',
    creator: 'Celine Song',
    year: 2023,
    status: 'wishlist',
    createdAt: iso(6),
  }),
  seedItem({
    id: 'i-outer-wilds',
    kindId: 'k-game',
    title: 'Outer Wilds',
    creator: 'Mobius Digital',
    year: 2019,
    status: 'active',
    cover: '4'.repeat(64),
    facts: { developer: 'Mobius Digital', platform: 'PC' },
    progress: { position: 11, total: null, unit: 'hour' },
    startedOn: day(16),
    createdAt: iso(20),
  }),
  seedItem({
    id: 'i-kob',
    kindId: 'k-music',
    title: 'Kind of Blue',
    creator: 'Miles Davis',
    year: 1959,
    status: 'done',
    rating: 100,
    cover: '5'.repeat(64),
    facts: { artist: 'Miles Davis', label: 'Columbia' },
    favourite: true,
    finishedOn: day(70),
    createdAt: iso(200),
  }),
  seedItem({
    id: 'i-somsaa',
    kindId: 'k-restaurant',
    title: 'Som Saa',
    status: 'done',
    rating: 85,
    facts: {
      cuisine: 'Thai',
      address: '43A Commercial Street, Spitalfields, London',
      url: 'https://somsaa.example',
    },
    notes: 'Go back for the fish. Book weeks ahead.',
    finishedOn: day(33),
    createdAt: iso(90),
  }),
  seedItem({
    id: 'i-tsuki',
    kindId: 'k-restaurant',
    title: 'Tsukiji-ya',
    status: 'wishlist',
    facts: { cuisine: 'Japanese' },
    createdAt: iso(2),
  }),
  seedItem({
    id: 'i-cacio',
    kindId: 'k-recipe',
    title: 'Cacio e pepe',
    status: 'done',
    rating: 90,
    summary: 'Pasta, pecorino and pepper, and nothing else to hide behind.',
    facts: {
      course: 'Main',
      cuisine: 'Italian',
      serves: '2',
      time: '20',
      source: 'A friend in Rome',
      ingredients: '200g spaghetti\n100g pecorino romano, finely grated\n2 tsp black peppercorns',
      method:
        'Toast the peppercorns in a dry pan, then crush them.\n' +
        'Cook the pasta in less water than usual and keep a mugful of it.\n' +
        'Off the heat, beat the cheese with a little of the water to a paste.\n' +
        'Toss the pasta through it with the pepper, loosening with more water.',
    },
    notes: 'Take the pan off the heat before the cheese goes in, or it seizes.',
    finishedOn: day(5),
    createdAt: iso(45),
  }),
  seedItem({
    id: 'i-negroni',
    kindId: 'k-drink',
    title: 'Negroni',
    status: 'done',
    rating: 90,
    favourite: true,
    facts: {
      type: 'Cocktail',
      style: 'Stirred',
      origin: 'Florence',
      ingredients: '25ml gin\n25ml Campari\n25ml sweet vermouth\nOrange peel',
      method:
        'Stir with ice for 30 seconds.\nStrain over one large cube.\nExpress the peel over the top.',
    },
    finishedOn: day(3),
    createdAt: iso(80),
  }),
  seedItem({
    id: 'i-lagavulin',
    kindId: 'k-drink',
    title: 'Lagavulin 16',
    creator: 'Lagavulin',
    status: 'active',
    rating: 85,
    facts: { type: 'Whiskey', style: 'Single malt', abv: '43', origin: 'Islay' },
    notes: 'Smoke first, then sweetness. A drop of water opens it up.',
    startedOn: day(20),
    createdAt: iso(25),
  }),
  seedItem({
    id: 'i-punk',
    kindId: 'k-drink',
    title: 'Pale Fire',
    creator: 'Cloudwater',
    status: 'wishlist',
    facts: { type: 'Beer', style: 'Pale ale', abv: '5.5', origin: 'Manchester' },
    createdAt: iso(4),
  }),
  seedItem({
    id: 'i-parkland',
    kindId: 'k-place',
    title: 'Parkland Walk',
    status: 'done',
    rating: 80,
    facts: { type: 'Hike', country: 'United Kingdom' },
    finishedOn: day(12),
    createdAt: iso(40),
  }),
  seedItem({
    id: 'i-soane',
    kindId: 'k-place',
    title: "Sir John Soane's Museum",
    status: 'wishlist',
    facts: { type: 'Museum', country: 'United Kingdom' },
    createdAt: iso(6),
  }),
  seedItem({
    id: 'i-ada',
    kindId: 'k-contact',
    title: 'Ada Byron',
    status: 'active',
    facts: { relationship: 'Friend', email: 'ada@example.com', circle: 'Inner circle' },
    notes: 'Owes me a book recommendation.',
    createdAt: iso(200),
  }),
  seedItem({
    id: 'i-rafa-k',
    kindId: 'k-contact',
    title: 'Rafa Kumar',
    status: 'active',
    facts: { relationship: 'Friend', circle: 'Close', phone: '+44 20 7946 0100' },
    createdAt: iso(200),
  }),
  seedItem({
    id: 'i-rafa-m',
    kindId: 'k-contact',
    title: 'Rafa Menon',
    status: 'active',
    facts: { relationship: 'Colleague', circle: 'Occasional' },
    createdAt: iso(200),
  }),
  seedItem({
    id: 'i-amma',
    kindId: 'k-contact',
    title: 'Lakshmi Iyer',
    status: 'active',
    facts: {
      relationship: 'Family',
      circle: 'Inner circle',
      aliases: 'Amma',
      celebrates: 'Diwali\nPongal',
    },
    createdAt: iso(200),
  }),
  seedItem({
    id: 'i-abandoned',
    kindId: 'k-book',
    title: 'Infinite Jest',
    creator: 'David Foster Wallace',
    year: 1996,
    status: 'abandoned',
    rating: 40,
    notes: 'Twice. Not this decade.',
    progress: { position: 210, total: 1079, unit: 'page' },
    startedOn: day(320),
    createdAt: iso(330),
  }),
]

// Where Up Next, which `mock-feed.ts` keeps, finds a library item to name.
mockSetItemLookup((id) => {
  const item = items.find((i) => i.id === id)
  return item ? { item, shelf: kinds.find((k) => k.id === item.kindId)?.name ?? '' } : undefined
})

const logs: LogEntry[] = [
  {
    id: 'l-1',
    itemId: 'i-dune',
    event: 'started',
    date: day(58),
    tz: 'Europe/London',
    note: 'Picked it up again after fifteen years.',
    rating: null,
    position: null,
    minutes: null,
    createdAt: iso(58),
    updatedAt: iso(58),
  },
  {
    id: 'l-2',
    itemId: 'i-dune',
    event: 'progress',
    date: day(40),
    tz: 'Europe/London',
    note: '',
    rating: null,
    position: 240,
    minutes: null,
    createdAt: iso(40),
    updatedAt: iso(40),
  },
  {
    id: 'l-3',
    itemId: 'i-dune',
    event: 'finished',
    date: day(24),
    tz: 'Europe/London',
    note: 'Holds up.',
    rating: 90,
    position: 412,
    minutes: null,
    createdAt: iso(24),
    updatedAt: iso(24),
  },
  {
    id: 'l-4',
    itemId: 'i-arrival',
    event: 'finished',
    date: day(140),
    tz: 'Europe/London',
    note: '',
    rating: 95,
    position: null,
    minutes: 116,
    createdAt: iso(140),
    updatedAt: iso(140),
  },
  {
    id: 'l-5',
    itemId: 'i-somsaa',
    event: 'finished',
    date: day(33),
    tz: 'Europe/London',
    note: 'The fish.',
    rating: 85,
    position: null,
    minutes: null,
    createdAt: iso(33),
    updatedAt: iso(33),
  },
  {
    id: 'l-ada',
    itemId: 'i-ada',
    event: 'contact',
    date: day(26),
    tz: 'Europe/London',
    note: 'Her new flat, and the book she still owes me.',
    via: 'call',
    source: { type: 'entry', id: 'e-1' },
    createdAt: iso(26),
    updatedAt: iso(26),
  },
  {
    id: 'l-rafa-k',
    itemId: 'i-rafa-k',
    event: 'contact',
    date: day(12),
    tz: 'Europe/London',
    note: 'Coffee',
    via: 'inPerson',
    createdAt: iso(12),
    updatedAt: iso(12),
  },
  {
    id: 'l-amma',
    itemId: 'i-amma',
    event: 'contact',
    date: day(3),
    tz: 'Europe/London',
    note: '',
    via: 'video',
    createdAt: iso(3),
    updatedAt: iso(3),
  },
]

// ── Keeping in touch ──────────────────────────────────────────────────

const keepInTouch: KeepInTouchStatus = {
  settings: {
    enabled: true,
    readJournal: true,
    circles: [
      { name: 'Inner circle', everyDays: 14 },
      { name: 'Close', everyDays: 30 },
      { name: 'Occasional', everyDays: 90 },
    ],
    perWeek: 3,
    leadDays: 2,
  },
  lastRun: day(0),
  lastReport: { entriesRead: 2, logged: 1, asked: 1, suggested: 1, occasions: 0 },
}

/** Who is due, worked out the way `jatayu_core::keepintouch` does. */
function peopleDue(): PersonDue[] {
  const s = keepInTouch.settings
  const today = new Date(day(0)).getTime()
  const out: PersonDue[] = []
  for (const item of items.filter((i) => i.kindId === 'k-contact')) {
    if (item.status === 'paused' || item.status === 'abandoned') continue
    const own = Number.parseInt(item.facts.every_days ?? '', 10)
    const circle = (item.facts.circle ?? '').trim()
    const every = Number.isFinite(own)
      ? own
      : s.circles.find((c) => c.name.toLowerCase() === circle.toLowerCase())?.everyDays
    if (!every) continue
    const last = logs
      .filter((l) => l.itemId === item.id && (l.event === 'contact' || l.event === 'revisited'))
      .sort((a, b) => b.date.localeCompare(a.date))[0]
    const since = new Date(last?.date ?? item.createdAt.slice(0, 10)).getTime()
    const daysSince = Math.round((today - since) / 86_400_000)
    out.push({
      itemId: item.id,
      name: item.title,
      circle,
      everyDays: every,
      lastContact: last?.date ?? null,
      lastVia: last?.via ?? null,
      lastNote: last?.note ?? '',
      lastSource: last?.source ?? null,
      daysSince,
      daysOver: daysSince - every,
    })
  }
  return out.sort(
    (a, b) => b.daysSince * a.everyDays - a.daysSince * b.everyDays || a.name.localeCompare(b.name),
  )
}

/** A log row dated today, as `new_log` mints one. */
function newLogEntry(itemId: string, event: LogEvent): LogEntry {
  const now = new Date().toISOString()
  return {
    id: `l-${Math.random().toString(36).slice(2, 10)}`,
    itemId,
    event,
    date: day(0),
    tz: Intl.DateTimeFormat().resolvedOptions().timeZone || 'UTC',
    note: '',
    rating: null,
    position: null,
    minutes: null,
    createdAt: now,
    updatedAt: now,
  }
}

/** Shelf counts, recomputed the way the backend does rather than cached. */
function kindCounts(): KindInfo[] {
  return kinds.map((k) => ({
    ...k,
    items: items.filter((i) => i.kindId === k.id).length,
    open: items.filter((i) => i.kindId === k.id && isAhead(i.status)).length,
  }))
}

function applyItemQuery(q: ItemQuery): Item[] {
  let rows = items.filter((i) => {
    if (q.kindId && i.kindId !== q.kindId) return false
    if (q.statuses?.length && !q.statuses.includes(i.status)) return false
    if (q.favourite !== null && q.favourite !== undefined && i.favourite !== q.favourite)
      return false
    // An unrated item is not a zero-rated one. Same rule as the core.
    if (q.ratingAtLeast != null && (i.rating == null || i.rating < q.ratingAtLeast)) return false
    if (q.finishedFrom && (!i.finishedOn || i.finishedOn < q.finishedFrom)) return false
    if (q.finishedTo && (!i.finishedOn || i.finishedOn > q.finishedTo)) return false
    if (q.tags?.length) {
      const have = i.tags.map((t) => t.toLowerCase())
      if (!q.tags.every((t) => have.includes(t.toLowerCase()))) return false
    }
    const needle = (q.text ?? '').trim().toLowerCase()
    if (!needle) return true
    const hay = [
      i.title,
      i.subtitle,
      i.creator,
      i.summary,
      i.notes,
      ...i.tags,
      ...Object.values(i.facts),
    ]
      .join('\n')
      .toLowerCase()
    return hay.includes(needle)
  })

  const byTitle = (a: Item, b: Item) => a.title.toLowerCase().localeCompare(b.title.toLowerCase())
  const nullsLast = <T>(a: T | null | undefined, b: T | null | undefined) =>
    (a == null ? 1 : 0) - (b == null ? 1 : 0)
  rows = rows.slice().sort((a, b) => {
    // Favourites float, exactly as `sort_items` does.
    const star = Number(b.favourite) - Number(a.favourite)
    if (star) return star
    switch (q.sort ?? 'addedDesc') {
      case 'addedAsc':
        return a.createdAt.localeCompare(b.createdAt) || byTitle(a, b)
      case 'updatedDesc':
        return b.updatedAt.localeCompare(a.updatedAt) || byTitle(a, b)
      case 'titleAsc':
        return byTitle(a, b)
      case 'ratingDesc':
        return (b.rating ?? 0) - (a.rating ?? 0) || byTitle(a, b)
      case 'finishedDesc':
        return (
          nullsLast(a.finishedOn, b.finishedOn) ||
          (b.finishedOn ?? '').localeCompare(a.finishedOn ?? '') ||
          byTitle(a, b)
        )
      case 'yearAsc':
        return nullsLast(a.year, b.year) || (a.year ?? 0) - (b.year ?? 0) || byTitle(a, b)
      case 'yearDesc':
        return nullsLast(a.year, b.year) || (b.year ?? 0) - (a.year ?? 0) || byTitle(a, b)
      case 'manual':
        return a.sortOrder - b.sortOrder || byTitle(a, b)
      default:
        return b.createdAt.localeCompare(a.createdAt) || byTitle(a, b)
    }
  })

  const from = q.offset ?? 0
  return rows.slice(from, q.limit == null ? undefined : from + q.limit)
}

function libraryStats(): LibraryStats {
  const year = new Date().getFullYear().toString()
  const rated = items.filter((i) => i.rating != null)
  return {
    kinds: kinds.length,
    items: items.length,
    wishlist: items.filter((i) => i.status === 'wishlist').length,
    active: items.filter((i) => i.status === 'active').length,
    done: items.filter((i) => i.status === 'done').length,
    finishedThisYear: logs.filter(
      (l) => (l.event === 'finished' || l.event === 'revisited') && l.date.startsWith(year),
    ).length,
    rated: rated.length,
    meanRating: rated.length
      ? Math.round(rated.reduce((sum, i) => sum + (i.rating ?? 0), 0) / rated.length)
      : null,
    byKind: kindCounts().map((k) => ({
      kindId: k.id,
      items: k.items,
      open: k.open,
      active: items.filter((i) => i.kindId === k.id && i.status === 'active').length,
    })),
  }
}

/**
 * A stand-in for the metadata sources.
 *
 * Deliberately not a network call: the point of this file is that the whole
 * interface runs in a browser with nothing behind it. It answers anything
 * with something plausible, so the add sheet, the suggestion list and the
 * "look this up again" panel can all be designed against.
 */
/**
 * What reading a picked web page adds, faked: the mock's one recipe page.
 * Only for a result from a plain web search, which is the only kind the
 * service reads a page for.
 */
function fakePage(hit: SearchResult): SearchResult {
  if (hit.source !== 'web' || !/^https?:\/\//i.test(hit.url)) return hit
  return {
    ...hit,
    title: 'Spiced lentil soup',
    creator: 'The Mock Kitchen',
    summary: 'A weeknight soup from the cupboard, written by the mock backend.',
    facts: {
      ...hit.facts,
      course: 'Soup',
      serves: '4',
      time: '40',
      source: 'The Mock Kitchen',
      url: hit.url,
      ingredients: '1 onion, chopped\n2 garlic cloves\n1 tsp cumin\n200g red lentils\n1l stock',
      method:
        'Soften the onion and garlic.\nAdd the cumin, then the lentils and stock.\nSimmer for 25 minutes and blend.',
    },
  }
}

/**
 * What `image_search` finds in the mock: addresses on hosts that do not
 * exist, which is fine, because nothing here fetches them -- `image_preview`
 * draws a tile for any address, and `fetch_image` answers with a seeded
 * jacket. The fourth's preview is refused on purpose; see `image_preview`.
 */
function fakeImages(query: string, limit: number): ImageResult[] {
  const q = query.trim()
  if (!q) return []
  const slug = encodeURIComponent(q.toLowerCase().replace(/\s+/g, '-'))
  const sites = [
    'openlibrary.org',
    'penguin.co.uk',
    'commons.wikimedia.org',
    'goodreads.com',
    'bookshop.org',
    'commons.wikimedia.org',
    'waterstones.com',
    'example.org',
  ]
  return sites.slice(0, Math.max(0, Math.min(limit, sites.length))).map((site, i) => {
    const commons = site === 'commons.wikimedia.org'
    return {
      title: commons ? `${q} (${2010 + i})` : `${q} \u2014 ${site}`,
      imageUrl: `https://${site}/images/${slug}/${i}.jpg`,
      thumbnailUrl: commons
        ? `https://thumb.wikimedia.org/${slug}/330px-${i}.jpg`
        : `https://th.bing.example/${i === 3 ? 'refused/' : ''}${slug}/${i}`,
      pageUrl: `https://${site}/${slug}`,
      width: 600 + i * 40,
      height: 900 + i * 20,
      site,
      source: commons ? 'commons' : 'bing',
    }
  })
}

/** A small number from a string, for picking a colour that stays put. */
function hashOf(text: string): number {
  let h = 0
  for (let i = 0; i < text.length; i++) h = (h * 31 + text.charCodeAt(i)) >>> 0
  return h
}

/** A preview tile for any address: a gradient whose colour follows it. */
function previewTile(url: string): string {
  const hue = hashOf(url) % 360
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="200" height="300">
    <defs><linearGradient id="g" x1="0" y1="0" x2="1" y2="1">
      <stop offset="0%" stop-color="hsl(${hue} 55% 62%)"/>
      <stop offset="100%" stop-color="hsl(${(hue + 40) % 360} 50% 32%)"/>
    </linearGradient></defs>
    <rect width="200" height="300" fill="url(#g)"/>
  </svg>`
  return `data:image/svg+xml;base64,${btoa(unescape(encodeURIComponent(svg)))}`
}

function fakeResults(query: string, limit: number): SearchResult[] {
  const q = query.trim()
  if (!q) return []
  const shapes = [
    { suffix: '', creator: 'Frank Herbert', year: 1965, rating: 84 },
    { suffix: ' (Messiah)', creator: 'Frank Herbert', year: 1969, rating: 71 },
    { suffix: ': the annotated edition', creator: 'Various', year: 2019, rating: null },
    { suffix: ' — a life', creator: 'Anne Carson', year: 2011, rating: 66 },
  ]
  return shapes.slice(0, limit).map((shape, i) => ({
    title: `${q[0]!.toUpperCase()}${q.slice(1)}${shape.suffix}`,
    subtitle: '',
    creator: shape.creator,
    summary: `A plausible blurb for “${q}”, written by the mock backend so the panel has something to lay out.`,
    year: shape.year,
    url: `https://example.org/${encodeURIComponent(q)}/${i}`,
    // No image: nothing in a mock should reach the network either, and the
    // placeholder is what a real cover-less result looks like anyway.
    imageUrl: '',
    rating: shape.rating,
    ratingCount: shape.rating ? 1200 - i * 137 : null,
    facts: { author: shape.creator, pages: String(280 + i * 40) },
    source: 'openLibrary',
  }))
}

/**
 * A plausible three-day forecast for `place`, with wind and air quality
 * filled in -- not just a temperature, so the Overview's Weather widget has
 * every field to lay out rather than only the one a bare mock would
 * exercise. No network, like everything else in this file; the numbers are
 * fixed rather than random so a screenshot of the widget does not change
 * between runs.
 */
function fakeWeather(place: string): WeatherReport {
  const today = isoDate(new Date())
  const conditions = ['partly cloudy', 'light rain', 'clear sky']
  const days: WeatherDay[] = conditions.map((condition, i) => ({
    date: addDays(today, i),
    condition,
    high: [21, 18, 23][i]!,
    low: [14, 13, 15][i]!,
    precipitationChance: [10, 70, 5][i]!,
    precipitation: [0, 4.2, 0][i]!,
    windMax: [18, 32, 14][i]!,
    windGustsMax: [28, 46, 20][i]!,
    windDirectionDominant: [280, 240, 10][i]!,
    windDirectionDominantCompass: ['W', 'WSW', 'N'][i]!,
    sunrise: `${addDays(today, i)}T07:12`,
    sunset: `${addDays(today, i)}T19:48`,
  }))

  const current: WeatherCurrent = {
    time: new Date().toISOString().slice(0, 16),
    temperature: 19.4,
    feelsLike: 18.1,
    humidity: 64,
    precipitation: 0,
    windSpeed: 16,
    windDirection: 275,
    windDirectionCompass: 'W',
    windGusts: 27,
    condition: 'partly cloudy',
  }

  const airQuality: AirQualityReport = {
    current: {
      time: current.time,
      usAqi: 42,
      europeanAqi: 28,
      scale: 'european' satisfies AqiScale,
      aqi: 28,
      category: 'Fair',
      pm25: 9.4,
      pm10: 14.1,
      ozone: 58,
      nitrogenDioxide: 12,
    } satisfies AirQualityCurrent,
    daily: days.map((d) => ({ date: d.date, maxAqi: 30 }) satisfies AirQualityDay),
  }

  return {
    place,
    latitude: 38.7223,
    longitude: -9.1393,
    timezone: Intl.DateTimeFormat().resolvedOptions().timeZone || 'UTC',
    units: { temperature: '°C', wind: 'km/h', precipitation: 'mm' },
    current,
    days,
    airQuality,
  }
}

// The vault's trackers, out of the journals that used to hold them.
//
// One of them measures a goal and is held to three days a week, because a
// habits view drawn against five daily checks looks finished when it is not:
// three runs a week is the shape that actually needs the arithmetic.
//
// The last two are derived: nobody records them, the backend works them out
// -- minutes of time filed under a goal, and books finished -- and they are
// what a goal's Targets section is made of.
const trackers: Tracker[] = [
  tracker('t-walk', 'Walk the dog', 'check', 'paw', '#16a34a', {
    sortOrder: 0,
    targets: [{ min: 1, per: 'day', tally: 'days' }],
  }),
  tracker('t-vitd', 'Vitamin D', 'dose', 'tablet', '#f59e0b', {
    unit: 'iu',
    defaultValue: 1000,
    sortOrder: 1,
  }),
  tracker('t-head', 'Headache', 'scale', 'bolt', '#e11d48', {
    onCalendar: true,
    sortOrder: 2,
  }),
  tracker('t-run', 'Run', 'amount', 'run', '#0284c7', {
    unit: 'min',
    defaultValue: 30,
    onCalendar: true,
    sortOrder: 3,
    // What a run tracker from before targets folds into: its cadence first,
    // then its daily amount.
    targets: [
      { min: 3, per: 'week', tally: 'days' },
      { min: 30, per: 'day', tally: 'value' },
    ],
    purpose: { type: 'goal', id: 'g-run' },
  }),
  tracker('t-read', 'Pages read', 'amount', 'book', '#4f46e5', {
    unit: 'pages',
    defaultValue: 20,
    targets: [{ min: 20, per: 'day', tally: 'value' }],
    sortOrder: 4,
  }),
  tracker('t-ship-time', 'Time on the rewrite', 'amount', 'clock', '#0284c7', {
    unit: 'min',
    sortOrder: 5,
    source: { type: 'time' },
    targets: [{ min: 300, max: 600, per: 'week', tally: 'value' }],
    purpose: { type: 'goal', id: 'g-ship' },
  }),
  tracker('t-drink', 'Alcohol', 'check', 'dot', '#78716c', {
    sortOrder: 7,
    // A habit being broken: every day one is recorded costs Karma.
    karma: -20,
  }),
  tracker('t-books', 'Books finished', 'amount', 'book', '#9333ea', {
    sortOrder: 6,
    source: { type: 'finished', kindId: 'k-book' },
    targets: [{ min: 12, per: 'year', tally: 'value' }],
    purpose: { type: 'goal', id: 'g-read' },
  }),
  tracker('t-marathon-km', 'Running from Health', 'amount', 'run', '#0284c7', {
    unit: 'km',
    sortOrder: 8,
    source: { type: 'workouts', activity: 'running', measure: 'kilometres' },
    targets: [{ min: 30, per: 'week', tally: 'value' }],
    purpose: { type: 'goal', id: 'g-marathon' },
  }),
  tracker('t-marathon-tasks', 'Marathon tasks finished', 'amount', 'check', '#0284c7', {
    sortOrder: 9,
    source: { type: 'tasksDone' },
    purpose: { type: 'goal', id: 'g-marathon' },
  }),
  tracker('t-evening', 'Family evening', 'scale', 'heart', '#db2777', {
    scaleMax: 5,
    sortOrder: 10,
    question: 'How was the evening with the kids, 0 to 5?',
    purpose: { type: 'goal', id: 'g-family' },
  }),
]

const journals: Journal[] = [
  {
    id: 'j-daily',
    name: 'Daily',
    color: '#c2410c',
    icon: '\u{1f342}',
    description: 'The ordinary days',
    sortOrder: 0,
    shownTrackers: ['t-walk', 't-vitd', 't-head', 't-run', 't-read'],
    assistantLearns: true,
    // Today's page from the daily template, Sundays' from the weekly one --
    // see mock-templates.ts.
    templates: {
      default: 'tpl-daily',
      rules: [{ when: { kind: 'weekdays', days: [7] }, template: 'tpl-weekly' }],
    },
    createdAt: iso(400),
    updatedAt: iso(1),
  },
  {
    id: 'j-travel',
    name: 'Travel',
    color: '#0f766e',
    icon: '\u{2708}\u{fe0f}',
    description: 'Trips, trains and long walks',
    sortOrder: 1,
    shownTrackers: [],
    createdAt: iso(300),
    updatedAt: iso(9),
  },
  {
    id: 'j-notes',
    name: 'Reading',
    color: '#4338ca',
    icon: '\u{1f4d6}',
    description: 'Books and the thoughts they caused',
    sortOrder: 2,
    shownTrackers: [],
    createdAt: iso(200),
    updatedAt: iso(20),
  },
  // The assistant's own journal: what its routines left themselves, filed
  // under the day each note is about -- see `Journal.assistant`.
  {
    id: 'j-assistant',
    name: "Robin's journal",
    color: '#7c3aed',
    icon: '\u{2728}',
    description: 'Notes the assistant leaves itself, filed under the day they are about.',
    sortOrder: 3,
    shownTrackers: [],
    assistant: true,
    createdAt: iso(30),
    updatedAt: iso(1),
  },
]

const entries: Entry[] = [
  {
    id: 'e-1',
    journalId: 'j-daily',
    title: 'First frost',
    body: {
      type: 'doc',
      content: [
        ...para(
          'The grass was stiff underfoot this morning and the light came in low and orange across the field, the way it only does for about three weeks a year.',
        ),
        {
          type: 'media',
          attrs: {
            blob: 'c'.repeat(64),
            kind: 'image',
            mime: 'image/svg+xml',
            filename: 'frost.jpg',
            caption: 'The field at half past seven',
          },
        },
        ...para(
          'I stood at the gate longer than I meant to. There is a particular silence to a cold morning that I never manage to describe properly, and every year I try again.',
        ),
        {
          type: 'blockquote',
          content: para('Note to self: buy proper gloves before this gets serious.'),
        },
      ],
    },
    localDate: day(0),
    tz: 'Europe/London',
    createdAt: iso(0),
    updatedAt: iso(0),
    tags: ['winter', 'walking'],
    starred: true,
    attachments: [
      {
        blob: 'c'.repeat(64),
        kind: 'image',
        mime: 'image/svg+xml',
        filename: 'frost.jpg',
        byteLen: 2_400_000,
        width: 1200,
        height: 800,
        caption: 'The field at half past seven',
      },
    ],
  },
  {
    id: 'e-2',
    journalId: 'j-daily',
    title: 'A slow Sunday',
    body: {
      type: 'doc',
      content: [
        ...para(
          'Bread, coffee, and most of a book. Nothing happened, which was the entire point of it.',
        ),
        {
          type: 'bulletList',
          content: [
            {
              type: 'listItem',
              content: para('Finished the sourdough, finally got the crumb right'),
            },
            { type: 'listItem', content: para('Walked to the bridge and back') },
            { type: 'listItem', content: para('Did not open the laptop once') },
          ],
        },
      ],
    },
    localDate: day(1),
    tz: 'Europe/London',
    createdAt: iso(1),
    updatedAt: iso(1),
    tags: ['rest'],
    starred: false,
    attachments: [],
  },
  {
    id: 'e-3',
    journalId: 'j-travel',
    title: 'Arriving in Lisbon',
    body: {
      type: 'doc',
      content: [
        ...para(
          'The taxi driver took the long way along the river so I could see the bridge lit up. Worth every extra euro, and he knew it.',
        ),
        {
          type: 'media',
          attrs: {
            blob: 'a'.repeat(64),
            kind: 'image',
            mime: 'image/svg+xml',
            filename: 'harbour.jpg',
            caption: 'From the taxi window, somewhere near Belém',
          },
        },
        ...para(
          'The flat smells of woodsmoke and the window opens onto a courtyard where somebody was practising scales until about ten.',
        ),
      ],
    },
    localDate: day(8),
    tz: 'Europe/Lisbon',
    createdAt: iso(8),
    updatedAt: iso(7),
    tags: ['portugal', 'travel'],
    starred: true,
    location: {
      latitude: 38.7223,
      longitude: -9.1393,
      placeName: 'Alfama',
      locality: 'Lisbon',
      country: 'Portugal',
    },
    attachments: [
      {
        blob: 'a'.repeat(64),
        kind: 'image',
        mime: 'image/svg+xml',
        filename: 'harbour.jpg',
        byteLen: 3_100_000,
        width: 1200,
        height: 800,
        caption: 'From the taxi window, somewhere near Belém',
      },
    ],
  },
  {
    id: 'e-4',
    journalId: 'j-travel',
    title: 'The train to Porto',
    body: {
      type: 'doc',
      content: [
        ...para('Three hours of eucalyptus and red roofs.'),
        {
          type: 'media',
          attrs: {
            blob: 'b'.repeat(64),
            kind: 'image',
            mime: 'image/svg+xml',
            filename: 'train.jpg',
            caption: 'Somewhere past Coimbra',
          },
        },
        ...para(
          'I read one page and looked out of the window for the rest, which felt like the correct allocation of a morning.',
        ),
      ],
    },
    localDate: day(9),
    tz: 'Europe/Lisbon',
    createdAt: iso(9),
    updatedAt: iso(9),
    tags: ['portugal', 'trains'],
    starred: false,
    attachments: [
      {
        blob: 'b'.repeat(64),
        kind: 'image',
        mime: 'image/svg+xml',
        filename: 'train.jpg',
        byteLen: 2_800_000,
        width: 1200,
        height: 800,
        caption: 'Somewhere past Coimbra',
      },
    ],
  },
  {
    id: 'e-5',
    journalId: 'j-notes',
    title: 'On rereading',
    body: {
      type: 'doc',
      content: [
        ...para(
          'Started the Berger again. I remember almost none of it, which is either a failure of attention or the entire argument for rereading.',
        ),
        {
          type: 'blockquote',
          content: para('We only see what we look at. To look is an act of choice.'),
        },
        ...para('Twelve years since the last time. Different book now.'),
      ],
    },
    localDate: day(21),
    tz: 'Europe/London',
    createdAt: iso(21),
    updatedAt: iso(21),
    tags: ['books'],
    starred: false,
    attachments: [],
  },
  {
    id: 'e-assistant-today',
    journalId: 'j-assistant',
    title: '',
    body: {
      type: 'doc',
      content: [
        {
          type: 'heading',
          attrs: { level: 2 },
          content: [{ type: 'text', text: 'From the weekly plan' }],
        },
        ...para('Ask about the boiler quote before Friday; they said Thursday at the latest.'),
      ],
    },
    localDate: day(0),
    tz: 'Europe/London',
    createdAt: iso(2),
    updatedAt: iso(2),
    tags: [],
    starred: false,
    attachments: [],
  },
  {
    id: 'e-assistant-ahead',
    journalId: 'j-assistant',
    title: '',
    body: {
      type: 'doc',
      content: [
        {
          type: 'heading',
          attrs: { level: 2 },
          content: [{ type: 'text', text: 'From the quarterly review' }],
        },
        ...para('First of the month: the budget review is due. Bring last quarter\u2019s numbers.'),
      ],
    },
    localDate: day(-3),
    tz: 'Europe/London',
    createdAt: iso(2),
    updatedAt: iso(2),
    tags: [],
    starred: false,
    attachments: [],
  },
]

/**
 * Enough notes that the list has to be read the way a real one is: a few
 * pinned, most of them the person's own, some the assistant wrote off a
 * routine or a research job, some from calls -- and a spread of tags, a
 * handful used often and many used once, which is the shape a real vault's
 * tags took (forty of them on thirty-seven notes, thirty-one used once).
 *
 * `n-2` is the shape the assistant produces: a report it wrote off a
 * routine, which is why prose from the assistant has a home that is not
 * somebody's journal.
 */
const notes: Note[] = [
  // The finished meeting note lives here, among the ordinary ones: a note
  // a call wrote is a note like any other once the recording is gone. See
  // `mock-meetings.ts` for the recording and transcript that go with it.
  ...mockMeetingsSeedNotes(),
  {
    id: 'n-plan-marathon',
    title: 'Plan: run a marathon',
    body: {
      type: 'doc',
      content: [
        ...para(
          'Sixteen weeks back from the race. Three runs a week: two easy, one long on Sunday.',
        ),
        ...para('Long run grows by 2 km a week for three weeks, then drops back for one.'),
        ...para('A missed run is not made up; the next one is simply the next one.'),
      ],
    },
    tags: ['plan'],
    pinned: false,
    attachments: [],
    origin: 'own',
    createdAt: iso(35),
    updatedAt: iso(7),
  },
  {
    id: 'n-1',
    title: 'Boat, before the spring launch',
    body: {
      type: 'doc',
      content: [
        ...para('Antifoul the hull. Two coats, and leave a day between them.'),
        ...para('Replace the port jib sheet — the cover has gone furry at the clutch.'),
        ...para('Service the outboard: plugs, impeller, gearbox oil.'),
      ],
    },
    tags: ['boats'],
    pinned: true,
    attachments: [],
    origin: 'own',
    createdAt: iso(20),
    updatedAt: iso(3),
  },
  {
    id: 'n-2',
    title: 'Week of the 7th, looking back',
    body: {
      type: 'doc',
      content: [
        ...para(
          'Eleven hours went to the deck and four to the boat. Nothing at all was recorded against being a parent, which is the third week running.',
        ),
        ...para('Swimming held: four sessions, which clears the three-a-week cadence.'),
      ],
    },
    tags: ['review'],
    pinned: false,
    attachments: [],
    origin: 'assistant',
    createdAt: iso(2),
    updatedAt: iso(2),
  },
  ...moreNotes(),
]

/** One seeded note: `[title, origin, tags, days since made, days since
 *  changed, lines]`. */
type SeedNote = [string, Note['origin'], string[], number, number, string[]]

/** The rest of the demo's notes, kept terse so the seed above stays readable. */
function moreNotes(): Note[] {
  const seeds: SeedNote[] = [
    [
      'Sourdough, the version that works',
      'own',
      ['recipes', 'baking'],
      40,
      0.1,
      [
        '500 g flour, 350 g water, 100 g starter, 10 g salt.',
        'Fold every half hour for two hours, then leave it overnight in the fridge.',
      ],
    ],
    [
      'Morning brief',
      'assistant',
      ['brief'],
      0.2,
      0.2,
      [
        'Three things are due today and one is a day overdue. Nothing on the calendar until three.',
        'Swimming is one short of the week.',
      ],
    ],
    [
      'Questions for the surveyor',
      'own',
      ['house', 'moving'],
      6,
      0.3,
      [
        'Is the damp in the back bedroom rising or penetrating?',
        'How old is the boiler, and is the flue to current regulations?',
      ],
    ],
    [
      'Planning with Sam',
      'meeting',
      ['meeting', 'planning'],
      1,
      1,
      [
        'Sam and you went through the spring schedule. The launch moves a week later.',
        'Sam — send the revised timeline by Thursday.',
      ],
    ],
    [
      'Books to read next',
      'own',
      ['reading'],
      60,
      1,
      ['The Overstory. Piranesi. Something on the history of maps.'],
    ],
    [
      'Morning brief',
      'assistant',
      ['brief'],
      1.2,
      1.2,
      ['Two things due and nothing overdue. The dentist is at eleven.'],
    ],
    [
      'Gift ideas',
      'own',
      ['family'],
      25,
      4,
      ['Mum: the walking boots she keeps looking at. Leo: a proper sketchbook.'],
    ],
    [
      'Onboarding review',
      'meeting',
      ['meeting', 'work'],
      4,
      4,
      [
        'Petra walked through the new flow. The empty state needs another pass.',
        'Decision: ship the simplified empty state.',
      ],
    ],
    [
      'Which outboard for the dinghy',
      'assistant',
      ['research', 'boats'],
      5,
      5,
      ['Four options under 6 hp, compared on weight, fuel and what a harbour allows.'],
    ],
    [
      'Trip to the Lakes',
      'own',
      ['travel', 'family'],
      30,
      5,
      ['Two nights in Keswick. Catbells on the first morning if the weather holds.'],
    ],
    [
      'Garden, autumn jobs',
      'own',
      ['garden'],
      12,
      9,
      ['Lift the dahlias after the first frost. Mulch the roses. Plant the tulips late.'],
    ],
    [
      'Weekly review',
      'assistant',
      ['review'],
      9,
      9,
      ['Nine hours went to the deck. Swimming slipped to two sessions.'],
    ],
    [
      'Quarterly planning',
      'meeting',
      ['meeting', 'work', 'planning'],
      11,
      11,
      ['Three priorities for the quarter, and the one that was dropped.'],
    ],
    [
      'Ideas for the illustration portfolio',
      'own',
      ['work', 'ideas'],
      50,
      15,
      ['A series of harbour scenes at different hours. Maybe a zine.'],
    ],
    [
      'Pasta e ceci',
      'own',
      ['recipes'],
      70,
      18,
      ['Soffritto, a tin of chickpeas, rosemary, a handful of small pasta. Half mashed.'],
    ],
    [
      'Weekly review',
      'assistant',
      ['review'],
      16,
      16,
      ['Eight hours on the deck, three on the boat. Swimming held at three.'],
    ],
    [
      'Call with the bank',
      'meeting',
      ['meeting', 'money'],
      19,
      19,
      ['The fixed rate ends in March. Two options to compare before then.'],
    ],
    [
      'Things Leo said',
      'own',
      ['family', 'kids'],
      120,
      22,
      ['"Clouds are just sky that got tired."'],
    ],
    [
      'Bike maintenance',
      'own',
      ['bike'],
      45,
      33,
      ['Chain every 300 miles. Brake pads are at the wear line on the front.'],
    ],
    [
      'Fermentation notes',
      'own',
      ['recipes', 'fermenting'],
      90,
      40,
      ['Sauerkraut: 2% salt by weight. Ten days was right in this kitchen.'],
    ],
    [
      'Learning to sail: knots',
      'own',
      ['boats', 'sailing'],
      100,
      48,
      ['Bowline, clove hitch, round turn and two half hitches, cleat hitch.'],
    ],
    [
      'Tax year, what to gather',
      'own',
      ['money', 'admin'],
      150,
      70,
      ['Invoices, the pension statement, and the receipts for the studio.'],
    ],
  ]
  // Not `iso`, which moves by whole calendar days: a fraction of one is how
  // "made this morning" and "changed two hours ago" are written here.
  const at = (days: number) => new Date(Date.now() - days * 86_400_000).toISOString()
  return seeds.map(([title, origin, tags, made, changed, lines], i) => ({
    id: `n-seed-${i + 1}`,
    title,
    body: { type: 'doc', content: para(...lines) },
    tags,
    pinned: i === 0,
    attachments: [],
    origin,
    createdAt: at(made),
    updatedAt: at(changed),
  }))
}

// Gives the meeting-notes pipeline simulation a way to add a note once a
// mock recording finishes, without exporting `notes` itself. See
// `mock-meetings.ts`'s own doc on the note sink.
mockMeetingsInit({ addNote: (note) => notes.unshift(note) })

// ── The task domain ──────────────────────────────────────────────────────

function ahead(days: number): string {
  return day(-days)
}

/**
 * Two routines and a run, so the Assistant app has something in it.
 *
 * One of them is switched off, because a list where everything is on does not
 * show what the switch looks like.
 */
const routines: Routine[] = [
  // The morning brief: a routine the application owns, made when it was
  // switched on in Settings → Briefs. See docs/plans/briefs.md.
  {
    id: 'ro-brief',
    name: 'Morning brief',
    instructions: '',
    trigger: { type: 'schedule', at: '07:00', days: ['mon', 'tue', 'wed', 'thu', 'fri'] },
    graceMinutes: 240,
    enabled: true,
    kind: { type: 'brief', brief: 'morning', sections: MOCK_SECTIONS.morning, length: 'standard' },
    delivery: { ask: false },
    maxSteps: 8,
    lastRunAt: iso(1),
    createdAt: iso(30),
    updatedAt: iso(30),
  },
  // The weekly brief, Sunday mornings: today and the week ahead.
  {
    id: 'ro-brief-weekly',
    name: 'Weekly brief',
    instructions: '',
    trigger: { type: 'schedule', at: '08:00', days: ['sun'] },
    graceMinutes: 360,
    enabled: true,
    kind: { type: 'brief', brief: 'weekly', sections: MOCK_SECTIONS.weekly, length: 'long' },
    delivery: { ask: false },
    maxSteps: 8,
    createdAt: iso(30),
    updatedAt: iso(30),
  },
  // The daily podcast: the Feed's own brief, made from what was followed and
  // heard as a script, every morning at six.
  { ...mockBriefRoutine('ro-brief-podcast', 'podcast'), enabled: true, lastRunAt: iso(1) },
  {
    id: 'ro-review',
    name: 'Weekly review',
    instructions:
      'Look back over the last seven days: where the time went by area, which goals were touched and which were not, and how the habits went. Write it up as a note.',
    trigger: { type: 'schedule', at: '17:00', days: ['fri'] },
    graceMinutes: 240,
    enabled: false,
    createdAt: iso(20),
    updatedAt: iso(20),
  },
]

/** Eight in the morning on the most recent Sunday, today included. */
function lastSunday(): Date {
  const at = new Date()
  at.setDate(at.getDate() - at.getDay())
  at.setHours(8, 0, 0, 0)
  return at
}

/** This morning, at seven: when today's brief in the demo was made. */
function sevenToday(): Date {
  const at = new Date()
  at.setHours(7, 0, 0, 0)
  return at
}

const runs: RoutineRun[] = [
  // Today's brief, already looked at so the count on the app bar stays the
  // demo's one unseen run. What the Overview's Brief page opens on.
  {
    ...mockBriefRun('run-brief-today', 'ro-brief', mockBrief('morning'), sevenToday()),
    seen: true,
  },
  // Last Sunday's weekly brief, so the page has a week ahead to show.
  {
    ...mockBriefRun(
      'run-brief-weekly',
      'ro-brief-weekly',
      mockBrief('weekly', lastSunday()),
      lastSunday(),
    ),
    seen: true,
  },
  // This morning's daily podcast, already looked at.
  {
    ...mockBriefRun(
      'run-brief-podcast',
      'ro-brief-podcast',
      mockBrief('podcast'),
      new Date(new Date().setHours(6, 0, 0, 0)),
    ),
    seen: true,
  },
  {
    id: 'run-1',
    routineId: 'ro-brief',
    routineName: 'Morning brief',
    slot: iso(1),
    startedAt: iso(1),
    finishedAt: iso(1),
    outcome: 'done',
    reason: '',
    summary:
      'Three things are due today and one is a day overdue. Nothing on the calendar until three. Swimming is one short of the week.',
    conversationId: 'c-1',
    seen: false,
    steps: 2,
    delivered: [{ to: 'chat', ok: true, detail: 'Matrix' }],
  },
  {
    id: 'run-2',
    routineId: 'ro-brief',
    routineName: 'Morning brief',
    slot: iso(4),
    startedAt: iso(4),
    finishedAt: iso(4),
    outcome: 'skipped',
    reason: 'its 07:00 was 6 hours ago, past the 60 minutes it allows',
    summary: '',
    seen: true,
    steps: 0,
  },
  // The nightly dream's own run, so the transcript fold and the "N
  // proposals" reading on an expanded routine have something to show. Its id
  // is `DREAM_RUN` below, which several of the seeded proposals point back
  // at through `madeBy`. See docs/plans/dreaming.md.
  {
    id: 'run-dream-1',
    routineId: 'ro-dream-day',
    routineName: 'Nightly dream',
    slot: iso(0),
    startedAt: iso(0),
    finishedAt: iso(0),
    outcome: 'done',
    reason: '',
    summary: '3 proposals, 1 memory revised.',
    conversationId: 'c-dream-1',
    // Already looked at: the pending proposals it left are their own count,
    // on their own pane, and are what should read as unseen here -- not the
    // run that made them. Keeping this `true` also leaves `unseen_runs`
    // matching what `assistant.test.mjs` has always asserted.
    seen: true,
    steps: 4,
  },
]

/** The trigger in words. The real one derives this in Rust; see `Trigger`. */
function describeTrigger(t: Trigger): string {
  if (t.type === 'manual') return 'Only when you ask'
  if (t.type === 'taskDue')
    return t.leadDays === 1 ? 'The day before a task is due' : 'When a task falls due'
  if (t.type === 'beforeEvent') return `${t.leadMinutes} minutes before a meeting`
  // The monthly dream's own shape: a day of the month rather than of the
  // week. See `monthlySchedule` in `dream.ts`, which the interface also
  // computes for itself so this is not the only place it can come from.
  if (t.dayOfMonth != null) return `Monthly on the ${ordinal(t.dayOfMonth)} at ${t.at}`
  const days = t.days
  if (days.length === 0 || days.length === 7) return `Every day at ${t.at}`
  const weekdays = ['mon', 'tue', 'wed', 'thu', 'fri']
  if (days.length === 5 && weekdays.every((d) => days.includes(d as Weekday))) {
    return `Weekdays at ${t.at}`
  }
  if (days.length === 2 && days.includes('sat') && days.includes('sun')) {
    return `Weekends at ${t.at}`
  }
  return `${days.join(', ')} at ${t.at}`
}

/** Roughly when a schedule next fires. Good enough for a demo build. */
function nextSlot(t: Extract<Trigger, { type: 'schedule' }>): string {
  const [hour, minute] = t.at.split(':').map(Number)
  const next = new Date()
  next.setHours(hour ?? 7, minute ?? 0, 0, 0)
  if (next.getTime() <= Date.now()) next.setDate(next.getDate() + 1)
  return next.toISOString()
}

// No morning brief here: the briefs are the application's own, in Settings →
// Briefs, as in `domains::routines::templates`.
const TEMPLATES: RoutineTemplate[] = [
  {
    name: 'Weekly review',
    instructions:
      'Look back over the last seven days: where the time went by area, which goals were touched and which were not, how each goal and habit stood against its targets, and what is still open. Write it up as a note. Be honest about the areas that got nothing.',
    trigger: { type: 'schedule', at: '17:00', days: ['fri'] },
    note: 'An honest account of the week, written down.',
    available: true,
  },
  {
    name: 'Weekend planner',
    instructions:
      'Look at the weekend: what is on the calendar, what is due, which parts of my life have had no time this week, and which goals are still short of a weekly time target. Suggest a shape for Saturday and Sunday and block out time for two or three things worth doing, filed under the goal they are for. Leave plenty unbooked.',
    trigger: { type: 'schedule', at: '18:00', days: ['thu'] },
    note: 'Something planned for the weekend, before it arrives.',
    available: true,
  },
  {
    name: 'Something to read',
    instructions:
      'Look at what is on my shelves and what I have finished lately. Pick two or three things from what is already there that fit what I seem interested in, and write me a note saying why each one.',
    trigger: { type: 'schedule', at: '20:00', days: ['sun'] },
    note: 'A nudge towards what is already on the shelf.',
    available: true,
  },
  {
    name: 'Meeting prep',
    instructions:
      'Before this meeting, look through my journal, my tasks and my notes for anything about the people in it or the subject, and write me a short note: who they are, what we last said, and what is outstanding.',
    trigger: { type: 'beforeEvent', leadMinutes: 60, areaId: null },
    note: 'Who is coming, and what you last said to them.',
    available: true,
  },
]

const projects: Project[] = [
  {
    id: 'p-house',
    name: 'Move house',
    purpose: { type: 'area', id: 'r-parent' },
    notes: 'Completion is the 12th. Everything hangs off that.',
    color: '#c2410c',
    icon: '\u{1f4e6}',
    status: 'active',
    priority: 'high',
    startDate: day(20),
    dueDate: ahead(12),
    estimateMinutes: 3_600,
    tags: ['home'],
    sortOrder: 0,
    createdAt: iso(40),
    updatedAt: iso(1),
  },
  {
    id: 'p-site',
    name: 'Rebuild the site',
    purpose: { type: 'goal', id: 'g-ship' },
    notes: 'Static, fast, and no analytics.',
    color: '#0f766e',
    icon: '\u{1f5a5}\u{fe0f}',
    status: 'active',
    priority: 'medium',
    dueDate: ahead(30),
    estimateMinutes: 1_800,
    tags: ['work'],
    sortOrder: 1,
    createdAt: iso(60),
    updatedAt: iso(3),
  },
  {
    id: 'p-garden',
    name: 'The garden',
    notes: '',
    color: '#15803d',
    icon: '\u{1f331}',
    status: 'paused',
    priority: 'low',
    tags: ['home'],
    sortOrder: 2,
    createdAt: iso(120),
    updatedAt: iso(30),
  },
]

let taskSeq = 0

function seedTask(t: Partial<Task> & { title: string }): Task {
  taskSeq += 1
  return {
    id: `t-${taskSeq}`,
    projectId: null,
    parentId: null,
    notes: '',
    status: 'todo',
    priority: 'none',
    tags: [],
    sortOrder: 0,
    createdAt: iso(10),
    updatedAt: iso(1),
    ...t,
  }
}

const tasks: Task[] = [
  // Time-sensitive: a deadline nobody can move, made from an email, and one
  // filing is asking about (a new goal under Money... here, Work).
  seedTask({
    id: 't-tax',
    title: 'Pay the quarterly tax estimate',
    dueDate: ahead(3),
    dueTime: '17:00:00',
    priority: 'high',
    timeSensitive: true,
    source: {
      type: 'mail',
      accountId: 'acc-1',
      threadId: 'th-1',
      messageId: 'm-1',
      subject: 'Reminder: Q4 estimated payment due',
      from: 'Tax Office <no-reply@tax.example>',
    },
    filed: {
      at: iso(0),
      outcome: {
        type: 'ask',
        new: { kind: 'goal', title: 'Keep taxes current', areaId: 'r-work' },
      },
    },
    sortOrder: 0,
  }),
  seedTask({
    id: 't-passport',
    title: 'Renew passport before the trip',
    dueDate: ahead(9),
    timeSensitive: true,
    filed: {
      at: iso(0),
      outcome: { type: 'filed', into: { kind: 'area', id: 'r-self' }, confidence: 0.82 },
    },
    purpose: { type: 'area', id: 'r-self' },
    sortOrder: 1,
  }),
  // Move house: a board with something in most columns.
  seedTask({
    id: 't-pack',
    title: 'Pack the study',
    projectId: 'p-house',
    status: 'doing',
    priority: 'high',
    dueDate: ahead(2),
    estimateMinutes: 240,
    tags: ['moving'],
    notes: 'The books are the whole job. Everything else is an afternoon.',
    sortOrder: 0,
  }),
  seedTask({
    id: 't-books',
    title: 'Box up the books',
    projectId: 'p-house',
    parentId: 't-pack',
    status: 'done',
    completedAt: iso(1),
    estimateMinutes: 120,
    sortOrder: 0,
  }),
  seedTask({
    id: 't-shelves',
    title: 'Take the shelves down',
    projectId: 'p-house',
    parentId: 't-pack',
    dueDate: ahead(2),
    estimateMinutes: 60,
    sortOrder: 1,
  }),
  seedTask({
    id: 't-cables',
    title: 'Label the cables',
    projectId: 'p-house',
    parentId: 't-pack',
    priority: 'low',
    sortOrder: 2,
  }),
  seedTask({
    id: 't-van',
    title: 'Book the van',
    projectId: 'p-house',
    priority: 'urgent',
    dueDate: day(1),
    dueTime: '17:00:00',
    estimateMinutes: 30,
    tags: ['moving', 'money'],
    notes: 'Two quotes so far. The cheaper one has no tail lift.',
    sortOrder: 1,
  }),
  seedTask({
    id: 't-meter',
    title: 'Read the meters on the day',
    projectId: 'p-house',
    status: 'backlog',
    dueDate: ahead(12),
    sortOrder: 2,
  }),
  seedTask({
    id: 't-broadband',
    title: 'Chase the broadband transfer',
    projectId: 'p-house',
    status: 'blocked',
    priority: 'high',
    tags: ['admin'],
    notes: 'They said 5 working days on the 3rd. It has been nine.',
    sortOrder: 3,
  }),
  seedTask({
    id: 't-deposit',
    title: 'Get the deposit back',
    projectId: 'p-house',
    status: 'done',
    completedAt: iso(4),
    tags: ['money'],
    sortOrder: 4,
  }),

  // The site.
  seedTask({
    id: 't-type',
    title: 'Settle the type scale',
    projectId: 'p-site',
    status: 'doing',
    priority: 'medium',
    dueDate: ahead(1),
    estimateMinutes: 90,
    tags: ['design'],
    // To be put to Petra at the next meeting with her: it is on that card.
    raiseWith: [{ name: 'Petra Raman', email: 'petra@example.com' }],
    sortOrder: 0,
  }),
  seedTask({
    id: 't-build',
    title: 'Move the build to the new runner',
    projectId: 'p-site',
    dueDate: ahead(5),
    estimateMinutes: 180,
    tags: ['work'],
    raiseWith: [{ name: 'Marcus' }],
    sortOrder: 1,
  }),
  seedTask({
    id: 't-archive',
    title: 'Import the old archive',
    projectId: 'p-site',
    status: 'backlog',
    tags: ['work'],
    sortOrder: 2,
  }),

  // The inbox: captured, not filed. Including one that has gone past.
  seedTask({
    id: 't-dentist',
    title: 'Ring the dentist back',
    priority: 'high',
    dueDate: day(2),
    tags: ['admin'],
    sortOrder: 0,
  }),
  seedTask({ id: 't-boots', title: 'Resole the walking boots', sortOrder: 1 }),
  seedTask({
    id: 't-gift',
    title: 'Something for Ana\u{2019}s birthday',
    dueDate: ahead(6),
    tags: ['family'],
    sortOrder: 2,
  }),
  // Under the marathon goal: one finished this week, one open.
  seedTask({
    id: 't-m-shoes',
    title: 'Buy a second pair of running shoes',
    status: 'done',
    completedAt: iso(1),
    purpose: { type: 'goal', id: 'g-marathon' },
  }),
  seedTask({
    id: 't-m-race',
    title: 'Enter the autumn marathon',
    purpose: { type: 'goal', id: 'g-marathon' },
  }),
]

function blockAt(
  id: string,
  taskId: string,
  daysAgo: number,
  hour: number,
  minutes: number,
  kind: BlockKind,
): TimeBlock {
  const start = new Date()
  start.setDate(start.getDate() - daysAgo)
  start.setHours(hour, 0, 0, 0)
  return {
    id,
    subject: { type: 'task', id: taskId },
    title: '',
    start: start.toISOString(),
    end: new Date(start.getTime() + minutes * 60_000).toISOString(),
    localDate: day(daysAgo),
    tz: Intl.DateTimeFormat().resolvedOptions().timeZone,
    allDay: false,
    kind,
    notes: '',
    tags: [],
    createdAt: iso(daysAgo),
    updatedAt: iso(daysAgo),
  }
}

const blocks: TimeBlock[] = [
  // The marathon's sessions this week: one done, two still to come.
  ...[
    blockAt('b-m1', 't-books', 2, 7, 40, 'actual'),
    blockAt('b-m2', 't-books', -1, 7, 45, 'planned'),
    blockAt('b-m3', 't-books', -3, 8, 120, 'planned'),
  ].map((b): TimeBlock => ({
    ...b,
    subject: { type: 'adhoc' },
    title: 'Run',
    purpose: { type: 'goal', id: 'g-marathon' },
  })),
  blockAt('b-1', 't-books', 1, 10, 150, 'actual'),
  blockAt('b-2', 't-pack', 0, 9, 120, 'planned'),
  blockAt('b-3', 't-type', 2, 14, 75, 'actual'),
  blockAt('b-4', 't-van', -1, 11, 30, 'planned'),
]

// ── The calendar domain ──────────────────────────────────────────────────
//
// Two subscribed calendars and a week of plausible meetings, so the grid can
// be designed against something that looks like a real Tuesday rather than
// against an empty page. One of them is deliberately in a failed state: a
// feed that cannot be reached is a thing the sidebar has to say well, and it
// is hard to get right if you never see it.
//
// Beside them, two account calendars that can be written to -- Fastmail's
// over CalDAV, and Google's "Work" -- so a new event has somewhere to go
// other than this computer. None is the default to begin with: new events
// are blocks until somebody chooses otherwise, as in a fresh vault.

const calendars: CalendarInfo[] = [
  {
    id: 'c-work',
    name: 'Petra — Work',
    areaId: 'r-work',
    color: '#0369a1',
    origin: { type: 'url', url: 'https://calendar.google.com/calendar/ical/…/basic.ics' },
    provider: 'google',
    visible: true,
    refreshMinutes: 60,
    lastSyncedAt: iso(0),
    isDefault: false,
    readOnly: false,
    createdAt: iso(30),
    updatedAt: iso(0),
    events: 0,
    access: 'readOnly',
  },
  {
    id: 'c-holidays',
    name: 'Public holidays',
    color: '#15803d',
    origin: { type: 'url', url: 'https://example.com/holidays.ics' },
    provider: 'other',
    visible: true,
    refreshMinutes: 1440,
    lastSyncedAt: iso(3),
    lastError: 'there is no calendar at that address any more. It may have been revoked.',
    isDefault: false,
    readOnly: false,
    createdAt: iso(60),
    updatedAt: iso(0),
    events: 0,
    access: 'readOnly',
  },
  // An account calendar (phase 6): read from `acct-fastmail`'s own CalDAV
  // collection rather than a pasted URL, so `CalendarNav` has something to
  // group under an account address from the first day.
  {
    id: 'c-fastmail-home',
    name: 'Home',
    color: '#9333ea',
    origin: {
      type: 'account',
      accountId: 'acct-fastmail',
      remoteId: '/dav/calendars/user/me@fastmail.com/home/',
      remoteName: 'Home',
      source: 'calDav',
    },
    provider: 'other',
    visible: true,
    refreshMinutes: 60,
    lastSyncedAt: iso(0),
    isDefault: false,
    readOnly: false,
    createdAt: iso(10),
    updatedAt: iso(0),
    events: 0,
    access: 'writable',
  },
  // Google's own calendar, read and written over the Calendar API with the
  // account's OAuth sign-in -- and the one whose events can be opened in the
  // editor with guests, a description and a repeat.
  {
    id: 'c-google-work',
    name: 'Work',
    color: '#c2410c',
    origin: {
      type: 'account',
      accountId: 'acct-google',
      remoteId: 'primary',
      remoteName: 'me@gmail.com',
      source: 'google',
    },
    provider: 'google',
    visible: true,
    refreshMinutes: 15,
    lastSyncedAt: iso(0),
    isDefault: false,
    readOnly: false,
    createdAt: iso(20),
    updatedAt: iso(0),
    events: 0,
    access: 'writable',
  },
]

/**
 * Scopes that let an account write to its calendars -- mirrors
 * `Account::can_write_calendars` in `jatayu-core`. An OAuth account signed
 * in before calendar writing existed has only the read scope, and its
 * calendars answer `needsSignIn` until it signs in again.
 */
const CALENDAR_WRITE_SCOPES = [
  'https://www.googleapis.com/auth/calendar.events',
  'https://www.googleapis.com/auth/calendar',
  'Calendars.ReadWrite',
  'https://graph.microsoft.com/Calendars.ReadWrite',
]

/** Whether a new event can go on `c` -- `access_of` in the calendars domain. */
function mockCalendarAccess(c: Calendar): CalendarAccess {
  if (c.origin.type !== 'account' || c.readOnly) return 'readOnly'
  const accountId = c.origin.accountId
  const account = accounts.find((a) => a.id === accountId)
  if (!account) return 'readOnly'
  const needsScope = account.provider === 'google' || account.provider === 'microsoft'
  if (
    needsScope &&
    account.auth.type === 'oAuth' &&
    !account.auth.scopes.some((s) => CALENDAR_WRITE_SCOPES.includes(s))
  ) {
    return 'needsSignIn'
  }
  return 'writable'
}

/** A calendar as `list_calendars` answers it: counted, and with its access worked out. */
function calendarInfo(c: Calendar): CalendarInfo {
  return {
    ...c,
    events: events.filter((e) => e.calendarId === c.id).length,
    access: mockCalendarAccess(c),
  }
}

/**
 * Every calendar `acct-fastmail` offers over CalDAV, discovery-shaped --
 * what `list_account_calendars` answers with. `Home` is already subscribed
 * (it is `c-fastmail-home` above); `Work` is not, so the add-calendar
 * sheet's "From an account" tab has something left to offer.
 */
const fastmailRemoteCalendars: RemoteCalendarInfo[] = [
  {
    remoteId: '/dav/calendars/user/me@fastmail.com/home/',
    name: 'Home',
    color: '#9333ea',
    source: 'calDav',
    writable: true,
    subscribed: true,
    calendarId: 'c-fastmail-home',
  },
  {
    remoteId: '/dav/calendars/user/me@fastmail.com/work/',
    name: 'Work',
    color: '#0f766e',
    source: 'calDav',
    writable: true,
    subscribed: false,
    calendarId: null,
  },
]

/**
 * What `acct-google` offers: its own calendar, subscribed above as "Work",
 * and a family calendar somebody shared with it read-only -- the shape a
 * picker has to leave out of "where can a new event go".
 */
const googleRemoteCalendars: RemoteCalendarInfo[] = [
  {
    remoteId: 'primary',
    name: 'Work',
    color: '#c2410c',
    source: 'google',
    writable: true,
    subscribed: true,
    calendarId: 'c-google-work',
  },
  {
    remoteId: 'family0123@group.calendar.google.com',
    name: 'Family',
    color: '#15803d',
    source: 'google',
    writable: false,
    subscribed: false,
    calendarId: null,
  },
]

/** Each account's discoverable calendars, by account id. */
const remoteCalendarsOf: Record<string, RemoteCalendarInfo[]> = {
  'acct-fastmail': fastmailRemoteCalendars,
  'acct-google': googleRemoteCalendars,
}

// ── Accounts ──────────────────────────────────────────────────────────────
//
// Two seeded accounts, deliberately unlike each other: one OAuth, one a
// password; one with the calendar switched on, one without -- so a
// Settings → Accounts screen built against this mock has both shapes to
// draw from the first day, rather than discovering the password case only
// once somebody adds a Fastmail account by hand.

const accounts: AccountView[] = [
  {
    id: 'acct-google',
    provider: 'google',
    address: 'me@gmail.com',
    displayName: 'Personal Gmail',
    identities: [],
    imap: { host: 'imap.gmail.com', port: 993, security: 'tls' },
    smtp: { host: 'smtp.gmail.com', port: 465, security: 'tls' },
    caldav: null,
    auth: {
      type: 'oAuth',
      clientId: 'demo-app.apps.googleusercontent.com',
      authUrl: 'https://accounts.google.com/o/oauth2/v2/auth',
      tokenUrl: 'https://oauth2.googleapis.com/token',
      // Signed in since calendar writing arrived, so its calendars can take
      // a new event. Drop the last scope to see them ask to sign in again.
      scopes: [
        'https://mail.google.com/',
        'https://www.googleapis.com/auth/calendar.readonly',
        'https://www.googleapis.com/auth/calendar.events',
      ],
    },
    services: { mail: true, calendar: true },
    assistantAccess: {
      read: true,
      draft: true,
      edit: true,
      remove: true,
      archive: true,
      send: false,
    },
    mcpAccess: { read: true, draft: true, edit: true, remove: true, archive: true, send: false },
    assistantProviderAcknowledged: 'OpenAI',
    attachmentCapBytes: null,
    status: { type: 'ok' },
    lastSyncedAt: iso(0),
    createdAt: iso(120),
    updatedAt: iso(0),
    hasPassword: false,
    signedIn: true,
    // (p) TODO: the Superhuman-layer agent's `MailAi` -- see `types.ts`'s
    // own TODO(p). Categorising and summaries on, auto-draft off, so both
    // halves of the split-inbox walkthrough (tabs with real categories, a
    // Summarise button) have something to show without every thread
    // opening straight into a drafted reply. Writing help on, so an open
    // thread offers its three suggested replies beside Reply.
    mailAi: { categorize: true, autoDraft: false, summaries: true, writing: true },
  },
  {
    id: 'acct-fastmail',
    provider: 'fastmail',
    address: 'me@fastmail.com',
    displayName: 'Fastmail',
    identities: [
      { name: 'Me', address: 'me@fastmail.com', signatureHtml: '<p>Sent from Fastmail</p>' },
    ],
    imap: { host: 'imap.fastmail.com', port: 993, security: 'tls' },
    smtp: { host: 'smtp.fastmail.com', port: 465, security: 'tls' },
    caldav: 'https://caldav.fastmail.com',
    auth: { type: 'password', username: 'me@fastmail.com' },
    services: { mail: true, calendar: true },
    assistantAccess: {
      read: true,
      draft: true,
      edit: true,
      remove: true,
      archive: true,
      send: false,
    },
    mcpAccess: {
      read: false,
      draft: false,
      edit: false,
      remove: false,
      archive: false,
      send: false,
    },
    assistantProviderAcknowledged: null,
    mailAi: { categorize: false, autoDraft: false, summaries: false },
    attachmentCapBytes: 25_000_000,
    status: { type: 'ok' },
    lastSyncedAt: iso(1),
    createdAt: iso(200),
    updatedAt: iso(1),
    hasPassword: true,
    signedIn: true,
    // (p) TODO: unacknowledged, so Settings → AI features' Mail switches
    // have an account to demonstrate the "not for this account yet" state
    // on -- every switch off, per `MailAi`'s own default.
  },
]

/** Mirrors `Provider::preset` in `jatayu-core`; see that function for the
 *  rationale behind each host, port and scope. */
const MAIL_PROVIDER_PRESETS: MailProviderInfo[] = [
  {
    provider: 'google',
    label: 'Google',
    imap: { host: 'imap.gmail.com', port: 993, security: 'tls' },
    smtp: { host: 'smtp.gmail.com', port: 465, security: 'tls' },
    caldav: null,
    oauth: {
      authUrl: 'https://accounts.google.com/o/oauth2/v2/auth',
      tokenUrl: 'https://oauth2.googleapis.com/token',
      mailScopes: ['https://mail.google.com/'],
      calendarScopes: [
        'https://www.googleapis.com/auth/calendar.readonly',
        'https://www.googleapis.com/auth/calendar.events',
      ],
    },
    needsClientSecret: true,
    appPasswordHelpUrl: null,
  },
  {
    provider: 'microsoft',
    label: 'Microsoft 365 / Outlook',
    imap: { host: 'outlook.office365.com', port: 993, security: 'tls' },
    smtp: { host: 'smtp.office365.com', port: 587, security: 'startTls' },
    caldav: null,
    oauth: {
      authUrl: 'https://login.microsoftonline.com/common/oauth2/v2.0/authorize',
      tokenUrl: 'https://login.microsoftonline.com/common/oauth2/v2.0/token',
      mailScopes: [
        'https://outlook.office.com/IMAP.AccessAsUser.All',
        'https://outlook.office.com/SMTP.Send',
        'offline_access',
      ],
      calendarScopes: ['Calendars.ReadWrite'],
    },
    needsClientSecret: false,
    appPasswordHelpUrl: null,
  },
  {
    provider: 'iCloud',
    label: 'iCloud',
    imap: { host: 'imap.mail.me.com', port: 993, security: 'tls' },
    smtp: { host: 'smtp.mail.me.com', port: 587, security: 'startTls' },
    caldav: 'https://caldav.icloud.com',
    oauth: null,
    needsClientSecret: false,
    appPasswordHelpUrl: 'https://support.apple.com/en-us/102654',
  },
  {
    provider: 'fastmail',
    label: 'Fastmail',
    imap: { host: 'imap.fastmail.com', port: 993, security: 'tls' },
    smtp: { host: 'smtp.fastmail.com', port: 465, security: 'tls' },
    caldav: 'https://caldav.fastmail.com',
    oauth: null,
    needsClientSecret: false,
    appPasswordHelpUrl: 'https://www.fastmail.help/hc/en-us/articles/360058752854',
  },
  {
    provider: 'yahoo',
    label: 'Yahoo',
    imap: { host: 'imap.mail.yahoo.com', port: 993, security: 'tls' },
    smtp: { host: 'smtp.mail.yahoo.com', port: 465, security: 'tls' },
    caldav: null,
    oauth: null,
    needsClientSecret: false,
    appPasswordHelpUrl: 'https://help.yahoo.com/kb/SLN15241.html',
  },
  {
    provider: 'custom',
    label: 'Custom (IMAP)',
    imap: { host: '', port: 993, security: 'tls' },
    smtp: { host: '', port: 587, security: 'startTls' },
    caldav: null,
    oauth: null,
    needsClientSecret: false,
    appPasswordHelpUrl: null,
  },
]

/** Password secrets the mock has been given, keyed by account id -- what
 *  `has_password` and `signed_in` are computed from after `save_account_password`. */
const accountPasswords = new Map<string, string>([['acct-fastmail', 'hunter2-demo']])

// ── Chat links ───────────────────────────────────────────────────────────
//
// The assistant as a Matrix bot -- docs/plans/chat.md. Empty to begin with,
// so Settings → Chat opens on its "add a bot" state.
//
// A real link signs in on its own task and reports when it gets there; the
// mock has no task, and no timers (a `setTimeout` at module load would keep
// the test runner's process alive). So a link just saved reads `connecting`
// once, and `chat_links` -- which the open panel calls every few seconds --
// settles whatever it finds connecting to `online` as it answers. The
// password is dropped at the same moment, the way a real one is once a
// session exists.

const chatLinks: ChatLinkView[] = []

/** The mock owner's devices, as a running bot would list them. The third is
 *  signed in but not signed by the account, the kind a stranger would add. */
const MOCK_OWNER_DEVICES: Omit<ChatDevice, 'trusted'>[] = [
  { deviceId: 'KQZVMBXTHE', displayName: 'Element on iPhone', crossSigned: true },
  { deviceId: 'RWNPCLDYAF', displayName: 'Element Desktop', crossSigned: true },
  { deviceId: 'TGUJSOHXIB', displayName: null, crossSigned: false },
]
/** Ids of the links the next `chat_links` will move from connecting to online. */
const chatSettling = new Set<string>()

function chatStatus(state: ChatState, detail: string): ChatStatus {
  return { state, detail, since: new Date().toISOString() }
}

function settleChatLinks() {
  for (const view of chatLinks) {
    advanceChatVerification(view)
    if (!chatSettling.delete(view.link.id)) continue
    const m = view.link.service
    view.signedIn = true
    view.hasPassword = false
    view.ownerVerified = false
    view.status = chatStatus('online', `Signed in as ${m.userId}. Talking to ${m.owner}.`)
    // The first device to write while none is trusted is the one the pane
    // says was turned away.
    if (m.trustedDevices.length === 0) {
      view.untrustedDevice = {
        deviceId: MOCK_OWNER_DEVICES[0]!.deviceId,
        displayName: MOCK_OWNER_DEVICES[0]!.displayName,
        at: new Date().toISOString(),
      }
    }
  }
}

// A verification moves on the same way, one stage per `chat_links`: a
// request sent from Settings has its emoji by the next poll, and a match
// said here is matched by "the owner's device" by the one after. The seven
// are fixed, from the specification's table, so a screenshot is the same
// every time.
const MOCK_EMOJI = [
  { symbol: '🐶', name: 'Dog' },
  { symbol: '🚀', name: 'Rocket' },
  { symbol: '🍄', name: 'Mushroom' },
  { symbol: '🎸', name: 'Guitar' },
  { symbol: '🔑', name: 'Key' },
  { symbol: '🌍', name: 'Globe' },
  { symbol: '⚓', name: 'Anchor' },
]

function verificationStep(
  v: ChatVerification,
  stage: ChatVerification['stage'],
  detail: string,
): ChatVerification {
  return { ...v, stage, detail, since: new Date().toISOString() }
}

function advanceChatVerification(view: ChatLinkView) {
  const v = view.verification
  if (!v) return
  if (v.stage === 'requested') {
    view.verification = {
      ...verificationStep(v, 'comparing', 'Do these match what your device shows?'),
      device: 'Element on iPhone',
      emoji: MOCK_EMOJI,
      decimals: [4123, 7781, 2054],
    }
  } else if (v.stage === 'confirmed') {
    view.verification = verificationStep(
      v,
      'done',
      "Verified. You and the bot now trust each other's keys.",
    )
    view.ownerVerified = true
  }
}

function chatVerificationOf(id: string, flow?: string): ChatLinkView {
  const view = chatLinks.find((v) => v.link.id === id)
  if (!view || view.status.state !== 'online') {
    throw new VaultError(
      'conflict',
      'The bot is not running here, so it cannot verify anybody. Switch it on and wait until it is online.',
    )
  }
  if (flow !== undefined && view.verification?.flow !== flow) {
    throw new VaultError('network', 'That verification is over. Start another one to try again.')
  }
  return view
}

/** Each seeded account's sync progress, as `sync_status` reads it back --
 *  both already settled at rest, the shape an account looks like once its
 *  first sync is long done, each with a pass that finished a minute or two
 *  ago, so Sync now's "last synced" has something to say from the start.
 *  `sync_account` nudges one back through a couple of phases before settling
 *  again, so a status screen built against this mock has something to
 *  watch move. A fixed instant computed once at load, not a timer: see
 *  `seedScheduledSend` in `mock-mail.ts` for why nothing here may start one. */
const mailSyncProgress = new Map<string, MailSyncProgress>(
  accounts.map((a, i) => [
    a.id,
    {
      accountId: a.id,
      phase: 'idling',
      done: 0,
      total: 0,
      lastError: null,
      lastSyncedAt: new Date(Date.now() - (60 + i * 45) * 1000).toISOString(),
    },
  ]),
)

function eventAt(
  id: string,
  calendarId: string,
  daysAhead: number,
  hour: number,
  minutes: number,
  title: string,
  extra: Partial<CalendarEvent> = {},
): CalendarEvent {
  const start = new Date()
  start.setDate(start.getDate() + daysAhead)
  start.setHours(hour, 0, 0, 0)
  const localDate = day(-daysAhead)
  return {
    id,
    calendarId,
    uid: `${id}@example.com`,
    title,
    description: '',
    location: '',
    start: start.toISOString(),
    end: new Date(start.getTime() + minutes * 60_000).toISOString(),
    localDate,
    endDate: localDate,
    tz: Intl.DateTimeFormat().resolvedOptions().timeZone,
    allDay: false,
    status: 'confirmed',
    organizer: '',
    url: '',
    busy: true,
    updatedAt: iso(1),
    ...extra,
  }
}

const events: CalendarEvent[] = [
  eventAt('ev-1', 'c-work', 0, 9, 15, 'Stand-up', { location: 'Meeting room 4' }),
  eventAt('ev-2', 'c-work', 0, 11, 60, 'Design review', {
    organizer: 'Petra Raman',
    description: 'Bring the two options and the numbers behind them.',
    // Somebody to brief on, outside the team too: the calendar's brief and
    // the offer's both read their people from here.
    attendees: [
      'Petra Raman <petra@example.com>',
      'Marcus Webb <marcus.webb@example.com>',
      'Jake Okafor <jake@northwind.example>',
      'me@gmail.com',
    ],
  }),
  eventAt('ev-3', 'c-work', 0, 15, 30, 'One-to-one', { status: 'tentative' }),
  eventAt('ev-4', 'c-work', 1, 9, 15, 'Stand-up', { location: 'Meeting room 4' }),
  eventAt('ev-5', 'c-work', 1, 13, 90, 'Quarterly planning'),
  eventAt('ev-6', 'c-work', 2, 9, 15, 'Stand-up', { location: 'Meeting room 4' }),
  eventAt('ev-7', 'c-work', 2, 16, 45, 'Retro', { status: 'cancelled', busy: false }),
  eventAt('ev-8', 'c-work', 3, 10, 120, 'Workshop', { location: 'Off site' }),
  eventAt('ev-9', 'c-holidays', 4, 0, 1440, 'Spring bank holiday', {
    allDay: true,
    busy: false,
  }),
  // Spans right now, deliberately, and carries a join link -- see
  // `meeting-hosts.ts`'s `MEETING_HOSTS`. Without this, nothing in the mock
  // calendar was ever "in progress" while the app happened to be open, and
  // `EventDetail`'s "Take notes" button -- which only draws for an online
  // call between its own start and end -- had nothing to be exercised
  // against outside a real vault.
  (() => {
    const start = new Date(Date.now() - 15 * 60_000)
    const end = new Date(Date.now() + 15 * 60_000)
    const localDate = day(0)
    return {
      id: 'ev-now',
      calendarId: 'c-work',
      uid: 'ev-now@example.com',
      title: 'Design sync',
      description: 'Weekly design sync. Join: https://meet.google.com/abc-defg-hij',
      location: '',
      start: start.toISOString(),
      end: end.toISOString(),
      localDate,
      endDate: localDate,
      tz: Intl.DateTimeFormat().resolvedOptions().timeZone,
      allDay: false,
      status: 'confirmed',
      organizer: 'petra@example.com',
      url: 'https://meet.google.com/abc-defg-hij',
      busy: true,
      updatedAt: iso(0),
    } satisfies CalendarEvent
  })(),
]

// Six weeks of past meetings, so the Overview's meeting and people cards have
// a history to count. Weekdays only, in the shapes a working calendar has: a
// daily stand-up, a weekly one-to-one, a fortnightly review, a lunch, and an
// all-hands too large to be time with anybody in particular.
{
  const team = [
    'Petra Raman <petra@example.com>',
    'Marcus Webb <marcus.webb@example.com>',
    'Nadia Osei <nadia@example.com>',
  ]
  const everybody = [
    ...team,
    'Sofia Alonso <sofia@example.com>',
    'Tom Fenwick <tom.fenwick@example.com>',
    'Ben Carrow <ben@example.com>',
    'Yuki Tanaka <yuki.tanaka@example.com>',
    'Jordan Lee <jordan@example.com>',
    'Ines Duarte <ines@example.com>',
    'Omar Haddad <omar@example.com>',
    'me@gmail.com',
  ]
  for (let back = 1; back <= 42; back++) {
    const at = new Date()
    at.setDate(at.getDate() - back)
    const weekday = at.getDay()
    if (weekday === 0 || weekday === 6) continue
    const id = (what: string) => `ev-past-${back}-${what}`
    events.push(
      eventAt(id('standup'), 'c-work', -back, 9, 15, 'Stand-up', {
        location: 'Meeting room 4',
        attendees: [...team, 'me@gmail.com'],
      }),
    )
    if (weekday === 2) {
      events.push(
        eventAt(id('1on1'), 'c-work', -back, 14, 30, 'One-to-one', {
          organizer: 'Petra Raman',
          attendees: ['Petra Raman <petra@example.com>', 'Sam Weatherby <me@gmail.com>'],
        }),
      )
    }
    if (weekday === 4 && Math.floor(back / 7) % 2 === 0) {
      events.push(
        eventAt(id('review'), 'c-work', -back, 11, 60, 'Design review', {
          organizer: 'Petra Raman',
          attendees: [...team, 'Jordan Lee <jordan@example.com>'],
        }),
      )
    }
    if (weekday === 3 && back % 2 === 1) {
      events.push(
        eventAt(id('lunch'), 'c-work', -back, 12, 60, 'Lunch with Ana', {
          attendees: ['Ana Ferreira'],
        }),
      )
    }
    if (weekday === 5) {
      events.push(
        eventAt(id('allhands'), 'c-work', -back, 16, 45, 'All hands', {
          attendees: everybody,
        }),
      )
      // Overlapping the all-hands on purpose: two at once are one hour of a
      // day, and the "Time in meetings" card should say so.
      events.push(eventAt(id('focus'), 'c-work', -back, 16, 90, 'Focus time'))
    }
  }
}

// ── Writing to an account calendar ───────────────────────────────────────
//
// The real backend writes to Google, Graph or CalDAV and lets the calendar's
// sync bring the result back as occurrences. The mock has no server, so it
// writes the occurrences itself -- twelve weeks of them for a repeat, which
// is more than the grid shows at once -- and keeps what it was asked for
// beside them, because an occurrence row has no room for a guest's address,
// their answer or the rule, and `load_event` has to hand all three back.

/** What a series was written from, and whose it is. */
interface MockSeries {
  calendarId: string
  draft: EventDraft
  organizer: string
  /** This account organised it -- only then may it be changed. */
  own: boolean
}
const mockSeries = new Map<string, MockSeries>()
/** Which series each written occurrence belongs to, by event id. */
const seriesOfEvent = new Map<string, string>()
/** A change made to one occurrence alone, by event id. */
const occurrenceEdits = new Map<string, EventDraft>()
let mockSeriesCounter = 0
let mockEventCounter = 0
/** How far ahead the mock writes a repeat -- the real backend reaches two years. */
const MOCK_SERIES_DAYS = 84

/** The fields of an occurrence that come from what was asked for. */
function eventFields(draft: EventDraft, start: Date, end: Date) {
  return {
    title: draft.title.trim(),
    description: draft.description,
    location: draft.location,
    start: start.toISOString(),
    end: end.toISOString(),
    localDate: isoDate(start),
    // An all-day event ends at the midnight after its last day.
    endDate: isoDate(draft.allDay ? new Date(end.getTime() - 1) : end),
    tz: draft.tz,
    allDay: draft.allDay,
    // As a feed gives them: a name where there is one, the address where not.
    attendees: draft.attendees.map((a) => a.name || a.email),
    updatedAt: new Date().toISOString(),
  }
}

/** Take a series off the calendar: its occurrences, and what it was written from. */
function dropMockSeries(key: string) {
  for (let i = events.length - 1; i >= 0; i--) {
    const id = events[i]!.id
    if (seriesOfEvent.get(id) !== key) continue
    events.splice(i, 1)
    seriesOfEvent.delete(id)
    occurrenceEdits.delete(id)
  }
  mockSeries.delete(key)
}

/** Write `series` out as occurrences, replacing whatever it had before. */
function writeMockSeries(key: string, series: MockSeries): CalendarEvent[] {
  dropMockSeries(key)
  mockSeries.set(key, series)
  const { draft } = series
  const first = new Date(draft.start)
  const length = Date.parse(draft.end) - first.getTime()
  const firstDay = isoDate(first)
  const days = draft.recurrence
    ? expandDays(draft.recurrence, firstDay, addDays(firstDay, MOCK_SERIES_DAYS), 200)
    : [firstDay]
  const written: CalendarEvent[] = []
  for (const d of days) {
    const [y = 1970, m = 1, dd = 1] = d.split('-').map(Number)
    // The same wall-clock time on each day, across a change of clocks.
    const start = new Date(first)
    start.setFullYear(y, m - 1, dd)
    const event: CalendarEvent = {
      id: `ev-w-${++mockEventCounter}`,
      calendarId: series.calendarId,
      uid: `${key}@${start.toISOString()}`,
      ...eventFields(draft, start, new Date(start.getTime() + length)),
      status: 'confirmed',
      organizer: series.organizer,
      url: '',
      busy: true,
      // As a sync records it: Google's `organizer.self` and the rest.
      own: series.own,
    }
    events.push(event)
    seriesOfEvent.set(event.id, key)
    written.push(event)
  }
  return written
}

/** An event the mock did not write, read back as the draft that would have made it. */
function draftOfEvent(e: CalendarEvent): EventDraft {
  return {
    title: e.title,
    description: e.description,
    location: e.location,
    start: e.start,
    end: e.end,
    allDay: e.allDay,
    tz: e.tz,
    attendees: (e.attendees ?? []).flatMap((raw) => {
      const angled = /^(.*?)\s*<([^<>]+)>$/.exec(raw.trim())
      if (angled) return [{ email: angled[2]!, name: angled[1]!.trim() }]
      return raw.includes('@') ? [{ email: raw.trim(), name: '' }] : []
    }),
    recurrence: null,
  }
}

/** The account calendar `id`, if a new event or a change may be written to it. */
function writableTarget(id: string): { calendar: CalendarInfo; address: string } {
  const calendar = calendars.find((c) => c.id === id)
  if (!calendar) throw new VaultError('not_found', `calendar ${id} not found`)
  const access = mockCalendarAccess(calendar)
  if (access === 'needsSignIn') {
    throw new VaultError('invalid', 'sign in to this account again to change its calendar')
  }
  if (access === 'readOnly' || calendar.origin.type !== 'account') {
    throw new VaultError('invalid', `“${calendar.name}” cannot be written to from here`)
  }
  const accountId = calendar.origin.accountId
  const address = accounts.find((a) => a.id === accountId)?.address ?? ''
  return { calendar, address }
}

/** What `EventDraft::validate` refuses, refused the same way. */
function checkMockDraft(draft: EventDraft) {
  if (!draft.title.trim()) throw new VaultError('invalid', 'an event needs a title')
  if (!draft.allDay && Date.parse(draft.end) <= Date.parse(draft.start)) {
    throw new VaultError('invalid', 'an event has to end after it starts')
  }
  for (const guest of draft.attendees) {
    if (!/^[^\s@]+@[^\s@]+$/.test(guest.email.trim())) {
      throw new VaultError(
        'invalid',
        `"${guest.email}" is not an email address a calendar can invite`,
      )
    }
  }
  if (draft.recurrence?.until && draft.recurrence.until < isoDate(new Date(draft.start))) {
    throw new VaultError('invalid', 'a repeat cannot end before the event first happens')
  }
  // A server that does not answer, on request: a title with "fail" in it is
  // refused, so the editor's inline error can be seen without a network.
  if (/\bfail\b/i.test(draft.title)) {
    throw new VaultError('network', 'Google Calendar did not answer. Nothing was saved.')
  }
}

// Google's "Work", seeded through the same writer `create_event` uses: a
// weekly sync with guests who have answered three different ways, a lunch
// with a place, and somebody else's meeting -- which the editor must refuse
// to change, and say why.
{
  const tz = Intl.DateTimeFormat().resolvedOptions().timeZone
  const draftAt = (
    daysAhead: number,
    hour: number,
    minute: number,
    minutes: number,
    fields: Partial<EventDraft>,
  ): EventDraft => {
    const start = new Date()
    start.setDate(start.getDate() + daysAhead)
    start.setHours(hour, minute, 0, 0)
    return {
      title: '',
      description: '',
      location: '',
      start: start.toISOString(),
      end: new Date(start.getTime() + minutes * 60_000).toISOString(),
      allDay: false,
      tz,
      attendees: [],
      recurrence: null,
      ...fields,
    }
  }
  const syncDay = new Date()
  syncDay.setDate(syncDay.getDate() - 14)
  writeMockSeries('mock-seed-sync', {
    calendarId: 'c-google-work',
    organizer: 'me@gmail.com',
    own: true,
    draft: draftAt(-14, 10, 0, 30, {
      title: 'Team sync',
      description: 'What moved, what is stuck, and who can help.',
      location: 'https://meet.google.com/abc-defg-hij',
      attendees: [
        { email: 'petra@example.com', name: 'Petra Raman', response: 'accepted' },
        { email: 'marcus.webb@example.com', name: 'Marcus Webb', response: 'tentative' },
        { email: 'nadia@example.com', name: 'Nadia Osei', response: 'declined' },
      ],
      recurrence: { frequency: 'weekly', interval: 1, weekdays: [weekdayOf(isoDate(syncDay))] },
    }),
  })
  writeMockSeries('mock-seed-lunch', {
    calendarId: 'c-google-work',
    organizer: 'me@gmail.com',
    own: true,
    draft: draftAt(2, 12, 30, 60, {
      title: 'Lunch with Ana',
      location: 'Café Rosa',
      attendees: [{ email: 'ana@example.com', name: 'Ana Ferreira', response: 'accepted' }],
    }),
  })
  writeMockSeries('mock-seed-review', {
    calendarId: 'c-google-work',
    organizer: 'Petra Raman',
    own: false,
    draft: draftAt(1, 15, 0, 60, {
      title: 'Quarterly review',
      description: 'Numbers first, then the plan for next quarter.',
      attendees: [
        { email: 'petra@example.com', name: 'Petra Raman', response: 'accepted' },
        { email: 'me@gmail.com', name: '', response: 'needsAction' },
      ],
    }),
  })
}

/**
 * `meeting_activity`, over the mock calendar: the rules
 * `jatayu_core::insights` counts by -- busy, timed events on visible
 * calendars, duplicates once, overlaps once, you left out of the people, a
 * meeting of more than eight other people left out of them too.
 */
function mockMeetingActivity(from: string, to: string): MeetingActivity {
  const start = new Date(`${from}T00:00:00`).getTime()
  const endDay = new Date(`${to}T00:00:00`)
  endDay.setDate(endDay.getDate() + 1)
  const end = endDay.getTime()
  const visible = new Set(calendars.filter((c) => c.visible).map((c) => c.id))
  const me = new Set(['me@gmail.com', 'me@fastmail.com', 'me', 'sam weatherby'])
  const seen = new Set<string>()
  const slots = events
    .filter((e) => !e.allDay && e.busy && e.status !== 'cancelled' && visible.has(e.calendarId))
    .map((e) => ({
      e,
      from: Math.max(start, Date.parse(e.start)),
      to: Math.min(end, Date.parse(e.end)),
    }))
    .filter((s) => s.from < s.to)
    .sort((a, b) => a.from - b.from)
    .filter((s) => {
      const key = `${s.e.title.trim().toLowerCase()}|${s.e.start}|${s.e.end}`
      if (seen.has(key)) return false
      seen.add(key)
      return true
    })

  const days = new Map<string, { events: number; spans: [number, number][] }>()
  for (let d = from; d <= to; d = addDays(d, 1)) days.set(d, { events: 0, spans: [] })
  for (const s of slots) {
    const d = days.get(isoDate(new Date(s.from)))
    if (!d) continue
    d.events += 1
    d.spans.push([s.from, s.to])
  }
  let total = 0
  const dayRows = [...days].map(([date, d]) => {
    let ms = 0
    let open: [number, number] | null = null
    for (const [a, b] of d.spans.sort((x, y) => x[0] - y[0])) {
      if (open && a <= open[1]) open[1] = Math.max(open[1], b)
      else {
        if (open) ms += open[1] - open[0]
        open = [a, b]
      }
    }
    if (open) ms += open[1] - open[0]
    total += ms
    return { date, events: d.events, minutes: Math.floor(ms / 60_000) }
  })

  // A name seen beside exactly one address is that address -- the organizer
  // the feed named only by name is the same Petra as the attendee with one.
  const parse = (raw: string) => {
    const m = /^\s*"?([^"<]*?)"?\s*<([^>]+)>\s*$/.exec(raw)
    return {
      name: (m ? m[1]! : raw.includes('@') ? '' : raw).trim(),
      email: (m ? m[2]! : raw.includes('@') ? raw : '').trim().toLowerCase(),
    }
  }
  const addressesOf = new Map<string, Set<string>>()
  for (const s of slots) {
    for (const raw of [s.e.organizer, ...(s.e.attendees ?? [])]) {
      const { name, email } = parse(raw)
      if (!name || !email) continue
      const set = addressesOf.get(name.toLowerCase()) ?? new Set()
      set.add(email)
      addressesOf.set(name.toLowerCase(), set)
    }
  }

  const titles = new Map<string, MeetingActivity['titles'][number]>()
  const people = new Map<string, MeetingActivity['people'][number]>()
  let crowded = 0
  for (const s of slots) {
    const minutes = Math.floor((s.to - s.from) / 60_000)
    const key = s.e.title.trim().toLowerCase()
    const t = titles.get(key) ?? { title: '', calendarId: s.e.calendarId, events: 0, minutes: 0 }
    t.title = s.e.title.trim()
    t.events += 1
    t.minutes += minutes
    titles.set(key, t)

    const here = new Map<string, { name: string; email?: string }>()
    for (const raw of [s.e.organizer, ...(s.e.attendees ?? [])]) {
      const { name } = parse(raw)
      let { email } = parse(raw)
      if (!name && !email) continue
      if (me.has(email) || me.has(name.toLowerCase())) continue
      const known = addressesOf.get(name.toLowerCase())
      if (!email && known?.size === 1) email = [...known][0]!
      const key = email || name.toLowerCase()
      here.set(key, {
        name: name || here.get(key)?.name || email,
        email: email || undefined,
      })
    }
    if (here.size === 0) continue
    if (here.size > 8) {
      crowded += 1
      continue
    }
    for (const [k, p] of here) {
      const row = people.get(k) ?? { ...p, meetings: 0, minutes: 0 }
      row.meetings += 1
      row.minutes += minutes
      people.set(k, row)
    }
  }

  return {
    events: slots.length,
    minutes: Math.floor(total / 60_000),
    days: dayRows,
    titles: [...titles.values()].sort((a, b) => b.minutes - a.minutes || b.events - a.events),
    people: [...people.values()].sort((a, b) => b.minutes - a.minutes || b.meetings - a.meetings),
    crowded,
  }
}

/** Open tasks grouped by project; `null` is the inbox. Mirrors the SQL. */
function openPerProject(): Map<string | null, number> {
  const out = new Map<string | null, number>()
  for (const t of tasks) {
    if (!isOpen(t.status)) continue
    const key = t.projectId ?? null
    out.set(key, (out.get(key) ?? 0) + 1)
  }
  return out
}

function putTask(t: Task) {
  const i = tasks.findIndex((x) => x.id === t.id)
  if (i >= 0) tasks[i] = structuredClone(t)
  else tasks.push(structuredClone(t))
}

/** `roots` plus every task nested under them, at any depth. */
function subtreeOf(roots: string[]): Set<string> {
  const out = new Set(roots)
  let grew = true
  while (grew) {
    grew = false
    for (const t of tasks) {
      if (t.parentId && out.has(t.parentId) && !out.has(t.id)) {
        out.add(t.id)
        grew = true
      }
    }
  }
  return out
}

function dropTasks(doomed: Set<string>) {
  for (let i = tasks.length - 1; i >= 0; i--) {
    if (doomed.has(tasks[i]!.id)) tasks.splice(i, 1)
  }
  for (let i = blocks.length - 1; i >= 0; i--) {
    const s = blocks[i]!.subject
    if (s.type === 'task' && doomed.has(s.id)) blocks.splice(i, 1)
  }
}

/**
 * The JavaScript twin of `TaskQuery::matches` and `apply` in the core.
 *
 * It has to agree with the Rust, or the interface would be designed against
 * behaviour the real backend does not have -- which is the one way a mock
 * this thorough can still mislead.
 */
function applyTaskQuery(q: TaskQuery): Task[] {
  let rows = tasks.filter((t) => {
    const project = q.project ?? { scope: 'any' }
    if (project.scope === 'inbox' && t.projectId) return false
    if (project.scope === 'project' && t.projectId !== project.id) return false

    const parent = q.parent ?? { scope: 'any' }
    if (parent.scope === 'topLevel' && t.parentId) return false
    if (parent.scope === 'of' && t.parentId !== parent.id) return false

    if (q.statuses?.length && !q.statuses.includes(t.status)) return false
    if (q.priorityAtLeast && priorityRank(t.priority) < priorityRank(q.priorityAtLeast)) {
      return false
    }
    if (q.hasDue != null && !!t.dueDate !== q.hasDue) return false
    // An undated task is outside every date window, not inside all of them.
    if (q.dueFrom || q.dueTo) {
      if (!t.dueDate) return false
      if (q.dueFrom && t.dueDate < q.dueFrom) return false
      if (q.dueTo && t.dueDate > q.dueTo) return false
    }
    if (q.text?.trim()) {
      const hay = `${t.title}\n${t.notes}\n${t.tags.join(' ')}`.toLowerCase()
      if (!hay.includes(q.text.trim().toLowerCase())) return false
    }
    return (q.tags ?? []).every((want) =>
      t.tags.some((have) => have.toLowerCase() === want.toLowerCase()),
    )
  })

  const byOrder = (a: Task, b: Task) =>
    a.sortOrder - b.sortOrder || a.createdAt.localeCompare(b.createdAt)
  rows = [...rows].sort((a, b) => {
    switch (q.sort ?? 'manual') {
      case 'dueAsc':
        if (!a.dueDate && !b.dueDate) return byOrder(a, b)
        if (!a.dueDate) return 1
        if (!b.dueDate) return -1
        return a.dueDate.localeCompare(b.dueDate) || byOrder(a, b)
      case 'priorityDesc':
        return priorityRank(b.priority) - priorityRank(a.priority) || byOrder(a, b)
      case 'createdDesc':
        return b.createdAt.localeCompare(a.createdAt)
      case 'updatedDesc':
        return b.updatedAt.localeCompare(a.updatedAt)
      case 'completedDesc':
        return (b.completedAt ?? '').localeCompare(a.completedAt ?? '')
      case 'titleAsc':
        return a.title.localeCompare(b.title)
      default:
        return byOrder(a, b)
    }
  })

  const from = q.offset ?? 0
  return rows.slice(from, q.limit ? from + q.limit : undefined).map((t) => structuredClone(t))
}

// A reference to keep the status list honest against the core's ordering.
void TASK_STATUSES

// Start unlocked when the URL says so. Only the mock honours this, and it
// exists so the interface can be opened straight to the main view when
// reviewing or screenshotting it.
let unlocked = new URLSearchParams(location.search).has('unlocked')
/**
 * A fortnight of readings, generated rather than typed out.
 *
 * Deterministic on purpose -- a mock that reshuffles itself every reload is
 * no use for judging a layout. The shape is meant to be *realistic* rather
 * than tidy: the walk is missed twice, the headaches cluster, and two of the
 * runs are on days with no journal entry at all, because a reading does not
 * require one.
 */
const readings: Reading[] = (() => {
  const out: Reading[] = []
  let n = 0
  const push = (
    trackerId: string,
    daysAgo: number,
    value: number,
    hour: number | null,
    note = '',
  ) => {
    const d = new Date()
    d.setDate(d.getDate() - daysAgo)
    const p = (x: number) => String(x).padStart(2, '0')
    const localDate = `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())}`
    let at: string | null = null
    if (hour !== null) {
      const t = new Date(d)
      t.setHours(hour, (n * 7) % 60, 0, 0)
      at = t.toISOString()
    }
    out.push({
      id: `r-${n++}`,
      journalId: 'j-daily',
      trackerId,
      entryId: null,
      localDate,
      at,
      tz: Intl.DateTimeFormat().resolvedOptions().timeZone,
      value,
      note,
      createdAt: at ?? iso(daysAgo),
      updatedAt: at ?? iso(daysAgo),
    })
  }
  for (let d = 0; d < 15; d++) {
    if (d !== 4 && d !== 11) push('t-walk', d, 1, 8 + (d % 3))
    push('t-vitd', d, 1000, 8)
    if (d % 3 === 0) push('t-read', d, 15 + ((d * 7) % 30), null)
    if ([1, 3, 6, 8, 13].includes(d)) push('t-run', d, 25 + ((d * 5) % 20), 7)
    if ([2, 3, 9].includes(d)) push('t-head', d, 3 + (d % 4), 15, d === 3 ? 'after the flight' : '')
    if (d === 3) push('t-head', d, 6, 21)
    if ([2, 5, 6, 12].includes(d)) push('t-drink', d, 1, 20)
  }
  return out
})()

// ── Areas and goals ──────────────────────────────────────────────────────
//
// Five areas and six goals, deliberately uneven: one area with three goals,
// one with none, one goal finished and one paused. A balance view drawn
// against a tidy set of five equal rows looks finished when it is not, and
// the interesting cases here are the empty area and the goal nothing has
// touched since March.

const areas: Area[] = [
  area('r-work', 'Work', '#0369a1', '\u{1f4bc}', 0),
  area('r-parent', 'Parent', '#c2410c', '\u{1f3e1}', 1),
  area('r-health', 'Health', '#15803d', '\u{1f331}', 2),
  area('r-friends', 'Friends', '#a21caf', '\u{1f465}', 3),
  area('r-self', 'Myself', '#4338ca', '\u{1f9ed}', 4),
]

function area(id: string, name: string, color: string, icon: string, sortOrder: number): Area {
  return {
    id,
    name,
    color,
    icon,
    notes: '',
    archived: false,
    sortOrder,
    createdAt: iso(200),
    updatedAt: iso(30),
  }
}

const goals: Goal[] = [
  goal('g-ship', 'r-work', 'Ship the vault rewrite', 'active', ahead(60), 0),
  goal('g-hire', 'r-work', 'Hire a second engineer', 'paused', null, 1),
  goal('g-review', 'r-work', 'Finish the pay review', 'done', null, 2),
  goal('g-bike', 'r-parent', 'Vera rides without stabilisers', 'active', ahead(180), 0),
  goal('g-run', 'r-health', 'Run 10k without stopping', 'active', ahead(90), 0),
  // Nothing points at this one, which is what makes it the interesting row:
  // the Overview has to say "not touched since March" well.
  goal('g-write', 'r-self', 'Write something every week', 'active', null, 0),
  goal('g-read', 'r-self', 'Read twelve books this year', 'active', null, 1),
  // Driven by the assistant: a marathon well under way, with three weekly
  // reviews, and a goal whose kickoff conversation has not happened yet.
  {
    ...goal('g-marathon', 'r-health', 'Run a marathon', 'active', ahead(112), 1),
    drive: {
      since: day(35),
      stage: 'underWay',
      why: 'To prove to myself that I finish what I start, and to be fit when Vera is old enough to ride beside me.',
      rhythm: 'Three runs a week: two easy, a long one on Sunday.',
      planNoteId: 'n-plan-marathon',
      push: 'steady',
      reviews: [
        {
          on: day(21),
          forecast: 'onTrack',
          summary: 'Three runs of three planned, and the long one reached 14 km. Legs were fine.',
          next: 'Long run to 16 km on Sunday; keep the two easy runs under 6 km.',
        },
        {
          on: day(14),
          forecast: 'atRisk',
          summary:
            'Two of three. A work trip took the Thursday run, and the long run was cut to 10 km.',
          next: 'Move the easy run to the morning before the trip, and put the long run back to 14 km.',
        },
        {
          on: day(7),
          forecast: 'atRisk',
          summary: 'Two of three again, 19 km for the week against 30 planned.',
          next: 'Drop the Tuesday run to 25 minutes so it is never the one that gets skipped.',
        },
      ],
    },
  },
  {
    ...goal('g-family', 'r-parent', 'Two family evenings a week, phones away', 'active', null, 1),
    drive: { since: day(0), stage: 'kickoff', why: '', rhythm: '' },
  },
]

connectMockGoals({
  all: () => goals,
  put: (goal) => {
    const at = goals.findIndex((g) => g.id === goal.id)
    if (at >= 0) goals[at] = goal
  },
  tasks: (goalId) =>
    tasks.filter((t) => (goalId ? t.purpose?.type === 'goal' && t.purpose.id === goalId : true)),
  blocks: (goalId) =>
    blocks.filter((b) => {
      const p = purposeOfBlock(b)
      return p?.type === 'goal' && p.id === goalId
    }),
  measures: (goalId) =>
    trackers.filter((t) => t.purpose?.type === 'goal' && t.purpose.id === goalId && !t.archived),
  noteText: (id) => {
    const note = notes.find((n) => n.id === id)
    if (!note) return null
    const lines: string[] = []
    const walk = (node: { type?: string; text?: string; content?: unknown[] }): void => {
      if (node.text) lines.push(node.text)
      for (const child of node.content ?? []) walk(child as typeof node)
    }
    walk(note.body)
    return `${note.title}\n\n${lines.join('\n\n')}`
  },
})

function goal(
  id: string,
  areaId: string,
  title: string,
  status: GoalStatus,
  horizon: string | null,
  sortOrder: number,
): Goal {
  return {
    id,
    areaId,
    title,
    notes: '',
    status,
    horizon,
    sortOrder,
    createdAt: iso(150),
    updatedAt: iso(10),
    completedAt: status === 'done' ? iso(20) : null,
  }
}

/**
 * Resolve one block's purpose the way the SQL does: its own, else its
 * task's, else that task's project's.
 *
 * Duplicated here rather than imported because that is what a mock backend
 * is — the *behaviour* of the store, reimplemented, so that a bug in one
 * shows up as a disagreement with the other rather than being shared by
 * both.
 */
function purposeOfBlock(b: TimeBlock): Purpose | null {
  if (b.purpose) return b.purpose
  const taskId = b.subject.type === 'task' ? b.subject.id : null
  const task = taskId ? tasks.find((t) => t.id === taskId) : undefined
  if (task?.purpose) return task.purpose
  const projectId = task?.projectId ?? (b.subject.type === 'project' ? b.subject.id : null)
  const project = projectId ? projects.find((p) => p.id === projectId) : undefined
  return project?.purpose ?? null
}

function samePurpose(a: Purpose | null, b: Purpose | null): boolean {
  if (!a || !b) return a === b
  return a.type === b.type && a.id === b.id
}

function balanceReport(from: string, to: string): BalanceReport {
  const within = (d: string) => d >= from && d <= to
  const purposes: PurposeMinutes[] = []
  for (const b of blocks) {
    if (!within(b.localDate)) continue
    const purpose = purposeOfBlock(b)
    let row = purposes.find((r) => samePurpose(r.purpose ?? null, purpose))
    if (!row) {
      row = { purpose, actualMinutes: 0, plannedMinutes: 0, blocks: 0 }
      purposes.push(row)
    }
    const minutes = Math.max(
      0,
      Math.round((new Date(b.end).getTime() - new Date(b.start).getTime()) / 60_000),
    )
    if (b.kind === 'actual') row.actualMinutes += minutes
    else row.plannedMinutes += minutes
    row.blocks += 1
  }

  const byArea = new Map<string | null, AreaEventMinutes>()
  for (const e of events) {
    if (e.endDate < from || e.localDate > to) continue
    const cal = calendars.find((c) => c.id === e.calendarId)
    const areaId = cal?.areaId ?? null
    const row = byArea.get(areaId) ?? { areaId, minutes: 0, events: 0 }
    row.minutes += Math.max(
      0,
      Math.round((new Date(e.end).getTime() - new Date(e.start).getTime()) / 60_000),
    )
    row.events += 1
    byArea.set(areaId, row)
  }
  return { purposes, events: [...byArea.values()] }
}

function goalActivity(id: string): GoalActivity {
  const points = (p: Purpose | null | undefined) => p?.type === 'goal' && p.id === id
  const out: GoalActivity = {
    openTasks: 0,
    doneTasks: 0,
    projects: projects.filter((p) => points(p.purpose)).length,
    actualMinutes: 0,
    entries: entries.filter((e) => points(e.purpose)).length,
    readings: 0,
    items: items.filter((i) => points(i.purpose)).length,
    lastTouched: null,
  }
  const touch = (at: string | null | undefined) => {
    if (at && (!out.lastTouched || at > out.lastTouched)) out.lastTouched = at
  }
  for (const t of tasks) {
    const project = t.projectId ? projects.find((p) => p.id === t.projectId) : undefined
    if (!points(t.purpose ?? project?.purpose)) continue
    if (t.status === 'done' || t.status === 'cancelled') out.doneTasks += 1
    else out.openTasks += 1
    touch(t.updatedAt)
  }
  for (const b of blocks) {
    if (b.kind !== 'actual' || !points(purposeOfBlock(b))) continue
    out.actualMinutes += Math.max(
      0,
      Math.round((new Date(b.end).getTime() - new Date(b.start).getTime()) / 60_000),
    )
    touch(b.start)
  }
  return out
}

let nextId = 100

// ── The assistant ────────────────────────────────────────────────────────
//
// A scripted one. There is no model behind the mock and there must not be:
// the whole point of this module is an interface that runs with no Rust, no
// vault and no network, and a mock that reached for an API key would be none
// of those things. What it does instead is exercise every shape the panel
// has to draw -- prose arriving in pieces, a tool card, a confirmation, and
// a failure -- so the panel can be built and reviewed without a provider.

/**
 * The quick ask catalogue, mirrored from `jatayu_core::quick::ASKS`.
 *
 * A copy, and the only one in this file that is a copy of a Rust table rather
 * than of a record shape -- which is a cost worth naming. It is here because
 * the settings pane's list of switches is a thing to lay out and read, and
 * laying it out against an empty array would be laying out nothing. The
 * *behaviour* it drives is all in Rust, so a drift here costs a mock pane
 * that lists the wrong asks and nothing else.
 */
const MOCK_QUICK_ASKS: QuickAskRow[] = (
  [
    [
      'library.fields',
      'Fill in a shelf\u2019s fields',
      'Library',
      true,
      'the title you looked up and the search results it found',
    ],
    [
      'library.pick',
      'Choose the right search result',
      'Library',
      true,
      'what you typed and the titles of the results found',
    ],
    [
      'library.kind',
      'Draft a new shelf',
      'Library',
      true,
      'the shelf name you typed, and nothing else',
    ],
    [
      'library.import_map',
      'Map an imported list\u2019s columns',
      'Library',
      true,
      'the column names of the file you are importing, and one example row',
    ],
    [
      'todo.purpose',
      'Suggest an area or goal',
      'Todo',
      true,
      'the task\u2019s title and the names of your areas and goals',
    ],
    [
      'todo.parse',
      'Read a task written as a sentence',
      'Todo',
      true,
      'the line you typed into the capture box',
    ],
    [
      'todo.subtasks',
      'Break a task into steps',
      'Todo',
      true,
      'the task\u2019s title and description',
    ],
    [
      'todo.estimate',
      'Suggest how long a task will take',
      'Todo',
      true,
      'the task\u2019s title and how long similar past tasks took',
    ],
    [
      'calendar.parse',
      'Read an appointment written as a sentence',
      'Calendar',
      true,
      'the line you typed into the capture box',
    ],
    [
      'calendar.title',
      'Tidy a subscribed event\u2019s title',
      'Calendar',
      false,
      'the titles of events from calendars you subscribe to',
    ],
    [
      'journal.readings',
      'Find numbers worth tracking in an entry',
      'Journal',
      false,
      'the text of the journal entry you just wrote',
    ],
    [
      'journal.title',
      'Suggest a title for an entry',
      'Journal',
      false,
      'the text of the journal entry you just wrote',
    ],
    [
      'journal.labels',
      'Suggest tags for an entry',
      'Journal',
      false,
      'the text of the journal entry you just wrote',
    ],
    [
      'tracker.parse',
      'Read a reading written as a sentence',
      'Tracking',
      true,
      'the line you typed, and the names of your trackers',
    ],
    [
      'tracker.draft',
      'Propose a new tracker\u2019s settings',
      'Tracking',
      true,
      'the tracker name and the line you first recorded against it',
    ],
    ['notes.title', 'Suggest a title for a note', 'Notes', true, 'the text of the note'],
    ['notes.tasks', 'Find the tasks in a note', 'Notes', true, 'the text of the note'],
    ['notes.labels', 'Suggest tags for a note', 'Notes', true, 'the text of the note'],
    [
      'purpose.goal',
      'Sharpen a goal\u2019s wording',
      'Areas and goals',
      true,
      'the goal you typed and the area it sits under',
    ],
    [
      'purpose.backfill',
      'Match existing records to a new goal',
      'Areas and goals',
      true,
      'the goal\u2019s name and the titles of records that have no purpose yet',
    ],
    [
      'overview.week',
      'Write the week in a sentence or two',
      'Overview',
      false,
      'this week\u2019s and last week\u2019s hours by area',
    ],
    [
      'data.import_map',
      'Map an imported folder\u2019s front matter',
      'Data',
      true,
      'the front-matter keys found in the files you are importing',
    ],
  ] as const
).map(([name, label, app, defaultOn, sends]) => ({
  name,
  label,
  // The blurb is the sentence somebody reads to decide, so the mock carries
  // the real ones: a pane of twenty identical placeholders cannot be
  // reviewed for the thing it is for.
  blurb: `Sends ${sends}.`,
  app,
  on: defaultOn,
  defaultOn,
}))

/**
 * The quick-ask policy, as the difference from the defaults.
 *
 * Two sets rather than one, mirroring `QuickPolicy` in the core -- a single
 * "off" set cannot express an ask switched *on* that defaults off, which is
 * every one of the journal's.
 */
const mockQuickOn = new Set<string>()
const mockQuickOff = new Set<string>()

let agentSettings: AgentSettings = {
  enabled: true,
  name: '',
  quickAsks: {},
  instructions: '',
  confirmDestructive: true,
  confirmWeb: true,
  maxSteps: 24,
  remember: true,
  web: false,
  browser: false,
  dreaming: false,
  proposals: {},
  parkUnattended: false,
  reminders: { yours: 'desktop', assistants: 'chat' },
  quietHours: { enabled: false, start: '22:00', end: '07:00' },
  desktop: true,
  companion: {},
  // Reaching out is off until said, as in the service: practice only.
  reachOut: false,
  calls: false,
  push: 'steady',
  maxContacts: 8,
  maxDeep: 3,
  maxChecks: 48,
}

// The assistant's day is proactive while it is enabled and dreaming.
bindAssistantOn(() => agentSettings.enabled && agentSettings.dreaming === true)
bindGrowthSettings(() => ({
  on: agentSettings.enabled && agentSettings.dreaming === true,
  settings: agentSettings.growth,
}))

/**
 * The models, and which endpoints have a key. Keys by endpoint, as the core
 * keeps them -- see `jatayu_core::llm` -- so two tiers at one address share
 * one here too. The small model is on: the mock runs the quick asks as well
 * (see `quickAsks` below, which answers with the catalogue and canned
 * suggestions), so the chips can be built and reviewed with no Rust, no vault
 * and no provider.
 */
let modelSettings: ModelSettings = {
  large: null,
  medium: {
    provider: 'openAi',
    baseUrl: null,
    model: 'gpt-5.1-mini',
    temperature: null,
    maxTokens: null,
    reasoningEffort: null,
  },
  small: {
    provider: 'openAi',
    baseUrl: null,
    model: 'gpt-5.1-nano',
    temperature: 0,
    maxTokens: 1024,
    reasoningEffort: null,
  },
  decision: null,
  speech: null,
  voice: null,
  image: null,
}
const modelKeys = new Set<string>(['https://api.openai.com/v1'])

/** `DecisionConfig::endpoint`: the URL, or the API's own maker's -- none for
 *  a model on this computer. */
function mockDecisionEndpoint(d: DecisionConfig): string | null {
  if (d.api === 'local') return null
  const typed = (d.url ?? '').replace(/\/+$/, '')
  if (typed) return typed
  switch (d.api) {
    case 'openAi':
      return 'https://api.openai.com/v1/decisions'
    case 'google':
      return 'https://generativelanguage.googleapis.com/v1beta'
    case 'llm':
      // A language model answering instead: OpenAI's chat base, its key too.
      return 'https://api.openai.com/v1'
    default:
      return 'https://api.typesafe.ai/v1/systemone'
  }
}

/** Every endpoint a configured card points at, sorted, each once. */
function mockModelEndpoints(): string[] {
  const decision = modelSettings.decision ? mockDecisionEndpoint(modelSettings.decision) : null
  return [
    ...new Set([
      ...[modelSettings.large, modelSettings.medium, modelSettings.small]
        .filter((t): t is LLMConfig => t != null)
        .map((t) => mockEndpoint(t.baseUrl)),
      ...(decision ? [decision] : []),
    ]),
  ].sort()
}

function mockEndpoint(baseUrl: string | null): string {
  return (baseUrl ?? '').trim().replace(/\/+$/, '') || 'https://api.openai.com/v1'
}

/** `ModelSettings::all_endpoints`: those mail may go to, and the speech
 *  model's, the voice's and the image model's -- every address a key may be
 *  kept for. */
function mockAllEndpoints(): string[] {
  const speech = modelSettings.speech ? speechEndpointOf(modelSettings.speech.transcriber) : null
  const voice = modelSettings.voice ? voiceEndpointOf(modelSettings.voice.synthesiser) : null
  const image = modelSettings.image ? imageEndpointOf(modelSettings.image.generator) : null
  return [
    ...new Set([
      ...mockModelEndpoints(),
      ...(speech ? [speech] : []),
      ...(voice ? [voice] : []),
      ...(image ? [image] : []),
    ]),
  ].sort()
}

/** The speech model as meeting notes see it -- see `MockSpeech`. */
function mockSpeech(): MockSpeech {
  const speech = modelSettings.speech ?? null
  const endpoint = speech ? speechEndpointOf(speech.transcriber) : null
  return { speech, hasKey: endpoint != null && modelKeys.has(endpoint) }
}
mockMeetingsReadSpeechFrom(mockSpeech)

function modelSettingsView(): ModelSettingsView {
  return {
    settings: structuredClone(modelSettings),
    keyed: mockAllEndpoints().filter((e) => modelKeys.has(e)),
    // Never the speech model's: it carries no mail.
    acknowledgement: mockModelEndpoints().join(', '),
    localDecisions: true,
    localSpeech: true,
    localVoice: true,
  }
}

/** The endpoint the card named by `args.tier` points at -- what its key is filed under. */
function modelSlotEndpoint(args: Record<string, unknown>): string {
  const tier = args.tier as ModelSlot
  if (tier === 'decision') {
    if (!modelSettings.decision) {
      throw new VaultError('invalid', 'no decision model is configured')
    }
    const endpoint = mockDecisionEndpoint(modelSettings.decision)
    if (!endpoint) throw new VaultError('invalid', 'a decision model on this computer needs no key')
    return endpoint
  }
  if (tier === 'speech') {
    const speech = modelSettings.speech
    if (!speech) {
      throw new VaultError('invalid', 'no speech model is configured; set one in Settings → Models')
    }
    const endpoint = speechEndpointOf(speech.transcriber)
    if (!endpoint) throw new VaultError('invalid', 'a speech model on this computer needs no key')
    return endpoint
  }
  if (tier === 'voice') {
    const voice = modelSettings.voice
    if (!voice) {
      throw new VaultError('invalid', 'no voice is configured; set one in Settings → Models')
    }
    const endpoint = voiceEndpointOf(voice.synthesiser)
    if (!endpoint) throw new VaultError('invalid', 'a voice on this computer needs no key')
    return endpoint
  }
  if (tier === 'image') {
    const image = modelSettings.image
    if (!image) {
      throw new VaultError('invalid', 'no image model is configured; set one in Settings → Models')
    }
    const endpoint = imageEndpointOf(image.generator)
    if (!endpoint) throw new VaultError('invalid', 'an image model on this computer needs no key')
    return endpoint
  }
  const config = modelSettings[tier]
  if (!config) throw new VaultError('invalid', `no ${tier} model is configured`)
  return mockEndpoint(config.baseUrl)
}

/** What every mail sorting command answers. */
function mailSortingView(): MailSortingView {
  const d = modelSettings.decision
  return {
    sorting: mockMailSorting(),
    decisionModel: !d
      ? null
      : d.api === 'local'
        ? `${d.model.trim().replace(/^d3/, 'd3-').toLowerCase()} on this computer`
        : `${d.model.trim()} at ${mockDecisionEndpoint(d)}`,
    older: mockOlderSortViews(),
    followUps: mockFollowUpStatus(),
  }
}

/** Follow-ups as `mailfollowup::status` reports them: on the decision model
 *  when one is switched on, else on Small, and an account with sorting off
 *  left out by name. */
function mockFollowUpStatus(): FollowUpStatus {
  const model = modelSettings.decision ? 'decision' : modelSettings.small ? 'small' : null
  const lookedAt = new Date(Date.now() - 3 * 60_000).toISOString()
  return {
    model,
    blocked:
      model === null
        ? 'No model can read mail for follow-ups: switch on a decision model or the Small model in Settings → Models.'
        : null,
    accounts: accounts
      .filter((a) => a.services.mail)
      .map((a) =>
        a.mailAi?.categorize
          ? {
              accountId: a.id,
              blocked: null,
              lookedAt: model ? lookedAt : null,
              fullLookAt: model ? lookedAt : null,
              asked: model ? 9 : 0,
              found: model ? 2 : 0,
              marked: model ? 41 : 0,
              waitingForSorting: 0,
              waitingForTurn: 0,
              error: null,
            }
          : {
              accountId: a.id,
              blocked: `${a.address} does not have AI categorisation switched on. Turn it on in Settings → AI features → Mail.`,
              lookedAt: null,
              fullLookAt: null,
              asked: 0,
              found: 0,
              marked: 0,
              waitingForSorting: 0,
              waitingForTurn: 0,
              error: null,
            },
      ),
  }
}
const conversations: Conversation[] = []
const agentMessages: AgentMessage[] = []
const memories: Memory[] = [
  {
    id: 'mem-1',
    text: 'Plans the week on Sunday evening.',
    sourceId: null,
    pinned: false,
    origin: 'told',
    topicId: 'topic-work',
    createdAt: iso(20),
    updatedAt: iso(20),
  },
  {
    id: 'mem-2',
    text: 'Usually writes in the journal after ten at night.',
    sourceId: null,
    pinned: false,
    origin: 'inferred',
    lastSupported: day(1),
    kind: 'pattern',
    topicId: 'topic-health',
    evidence: [
      'Eleven of the last fourteen journal entries were saved between 22:00 and 01:00.',
      'Two of the others were written on a train.',
    ],
    prediction: 'A late meeting will push the entry later, not skip it.',
    tests: [{ on: day(6), held: true, note: 'A 21:30 call, and the entry went in at 23:40.' }],
    createdAt: iso(6),
    updatedAt: iso(1),
  },
  {
    id: 'mem-3',
    text: 'Skips the gym on Thursdays.',
    sourceId: null,
    pinned: false,
    origin: 'rejected',
    topicId: 'topic-health',
    createdAt: iso(12),
    updatedAt: iso(9),
  },
  {
    id: 'mem-4',
    text: 'Keep replies to the team short, and put the decision first.',
    sourceId: null,
    pinned: true,
    origin: 'told',
    kind: 'instruction',
    topicId: 'topic-work',
    createdAt: iso(30),
    updatedAt: iso(30),
  },
  {
    id: 'mem-5',
    text: 'Likes science fiction that asks what is real more than science fiction that explains it.',
    sourceId: null,
    pinned: false,
    origin: 'inferred',
    lastSupported: day(2),
    kind: 'taste',
    topicId: 'topic-films',
    evidence: [
      'Rated Arrival, Solaris and Annihilation five stars; rated two space operas two.',
      'Came back to the ending of Arrival on three pages that week.',
    ],
    prediction: 'Will like Stalker, and will not finish a film with a long explanation scene.',
    tests: [
      { on: day(20), held: true, note: 'Watched Stalker and rated it five.' },
      { on: day(9), held: true, note: 'Gave up on an explained-twist thriller at the hour.' },
      { on: day(3), held: false, note: 'Loved a loud space-war film.' },
    ],
    fromJournal: { journalId: 'j-daily', day: day(8) },
    createdAt: iso(25),
    updatedAt: iso(1),
  },
  {
    id: 'mem-6',
    text: 'Takes on new work before closing what is open, and feels behind by Thursday.',
    sourceId: null,
    pinned: false,
    origin: 'inferred',
    lastSupported: day(4),
    kind: 'judgment',
    topicId: 'topic-work',
    evidence: [
      'Nine tasks were added on Mondays in the last month; four of them were done that week.',
      'Three journal pages in a row end with “behind again”.',
    ],
    prediction: 'A week with fewer than six new tasks on Monday ends with less left open.',
    tests: [
      { on: day(14), held: true, note: 'Five new tasks, two left open by Friday.' },
      { on: day(7), held: false, note: 'Four new tasks and still seven open.' },
    ],
    fromJournal: { journalId: 'j-daily', day: day(5) },
    createdAt: iso(21),
    updatedAt: iso(4),
  },
  {
    id: 'mem-7',
    text: 'Lives with Anita; their daughter Maya is in year 4.',
    sourceId: null,
    pinned: true,
    origin: 'told',
    kind: 'fact',
    topicId: 'topic-family',
    createdAt: iso(60),
    updatedAt: iso(60),
  },
  {
    id: 'mem-8',
    text: 'Evenings are for family, not work.',
    sourceId: null,
    pinned: true,
    origin: 'confirmed',
    kind: 'value',
    topicId: 'topic-family',
    evidence: ['In your own words: “I do not want to be a person who answers mail at dinner.”'],
    createdAt: iso(40),
    updatedAt: iso(15),
  },
  {
    id: 'mem-9',
    text: 'Orders the same flat white most mornings.',
    sourceId: null,
    pinned: false,
    origin: 'inferred',
    lastSupported: day(3),
    createdAt: iso(3),
    updatedAt: iso(3),
  },
  {
    id: 'mem-10',
    text: 'Prefers long narrative history to business books.',
    sourceId: null,
    pinned: false,
    origin: 'inferred',
    lastSupported: day(10),
    kind: 'taste',
    topicId: 'topic-books',
    evidence: [
      'Finished four of the five history books started this year; none of the three business ones.',
    ],
    prediction: 'Will not finish the business book on the shelf.',
    createdAt: iso(30),
    updatedAt: iso(10),
  },
  {
    id: 'mem-run-merged',
    text: 'Runs before work on weekdays, in the morning.',
    sourceId: null,
    pinned: false,
    origin: 'inferred',
    lastSupported: day(1),
    kind: 'pattern',
    topicId: 'topic-health',
    evidence: ['Eighteen runs logged in six weeks; sixteen before 08:00 on a weekday.'],
    prediction: 'A rainy weekday morning moves the run to lunch, not to another day.',
    createdAt: iso(1),
    updatedAt: iso(1),
  },
]
attachMockMemories(memories)

// One example, so the panel demonstrates what a skill is rather than opening
// on an empty list the first time anybody looks.
const skills: Skill[] = [
  {
    id: 'skill-1',
    name: 'Plan a trip',
    description: 'Use when asked to plan a trip or a multi-day journey.',
    instructions:
      'Check the calendar for the travel dates and flag any conflicts. Check the weather for ' +
      'the destination over those dates. Propose blocks of time for packing and for travel ' +
      'itself. Draft a task with a packing list suited to the weather and the length of the trip.',
    enabled: true,
    createdAt: iso(14),
    updatedAt: iso(14),
  },
]

// Skills that ship with the app; adding one copies it into `skills`.
const skillLibrary: Omit<LibrarySkillEntry, 'added' | 'unchanged' | 'nameTaken'>[] = [
  {
    slug: 'socratic-tutor',
    name: 'Socratic tutor',
    description: 'Use when asked to help understand or learn a topic rather than just answer.',
    instructions:
      'Ask what the person already knows about the topic.\n' +
      'Ask one question at a time that leads to the next step.\n' +
      'Only explain directly when they are stuck twice in a row.',
  },
  {
    slug: 'decision-making',
    name: 'Decision making',
    description: 'Use when asked to help choose between options.',
    instructions:
      'Name the options and what each one costs.\n' +
      'Ask what matters most, then weigh the options against it.\n' +
      'Say which one you would pick and why.',
  },
  {
    slug: 'meal-planning',
    name: 'Meal planning',
    description: 'Use when asked to plan meals for the week.',
    instructions:
      'Check the calendar for evenings out.\n' +
      'Propose dinners for the other days and draft a shopping-list task.',
  },
]

// Matched by name the way the service does: case and surrounding spaces aside.
const sameSkillName = (a: string, b: string) => a.trim().toLowerCase() === b.trim().toLowerCase()

function libraryEntries(): LibrarySkillEntry[] {
  return skillLibrary.map((l) => {
    const mine = skills.find((s) => s.fromLibrary === l.slug)
    return {
      ...l,
      added: mine ? mine.id : null,
      unchanged:
        !!mine && mine.description === l.description && mine.instructions === l.instructions,
      nameTaken:
        !mine && skills.some((s) => s.fromLibrary !== l.slug && sameSkillName(s.name, l.name)),
    }
  })
}

// ── Proposals ────────────────────────────────────────────────────────────
//
// Work a dream prepared: a task and a block for tomorrow, a memory, a
// routine, and two already answered so the weekly reading has something to
// show. See docs/plans/dreaming.md.

function blockProposalAt(daysAhead: number, hour: number, minutes: number): TimeBlock {
  const b = blockAt(`b-prop-${hour}`, 't-van', -daysAhead, hour, minutes, 'planned')
  return { ...b, subject: { type: 'adhoc' }, title: 'Deep work: the insurance claim' }
}

const DREAM_RUN = 'run-dream-1'
const DREAM_CONVERSATION = 'c-dream-1'

// The nightly dream's own transcript: a digest as its opening *user* message,
// folded in the rail behind "What it looked at" -- see `splitDigest` in
// `dream.ts` and the run this belongs to, `DREAM_RUN`, above.
conversations.push({
  id: DREAM_CONVERSATION,
  title: 'Nightly dream',
  createdAt: iso(0),
  updatedAt: iso(0),
})
agentMessages.push(
  {
    id: 'am-dream-1',
    conversationId: DREAM_CONVERSATION,
    role: 'user',
    content: [
      'Here is what yesterday looked like.',
      DIGEST_MARKER,
      '## Tasks',
      '- 2 completed, 1 rescheduled',
      '- Overdue: **Book the dentist** (mentioned in two journal entries this week)',
      '',
      '## Time',
      '5.5 hours logged: 3h work, 1.5h home, 1h health. Work ran forty minutes over plan.',
      '',
      '## Readings',
      'Runs: a three-day streak kept.',
      '',
      '## Calendar',
      'One meeting: the one-to-one with Petra, two o’clock. No meeting note.',
      '',
      '## Notes',
      '“Weekly review” touched.',
      '',
      '## Mail',
      '14 threads, 3 awaiting a reply.',
      '',
      '## Proposals pending',
      '2, against a cap of 40.',
    ].join('\n'),
    toolCalls: [],
    toolCallId: null,
    failed: false,
    createdAt: iso(0),
  },
  {
    id: 'am-dream-2',
    conversationId: DREAM_CONVERSATION,
    role: 'assistant',
    content:
      'The dentist has come up twice and is not on your list, and tomorrow morning is clear for the insurance claim. Left three proposals and revised one memory about when you run.',
    toolCalls: [],
    toolCallId: null,
    failed: false,
    createdAt: iso(0),
  },
)

// Five background jobs -- research that finished and research that failed, a
// project still running, a watch asleep between looks, and a watch that has
// stopped -- with their notes and transcripts, and the threads that asked.
// Plain data: the timers that walk a *new* job through its life start only
// when one is started. See `mock-jobs.ts`.
mockJobsInit({
  putNote: (note) => {
    const at = notes.findIndex((n) => n.id === note.id)
    if (at < 0) notes.unshift(note)
    else notes[at] = note
  },
  putConversation: (conversation) => {
    const at = conversations.findIndex((c) => c.id === conversation.id)
    if (at < 0) conversations.push(conversation)
    else conversations[at] = conversation
  },
  addMessage: (message) => {
    agentMessages.push(message)
    const thread = conversations.find((c) => c.id === message.conversationId)
    if (thread) thread.updatedAt = message.createdAt
  },
  dropConversation: (id) => {
    const at = conversations.findIndex((c) => c.id === id)
    if (at >= 0) conversations.splice(at, 1)
    for (let n = agentMessages.length - 1; n >= 0; n--) {
      if (agentMessages[n]?.conversationId === id) agentMessages.splice(n, 1)
    }
  },
  busy: (id) => mockRunning.has(id),
})

const proposals: Proposal[] = [
  {
    id: 'prop-touch',
    kind: 'task',
    payload: {
      type: 'create',
      record: {
        kind: 'task',
        value: seedTask({
          id: 't-prop-ada',
          title: 'Get in touch with Ada Byron',
          notes: 'Last caught up by phone: her new flat, and the book she still owes me.',
        }),
      },
    },
    caption: 'Get in touch with Ada Byron',
    why: 'Every 14 days, and it has been 26. Last caught up by phone: her new flat.',
    about: { kind: 'item', id: 'i-ada' },
    madeBy: { type: 'keepInTouch' },
    madeAt: iso(0),
    expiresAt: iso(-7),
    outcome: { type: 'pending' },
    seen: false,
    updatedAt: iso(0),
  },
  {
    id: 'prop-which-rafa',
    kind: 'log',
    payload: {
      type: 'create',
      record: {
        kind: 'log',
        value: {
          log: {
            id: 'l-prop-rafa',
            itemId: 'i-rafa-k',
            event: 'contact',
            date: day(1),
            tz: 'Europe/London',
            note: 'Talked about the move',
            via: 'call',
            source: { type: 'entry', id: 'e-1' },
            createdAt: iso(0),
            updatedAt: iso(0),
          },
          candidates: [
            { itemId: 'i-rafa-k', name: 'Rafa Kumar' },
            { itemId: 'i-rafa-m', name: 'Rafa Menon' },
          ],
          askedAs: 'Rafa',
        },
      },
    },
    caption: 'Which Rafa were you in touch with yesterday?',
    why: 'Talked about the move',
    about: { kind: 'entry', id: 'e-1' },
    madeBy: { type: 'keepInTouch' },
    madeAt: iso(0),
    expiresAt: iso(-7),
    outcome: { type: 'pending' },
    seen: false,
    updatedAt: iso(0),
  },
  {
    id: 'prop-task',
    kind: 'task',
    payload: {
      type: 'create',
      record: {
        kind: 'task',
        value: seedTask({
          id: 't-prop-dentist',
          title: 'Book the dentist',
          dueDate: day(-1),
          estimateMinutes: 10,
        }),
      },
    },
    caption: 'Create task: Book the dentist',
    why: 'Mentioned in two journal entries this week and not on the list.',
    madeBy: { type: 'run', runId: DREAM_RUN },
    targetDate: day(-1),
    madeAt: iso(0),
    expiresAt: iso(-2),
    outcome: { type: 'pending' },
    seen: false,
    updatedAt: iso(0),
  },
  {
    id: 'prop-block',
    kind: 'block',
    payload: { type: 'create', record: { kind: 'block', value: blockProposalAt(1, 9, 90) } },
    caption: 'Plan time tomorrow 09:00–10:30: Deep work: the insurance claim',
    why: 'The claim is due Friday and tomorrow morning is clear.',
    about: { kind: 'task', id: 't-van' },
    madeBy: { type: 'run', runId: DREAM_RUN },
    targetDate: day(-1),
    madeAt: iso(0),
    expiresAt: iso(-1),
    outcome: { type: 'pending' },
    seen: false,
    updatedAt: iso(0),
  },
  {
    id: 'prop-skill',
    kind: 'skill',
    payload: {
      type: 'replace',
      record: {
        kind: 'skill',
        value: {
          ...skills[0]!,
          instructions:
            skills[0]!.instructions +
            ' Ask whether the trip is for work or for leisure before proposing any blocks.',
          updatedAt: iso(0),
        },
      },
      expectedUpdatedAt: skills[0]!.updatedAt,
    },
    caption: 'Change skill: Plan a trip',
    why: 'Twice yesterday you asked whether a trip was for work before planning it.',
    madeBy: { type: 'run', runId: DREAM_RUN },
    madeAt: iso(0),
    expiresAt: iso(-14),
    outcome: { type: 'pending' },
    seen: false,
    updatedAt: iso(0),
  },
  {
    id: 'prop-memory',
    kind: 'memory',
    payload: {
      type: 'create',
      record: {
        kind: 'memory',
        value: {
          id: 'mem-prop-1',
          text: 'Runs on Tuesday and Saturday mornings.',
          sourceId: null,
          pinned: false,
          origin: 'inferred',
          lastSupported: day(1),
          createdAt: iso(0),
          updatedAt: iso(0),
        },
      },
    },
    caption: 'Remember: Runs on Tuesday and Saturday mornings.',
    why: 'Run readings on six of the last eight Tuesdays and Saturdays.',
    madeBy: { type: 'run', runId: DREAM_RUN },
    madeAt: iso(0),
    expiresAt: iso(-30),
    outcome: { type: 'pending' },
    seen: false,
    updatedAt: iso(0),
  },
  {
    id: 'prop-routine',
    kind: 'routine',
    payload: {
      type: 'create',
      record: {
        kind: 'routine',
        value: {
          id: 'ro-prop-1',
          name: 'Friday wind-down',
          instructions:
            'Remind me at half past nine to write in the journal, and list what I finished this week.',
          trigger: { type: 'schedule', at: '21:30', days: ['fri'] },
          graceMinutes: 60,
          enabled: true,
          kind: { type: 'custom' },
          createdAt: iso(0),
          updatedAt: iso(0),
        },
      },
    },
    caption: 'Create routine: Friday wind-down',
    why: 'You wrote on five of the last seven nights, and never on a Friday.',
    madeBy: { type: 'run', runId: DREAM_RUN },
    madeAt: iso(0),
    expiresAt: iso(-14),
    outcome: { type: 'pending' },
    seen: false,
    updatedAt: iso(0),
  },
  // Four more, for WP6's ghosts: a proposed change to a task already on the
  // list, a proposed deletion, a note nobody asked for, and a mail draft the
  // dream wants sent -- see `docs/plans/dreaming.md`.
  {
    id: 'prop-task-replace',
    kind: 'task',
    payload: {
      type: 'replace',
      record: {
        kind: 'task',
        value: seedTask({
          id: 't-van',
          title: 'Book the van',
          projectId: 'p-house',
          priority: 'urgent',
          dueDate: day(1),
          dueTime: '12:00:00',
          estimateMinutes: 30,
          tags: ['moving', 'money'],
          notes:
            'Two quotes so far. The cheaper one has no tail lift. Moved earlier: the depot closes at five.',
          sortOrder: 1,
        }),
      },
      expectedUpdatedAt: iso(0),
    },
    caption: 'Update task: Book the van — move to midday',
    why: 'The depot closes at five and the quote appointment overruns most days.',
    about: { kind: 'task', id: 't-van' },
    madeBy: { type: 'run', runId: DREAM_RUN },
    targetDate: day(1),
    madeAt: iso(0),
    expiresAt: iso(-1),
    outcome: { type: 'pending' },
    seen: false,
    updatedAt: iso(0),
  },
  {
    id: 'prop-task-delete',
    kind: 'task',
    payload: { type: 'delete', kind: 'task', id: 't-meter' },
    caption: 'Delete task: Read the meters on the day',
    why: 'The completion note for the house move already covers this.',
    about: { kind: 'task', id: 't-meter' },
    madeBy: { type: 'run', runId: DREAM_RUN },
    madeAt: iso(0),
    expiresAt: iso(-7),
    outcome: { type: 'pending' },
    seen: false,
    updatedAt: iso(0),
  },
  {
    id: 'prop-note',
    kind: 'note',
    payload: {
      type: 'create',
      record: {
        kind: 'note',
        value: {
          id: 'n-prop-1',
          title: 'Packing day, the short version',
          body: {
            type: 'doc',
            content: [
              ...para('Books first, while the boxes are still flat-packed and easy to carry down.'),
              ...para('Label everything for the room it is going *to*, not the room it is in.'),
              ...para('Keep the kettle and two mugs out until the last hour.'),
            ],
          },
          tags: ['moving'],
          pinned: false,
          attachments: [],
          origin: 'assistant',
          createdAt: iso(0),
          updatedAt: iso(0),
        },
      },
    },
    caption: 'Create note: Packing day, the short version',
    why: 'The same three things came up across four journal entries this week.',
    madeBy: { type: 'run', runId: DREAM_RUN },
    madeAt: iso(0),
    expiresAt: iso(-7),
    outcome: { type: 'pending' },
    seen: false,
    updatedAt: iso(0),
  },
  {
    id: 'prop-mail',
    kind: 'mail',
    payload: { type: 'sendMail', draftId: 'draft-2' },
    caption: "Send: Re: Ana's birthday — thoughts?",
    why: 'Drafted three days ago and the birthday is Saturday.',
    about: { kind: 'thread', id: 'th-6' },
    madeBy: { type: 'run', runId: DREAM_RUN },
    madeAt: iso(0),
    expiresAt: iso(-2),
    outcome: { type: 'pending' },
    seen: false,
    updatedAt: iso(0),
  },
  {
    id: 'prop-old-1',
    kind: 'task',
    payload: {
      type: 'create',
      record: { kind: 'task', value: seedTask({ id: 't-prop-old', title: 'Renew the passport' }) },
    },
    caption: 'Create task: Renew the passport',
    why: 'Expires in March.',
    madeBy: { type: 'run', runId: 'run-dream-0' },
    madeAt: iso(4),
    expiresAt: iso(-3),
    outcome: { type: 'accepted', at: iso(3), savedAs: 't-prop-old', edited: true },
    seen: true,
    updatedAt: iso(3),
  },
  {
    id: 'prop-old-2',
    kind: 'block',
    payload: { type: 'create', record: { kind: 'block', value: blockProposalAt(-3, 13, 60) } },
    caption: 'Plan time 13:00–14:00: Prepare for the one-to-one',
    why: 'A one-to-one with Petra is at two.',
    madeBy: { type: 'run', runId: 'run-dream-0' },
    targetDate: day(3),
    madeAt: iso(4),
    expiresAt: iso(3),
    outcome: { type: 'declined', at: iso(3), reason: { type: 'neverThis' } },
    seen: true,
    updatedAt: iso(3),
  },
]

/** The three routines dreaming owns, made the first time it is turned on. */
function dreamRoutines(): Routine[] {
  const make = (
    scope: DreamScope,
    name: string,
    at: string,
    days: Weekday[],
    graceMinutes: number,
    dayOfMonth: number | null = null,
  ): Routine => ({
    id: `ro-dream-${scope}`,
    name,
    instructions: '',
    trigger: { type: 'schedule', at, days, dayOfMonth },
    graceMinutes,
    enabled: true,
    kind: { type: 'dream', scope },
    createdAt: iso(0),
    updatedAt: iso(0),
  })
  return [
    make('day', 'Nightly dream', '04:15', [], 20 * 60),
    make('week', 'Weekly dream', '04:45', ['sun'], 44 * 60),
    make('month', 'Monthly dream', '05:15', [], 6 * 24 * 60, 1),
  ]
}

function proposalPending(p: Proposal): boolean {
  return p.outcome.type === 'pending'
}

/** Save what a proposal carries, the way the real accept does. */
function applyProposal(p: Proposal, edited: ProposedRecord | null, confirm: boolean): string {
  const payload = p.payload
  if (payload.type === 'delete') {
    const lists: Record<string, { id: string }[]> = {
      task: tasks,
      block: blocks,
      memory: memories,
      routine: routines,
      note: notes,
      skill: skills,
    }
    const list = lists[payload.kind]
    const at = list?.findIndex((r) => r.id === payload.id) ?? -1
    if (list && at >= 0) list.splice(at, 1)
    return payload.id
  }
  if (payload.type === 'sendMail') return payload.draftId
  const record = edited ?? payload.record
  const upsert = <R extends { id: string }>(list: R[], value: R) => {
    const at = list.findIndex((r) => r.id === value.id)
    if (payload.type === 'replace' && at < 0) {
      throw new VaultError('not_found', 'what this proposal changes has been deleted')
    }
    if (at >= 0) list[at] = value
    else list.push(value)
    return value.id
  }
  switch (record.kind) {
    case 'task':
      return upsert(tasks, { ...record.value, updatedAt: new Date().toISOString() })
    case 'block':
      return upsert(blocks, { ...record.value, updatedAt: new Date().toISOString() })
    case 'memory': {
      const origin: MemoryOrigin = confirm || edited ? 'confirmed' : 'inferred'
      return upsert(memories, { ...record.value, origin })
    }
    case 'routine':
      return upsert(routines, { ...record.value, kind: { type: 'custom' } })
    case 'note':
      return upsert(notes, record.value)
    case 'skill':
      return upsert(skills, record.value)
    case 'log': {
      const { log, newContact, candidates } = record.value
      if (!edited && (candidates?.length ?? 0) > 1) {
        throw new VaultError('invalid', 'this needs to say which person it was')
      }
      if (newContact) {
        items.push({ ...newContact, status: 'active' })
        log.itemId = newContact.id
      }
      return upsert(logs, { ...log, updatedAt: new Date().toISOString() })
    }
  }
}

function plainText(node: unknown): string {
  if (!node || typeof node !== 'object') return ''
  const n = node as Record<string, unknown>
  if (n.type === 'text') return str(n.text)
  const caption = (n.attrs as Record<string, unknown> | undefined)?.caption
  const own = n.type === 'media' && typeof caption === 'string' ? caption : ''
  const kids = Array.isArray(n.content) ? n.content.map(plainText).join(' ') : ''
  return [own, kids].filter(Boolean).join(' ')
}

function summarize(e: Entry): EntrySummary {
  const text = plainText(e.body)
  return {
    id: e.id,
    journalId: e.journalId,
    title: e.title || text.slice(0, 60) || 'Untitled entry',
    excerpt: text.slice(0, 240),
    localDate: e.localDate,
    createdAt: e.createdAt,
    updatedAt: e.updatedAt,
    tags: e.tags,
    starred: e.starred,
    wordCount: text.split(/\s+/).filter(Boolean).length,
    attachmentCount: e.attachments.length,
    cover: e.attachments.find((a) => a.kind === 'image')?.blob,
    place: e.location?.placeName ?? e.location?.locality,
  }
}

// `?longjournal` (or `?longjournal=N`): sixty-four more entries -- N, if given --
// all older than the rest, so a list
// long enough to need scrolling for a good while can be measured -- the
// phone check's scroll timing (docs/mobile.md). Off by default, so nothing
// else in the demo vault, or any other screen's picture of it, changes.
const longJournal = new URLSearchParams(location.search).get('longjournal')
if (longJournal !== null) {
  const places = ['Lisbon', 'Porto', 'Sintra', 'Hackney', undefined, undefined]
  const tagSets = [['walking'], ['rest', 'family'], [], ['work'], ['books', 'rain', 'train'], []]
  const count = Number(longJournal) || 64
  for (let i = 0; i < count; i++) {
    const place = places[i % places.length]
    entries.push({
      id: `e-long-${i}`,
      journalId: 'j-daily',
      title:
        i % 5 === 4
          ? ''
          : `Day ${i + 1}: ${['the market', 'a long walk', 'rain', 'the ferry', 'bread'][i % 5]}`,
      body: {
        type: 'doc',
        content: [
          ...para(
            `Entry ${i + 1}. The morning was slow and the afternoon was not. I wrote some of it down at the kitchen table before the light went, and kept the rest for later.`,
          ),
          ...para('A second paragraph, so the excerpt has something to cut off at two lines.'),
        ],
      },
      localDate: day(30 + (i % 300) * 3 + Math.floor(i / 300)),
      tz: 'Europe/London',
      createdAt: iso(30 + i * 3),
      updatedAt: iso(30 + i * 3),
      tags: tagSets[i % tagSets.length]!,
      starred: i % 9 === 0,
      attachments: [],
      ...(place ? { location: { placeName: place, locality: place } } : {}),
    } as Entry)
  }
}

/**
 * Who the demo vault belongs to.
 *
 * Filled in, unlike a real new vault, so the assistant tab and the prompt it
 * describes can be seen doing something on `make ui`.
 */
let profile: Profile = {
  firstName: 'Sam',
  lastName: 'Weatherby',
  born: '1988-06-02',
  gender: 'they/them',
  location: 'Lisbon',
  about:
    'Freelance illustration, one daughter, learning to sail. Trying to swim three times a week.',
  updatedAt: null,
}

/** The heading a note shows: its title, else its first line. */
function noteTitle(n: Note): string {
  if (n.title.trim()) return n.title.trim()
  const text = plainText(n.body).trim()
  return text.split('\n')[0]?.slice(0, 120) || 'Untitled note'
}

function summarizeNote(n: Note): NoteSummary {
  const text = plainText(n.body)
  return {
    id: n.id,
    title: noteTitle(n),
    excerpt: text.slice(0, 240),
    tags: n.tags,
    pinned: n.pinned,
    purpose: n.purpose,
    wordCount: text.split(/\s+/).filter(Boolean).length,
    attachmentCount: n.attachments.length,
    cover: n.attachments.find((a) => a.kind === 'image')?.blob,
    // Read from the tags for a note older than the field, as the vault
    // reads every list row.
    origin: noteOrigin(n),
    createdAt: n.createdAt,
    updatedAt: n.updatedAt,
  }
}

/**
 * A server holding several people's vaults, which the mock never is unless
 * `?multiuser=1` says so -- to review the sign-in, the recovery code page and
 * the shared-model labels without a server. Server mode is a Rust feature
 * end to end; this only draws what its answers lead to.
 */
const MOCK_MULTI_USER = new URLSearchParams(location.search).has('multiuser')
let mockRecoverySet = MOCK_MULTI_USER
let mockRemoteUnlock = false

/** The connection the mock attaches when somebody signs in. */
function mockConnection(user: string): Connection {
  return {
    id: 'mock-shared',
    name: 'My Journal',
    host: 'server.example:7397',
    fingerprint: '00',
    certPem: '',
    paired: new Date().toISOString(),
    user,
  }
}

/** A recovery code for the page to show; random-looking, and worth nothing. */
function mockRecoveryCode(): string {
  const alphabet = 'abcdefghjkmnpqrstuvwxyz23456789'
  let out = ''
  for (let i = 0; i < 24; i++) out += alphabet[Math.floor(Math.random() * alphabet.length)]
  return out
}

function status(): VaultStatus {
  return {
    name: 'My Journal',
    recoverySet: MOCK_MULTI_USER ? mockRecoverySet : undefined,
    backend: 'sqlite',
    unlocked,
    encrypted: true,
    autoLockSeconds: 900,
    forgetKeySeconds: 0,
    path: '/Users/you/Library/Application Support/Jatayu',
    // `?readonly=1` to review the read-only banner without a second process.
    writable: !new URLSearchParams(location.search).has('readonly'),
    stats: unlocked
      ? {
          journals: journals.length,
          entries: entries.length,
          assistantEntries: entries.filter((e) =>
            journals.some((j) => j.assistant && j.id === e.journalId),
          ).length,
          blobs: Object.keys(BLOBS).length + Object.keys(COVERS).length,
          blobBytes: 8_300_000,
        }
      : undefined,
    capabilities: unlocked
      ? {
          blobs: true,
          transactional: true,
          humanReadable: false,
          tasks: true,
          calendars: true,
          library: true,
          trackers: true,
          purpose: true,
          notes: true,
          routines: true,
          proposals: true,
          agent: true,
          accounts: true,
          mail: true,
          news: true,
          money: true,
          screentime: true,
          files: true,
          health: true,
          jobs: true,
        }
      : undefined,
  }
}

/** The local day an instant falls on, which is what a reading is filed under. */
function localDayOf(at: string): string {
  const d = new Date(at)
  const p = (x: number) => String(x).padStart(2, '0')
  return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())}`
}

/**
 * The filter `list_readings` and `tracker_days` share, as the store does.
 *
 * `paginate` is the one thing they do not share: a cap belongs to a list,
 * and an aggregate that honoured it would return silently partial totals.
 * The real backend leaves `LIMIT` out of its `GROUP BY` for the same reason.
 */
function matchReadings(q: ReadingQuery, paginate = true): Reading[] {
  return readings
    .filter((r) => {
      if (q.journalId && r.journalId !== q.journalId) return false
      if (q.trackerIds?.length && !q.trackerIds.includes(r.trackerId)) return false
      if (q.entryId && r.entryId !== q.entryId) return false
      if (q.from && r.localDate < q.from) return false
      if (q.to && r.localDate > q.to) return false
      if (q.timedOnly && !r.at) return false
      return true
    })
    .sort(
      (a, b) =>
        a.localDate.localeCompare(b.localDate) ||
        (a.at ?? '').localeCompare(b.at ?? '') ||
        a.id.localeCompare(b.id),
    )
    .slice(0, (paginate ? q.limit : null) ?? undefined)
}

/** One row per tracker per day, recorded and derived -- `tracker_days`. */
function trackerDaysOf(q: ReadingQuery): TrackerDay[] {
  const days = new Map<string, TrackerDay>()
  for (const r of matchReadings(q, false)) {
    const key = `${r.localDate}/${r.trackerId}`
    const d = days.get(key) ?? {
      trackerId: r.trackerId,
      date: r.localDate,
      count: 0,
      sum: 0,
      max: 0,
      firstAt: null,
      lastAt: null,
    }
    d.count += 1
    d.sum += r.value
    d.max = Math.max(d.max, r.value)
    if (r.at) {
      d.firstAt = d.firstAt && d.firstAt < r.at ? d.firstAt : r.at
      d.lastAt = d.lastAt && d.lastAt > r.at ? d.lastAt : r.at
    }
    days.set(key, d)
  }
  for (const d of derivedDays(q)) days.set(`${d.date}/${d.trackerId}`, d)
  return [...days.values()].sort(
    (a, b) => a.date.localeCompare(b.date) || a.trackerId.localeCompare(b.trackerId),
  )
}

/**
 * `karma`, from the mock's own records, by the rules `karma.ts` mirrors.
 *
 * Karma "started" a fortnight ago here rather than today, which is what a
 * real vault does on its first read: the mock's readings reach back fifteen
 * days, and a heatmap with one square on it shows nothing worth checking.
 * Time on goals is left out -- the mock's blocks are a week of fixtures, not
 * a history.
 */
function mockKarma(from: string, to: string): KarmaReport {
  const since = day(14)
  const today = day(0)
  const byDay = new Map<string, Deed[]>()
  const add = (date: string, deed: Deed) => {
    if (date < since || date > today || deed.points === 0) return
    const list = byDay.get(date) ?? []
    list.push(deed)
    byDay.set(date, list)
  }
  for (const t of tasks) {
    if (t.status !== 'done' || !t.completedAt || t.assignee === 'assistant') continue
    const project = projects.find((p) => p.id === t.projectId)
    add(isoDate(new Date(t.completedAt)), {
      kind: 'task',
      label: t.title,
      points: taskPoints(!!t.purpose || !!project?.purpose),
    })
  }
  const days = trackerDaysOf({ from: since, to: today })
  for (const tracker of trackers) {
    // A return: the first kept day after two or more missed in a row, once a
    // week per tracker, and only once there was something to come back to.
    const keptOn = new Set<string>()
    let lastReturn = ''
    let seen = false
    const mine = days
      .filter((d) => d.trackerId === tracker.id)
      .sort((a, b) => a.date.localeCompare(b.date))
    for (const d of mine) {
      const points = habitPoints(tracker, d)
      add(d.date, { kind: 'habit', label: tracker.name, points })
      if (points <= 0) continue
      const missed = !keptOn.has(addDays(d.date, -1)) && !keptOn.has(addDays(d.date, -2))
      if (seen && missed && (!lastReturn || d.date > addDays(lastReturn, 7))) {
        add(d.date, { kind: 'return', label: tracker.name, points: RETURN_POINTS })
        lastReturn = d.date
      }
      keptOn.add(d.date)
      seen = true
    }
  }
  const wrote = new Set(
    entries.filter((e) => e.journalId !== 'j-assistant').map((e) => e.localDate),
  )
  for (const date of wrote) {
    add(date, { kind: 'journal', label: 'Wrote in the journal', points: JOURNAL_POINTS })
  }
  for (const log of logs) {
    if (log.event !== 'finished' && log.event !== 'revisited') continue
    const item = items.find((i) => i.id === log.itemId)
    add(log.date, { kind: 'finished', label: item?.title ?? '', points: FINISHED_POINTS })
  }
  const scored = [...byDay].sort(([a], [b]) => a.localeCompare(b)).map(([d, l]) => scoreDay(d, l))
  const total = scored.reduce((sum, d) => sum + d.net, 0)
  const siddhis: SiddhiEarned[] = []
  const good = scored.find((d) => d.net >= 50)
  if (good) {
    siddhis.push({
      siddhi: 'firstGoodDay',
      on: good.date,
      evidence: `${good.net} Karma on one day.`,
    })
  }
  return {
    since,
    total,
    today: scored.find((d) => d.date === today)?.net ?? 0,
    days: scored.filter((d) => d.date >= from && d.date <= to),
    rules: 2,
    standing: standingFor(total),
    siddhis,
  }
}

/**
 * A derived tracker's days, worked out the way the vault's `derived_days`
 * does: actual minutes of blocks whose resolved purpose is the tracker's own
 * (an area counting its goals too), or library items finished or re-read,
 * per day. Nothing derived was ticked on a page, beside an entry, or at a
 * known minute, so a query asking for any of those gets none.
 */
function derivedDays(q: ReadingQuery): TrackerDay[] {
  if (q.recordedOnly || q.journalId || q.entryId || q.timedOnly) return []
  const within = (d: string) => (!q.from || d >= q.from) && (!q.to || d <= q.to)
  const out: TrackerDay[] = []
  for (const t of trackers) {
    if (!t.source || t.source.type === 'manual') continue
    if (q.trackerIds?.length && !q.trackerIds.includes(t.id)) continue
    const byDay = new Map<string, number>()
    if (t.source.type === 'time') {
      const mine = t.purpose
      if (!mine) continue
      for (const b of blocks) {
        if (b.kind !== 'actual' || !within(b.localDate)) continue
        const p = purposeOfBlock(b)
        const counts =
          samePurpose(p, mine) ||
          (mine.type === 'area' &&
            p?.type === 'goal' &&
            goals.find((g) => g.id === p.id)?.areaId === mine.id)
        if (!counts) continue
        const minutes = Math.max(
          0,
          Math.round((new Date(b.end).getTime() - new Date(b.start).getTime()) / 60_000),
        )
        byDay.set(b.localDate, (byDay.get(b.localDate) ?? 0) + minutes)
      }
    } else if (t.source.type === 'screenTime') {
      // Minutes of screen time a day, from `mock-screentime.ts`'s spans --
      // all of it, one category's, or one app's or site's by its key.
      const minutes = mockScreenMinutes(q.from, q.to, t.source.category, t.source.item)
      for (const [date, value] of minutes) byDay.set(date, Math.round(value))
    } else if (t.source.type === 'health') {
      // One value a day from `mock-health.ts`'s samples: a metric under its
      // stat, an in-range share as a percentage.
      for (const [date, value] of mockHealthDaily(t.source.metric, t.source.stat, q.from, q.to)) {
        byDay.set(date, value)
      }
    } else if (t.source.type === 'tasksDone' || t.source.type === 'workouts') {
      // Worked out from the mock's tasks and workouts: see `mock-drive.ts`.
      for (const [date, value] of mockMeasureDays(t)) if (within(date)) byDay.set(date, value)
    } else {
      const kindId = t.source.kindId ?? null
      for (const log of logs) {
        if (log.event !== 'finished' && log.event !== 'revisited') continue
        if (!within(log.date)) continue
        if (kindId && items.find((i) => i.id === log.itemId)?.kindId !== kindId) continue
        byDay.set(log.date, (byDay.get(log.date) ?? 0) + 1)
      }
    }
    for (const [date, value] of byDay) {
      if (value <= 0) continue
      out.push({
        trackerId: t.id,
        date,
        count: 1,
        sum: value,
        max: value,
        firstAt: null,
        lastAt: null,
      })
    }
  }
  return out
}

/** A derived day as the one reading it stands for. The id holds still. */
function derivedReading(d: TrackerDay): Reading {
  return {
    id: `derived-${d.trackerId}-${d.date}`,
    journalId: null,
    trackerId: d.trackerId,
    entryId: null,
    localDate: d.date,
    at: null,
    tz: 'UTC',
    value: d.sum,
    note: '',
    createdAt: iso(0),
    updatedAt: iso(0),
  }
}

/** The vault refuses to be told what it works out for itself. */
function refuseDerived(tracker: Tracker | undefined) {
  if (tracker?.source && tracker.source.type !== 'manual') {
    throw new VaultError(
      'invalid',
      `“${tracker.name}” is worked out from what the vault already records, and cannot be recorded by hand`,
    )
  }
}

/** What the real vault does on the way in: a value has to mean something. */
function clampReading(tracker: Tracker | undefined, value: number): number {
  if (!Number.isFinite(value)) return 0
  if (!tracker) return Math.max(0, value)
  if (tracker.kind === 'check') return value > 0 ? 1 : 0
  if (tracker.kind === 'scale') return Math.min(Math.max(value, 0), tracker.scaleMax)
  return Math.max(0, value)
}

function requireUnlocked() {
  if (!unlocked) throw new VaultError('locked', 'vault is locked')
}

/**
 * OAuth sign-ins the mock is pretending to drive, keyed by the id
 * `begin_oauth_sign_in` minted -- the same shape `crate::signin::SignIns`
 * holds in the real backend, minus the loopback and the token endpoint.
 * `awaited` is what makes `await_oauth_sign_in` resolve only once: the real
 * command is idempotent (see its own doc), and a mock that answered
 * instantly on every call would never show the "waiting for the browser"
 * state the Accounts screen has to draw.
 */
const oauthSignIns = new Map<string, { cancelled: boolean; awaited: boolean }>()
let oauthSignInCounter = 0

/** The standing remote-image allow-list -- see `allow_remote_images` and its
 * two siblings, below. The per-message one-off grant those commands can
 * also express is session state on the real backend
 * (`Service::remote_image_once`) and has no mock equivalent to persist: it
 * is accepted and simply not remembered, which is a harmless difference --
 * nothing in the mock UI reopens a "session" to notice. */
const mockRemoteImageSettings: RemoteImageSettings = { senders: [], domains: [] }

// Re-exported so `api.ts`'s mock branch can wire the three meeting events
// the way it wires everything else emitted by the (here, simulated) shell.
export {
  mockOnChange,
  mockOnMeetingCountdown,
  mockOnMeetingOffer,
  mockOnMeetingOfferFailed,
  mockOnMeetingOfferSettled,
  mockOnMeetingOfferSetup,
  mockOnMeetingStatus,
  mockOnMeetingStillOn,
}

/** The Articles shelf, which the mock library does not have until something
 *  asks for it -- a story sent to the library, or a PDF made into an item --
 *  and then keeps. */
function articleShelf(): KindInfo {
  let shelf = kinds.find((k) => k.slug === 'article')
  if (!shelf) {
    shelf = {
      id: 'k-article',
      slug: 'article',
      name: 'Articles',
      singular: 'Article',
      icon: '\u{1f4f0}',
      color: '#0369a1',
      verbs: verbs('To read', 'Reading', 'Read', 'read'),
      fields: [
        field('url', 'Address', 'text'),
        field('author', 'Author', 'text'),
        field('publication', 'Publication', 'text'),
        field('doi', 'DOI', 'text'),
        field('volume', 'Volume', 'text'),
        field('issue', 'Issue', 'text'),
        field('pages', 'Pages', 'text'),
      ],
      source: 'none',
      progressUnit: '',
      sortOrder: kinds.length,
      builtin: true,
      visible: true,
      revision: 1,
      createdAt: new Date().toISOString(),
      updatedAt: new Date().toISOString(),
      items: 0,
      open: 0,
    }
    kinds.push(shelf)
  }
  return shelf
}

/** `glance`: the top bar's counts, worked out from the mock's own records
 *  where it has them, and fixed numbers for mail, which lives in its own mock. */
function mockGlance(stats: GlanceStat[], weekStart: string | null): Glance {
  const out: Glance = {}
  const today = day(0)
  const open = tasks.filter((t) => t.status !== 'done' && t.status !== 'cancelled')
  for (const stat of stats) {
    switch (stat) {
      case 'karmaToday':
        out.karmaToday = mockKarma(today, today).today
        break
      case 'karmaWeek': {
        const from = weekStart ?? today
        out.karmaWeek = mockKarma(from, today).days.reduce((n, d) => n + d.net, 0)
        break
      }
      case 'nextEvent': {
        const now = new Date().toISOString()
        const next = events
          .filter((e) => e.end > now && e.status !== 'cancelled')
          .sort((a, b) => a.start.localeCompare(b.start))[0]
        if (next) {
          const cal = calendars.find((c) => c.id === next.calendarId)
          out.nextEvent = {
            id: next.id,
            title: next.title,
            start: next.start,
            end: next.end,
            day: next.localDate,
            allDay: next.allDay,
            ...(cal?.color ? { color: cal.color } : {}),
          }
        }
        break
      }
      case 'tasksToday':
        out.tasksToday = open.filter((t) => t.dueDate && t.dueDate <= today).length
        break
      case 'overdue':
        out.overdue = open.filter((t) => t.dueDate && t.dueDate < today).length
        break
      case 'timeSensitive': {
        const week = addDays(today, 7)
        const soon = open
          .filter((t) => t.timeSensitive && t.dueDate && t.dueDate <= week)
          .sort((a, b) => (a.dueDate ?? '').localeCompare(b.dueDate ?? ''))
        const first = soon[0]
        out.timeSensitive = {
          count: soon.length,
          ...(first
            ? {
                next: {
                  id: first.id,
                  title: first.title,
                  dueDate: first.dueDate!,
                  ...(first.dueTime ? { dueTime: first.dueTime } : {}),
                },
              }
            : {}),
        }
        break
      }
      case 'inboxTasks':
        out.inboxTasks = open.filter((t) => !t.projectId && !t.parentId).length
        break
      case 'unreadMail':
        out.unreadMail = 7
        break
      case 'needsYou':
        out.needsYou = mockFollowUps(null).threads.filter(
          (t) => t.followUp?.kind === 'reply',
        ).length
        break
      case 'goalProgress': {
        const active = goals.filter((g) => g.status === 'active')
        let done = 0
        let total = 0
        for (const g of active) {
          const mine = tasks.filter((t) => {
            const project = t.projectId ? projects.find((p) => p.id === t.projectId) : undefined
            const purpose = t.purpose ?? project?.purpose
            return purpose?.type === 'goal' && purpose.id === g.id
          })
          total += mine.filter((t) => t.status !== 'cancelled').length
          done += mine.filter((t) => t.status === 'done').length
        }
        out.goalProgress = { goals: active.length, done, total }
        break
      }
    }
  }
  return out
}

/** `suggest_goal_area`: the area whose name or goals share a word with the
 *  title, or a new area named after the title's first word. */
function mockSuggestGoalArea(title: string): AreaSuggestion {
  const words = new Set(
    title
      .toLowerCase()
      .split(/[^a-z0-9]+/)
      .filter((w) => w.length > 2),
  )
  if (words.size === 0) return { type: 'unsure', why: 'Nothing to go on yet.' }
  const live = areas.filter((a) => !a.archived)
  const score = (a: Area) => {
    const text = [a.name, a.notes, ...goals.filter((g) => g.areaId === a.id).map((g) => g.title)]
      .join(' ')
      .toLowerCase()
    return [...words].filter((w) => text.includes(w)).length
  }
  const best = live.map((a) => ({ a, n: score(a) })).sort((x, y) => y.n - x.n)[0]
  if (best && best.n > 0) return { type: 'area', areaId: best.a.id, confidence: 0.8 }
  const first = [...words][0]!
  return { type: 'newArea', name: first.charAt(0).toUpperCase() + first.slice(1) }
}

/** `answer_filing`: yes makes the new goal (or area) and files the record; no declines. */
function mockAnswerFiling(record: FilingRef, accept: boolean) {
  const target =
    record.kind === 'task'
      ? tasks.find((t) => t.id === record.id)
      : projects.find((p) => p.id === record.id)
  if (!target) throw new VaultError('not_found', 'That is no longer there.')
  const mark = target.filed
  if (!mark || mark.outcome.type !== 'ask') {
    throw new VaultError('invalid', 'Nothing is waiting on an answer there.')
  }
  const now = new Date().toISOString()
  if (!accept) {
    target.filed = { at: now, outcome: { type: 'declined' } }
    target.updatedAt = now
    return
  }
  const asked = mark.outcome.new
  let purpose: Purpose
  if (asked.kind === 'goal') {
    const made = goal(`g-${nextId++}`, asked.areaId, asked.title, 'active', null, goals.length)
    goals.push(made)
    purpose = { type: 'goal', id: made.id }
    target.filed = { at: now, outcome: { type: 'filed', into: { kind: 'goal', id: made.id } } }
  } else if (asked.kind === 'goalInNewArea') {
    const home = area(`r-${nextId++}`, asked.areaName, '#0d9488', '\u{1f9ed}', areas.length)
    areas.push(home)
    const made = goal(`g-${nextId++}`, home.id, asked.title, 'active', null, goals.length)
    goals.push(made)
    purpose = { type: 'goal', id: made.id }
    target.filed = { at: now, outcome: { type: 'filed', into: { kind: 'goal', id: made.id } } }
  } else {
    const made = area(`r-${nextId++}`, asked.name, '#0d9488', '\u{1f9ed}', areas.length)
    areas.push(made)
    purpose = { type: 'area', id: made.id }
    target.filed = { at: now, outcome: { type: 'filed', into: { kind: 'area', id: made.id } } }
  }
  target.purpose = purpose
  target.updatedAt = now
}

export const mockInvoke = async <T>(
  cmd: string,
  payload: Record<string, unknown> | Uint8Array = {},
): Promise<T> => {
  // `put_blob` is the one command whose payload is a bare buffer rather than
  // a bag of named arguments -- see `api.putBlob`. Only it reads those bytes,
  // so the shape is normalised here and every case below can go on assuming
  // an object.
  const bytes = payload instanceof Uint8Array ? payload : null
  const args: Record<string, unknown> = payload instanceof Uint8Array ? {} : payload
  // A touch of latency, so loading states are exercised rather than skipped.
  await new Promise((r) => setTimeout(r, 40))

  // Files -- docs/plans/files.md. `mock-files.ts` keeps the catalog, the
  // folder tree and the albums, and answers the vault's commands and the
  // shell's own (pickers, open, reveal, export). All but the folder picker
  // want the vault open.
  if (isMockFilesCommand(cmd)) {
    if (cmd !== 'pick_files_folder') requireUnlocked()
    // The files the Feed's mock makes up for episodes and article audio are in
    // no catalog; it answers for them, so the Feed can ask whether one is there.
    if (cmd === 'get_file') {
      const made = mockFeedFile(str(args.id))
      if (made) return made as T
    }
    return mockFilesInvoke(cmd, args) as T
  }

  // Documents -- docs/plans/reading.md. `mock-documents.ts` reads what the
  // files mock holds into blocks, searches them and remembers where somebody
  // left off. Making an item from one (`create_item_from_file`) is the
  // library's, below.
  if (isMockDocumentsCommand(cmd)) {
    requireUnlocked()
    return mockDocumentsInvoke(cmd, args) as T
  }

  // The domains with a file of their own -- backups, connections, money, screen
  // time, health -- are listed in `mock-registry.ts`: each says which of its
  // commands want the vault open and answers them itself. `pick_folder`,
  // `screentime_*` and `health_push_*` are the shell's, answered locked or not.
  const domain = mockDomainFor(cmd)
  if (domain) {
    if (domain.needsVault(cmd)) requireUnlocked()
    return domain.invoke(cmd, args) as T
  }

  switch (cmd) {
    case 'bootstrap':
      return {
        // `?fresh`: no vault yet, so the first-run screen and then the setup
        // wizard show (`mock-setup.ts`).
        vaultExists: !mockFreshVault(),
        defaultPath: '/Users/you/Library/Application Support/Jatayu',
        backends: [
          {
            id: 'sqlite',
            name: 'On this computer',
            description:
              'A SQLite database in the vault folder — fastest, works offline (recommended)',
            settings: [],
          },
          {
            id: 'postgres',
            name: 'On a Postgres server',
            description:
              'A Postgres database — Supabase or your own, reachable from more than one computer',
            settings: [
              {
                key: 'url',
                label: 'Connection URL',
                placeholder: 'postgresql://user:password@host:5432/database',
                required: true,
                secret: true,
              },
              {
                key: 'schema',
                label: 'Schema',
                placeholder: 'jatayu',
                required: false,
                secret: false,
              },
            ],
          },
        ],
        status: status(),
        protocol: 2,
        // The mock is one machine with one vault. Server mode is a Rust
        // feature end to end -- the pinning, the pairing, the socket -- and
        // pretending to have paired devices here would be a screen that could
        // never be exercised against anything.
        remotes: [],
        remote: MOCK_MULTI_USER ? mockConnection('alma') : null,
        // No keychain in a browser, and nothing to keep a key in, so the
        // switch itself always refuses -- see `set_opens_itself` below. The
        // state it leads to is still worth previewing, the same way
        // `?readonly=1` previews the read-only banner: `?keychain=1` says
        // the switch is on, which is what the Settings dialog suspends its
        // two idle timers' controls for and what stops this window's own
        // screen timer.
        opensItself: new URLSearchParams(location.search).has('keychain') || mockRemoteUnlock,
      } satisfies Bootstrap as T

    case 'unlock':
      if (args.password !== PASSWORD) throw new VaultError('bad_password', 'incorrect password')
      unlocked = true
      return status() as T

    case 'create_vault':
      unlocked = true
      return status() as T

    case 'open_vault':
    case 'status':
      return status() as T

    case 'vault_stats':
      requireUnlocked()
      return status().stats as T

    case 'lock':
      unlocked = false
      return status() as T

    case 'connect_remote_login':
      if (!MOCK_MULTI_USER) throw new VaultError('unsupported', 'no server in the mock')
      if (args.password !== PASSWORD) throw new VaultError('bad_password', 'incorrect password')
      unlocked = true
      return {
        status: status(),
        connection: mockConnection(typeof args.user === 'string' ? args.user : 'you'),
      } as T

    case 'enroll_remote':
      if (!MOCK_MULTI_USER) throw new VaultError('unsupported', 'no server in the mock')
      unlocked = true
      mockRecoverySet = true
      return {
        status: status(),
        connection: mockConnection('you'),
        recoveryCode: mockRecoveryCode(),
      } as T

    case 'enable_remote_unlock':
      if (args.password !== PASSWORD) throw new VaultError('bad_password', 'incorrect password')
      mockRemoteUnlock = true
      return true as T

    case 'disable_remote_unlock':
      mockRemoteUnlock = false
      return false as T

    case 'set_recovery_code':
      if (args.password !== PASSWORD) throw new VaultError('bad_password', 'incorrect password')
      mockRecoverySet = true
      return { code: mockRecoveryCode() } as T

    case 'clear_recovery_code':
      if (args.password !== PASSWORD) throw new VaultError('bad_password', 'incorrect password')
      mockRecoverySet = false
      return undefined as T

    case 'reset_password_with_recovery':
      if (!mockRecoverySet) throw new VaultError('bad_code', 'no recovery code is set')
      return { code: mockRecoveryCode() } as T

    case 'model_sources':
      return (
        MOCK_MULTI_USER
          ? { shared: true, slots: ['large', 'small', 'speech'] }
          : { shared: false, slots: [] }
      ) as T

    case 'change_password':
      if (args.current !== PASSWORD) throw new VaultError('bad_password', 'incorrect password')
      return undefined as T

    case 'set_opens_itself':
      requireUnlocked()
      throw new VaultError(
        'no_keychain',
        'a browser has no keychain to keep a key in. This works in the desktop app.',
      )

    case 'owner_voice':
      return null as T
    case 'badge_count':
      return 0 as T
    case 'tray_summary':
      return {} as T
    case 'share_invite_desktop':
      // Nobody pairs in a browser preview; an invitation that could never be
      // taken would only be a screen to look at.
      throw new VaultError('unsupported', 'Pairing another desktop works in the desktop app.')

    case 'verify_password':
      if (args.password !== PASSWORD) throw new VaultError('bad_password', 'incorrect password')
      return undefined as T

    case 'set_auto_lock':
    case 'set_forget_key':
    case 'touch':
      return undefined as T

    // Phones and calls (`domains/phones.rs`): the mock has no push service
    // and never rings, and keeps no phones -- the web app is what adds one.
    case 'push_public_key':
      requireUnlocked()
      return 'BMockPublicKeyForPushNotificationsOnlyUsedInTheMockBackend' as T
    case 'list_push_phones':
      requireUnlocked()
      return { phones: [], this: null } as T
    case 'add_push_phone':
    case 'test_push':
      requireUnlocked()
      throw new VaultError('unsupported', 'Notifications to a phone work against a real computer.')
    case 'remove_push_phone':
      requireUnlocked()
      return false as T
    case 'answer_call':
      requireUnlocked()
      throw new VaultError('not_found', 'That call has ended.')
    case 'decline_call':
      return undefined as T
    case 'ringing_calls':
      return [] as T

    case 'poll_auto_lock':
      return false as T

    case 'list_journals':
      requireUnlocked()
      return [...journals].sort((a, b) => a.sortOrder - b.sortOrder) as T

    case 'new_journal': {
      requireUnlocked()
      const now = new Date().toISOString()
      return {
        id: `j-${nextId++}`,
        name: args.name as string,
        color: DEFAULT_COLORS[journals.length % DEFAULT_COLORS.length]!,
        icon: '\u{1f4d3}',
        description: '',
        sortOrder: journals.length,
        trackers: [],
        createdAt: now,
        updatedAt: now,
      } as T
    }

    case 'save_journal': {
      requireUnlocked()
      const j = args.journal as Journal
      const i = journals.findIndex((x) => x.id === j.id)
      // Whose journal it is is the backend's to say: a save keeps it.
      const kept = { ...j, assistant: i >= 0 ? journals[i]!.assistant : false }
      if (i >= 0) journals[i] = kept
      else journals.push(kept)
      return undefined as T
    }

    case 'delete_journal': {
      requireUnlocked()
      const id = args.id as string
      journals.splice(
        journals.findIndex((j) => j.id === id),
        1,
      )
      for (let i = entries.length - 1; i >= 0; i--) {
        if (entries[i]!.journalId === id) entries.splice(i, 1)
      }
      return undefined as T
    }

    case 'list_notes': {
      requireUnlocked()
      const q = (args.query ?? {}) as NoteQuery
      let rows = notes.map(summarizeNote)
      if (q.pinned != null) rows = rows.filter((r) => r.pinned === q.pinned)
      for (const want of q.tags ?? []) {
        rows = rows.filter((r) => r.tags.some((t) => t.toLowerCase() === want.toLowerCase()))
      }
      rows.sort((a, b) => {
        if (a.pinned !== b.pinned) return a.pinned ? -1 : 1
        if (q.sort === 'titleAsc') return a.title.localeCompare(b.title)
        if (q.sort === 'createdDesc') return b.createdAt.localeCompare(a.createdAt)
        return b.updatedAt.localeCompare(a.updatedAt)
      })
      return rows.slice(0, q.limit ?? rows.length) as T
    }

    case 'get_note': {
      requireUnlocked()
      const found = notes.find((n) => n.id === args.id)
      if (!found) throw new VaultError('not_found', 'no such note')
      return found as T
    }

    case 'new_note': {
      requireUnlocked()
      const blank = {
        id: `n-${nextId++}`,
        title: '',
        body: { type: 'doc', content: [{ type: 'paragraph' }] },
        tags: [],
        pinned: false,
        attachments: [],
        origin: 'own',
        createdAt: new Date().toISOString(),
        updatedAt: new Date().toISOString(),
      } satisfies Note
      const templateId = args.templateId as string | null | undefined
      if (!templateId) return blank as T
      const template = mockTemplate(templateId)
      if (!template) throw new VaultError('notFound', 'template not found')
      const filled = mockRenderTemplate(template, day(0), null)
      return { ...blank, title: filled.title, body: filled.body, tags: filled.tags } as T
    }

    // ── templates ──
    case 'list_templates':
      requireUnlocked()
      return mockTemplates() as T
    case 'new_template':
      requireUnlocked()
      return mockNewTemplate((args.uses as TemplateUse[] | undefined) ?? []) as T
    case 'save_template': {
      requireUnlocked()
      const template = args.template as Template
      mockSaveTemplate(template)
      return undefined as T
    }
    case 'delete_template':
      requireUnlocked()
      mockDeleteTemplate(args.id as string)
      return undefined as T
    case 'lint_template':
      requireUnlocked()
      return mockLintTemplate(args.template as Template) as T
    case 'render_template': {
      requireUnlocked()
      const journal = journals.find((j) => j.id === args.journalId)
      return mockRenderTemplate(
        args.template as Template,
        (args.date as string | null | undefined) ?? day(0),
        journal?.name ?? null,
      ) as T
    }

    case 'save_note':
    case 'save_note_force': {
      requireUnlocked()
      const next = args.note as Note
      const at = notes.findIndex((n) => n.id === next.id)
      if (at < 0) notes.unshift(next)
      else notes[at] = next
      return undefined as T
    }

    case 'delete_note': {
      requireUnlocked()
      const at = notes.findIndex((n) => n.id === args.id)
      if (at >= 0) notes.splice(at, 1)
      return undefined as T
    }

    case 'list_routines':
      requireUnlocked()
      return routines.map((r) => ({
        ...r,
        when: describeTrigger(r.trigger),
        nextDue: r.enabled && r.trigger.type === 'schedule' ? nextSlot(r.trigger) : undefined,
      })) satisfies RoutineInfo[] as T

    case 'new_routine':
      requireUnlocked()
      return {
        id: `ro-${nextId++}`,
        name: '',
        instructions: '',
        trigger: { type: 'schedule', at: '07:00', days: [] },
        graceMinutes: 60,
        enabled: true,
        delivery: { ask: false },
        createdAt: new Date().toISOString(),
        updatedAt: new Date().toISOString(),
      } satisfies Routine as T

    case 'save_routine': {
      requireUnlocked()
      const next = { ...(args.routine as Routine), updatedAt: new Date().toISOString() }
      const at = routines.findIndex((r) => r.id === next.id)
      if (at < 0) routines.push(next)
      else routines[at] = next
      return next as T
    }

    case 'delete_routine': {
      requireUnlocked()
      if (routines.find((r) => r.id === args.id)?.kind?.type === 'dream') {
        throw new VaultError(
          'invalid',
          'a dream belongs to the application; turn dreaming off in Settings instead',
        )
      }
      if (routines.find((r) => r.id === args.id)?.kind?.type === 'brief') {
        throw new VaultError(
          'invalid',
          'a brief belongs to the application; switch it on or off in Settings → Briefs instead',
        )
      }
      const at = routines.findIndex((r) => r.id === args.id)
      if (at >= 0) routines.splice(at, 1)
      for (let i = runs.length - 1; i >= 0; i -= 1) {
        if (runs[i]!.routineId === args.id) runs.splice(i, 1)
      }
      return undefined as T
    }

    case 'set_brief': {
      requireUnlocked()
      const kind = args.kind as BriefKind
      let routine = routines.find((r) => r.kind?.type === 'brief' && r.kind.brief === kind)
      if (!routine) {
        routine = mockBriefRoutine(`ro-${nextId++}`, kind)
        routines.push(routine)
      }
      routine.enabled = args.on === true
      routine.updatedAt = new Date().toISOString()
      return { ...routine } as T
    }

    case 'briefs': {
      requireUnlocked()
      const kind = (args.kind ?? null) as BriefKind | null
      const limit = typeof args.limit === 'number' ? args.limit : 14
      return runs
        .filter((r) => r.brief && (kind === null || r.brief.kind === kind))
        .sort((a, b) => b.startedAt.localeCompare(a.startedAt))
        .slice(0, limit) as T
    }

    case 'run_routine': {
      requireUnlocked()
      const routine = routines.find((r) => r.id === args.id)
      if (!routine) throw new VaultError('not_found', 'no such routine')
      // A brief writes a brief: the demo's own day, made now.
      if (routine.kind?.type === 'brief') {
        const made = mockBriefRun(
          `run-${nextId++}`,
          routine.id,
          mockBrief(routine.kind.brief),
          new Date(),
        )
        made.brief!.digest.sections = routine.kind.sections
        made.brief!.parts = made.brief!.parts.filter(
          (p) =>
            !p.section ||
            routine.kind?.type !== 'brief' ||
            routine.kind.sections.includes(p.section),
        )
        runs.unshift(made)
        return made as T
      }
      // The real one queues and lets the scheduler do it. There is no
      // scheduler here, so this finishes at once and says something plausible
      // -- the demo build has no model to ask.
      const run: RoutineRun = {
        id: `run-${nextId++}`,
        routineId: routine.id,
        routineName: routine.name,
        startedAt: new Date().toISOString(),
        finishedAt: new Date().toISOString(),
        outcome: 'done',
        reason: '',
        summary: 'There is no model configured in the demo build, so this is a stand-in.',
        seen: false,
        steps: 0,
      }
      runs.unshift(run)
      return run as T
    }

    case 'list_runs': {
      requireUnlocked()
      const q = (args.query ?? {}) as RunQuery
      let rows = [...runs]
      if (q.routineId) rows = rows.filter((r) => r.routineId === q.routineId)
      if (q.unseen != null) rows = rows.filter((r) => r.seen === !q.unseen)
      if (q.outcomes?.length) rows = rows.filter((r) => q.outcomes!.includes(r.outcome))
      rows.sort((a, b) => b.startedAt.localeCompare(a.startedAt))
      rows = rows.slice(0, q.limit ?? rows.length)
      // `slim`: the runs pane never reads a brief, so the server leaves it out.
      return (args.slim ? rows.map((r) => ({ ...r, brief: null })) : rows) as T
    }

    case 'get_run': {
      requireUnlocked()
      const found = runs.find((r) => r.id === args.id)
      if (!found) throw new VaultError('not_found', 'no such run')
      return found as T
    }

    case 'delete_run': {
      requireUnlocked()
      const at = runs.findIndex((r) => r.id === args.id)
      if (at >= 0) runs.splice(at, 1)
      return undefined as T
    }

    case 'mark_runs_seen': {
      requireUnlocked()
      const ids = (args.ids ?? []) as string[]
      for (const run of runs) {
        if (ids.length === 0 || ids.includes(run.id)) run.seen = true
      }
      return undefined as T
    }

    case 'unseen_runs':
      requireUnlocked()
      return runs.filter((r) => !r.seen).length as T

    // ── Background jobs ──────────────────────────────────────────────────
    //
    // The queue, the script that walks a job through its life, and the
    // events it raises are in `mock-jobs.ts`; these are the doors into it.

    case 'list_jobs':
      requireUnlocked()
      return mockListJobs(args.query ?? {}) as T

    case 'get_job':
      requireUnlocked()
      return mockGetJob(str(args.id)) as T

    case 'unseen_jobs':
      requireUnlocked()
      return mockUnseenJobs() as T

    case 'start_research':
      requireUnlocked()
      return mockStartResearch(
        str(args.question),
        str(args.brief),
        str(args.conversationId) || null,
      ) as T

    case 'cancel_job':
      requireUnlocked()
      return mockCancelJob(str(args.id)) as T

    case 'delete_job':
      requireUnlocked()
      mockDeleteJob(str(args.id))
      return undefined as T

    case 'mark_jobs_seen':
      requireUnlocked()
      mockMarkJobsSeen(strArray(args.ids))
      return undefined as T

    case 'answer_job':
      requireUnlocked()
      await mockAnswerJob(str(args.id))
      return undefined as T

    case 'list_proposals': {
      requireUnlocked()
      const q = (args.query ?? {}) as ProposalQuery
      let rows = [...proposals]
      if (q.kinds?.length) rows = rows.filter((p) => q.kinds!.includes(p.kind))
      if (q.states?.length) rows = rows.filter((p) => q.states!.includes(p.outcome.type))
      if (q.from || q.to) {
        rows = rows.filter(
          (p) =>
            !!p.targetDate &&
            (!q.from || p.targetDate >= q.from) &&
            (!q.to || p.targetDate <= q.to),
        )
      }
      if (q.madeSince) rows = rows.filter((p) => p.madeAt >= q.madeSince!)
      if (q.aboutKind) rows = rows.filter((p) => p.about?.kind === q.aboutKind)
      if (q.aboutId) rows = rows.filter((p) => p.about?.id === q.aboutId)
      if (q.runId) {
        rows = rows.filter((p) => p.madeBy?.type === 'run' && p.madeBy.runId === q.runId)
      }
      if (q.unseen != null) rows = rows.filter((p) => p.seen === !q.unseen)
      rows.sort((a, b) => b.madeAt.localeCompare(a.madeAt))
      return rows.slice(0, q.limit ?? rows.length) as T
    }

    case 'get_proposal': {
      requireUnlocked()
      const found = proposals.find((p) => p.id === args.id)
      if (!found) throw new VaultError('not_found', 'no such proposal')
      return found as T
    }

    case 'accept_proposal': {
      requireUnlocked()
      const found = proposals.find((p) => p.id === args.id)
      if (!found) throw new VaultError('not_found', 'no such proposal')
      if (!proposalPending(found)) throw new VaultError('invalid', 'this has already been answered')
      const edited = (args.edited ?? null) as ProposedRecord | null
      const savedAs = applyProposal(found, edited, args.confirm === true)
      const now = new Date().toISOString()
      found.outcome = { type: 'accepted', at: now, savedAs, edited: edited !== null }
      found.seen = true
      found.updatedAt = now
      return found as T
    }

    case 'decline_proposal': {
      requireUnlocked()
      const found = proposals.find((p) => p.id === args.id)
      if (!found) throw new VaultError('not_found', 'no such proposal')
      if (!proposalPending(found)) throw new VaultError('invalid', 'this has already been answered')
      const now = new Date().toISOString()
      found.outcome = {
        type: 'declined',
        at: now,
        reason: (args.reason ?? null) as DeclineReason | null,
      }
      found.seen = true
      found.updatedAt = now
      if (found.payload.type === 'create' && found.payload.record.kind === 'memory') {
        // A struck-out inference is kept, so a later dream cannot learn it.
        memories.push({ ...found.payload.record.value, origin: 'rejected' })
      }
      return found as T
    }

    case 'mark_proposals_seen': {
      requireUnlocked()
      const ids = (args.ids ?? []) as string[]
      for (const p of proposals) {
        if (proposalPending(p) && (ids.length === 0 || ids.includes(p.id))) p.seen = true
      }
      return undefined as T
    }

    case 'unseen_proposals':
      requireUnlocked()
      return proposals.filter((p) => proposalPending(p) && !p.seen).length as T

    case 'routine_templates':
      requireUnlocked()
      return TEMPLATES as T

    case 'profile':
      requireUnlocked()
      return profile as T

    case 'save_profile': {
      requireUnlocked()
      profile = { ...(args.profile as Profile), updatedAt: new Date().toISOString() }
      return profile as T
    }

    case 'note_tags': {
      requireUnlocked()
      // Counted and ordered the way `note_tags` answers: most used first,
      // ties alphabetical.
      const counts = new Map<string, number>()
      for (const tag of notes.flatMap((n) => n.tags)) counts.set(tag, (counts.get(tag) ?? 0) + 1)
      return [...counts]
        .map(([tag, count]) => ({ tag, count }))
        .sort((a, b) => b.count - a.count || a.tag.localeCompare(b.tag)) as T
    }

    case 'list_entries': {
      requireUnlocked()
      const q = (args.query ?? {}) as EntryQuery
      let rows = entries.map(summarize)
      if (q.journalId) rows = rows.filter((r) => r.journalId === q.journalId)
      if (q.notJournal) rows = rows.filter((r) => r.journalId !== q.notJournal)
      if (q.starred) rows = rows.filter((r) => r.starred)
      // Both bounds are inclusive, as the core's `EntryQuery` documents.
      // Dates are `YYYY-MM-DD`, so a string comparison is a date comparison.
      if (q.from) rows = rows.filter((r) => r.localDate >= q.from!)
      if (q.to) rows = rows.filter((r) => r.localDate <= q.to!)
      if (q.tags?.length) {
        rows = rows.filter((r) =>
          q.tags!.every((t) => r.tags.some((x) => x.toLowerCase() === t.toLowerCase())),
        )
      }
      rows.sort((a, b) => {
        if (q.sort === 'dateAsc') return a.localDate.localeCompare(b.localDate)
        if (q.sort === 'titleAsc') return a.title.localeCompare(b.title)
        if (q.sort === 'updatedDesc') return b.updatedAt.localeCompare(a.updatedAt)
        return b.localDate.localeCompare(a.localDate)
      })
      return rows.slice(q.offset ?? 0, q.limit ? (q.offset ?? 0) + q.limit : undefined) as T
    }

    case 'get_entry': {
      requireUnlocked()
      const e = entries.find((x) => x.id === args.id)
      if (!e) throw new VaultError('not_found', 'entry not found')
      return structuredClone(e) as T
    }

    case 'new_entry': {
      requireUnlocked()
      const now = new Date()
      const blank = {
        id: `e-${nextId++}`,
        journalId: args.journalId as string,
        title: '',
        body: { type: 'doc', content: [{ type: 'paragraph' }] },
        localDate: day(0),
        tz: Intl.DateTimeFormat().resolvedOptions().timeZone,
        createdAt: now.toISOString(),
        updatedAt: now.toISOString(),
        tags: [],
        starred: false,
        attachments: [],
      } satisfies Entry
      // Started from the journal's template for the day, as the real
      // `new_entry` does.
      return mockStartEntry(
        blank,
        journals.find((j) => j.id === blank.journalId),
      ) as T
    }

    case 'save_entry': {
      requireUnlocked()
      const e = args.entry as Entry
      const expect = args.expect as string | null
      const stored = entries.find((x) => x.id === e.id)
      // The same version check the real backend makes, so the mock can drive
      // the conflict banner without a Rust build behind it.
      if (stored ? stored.updatedAt !== expect : expect !== null) {
        throw new VaultError('conflict', 'entry was changed elsewhere since you loaded it')
      }
      const i = entries.findIndex((x) => x.id === e.id)
      if (i >= 0) entries[i] = structuredClone(e)
      else entries.unshift(structuredClone(e))
      return undefined as T
    }

    case 'save_entry_force': {
      requireUnlocked()
      const e = args.entry as Entry
      const i = entries.findIndex((x) => x.id === e.id)
      if (i >= 0) entries[i] = structuredClone(e)
      else entries.unshift(structuredClone(e))
      return undefined as T
    }

    case 'delete_entry': {
      requireUnlocked()
      entries.splice(
        entries.findIndex((e) => e.id === args.id),
        1,
      )
      return undefined as T
    }

    case 'search': {
      requireUnlocked()
      const q = str(args.query).trim().toLowerCase()
      if (!q) return [] as T
      const hits: SearchHit[] = []
      /** The window of text around a match, and where in it the match is. */
      const around = (text: string) => {
        const at = text.toLowerCase().indexOf(q)
        if (at < 0) return null
        const start = Math.max(0, at - 60)
        const snippet = (start > 0 ? '…' : '') + text.slice(start, at + 140)
        // In UTF-8 bytes, the way the vault's search counts (see `pieces`).
        const bytes = (s: string) => new TextEncoder().encode(s).length
        const rel = bytes(snippet.slice(0, at - start + (start > 0 ? 1 : 0)))
        const end = rel + bytes(text.slice(at, at + q.length))
        return { snippet, highlights: [[rel, end]] as [number, number][] }
      }
      // Naming a journal narrows to entries as well, because a note is in no
      // journal. Same rule as the real one.
      const wantEntries = args.kind !== 'note'
      const wantNotes = args.kind !== 'entry' && !args.journalId
      if (wantEntries) {
        for (const e of entries) {
          if (args.journalId && e.journalId !== args.journalId) continue
          const hit = around(`${e.title}\n${plainText(e.body)}\n${e.tags.join(' ')}`)
          if (!hit) continue
          hits.push({
            type: 'entry',
            id: e.id,
            journalId: e.journalId,
            title: e.title,
            localDate: e.localDate,
            score: 1,
            ...hit,
          })
        }
      }
      if (wantNotes) {
        for (const n of notes) {
          const hit = around(`${n.title}\n${plainText(n.body)}\n${n.tags.join(' ')}`)
          if (!hit) continue
          hits.push({ type: 'note', id: n.id, title: noteTitle(n), score: 1, ...hit })
        }
      }
      return hits.slice(0, Number(args.limit ?? 10)) as T
    }

    // The shell reading a screenshot off the system clipboard, for the paste
    // WebKitGTK gives the page no file for. A browser hands the picture over
    // as a file, so there is nothing for it to read here.
    case 'clipboard_image':
      return null as T

    case 'put_blob': {
      requireUnlocked()
      // Kept, by an address of its own, so a picture put in the composer can
      // be drawn back -- in the thread, and as its thumbnail before it is sent.
      const id = (++uploadCount).toString(16).padStart(64, 'e')
      if (bytes)
        UPLOADS.set(id, { url: URL.createObjectURL(new Blob([bytes.slice()])), size: bytes.length })
      return id as T
    }

    case 'prepare_picture': {
      // The real one shrinks, turns and re-encodes; the mock keeps the bytes
      // and reads the picture's size back, which is all the composer shows.
      requireUnlocked()
      const blob = str(args.blob)
      const upload = UPLOADS.get(blob)
      const name = str(args.filename).split(/[\\/]/).pop()?.trim() || 'picture.jpg'
      const size = upload ? await pictureSize(upload.url) : null
      if (upload && !size) {
        throw new VaultError(
          'not_an_image',
          'That picture could not be read. JPEG, PNG, WebP, GIF and BMP pictures can be sent to the assistant.',
        )
      }
      return {
        blob,
        kind: 'image',
        mime: 'image/jpeg',
        filename: name,
        byteLen: upload?.size ?? 0,
        width: size?.width,
        height: size?.height,
        caption: '',
      } as T
    }

    // There is no window to close in the mock, but the command must exist
    // so the close handshake does not throw if something calls it.
    case 'ready_to_close':
      return undefined as T

    case 'list_tags':
      requireUnlocked()
      return [...new Set(entries.flatMap((e) => e.tags))].sort() as T

    // ── The task domain ──────────────────────────────────────────────

    case 'list_projects':
      requireUnlocked()
      return [...projects].sort((a, b) => a.sortOrder - b.sortOrder) as T

    case 'new_project': {
      requireUnlocked()
      const now = new Date().toISOString()
      return {
        id: `p-${nextId++}`,
        name: args.name as string,
        notes: '',
        color: DEFAULT_COLORS[projects.length % DEFAULT_COLORS.length]!,
        icon: '\u{1f5c2}\u{fe0f}',
        status: 'active',
        priority: 'none',
        tags: [],
        sortOrder: projects.length,
        createdAt: now,
        updatedAt: now,
      } satisfies Project as T
    }

    case 'save_project': {
      requireUnlocked()
      const p = args.project as Project
      const i = projects.findIndex((x) => x.id === p.id)
      if (i >= 0) projects[i] = structuredClone(p)
      else projects.push(structuredClone(p))
      return undefined as T
    }

    case 'delete_project': {
      requireUnlocked()
      const id = args.id as string
      const doomed = subtreeOf(tasks.filter((t) => t.projectId === id).map((t) => t.id))
      dropTasks(doomed)
      for (let i = blocks.length - 1; i >= 0; i--) {
        const subject = blocks[i]!.subject
        if (subject.type === 'project' && subject.id === id) blocks.splice(i, 1)
      }
      projects.splice(
        projects.findIndex((p) => p.id === id),
        1,
      )
      return undefined as T
    }

    case 'list_tasks': {
      requireUnlocked()
      return applyTaskQuery(args.query ?? {}) as T
    }

    case 'get_task': {
      requireUnlocked()
      const t = tasks.find((x) => x.id === args.id)
      if (!t) throw new VaultError('not_found', 'task not found')
      return structuredClone(t) as T
    }

    case 'new_task': {
      requireUnlocked()
      const now = new Date().toISOString()
      return {
        id: `t-${nextId++}`,
        projectId: (args.projectId as string | null) ?? null,
        parentId: (args.parentId as string | null) ?? null,
        title: '',
        notes: '',
        status: (args.status as TaskStatus | null) ?? 'todo',
        priority: 'none',
        tags: [],
        sortOrder: 0,
        createdAt: now,
        updatedAt: now,
      } satisfies Task as T
    }

    case 'save_task':
      requireUnlocked()
      putTask(args.task as Task)
      return undefined as T

    case 'save_tasks':
      requireUnlocked()
      for (const t of args.tasks as Task[]) putTask(t)
      return undefined as T

    case 'delete_task':
      requireUnlocked()
      dropTasks(subtreeOf([args.id as string]))
      return undefined as T

    case 'list_blocks': {
      requireUnlocked()
      const q = (args.query ?? {}) as BlockQuery
      return blocks
        .filter((b) => {
          if (q.from && b.localDate < q.from) return false
          if (q.to && b.localDate > q.to) return false
          if (q.kind && b.kind !== q.kind) return false
          if (q.taskId && !(b.subject.type === 'task' && b.subject.id === q.taskId)) return false
          if (q.projectId && !(b.subject.type === 'project' && b.subject.id === q.projectId)) {
            return false
          }
          return true
        })
        .sort((a, b) => a.start.localeCompare(b.start))
        .map((b) => structuredClone(b)) as T
    }

    case 'new_block': {
      requireUnlocked()
      const start = new Date(args.start as string)
      const minutes = args.minutes as number
      const now = new Date().toISOString()
      const p = (n: number) => String(n).padStart(2, '0')
      return {
        id: `b-${nextId++}`,
        subject: args.subject as BlockSubject,
        title: '',
        start: start.toISOString(),
        end: new Date(start.getTime() + minutes * 60_000).toISOString(),
        localDate: `${start.getFullYear()}-${p(start.getMonth() + 1)}-${p(start.getDate())}`,
        tz: Intl.DateTimeFormat().resolvedOptions().timeZone,
        allDay: false,
        kind: (args.kind as BlockKind | null) ?? 'planned',
        notes: '',
        tags: [],
        createdAt: now,
        updatedAt: now,
      } satisfies TimeBlock as T
    }

    case 'save_block': {
      requireUnlocked()
      // The vault decides plan or time spent by the clock; this mirrors the
      // rule without `Vault::settle_blocks`' overlap exception.
      const b = settled(args.block as TimeBlock)
      const i = blocks.findIndex((x) => x.id === b.id)
      if (i >= 0) blocks[i] = b
      else blocks.push(b)
      return undefined as T
    }

    case 'delete_block':
      requireUnlocked()
      blocks.splice(
        blocks.findIndex((b) => b.id === args.id),
        1,
      )
      return undefined as T

    // Mirrors `Vault::save_block_series`: the block becomes the head of a
    // series, every later block of the series it was already in is
    // replaced, and the copies are written out -- twelve weeks of them here,
    // where the real one writes two years.
    case 'save_block_series': {
      requireUnlocked()
      const block = structuredClone(args.block as TimeBlock)
      const rule = (args.recurrence as Recurrence | null | undefined) ?? null
      const stored = blocks.find((b) => b.id === block.id)
      const old = stored?.series ?? block.series ?? null
      const from = stored && stored.start < block.start ? stored.start : block.start
      if (old) {
        for (let i = blocks.length - 1; i >= 0; i--) {
          const b = blocks[i]!
          if (b.id !== block.id && b.series?.id === old.id && b.start >= from) blocks.splice(i, 1)
        }
      }
      const now = new Date().toISOString()
      const head: TimeBlock = {
        ...block,
        updatedAt: now,
        series: rule ? { id: block.id, rule: structuredClone(rule) } : null,
      }
      const written: TimeBlock[] = [settled(head)]
      if (rule) {
        const first = new Date(head.start)
        const length = Date.parse(head.end) - first.getTime()
        const through = addDays(head.localDate, MOCK_SERIES_DAYS)
        for (const d of expandDays(rule, head.localDate, through, 200).slice(1)) {
          const [y = 1970, m = 1, dd = 1] = d.split('-').map(Number)
          const start = new Date(first)
          start.setFullYear(y, m - 1, dd)
          written.push({
            ...structuredClone(head),
            id: `b-${nextId++}`,
            start: start.toISOString(),
            end: new Date(start.getTime() + length).toISOString(),
            localDate: d,
            kind: blockKindFor(start.toISOString(), length / 60_000),
            createdAt: now,
            updatedAt: now,
          })
        }
      }
      const at = blocks.findIndex((b) => b.id === head.id)
      if (at >= 0) blocks[at] = written[0]!
      else blocks.push(written[0]!)
      blocks.push(...written.slice(1))
      return structuredClone(written) as T
    }

    // Mirrors `Vault::delete_block_series`: from this block on, or all of
    // it -- and a block that does not repeat is refused, not deleted alone.
    case 'delete_block_series': {
      requireUnlocked()
      const block = blocks.find((b) => b.id === args.id)
      if (!block) throw new VaultError('not_found', `block ${str(args.id)} not found`)
      const series = block.series
      if (!series) throw new VaultError('invalid', 'that block does not repeat')
      const all = args.scope === 'all'
      const doomed = blocks
        .filter(
          (b) => b.series?.id === series.id && (all || b.start >= block.start || b.id === block.id),
        )
        .map((b) => b.id)
      for (let i = blocks.length - 1; i >= 0; i--) {
        if (doomed.includes(blocks[i]!.id)) blocks.splice(i, 1)
      }
      return doomed as T
    }

    case 'task_tags': {
      requireUnlocked()
      const counts = new Map<string, number>()
      for (const tags of [
        ...projects.map((p) => p.tags),
        ...tasks.map((t) => t.tags),
        ...blocks.map((b) => b.tags),
      ]) {
        for (const tag of tags) counts.set(tag, (counts.get(tag) ?? 0) + 1)
      }
      return [...counts]
        .map(([tag, count]) => ({ tag, count }))
        .sort((a, b) => b.count - a.count || a.tag.localeCompare(b.tag)) as T
    }

    case 'task_stats': {
      requireUnlocked()
      const minutes = (kind: BlockKind) =>
        blocks
          .filter((b) => b.kind === kind)
          .reduce(
            (sum, b) =>
              sum + Math.max(0, Math.round((Date.parse(b.end) - Date.parse(b.start)) / 60_000)),
            0,
          )
      return {
        projects: projects.length,
        activeProjects: projects.filter((p) => p.status === 'active' || p.status === 'paused')
          .length,
        tasks: tasks.length,
        openTasks: tasks.filter((t) => isOpen(t.status)).length,
        doneTasks: tasks.filter((t) => t.status === 'done').length,
        blocks: blocks.length,
        loggedMinutes: minutes('actual'),
        plannedMinutes: minutes('planned'),
        dueToday: tasks.filter((t) => isOpen(t.status) && t.dueDate && t.dueDate <= day(0)).length,
        overdue: tasks.filter((t) => isOpen(t.status) && t.dueDate && t.dueDate < day(0)).length,
        openByProject: [...openPerProject()].map(([projectId, open]) => ({
          projectId,
          open,
        })),
      } satisfies TaskStats as T
    }

    // ── The calendar domain ──────────────────────────────────────────

    case 'list_calendars':
      requireUnlocked()
      return calendars.map(calendarInfo) as T

    case 'save_calendar': {
      requireUnlocked()
      const c = args.calendar as Calendar
      const i = calendars.findIndex((x) => x.id === c.id)
      // The default and the read-only flag are the backend's to keep:
      // `set_default_calendar` and discovery move them, a save does not.
      const kept = calendars[i]
      const withCount = calendarInfo({
        ...c,
        isDefault: kept?.isDefault ?? false,
        thisComputerOff: kept?.thisComputerOff ?? false,
        readOnly: kept?.readOnly ?? false,
      })
      if (i >= 0) calendars[i] = withCount
      else calendars.push(withCount)
      return undefined as T
    }

    case 'set_default_calendar': {
      requireUnlocked()
      const id = (args.id as string | null | undefined) ?? null
      if (id !== null) {
        const chosen = calendars.find((c) => c.id === id)
        if (!chosen) throw new VaultError('not_found', `calendar ${id} not found`)
        if (mockCalendarAccess(chosen) !== 'writable') {
          throw new VaultError(
            'invalid',
            'new events can only go to a calendar this account can write to',
          )
        }
      }
      const off = calendars.some((c) => c.isDefault && c.thisComputerOff)
      if (off && id === null) {
        throw new VaultError(
          'invalid',
          'this computer is switched off as a calendar, so new events cannot go to it; switch it back on first',
        )
      }
      for (const c of calendars) {
        c.isDefault = c.id === id
        c.thisComputerOff = off && c.id === id
      }
      return undefined as T
    }

    case 'set_this_computer': {
      requireUnlocked()
      const on = !!args.on
      const target = calendars.find((c) => c.isDefault && mockCalendarAccess(c) === 'writable')
      if (!on && !target) {
        throw new VaultError(
          'invalid',
          "this computer can only be switched off as a calendar while new events go to one of an account's calendars: choose that first",
        )
      }
      for (const c of calendars) c.thisComputerOff = !on && c.id === target?.id
      return undefined as T
    }

    case 'create_event': {
      requireUnlocked()
      const { calendar, address } = writableTarget(str(args.calendarId))
      const draft = structuredClone(args.draft as EventDraft)
      checkMockDraft(draft)
      const written = writeMockSeries(`mock-series-${++mockSeriesCounter}`, {
        calendarId: calendar.id,
        draft,
        organizer: address,
        own: true,
      })
      return (written[0] ? structuredClone(written[0]) : null) as T
    }

    case 'load_event': {
      requireUnlocked()
      const event = events.find((e) => e.id === args.id)
      if (!event) throw new VaultError('not_found', `event ${str(args.id)} not found`)
      const { address } = writableTarget(event.calendarId)
      const key = seriesOfEvent.get(event.id)
      const series = key ? mockSeries.get(key) : undefined
      const base = occurrenceEdits.get(event.id) ?? series?.draft ?? draftOfEvent(event)
      const rule = series?.draft.recurrence ?? null
      return {
        eventId: event.id,
        calendarId: event.calendarId,
        draft: { ...structuredClone(base), start: event.start, end: event.end, recurrence: rule },
        recurring: !!rule,
        customRecurrence: false,
        own: series ? series.own : !event.organizer || event.organizer === address,
        organizer: series?.organizer ?? event.organizer,
      } satisfies EditableEvent as T
    }

    case 'update_event': {
      requireUnlocked()
      const event = events.find((e) => e.id === args.id)
      if (!event) throw new VaultError('not_found', `event ${str(args.id)} not found`)
      const { address } = writableTarget(event.calendarId)
      const draft = structuredClone(args.draft as EventDraft)
      checkMockDraft(draft)
      const scope = (args.scope as EventScope | undefined) ?? 'occurrence'
      const key = seriesOfEvent.get(event.id)
      const series = key ? mockSeries.get(key) : undefined
      if (!key || !series) {
        // One the mock was seeded with rather than wrote: adopted as a
        // series of its own, so the next load reads back what this said.
        events.splice(events.indexOf(event), 1)
        writeMockSeries(`mock-series-${++mockSeriesCounter}`, {
          calendarId: event.calendarId,
          draft,
          organizer: event.organizer || address,
          own: true,
        })
        return undefined as T
      }
      if (scope === 'series' || !series.draft.recurrence) {
        // The whole series, moved the way this occurrence was: as many days
        // on, at its new clock time and length -- `draft_for_series` in the
        // service, so a weekly Tuesday dragged to Thursday starts a Thursday.
        const length = Date.parse(draft.end) - Date.parse(draft.start)
        const start = new Date(series.draft.recurrence ? series.draft.start : draft.start)
        if (series.draft.recurrence) {
          const moved = new Date(draft.start)
          const was = new Date(event.start)
          const days = Math.round(
            (Date.UTC(moved.getFullYear(), moved.getMonth(), moved.getDate()) -
              Date.UTC(was.getFullYear(), was.getMonth(), was.getDate())) /
              86_400_000,
          )
          start.setDate(start.getDate() + days)
          start.setHours(moved.getHours(), moved.getMinutes(), 0, 0)
        }
        writeMockSeries(key, {
          ...series,
          draft: {
            ...draft,
            start: start.toISOString(),
            end: new Date(start.getTime() + length).toISOString(),
          },
        })
      } else {
        Object.assign(event, eventFields(draft, new Date(draft.start), new Date(draft.end)))
        occurrenceEdits.set(event.id, draft)
      }
      return undefined as T
    }

    case 'delete_event': {
      requireUnlocked()
      const event = events.find((e) => e.id === args.id)
      if (!event) throw new VaultError('not_found', `event ${str(args.id)} not found`)
      writableTarget(event.calendarId)
      const key = seriesOfEvent.get(event.id)
      if (key && args.scope === 'series') {
        dropMockSeries(key)
      } else {
        events.splice(events.indexOf(event), 1)
        seriesOfEvent.delete(event.id)
        occurrenceEdits.delete(event.id)
      }
      return undefined as T
    }

    case 'delete_calendar': {
      requireUnlocked()
      const id = args.id as string
      const i = calendars.findIndex((c) => c.id === id)
      if (i >= 0) calendars.splice(i, 1)
      for (const [key, series] of mockSeries) {
        if (series.calendarId === id) dropMockSeries(key)
      }
      for (let j = events.length - 1; j >= 0; j--) {
        if (events[j]!.calendarId === id) events.splice(j, 1)
      }
      return undefined as T
    }

    case 'list_events': {
      requireUnlocked()
      const q = (args.query ?? {}) as EventQuery
      const visible = new Set(calendars.filter((c) => c.visible).map((c) => c.id))
      return events
        .filter((e) => {
          // The same overlap test the SQL does: any day the event covers.
          if (q.from && e.endDate < q.from) return false
          if (q.to && e.localDate > q.to) return false
          if (q.calendarId && e.calendarId !== q.calendarId) return false
          if (q.visibleOnly && !visible.has(e.calendarId)) return false
          if (q.text?.trim()) {
            const hay = `${e.title}\n${e.description}\n${e.location}`.toLowerCase()
            if (!hay.includes(q.text.trim().toLowerCase())) return false
          }
          return true
        })
        .sort((a, b) => Number(b.allDay) - Number(a.allDay) || a.start.localeCompare(b.start))
        .slice(0, q.limit ?? undefined) as T
    }

    case 'meeting_activity':
      requireUnlocked()
      return mockMeetingActivity(str(args.from), str(args.to)) as T

    case 'mail_activity':
      requireUnlocked()
      return mockMailActivity(str(args.from), str(args.to)) as T

    case 'get_event': {
      requireUnlocked()
      const e = events.find((x) => x.id === args.id)
      if (!e) throw new VaultError('not_found', `event ${str(args.id)} not found`)
      return e as T
    }

    case 'subscribe_calendar':
    case 'import_calendar': {
      requireUnlocked()
      // No network here, obviously. What the mock does provide is the two
      // shapes the interface has to handle -- a subscription that works and
      // one that does not -- so both paths through the sheet are reachable
      // without a server to point at.
      const address = str(args.url) || str(args.label)
      if (/fail|nope|localhost/i.test(address)) {
        throw new VaultError(
          'network',
          'there is no calendar at that address any more. It may have been revoked.',
        )
      }
      const added: CalendarInfo = {
        id: `c-${Math.random().toString(36).slice(2, 8)}`,
        name: str(args.name).trim() || 'Subscribed calendar',
        color: str(args.color, '#4338ca'),
        origin:
          cmd === 'import_calendar'
            ? { type: 'file', label: str(args.label, 'calendar.ics') }
            : { type: 'url', url: address },
        provider: /google/i.test(address)
          ? 'google'
          : /outlook|office/i.test(address)
            ? 'outlook'
            : /icloud/i.test(address)
              ? 'apple'
              : 'other',
        visible: true,
        refreshMinutes: cmd === 'import_calendar' ? 0 : 60,
        lastSyncedAt: new Date().toISOString(),
        isDefault: false,
        readOnly: false,
        createdAt: new Date().toISOString(),
        updatedAt: new Date().toISOString(),
        events: 0,
        access: 'readOnly',
      }
      calendars.push(added)
      return added as T
    }

    case 'sync_calendar':
    case 'sync_due_calendars': {
      requireUnlocked()
      // One calendar by id when one was named -- an account's as well as a
      // feed's -- or every feed on the timer.
      const named = cmd === 'sync_calendar' ? str(args.id) : ''
      const reports: SyncReport[] = calendars
        .filter((c) => (named ? c.id === named : c.origin.type === 'url') && !c.lastError)
        .map((c) => ({
          calendarId: c.id,
          events: events.filter((e) => e.calendarId === c.id).length,
          skipped: 0,
        }))
      return (cmd === 'sync_calendar' ? (reports[0] ?? { events: 0, skipped: 0 }) : reports) as T
    }

    case 'new_tracker': {
      requireUnlocked()
      const now = new Date().toISOString()
      return {
        id: `t-${nextId++}`,
        name: str(args.name),
        kind: args.kind as TrackerKind,
        icon: 'dot',
        color: '#e11d48',
        unit: '',
        defaultValue: 1,
        targets: [],
        scaleMax: 10,
        onCalendar: false,
        archived: false,
        sortOrder: 0,
        createdAt: now,
        updatedAt: now,
      } satisfies Tracker as T
    }

    case 'list_readings': {
      requireUnlocked()
      const q = (args.query ?? {}) as ReadingQuery
      const derived = derivedDays(q).map(derivedReading)
      const all = [...matchReadings(q, false), ...derived].sort(
        (a, b) =>
          a.localDate.localeCompare(b.localDate) ||
          (a.at ?? '').localeCompare(b.at ?? '') ||
          a.id.localeCompare(b.id),
      )
      return all.slice(0, q.limit ?? undefined).map((r) => structuredClone(r)) as T
    }

    case 'tracker_days': {
      requireUnlocked()
      return trackerDaysOf(args.query ?? {}) as T
    }

    case 'karma': {
      requireUnlocked()
      return mockKarma(str(args.from), str(args.to)) as T
    }

    case 'glance':
      requireUnlocked()
      return mockGlance(
        (args.stats as GlanceStat[] | undefined) ?? [],
        (args.weekStart as string | null | undefined) ?? null,
      ) as T

    case 'suggest_goal_area':
      requireUnlocked()
      return mockSuggestGoalArea(str(args.title)) as T

    case 'answer_filing':
      requireUnlocked()
      mockAnswerFiling(args.record as FilingRef, args.accept === true)
      return undefined as T

    case 'log_reading': {
      requireUnlocked()
      const date = str(args.date)
      const today = day(0)
      const at = (args.at as string | null) ?? (date === today ? new Date().toISOString() : null)
      const tracker = trackers.find((t) => t.id === args.trackerId)
      refuseDerived(tracker)
      const raw = Number(args.value)
      const value = clampReading(tracker, raw)
      const now = new Date().toISOString()
      const reading: Reading = {
        id: `r-${nextId++}`,
        // Both optional: a reading logged from the Overview or the tray was
        // ticked on no page at all.
        journalId: (args.journalId as string | null) ?? null,
        trackerId: str(args.trackerId),
        entryId: (args.entryId as string | null) ?? null,
        localDate: at ? localDayOf(at) : date,
        at,
        tz: Intl.DateTimeFormat().resolvedOptions().timeZone,
        value,
        note: '',
        createdAt: now,
        updatedAt: now,
      }
      readings.push(reading)
      return structuredClone(reading) as T
    }

    case 'save_reading': {
      requireUnlocked()
      const r = structuredClone(args.reading as Reading)
      const tracker = trackers.find((t) => t.id === r.trackerId)
      refuseDerived(tracker)
      r.value = clampReading(tracker, r.value)
      r.updatedAt = new Date().toISOString()
      const i = readings.findIndex((x) => x.id === r.id)
      if (i >= 0) readings[i] = r
      else readings.push(r)
      return undefined as T
    }

    case 'delete_reading': {
      requireUnlocked()
      const i = readings.findIndex((r) => r.id === args.id)
      if (i >= 0) readings.splice(i, 1)
      return undefined as T
    }

    case 'list_trackers':
      requireUnlocked()
      return structuredClone(trackers) as T

    case 'save_tracker': {
      requireUnlocked()
      const t = structuredClone(args.tracker as Tracker)
      // `Tracker::normalize`, the parts a derived tracker depends on.
      if (t.source && t.source.type !== 'manual') {
        t.kind = 'amount'
        t.onCalendar = false
        // Screen time is counted in minutes too.
        t.unit = t.source.type === 'time' || t.source.type === 'screenTime' ? 'min' : ''
      }
      t.targets = (t.targets ?? []).filter((x) => x.min != null || x.max != null)
      const at = trackers.findIndex((x) => x.id === t.id)
      if (at >= 0) trackers[at] = t
      else trackers.push(t)
      return undefined as T
    }

    case 'merge_trackers': {
      requireUnlocked()
      const from = str(args.from)
      const into = str(args.into)
      let moved = 0
      for (const r of readings) {
        if (r.trackerId === from) {
          r.trackerId = into
          moved++
        }
      }
      const at = trackers.findIndex((t) => t.id === from)
      if (at >= 0) trackers.splice(at, 1)
      // Every journal drawing the old chip draws the new one; left alone,
      // the strip would silently stop showing anything.
      for (const j of journals) {
        if (!j.shownTrackers.includes(from)) continue
        j.shownTrackers = j.shownTrackers.filter((id) => id !== from)
        if (!j.shownTrackers.includes(into)) j.shownTrackers.push(into)
      }
      return moved as T
    }

    case 'delete_tracker': {
      requireUnlocked()
      const id = str(args.id)
      const at = trackers.findIndex((t) => t.id === id)
      if (at >= 0) trackers.splice(at, 1)
      let gone = 0
      for (let i = readings.length - 1; i >= 0; i--) {
        if (readings[i]!.trackerId === id) {
          readings.splice(i, 1)
          gone++
        }
      }
      return gone as T
    }

    case 'calendar_providers':
      requireUnlocked()
      return [
        {
          id: 'google',
          label: 'Google Calendar',
          hint: 'Settings \u2192 your calendar \u2192 Integrate calendar \u2192 Secret address in iCal format.',
        },
        {
          id: 'outlook',
          label: 'Outlook',
          hint: 'Settings \u2192 Calendar \u2192 Shared calendars \u2192 Publish a calendar, then copy the ICS link.',
        },
        {
          id: 'apple',
          label: 'Apple Calendar',
          hint: 'iCloud.com \u2192 Calendar \u2192 the share icon beside a calendar \u2192 Public Calendar, then copy the link.',
        },
        {
          id: 'other',
          label: 'Another calendar',
          hint: 'Any address publishing an iCalendar (.ics) feed \u2014 a team calendar, a fixture list, your country\u2019s public holidays.',
        },
      ] satisfies ProviderInfo[] as T

    case 'list_account_calendars': {
      requireUnlocked()
      const accountId = str(args.account)
      // An account with calendar switched off, or one the mock never seeded,
      // offers nothing to discover -- the same honest answer
      // `accountcal::discover` gives for an account whose calendar is off.
      return (remoteCalendarsOf[accountId] ?? []) as T
    }

    case 'subscribe_account_calendar': {
      requireUnlocked()
      const accountId = str(args.account)
      const remoteId = str(args.remoteId)
      const remote = (remoteCalendarsOf[accountId] ?? []).find((r) => r.remoteId === remoteId)
      if (!remote) throw new VaultError('not_found', 'that calendar is no longer offered')
      const added: CalendarInfo = {
        id: `c-${Math.random().toString(36).slice(2, 8)}`,
        name: remote.name,
        color: remote.color ?? DEFAULT_COLORS[calendars.length % DEFAULT_COLORS.length]!,
        origin: {
          type: 'account',
          accountId,
          remoteId: remote.remoteId,
          remoteName: remote.name,
          source: remote.source,
        },
        provider:
          remote.source === 'google' ? 'google' : remote.source === 'graph' ? 'outlook' : 'other',
        visible: true,
        refreshMinutes: 60,
        lastSyncedAt: new Date().toISOString(),
        isDefault: false,
        // What discovery said: a calendar shared without edit rights stays
        // read-only however the account is signed in.
        readOnly: !remote.writable,
        createdAt: new Date().toISOString(),
        updatedAt: new Date().toISOString(),
        events: 0,
        access: 'readOnly',
      }
      added.access = mockCalendarAccess(added)
      calendars.push(added)
      remote.subscribed = true
      remote.calendarId = added.id
      return added as T
    }

    // ── The library domain ───────────────────────────────────────────

    case 'list_kinds':
      requireUnlocked()
      return kindCounts() as T

    case 'new_kind': {
      requireUnlocked()
      const name = str(args.name, 'Shelf')
      const singular = str(args.singular) || name
      const now = new Date().toISOString()
      return {
        id: `k-${Math.random().toString(36).slice(2, 8)}`,
        slug:
          singular
            .toLowerCase()
            .replace(/[^a-z0-9]/g, '')
            .slice(0, 24) || 'custom',
        name,
        singular,
        icon: '\u{1f516}',
        color: DEFAULT_COLORS[kinds.length % DEFAULT_COLORS.length]!,
        verbs: verbs('To try', 'Underway', 'Done', 'finished'),
        fields: [],
        source: '',
        progressUnit: '',
        sortOrder: kinds.length,
        builtin: false,
        visible: true,
        revision: 0,
        createdAt: now,
        updatedAt: now,
      } satisfies Kind as T
    }

    case 'save_kind': {
      requireUnlocked()
      const kind = args.kind as Kind
      const at = kinds.findIndex((k) => k.id === kind.id)
      const withCounts: KindInfo = { ...kind, items: 0, open: 0 }
      if (at >= 0) kinds[at] = { ...kinds[at]!, ...kind }
      else kinds.push(withCounts)
      return undefined as T
    }

    case 'delete_kind': {
      requireUnlocked()
      const id = str(args.id)
      // The cascade the real backend makes: the shelf, its items, their log.
      const doomed = new Set(items.filter((i) => i.kindId === id).map((i) => i.id))
      for (let i = logs.length - 1; i >= 0; i--) if (doomed.has(logs[i]!.itemId)) logs.splice(i, 1)
      for (let i = items.length - 1; i >= 0; i--) if (doomed.has(items[i]!.id)) items.splice(i, 1)
      const at = kinds.findIndex((k) => k.id === id)
      if (at >= 0) kinds.splice(at, 1)
      return undefined as T
    }

    case 'list_items': {
      requireUnlocked()
      const q = (args.query ?? {}) as ItemQuery
      return applyItemQuery(q) as T
    }

    case 'get_item': {
      requireUnlocked()
      const item = items.find((i) => i.id === args.id)
      if (!item) throw new VaultError('not_found', 'no such item')
      return item as T
    }

    case 'add_item': {
      requireUnlocked()
      const title = str(args.title).trim()
      if (!title) throw new VaultError('invalid', 'give it a name and it will be added')
      const item = seedItem({
        kindId: str(args.kindId),
        title,
        createdAt: new Date().toISOString(),
        updatedAt: new Date().toISOString(),
      })
      // The lookup is best-effort in the real backend too: the item lands
      // either way, and `lookedUp` says whether anything was found.
      const hit = args.lookup ? fakeResults(title, 1)[0] : undefined
      if (hit) {
        item.creator = hit.creator
        item.year = hit.year ?? null
        item.summary = hit.summary
        item.source = hit.source
        item.external = hit.rating
          ? [{ source: 'Open Library', score: hit.rating, count: hit.ratingCount, url: hit.url }]
          : []
        item.links = [{ label: 'Open Library', url: hit.url }]
      }
      items.unshift(item)
      return { item, lookedUp: Boolean(hit) } satisfies AddedItem as T
    }

    // An item made from a document in the files catalog, filled from what the
    // file says about itself: an EPUB goes on Books and anything else on
    // Articles, unless a shelf is named. One already made from the file is
    // answered as it is, as the service does.
    case 'create_item_from_file': {
      requireUnlocked()
      const file = str(args.file)
      const fields = mockDocumentFields(file)
      const have = items.find((i) => i.files.includes(file))
      if (have) return have as T
      const shelf =
        kinds.find((k) => k.id === str(args.kindId)) ??
        (fields.format === 'epub' ? kinds.find((k) => k.slug === 'book') : undefined) ??
        articleShelf()
      const now = new Date().toISOString()
      const item = seedItem({
        kindId: shelf.id,
        title: fields.title,
        creator: fields.creator,
        year: fields.year,
        summary: fields.summary,
        files: [file],
        source: 'file',
        createdAt: now,
        updatedAt: now,
      })
      items.unshift(item)
      return item as T
    }

    case 'save_item': {
      requireUnlocked()
      const item = args.item as Item
      const at = items.findIndex((i) => i.id === item.id)
      if (at >= 0) items[at] = item
      else items.unshift(item)
      return undefined as T
    }

    case 'save_items': {
      requireUnlocked()
      for (const item of args.items as Item[]) {
        const at = items.findIndex((i) => i.id === item.id)
        if (at >= 0) items[at] = item
        else items.unshift(item)
      }
      return undefined as T
    }

    case 'delete_item': {
      requireUnlocked()
      const id = str(args.id)
      for (let i = logs.length - 1; i >= 0; i--) if (logs[i]!.itemId === id) logs.splice(i, 1)
      const at = items.findIndex((i) => i.id === id)
      if (at >= 0) items.splice(at, 1)
      return undefined as T
    }

    case 'set_item_status': {
      requireUnlocked()
      const item = items.find((i) => i.id === args.id)
      if (!item) throw new VaultError('not_found', 'no such item')
      const status = args.status as ItemStatus
      const today = day(0)
      item.status = status
      // The same date bookkeeping `Item::set_status` does: fill a blank,
      // never overwrite what somebody set.
      if (status === 'active' && !item.startedOn) item.startedOn = today
      if (status === 'done') {
        item.startedOn ??= today
        item.finishedOn ??= today
      }
      if (status === 'wishlist') {
        item.startedOn = null
        item.finishedOn = null
      }
      item.updatedAt = new Date().toISOString()
      const event: LogEvent | null =
        status === 'active'
          ? 'started'
          : status === 'done'
            ? 'finished'
            : status === 'paused' || status === 'abandoned'
              ? 'stopped'
              : null
      if (args.log && event) logs.push(newLogEntry(item.id, event))
      return item as T
    }

    case 'set_item_progress': {
      requireUnlocked()
      const item = items.find((i) => i.id === args.id)
      if (!item) throw new VaultError('not_found', 'no such item')
      const position = Number(args.position) || 0
      const kind = kinds.find((k) => k.id === item.kindId)
      const total = (args.total as number | null) ?? item.progress?.total ?? null
      item.progress = { position, total, unit: item.progress?.unit || kind?.progressUnit || 'step' }
      if (item.status === 'wishlist') {
        item.status = 'active'
        item.startedOn ??= day(0)
      }
      item.updatedAt = new Date().toISOString()
      if (args.log) {
        const entry = newLogEntry(item.id, 'progress')
        entry.position = position
        logs.push(entry)
      }
      return item as T
    }

    case 'list_logs': {
      requireUnlocked()
      const q = (args.query ?? {}) as LogQuery
      const rows = logs
        .filter((l) => {
          if (q.itemId && l.itemId !== q.itemId) return false
          if (q.from && l.date < q.from) return false
          if (q.to && l.date > q.to) return false
          return !q.events?.length || q.events.includes(l.event)
        })
        .sort((a, b) => b.date.localeCompare(a.date) || b.createdAt.localeCompare(a.createdAt))
      return (q.limit == null ? rows : rows.slice(0, q.limit)) as T
    }

    case 'new_log':
      requireUnlocked()
      return newLogEntry(str(args.itemId), args.event as LogEvent) as T

    case 'save_log': {
      requireUnlocked()
      const entry = args.log as LogEntry
      const at = logs.findIndex((l) => l.id === entry.id)
      if (at >= 0) logs[at] = entry
      else logs.push(entry)
      return undefined as T
    }

    case 'delete_log': {
      requireUnlocked()
      const at = logs.findIndex((l) => l.id === args.id)
      if (at >= 0) logs.splice(at, 1)
      return undefined as T
    }

    case 'library_stats':
      requireUnlocked()
      return libraryStats() as T

    case 'keep_in_touch_status':
      requireUnlocked()
      return structuredClone(keepInTouch) as T

    case 'save_keep_in_touch_settings':
      requireUnlocked()
      keepInTouch.settings = structuredClone(args.settings as KeepInTouchSettings)
      return undefined as T

    case 'list_people_due':
      requireUnlocked()
      return peopleDue() as T

    case 'run_keep_in_touch': {
      requireUnlocked()
      if (!keepInTouch.settings.enabled) {
        throw new VaultError('unsupported', 'keeping in touch is switched off')
      }
      const report: PassReport = { entriesRead: 1, logged: 0, asked: 0, suggested: 0, occasions: 0 }
      keepInTouch.lastRun = day(0)
      keepInTouch.lastReport = report
      return report as T
    }

    // ── Areas and goals ──────────────────────────────────────────────

    case 'list_areas': {
      requireUnlocked()
      return areas.map((r) => ({
        ...r,
        goals: goals.filter((g) => g.areaId === r.id).length,
        open: goals.filter((g) => g.areaId === r.id && goalIsOpen(g.status)).length,
      })) as T
    }

    case 'new_area': {
      requireUnlocked()
      const now = new Date().toISOString()
      return {
        id: `r-${nextId++}`,
        name: str(args.name, 'Area').trim(),
        color: '#c2410c',
        icon: '\u{1f9ed}',
        notes: '',
        archived: false,
        sortOrder: areas.length,
        createdAt: now,
        updatedAt: now,
      } as T
    }

    case 'save_area': {
      requireUnlocked()
      const area = args.area as Area
      const at = areas.findIndex((r) => r.id === area.id)
      if (at >= 0) areas[at] = area
      else areas.push(area)
      return undefined as T
    }

    case 'delete_area': {
      requireUnlocked()
      const id = str(args.id)
      // Refused while goals point at it, as the real store refuses — so the
      // interface's message for this case can actually be seen.
      const held = goals.filter((g) => g.areaId === id).length
      if (held > 0) {
        throw new VaultError(
          'invalid',
          `this area still has ${held} goal${held === 1 ? '' : 's'} under it. ` +
            'Move them to another area, or archive this one to keep its history.',
        )
      }
      const at = areas.findIndex((r) => r.id === id)
      if (at >= 0) areas.splice(at, 1)
      return undefined as T
    }

    case 'seed_areas':
      requireUnlocked()
      // The mock ships with areas, so this always answers zero — which is
      // the branch the Overview takes on a vault that already has some.
      return 0 as T

    case 'list_goals': {
      requireUnlocked()
      const query = (args.query ?? {}) as GoalQuery
      let out = goals.slice()
      if (query.areaId) out = out.filter((g) => g.areaId === query.areaId)
      if (query.statuses?.length) out = out.filter((g) => query.statuses!.includes(g.status))
      if (query.horizonTo) out = out.filter((g) => !!g.horizon && g.horizon <= query.horizonTo!)
      out.sort(
        (a, b) =>
          a.sortOrder - b.sortOrder || a.title.toLowerCase().localeCompare(b.title.toLowerCase()),
      )
      if (query.limit) out = out.slice(0, query.limit)
      return structuredClone(out) as T
    }

    case 'get_goal': {
      requireUnlocked()
      const goal = goals.find((g) => g.id === str(args.id))
      if (!goal) throw new VaultError('notFound', 'no such goal')
      return structuredClone(goal) as T
    }

    case 'new_goal': {
      requireUnlocked()
      const now = new Date().toISOString()
      return {
        id: `g-${nextId++}`,
        areaId: str(args.areaId),
        title: str(args.title).trim(),
        notes: '',
        status: 'active',
        horizon: null,
        sortOrder: goals.length,
        createdAt: now,
        updatedAt: now,
        completedAt: null,
      } as T
    }

    case 'save_goal':
    case 'save_goals': {
      requireUnlocked()
      const incoming = (cmd === 'save_goal' ? [args.goal] : (args.goals ?? [])) as Goal[]
      for (const goal of incoming) {
        if (!areas.some((r) => r.id === goal.areaId)) {
          throw new VaultError('notFound', 'no such area')
        }
        const at = goals.findIndex((g) => g.id === goal.id)
        // How the assistant drives it is not this command's to change: the
        // stored one is kept, as the real save does.
        if (at >= 0) goals[at] = { ...goal, drive: goals[at]?.drive ?? null }
        else goals.push({ ...goal, drive: null })
      }
      return undefined as T
    }

    case 'delete_goal': {
      requireUnlocked()
      const at = goals.findIndex((g) => g.id === str(args.id))
      if (at >= 0) goals.splice(at, 1)
      return undefined as T
    }

    case 'time_by_purpose':
      requireUnlocked()
      return balanceReport(str(args.from), str(args.to)) as T

    case 'goal_activity':
      requireUnlocked()
      return goalActivity(str(args.id)) as T

    // ── Web search ───────────────────────────────────────────────────

    case 'web_search': {
      requireUnlocked()
      const request = (args.request ?? {}) as SearchRequest
      return fakeResults(request.query, request.limit || 8) as T
    }

    case 'lookup_metadata': {
      requireUnlocked()
      // As the service does: a shelf that looks nothing up answers nothing.
      if (kinds.find((k) => k.id === args.kindId)?.source === 'none') return [] as T
      // And a pasted address is answered with itself, unread until picked.
      const query = str(args.query).trim()
      if (/^https?:\/\/[^\s/]+\S*$/i.test(query)) {
        return [
          {
            ...fakeResults('x', 1)[0]!,
            title: query,
            creator: '',
            year: null,
            summary: '',
            rating: null,
            ratingCount: null,
            facts: {},
            url: query,
            source: 'web',
          },
        ] as T
      }
      return fakeResults(query, (args.limit as number) ?? 8) as T
    }

    case 'search_sources':
      return [
        { id: 'web', label: 'the web', hasImages: false },
        { id: 'wikipedia', label: 'Wikipedia', hasImages: true },
        { id: 'openLibrary', label: 'Open Library', hasImages: true },
        { id: 'itunes', label: 'iTunes', hasImages: true },
        { id: 'tvmaze', label: 'TVmaze', hasImages: true },
        { id: 'musicBrainz', label: 'MusicBrainz', hasImages: true },
        { id: 'steam', label: 'Steam', hasImages: true },
        { id: 'nominatim', label: 'OpenStreetMap', hasImages: false },
        { id: 'crossref', label: 'Crossref', hasImages: false },
      ] satisfies SourceInfo[] as T

    case 'apply_metadata': {
      requireUnlocked()
      const item = items.find((i) => i.id === args.id)
      if (!item) throw new VaultError('not_found', 'no such item')
      // A web result is read from its own page on the way in, as the
      // service does; here the "page" is always the same recipe.
      const hit = fakePage(args.result as SearchResult)
      const overwrite = Boolean(args.overwrite)
      // The rule the core enforces and this has to mirror or the mock lies:
      // metadata fills gaps, and never touches notes, your rating or status.
      const fill = (current: string, next: string) =>
        next.trim() && (overwrite || !current.trim()) ? next.trim() : current
      // An address for a title is a placeholder, as the core treats it.
      item.title = /^https?:\/\/\S+$/i.test(item.title.trim())
        ? hit.title
        : fill(item.title, hit.title)
      item.creator = fill(item.creator, hit.creator)
      item.summary = hit.summary || item.summary
      if (hit.year != null && (overwrite || item.year == null)) item.year = hit.year
      const kind = kinds.find((k) => k.id === item.kindId)
      for (const [key, value] of Object.entries(hit.facts)) {
        const field = kind?.fields.find((f) => f.key === key)
        if (!field) continue
        // A list somebody has written in is theirs, even on a re-fetch.
        const written = Boolean(item.facts[key]?.trim())
        if (written && (!overwrite || field.fieldType === 'list')) continue
        item.facts[key] = value
      }
      if (hit.rating != null) {
        const label = 'Open Library'
        const existing = item.external.find((r) => r.source === label)
        const rating = { source: label, score: hit.rating, count: hit.ratingCount, url: hit.url }
        if (existing) Object.assign(existing, rating)
        else item.external.push(rating)
      }
      if (hit.url && !item.links.some((l) => l.url === hit.url)) {
        item.links.push({ label: 'Open Library', url: hit.url })
      }
      item.source = item.source && !overwrite ? item.source : hit.source
      item.updatedAt = new Date().toISOString()
      return item as T
    }

    case 'fetch_image':
      requireUnlocked()
      // Any of the seeded jackets, so the "get the cover" button visibly
      // does something without a network.
      return (Object.keys(COVERS)[0] ?? '1'.repeat(64)) as T

    case 'shrink_cover':
      // The mock's pictures are already cover-sized; the real one shrinks and
      // re-encodes, and hands back the same id when there was nothing to do.
      requireUnlocked()
      return str(args.blob) as T

    case 'image_search': {
      requireUnlocked()
      await sleep(300)
      return fakeImages(str(args.query), (args.limit as number | null) ?? 12) as T
    }

    case 'image_preview': {
      requireUnlocked()
      const url = str(args.url)
      // Staggered, as previews from a dozen strangers' servers arrive.
      await sleep(120 + (hashOf(url) % 5) * 90)
      // And one that never does, so the grid's placeholder tile has
      // something to be drawn for.
      if (url.includes('/refused/')) {
        throw new VaultError('network', 'the picture could not be fetched (403 Forbidden).')
      }
      return previewTile(url) as T
    }

    // ── Weather ──────────────────────────────────────────────────────

    case 'weather': {
      requireUnlocked()
      const place = str(args.place).trim() || profile.location.trim()
      if (!place) {
        throw new VaultError('no_location', 'no place was given and the profile has no location')
      }
      return fakeWeather(place) as T
    }

    // ── The quick model ────────────────────────────────────────────────
    //
    // Canned answers rather than a fake model: the point of these is that the
    // *chips* can be built and reviewed -- where they sit, what dismissing
    // one does, what happens when the answer is empty -- with no provider
    // anywhere. So each returns something plausible for the shapes the
    // components have to draw, and the empty-answer case is reachable by
    // asking about anything whose text contains "nothing".

    case 'quick_asks':
    case 'set_quick_ask': {
      requireUnlocked()
      if (cmd === 'set_quick_ask') {
        const { name, on } = args as { name: string; on: boolean }
        mockQuickOn.delete(name)
        mockQuickOff.delete(name)
        const ask = MOCK_QUICK_ASKS.find((a) => a.name === name)
        if (ask && on !== ask.defaultOn) (on ? mockQuickOn : mockQuickOff).add(name)
      }
      return MOCK_QUICK_ASKS.map((ask) => ({
        ...ask,
        on: mockQuickOn.has(ask.name) || (ask.defaultOn && !mockQuickOff.has(ask.name)),
      })) as T
    }

    case 'quick_item_fields': {
      requireUnlocked()
      return {
        creator: 'Frank Herbert',
        year: 1965,
        summary: 'A desert planet, a spice, and a boy who is told what he is.',
        facts: { pages: '412' },
      } as T
    }

    case 'quick_pick_result':
      requireUnlocked()
      return ((args.results as unknown[]).length > 0 ? 0 : null) as T

    case 'quick_kind_draft': {
      requireUnlocked()
      return {
        icon: '\u{1f377}',
        color: '#7a2f4a',
        wishlistVerb: 'To try',
        activeVerb: 'Tasting',
        doneVerb: 'Tasted',
        itemNoun: 'wine',
        fields: [
          { key: 'producer', label: 'Producer' },
          { key: 'vintage', label: 'Vintage' },
          { key: 'region', label: 'Region' },
          { key: 'grape', label: 'Grape' },
        ],
        source: 'wikipedia',
      } as T
    }

    case 'quick_import_columns':
    case 'quick_front_matter':
      requireUnlocked()
      return { columns: { title: 'Title' } } as T

    case 'quick_task_labels':
    case 'quick_entry_labels':
    case 'quick_note_labels':
      requireUnlocked()
      return { tags: ['travel'], purpose: null } as T

    case 'quick_task_from_line': {
      requireUnlocked()
      const line = (args.line as string | undefined) ?? ''
      if (line.includes('nothing')) return null as T
      return {
        title: line.trim() || 'Something to do',
        dueDate: day(0),
        dueTime: null,
        priority: 'medium',
        estimateMinutes: 30,
        tags: [],
      } as T
    }

    case 'quick_subtasks':
    case 'quick_note_tasks':
      requireUnlocked()
      return [
        {
          title: 'Draft the list',
          dueDate: null,
          dueTime: null,
          priority: null,
          estimateMinutes: 20,
          tags: [],
        },
        {
          title: 'Send the invitations',
          dueDate: null,
          dueTime: null,
          priority: null,
          estimateMinutes: 15,
          tags: [],
        },
      ] as T

    case 'quick_estimate':
      requireUnlocked()
      return 45 as T

    case 'quick_event_from_line': {
      requireUnlocked()
      const line = (args.line as string | undefined) ?? ''
      if (line.includes('nothing')) return null as T
      // Enough of the grammar for a repeat to be tried from the command bar:
      // "every tuesday", "daily", "weekly". An "every Tuesday" begins on the
      // next Tuesday, today included.
      const weekly = WEEKDAYS.find((d) => new RegExp(`\\bevery\\s+${d}`, 'i').test(line))
      const recurrence: Recurrence | null = weekly
        ? { frequency: 'weekly', interval: 1, weekdays: [weekly] }
        : /\b(daily|every day)\b/i.test(line)
          ? { frequency: 'daily', interval: 1 }
          : /\b(weekly|every week)\b/i.test(line)
            ? { frequency: 'weekly', interval: 1 }
            : null
      let date = day(0)
      if (weekly) {
        const at = new Date()
        while (weekdayOf(isoDate(at)) !== weekly) at.setDate(at.getDate() + 1)
        date = isoDate(at)
      }
      return {
        title: line.trim() || 'Lunch',
        date,
        start: '13:00',
        end: '14:00',
        location: '',
        recurrence,
      } as T
    }

    case 'quick_event_title':
      requireUnlocked()
      return ((args.title as string | undefined) ?? '')
        .replace(/^(\[[^\]]*\]|FW:|RE:|Fwd:)\s*/gi, '')
        .trim() as T

    case 'quick_entry_readings': {
      requireUnlocked()
      const first = trackers[0]
      if (!first) return [] as T
      return [
        {
          trackerId: first.id,
          name: first.name,
          value: 1,
          at: '08:00',
          label: `${first.name}, 8am`,
        },
      ] as T
    }

    case 'quick_reading_from_line': {
      requireUnlocked()
      const first = trackers[0]
      if (!first) return null as T
      return {
        trackerId: first.id,
        name: first.name,
        value: 1,
        at: null,
        label: `${first.name} \u00d7 1`,
      } as T
    }

    case 'quick_tracker_draft':
      requireUnlocked()
      return {
        name: (args.name as string | undefined) ?? 'Something',
        kind: 'amount',
        unit: 'minutes',
        scaleMax: null,
        icon: '\u{1f3c3}',
        color: '#2f6f4a',
      } as T

    case 'quick_entry_title':
    case 'quick_note_title':
      requireUnlocked()
      return 'The long way round' as T

    case 'quick_goal_wording':
      requireUnlocked()
      return 'Run 10k without stopping' as T

    case 'quick_goal_backfill':
      requireUnlocked()
      return tasks
        .filter((t) => !t.purpose)
        .slice(0, 2)
        .map((t) => ({ taskId: t.id, title: t.title })) as T

    case 'quick_week_note':
      requireUnlocked()
      return 'You logged eleven hours against Parent this week and two against Yourself, which is the reverse of the fortnight before.' as T

    case 'agent_settings':
      requireUnlocked()
      return agentSettings as T

    case 'save_agent_settings': {
      requireUnlocked()
      // The safe websites are `trust_site`'s and `untrust_site`'s to change,
      // and the quick asks `set_quick_ask`'s, as in the service: whatever a
      // save carries for either is not read.
      const next = { ...(args.settings as AgentSettings), quickAsks: agentSettings.quickAsks }
      if (agentSettings.safeSites?.length) next.safeSites = [...agentSettings.safeSites]
      else delete next.safeSites
      // And the pronunciations `set_pronunciation`'s.
      if (agentSettings.pronunciations?.length)
        next.pronunciations = agentSettings.pronunciations.map((p) => ({ ...p }))
      else delete next.pronunciations
      // And feedback's settings `save_growth_settings`'.
      if (agentSettings.growth) next.growth = structuredClone(agentSettings.growth)
      else delete next.growth
      agentSettings = next
      // The real one makes the three dream routines the first time dreaming
      // is turned on, and switches them with it after that.
      const dreams = routines.filter((r) => r.kind?.type === 'dream')
      if (agentSettings.dreaming && dreams.length === 0) routines.push(...dreamRoutines())
      for (const r of routines) {
        if (r.kind?.type === 'dream') r.enabled = agentSettings.dreaming === true
      }
      return agentSettings as T
    }

    case 'trust_site':
      requireUnlocked()
      return mockTrustSite(str(args.site)) as T

    case 'save_growth_settings':
      requireUnlocked()
      agentSettings = { ...agentSettings, growth: structuredClone(args.settings as GrowthSettings) }
      return agentSettings as T

    case 'untrust_site': {
      requireUnlocked()
      const site = mockNormalizeSite(str(args.site))
      const kept = (agentSettings.safeSites ?? []).filter((s) => s !== site)
      const { safeSites: _before, ...rest } = agentSettings
      agentSettings = kept.length > 0 ? { ...rest, safeSites: kept } : rest
      return agentSettings as T
    }

    case 'set_pronunciation': {
      requireUnlocked()
      const word = str(args.word).trim().replace(/\s+/g, ' ')
      const say = str(args.say).trim().replace(/\s+/g, ' ')
      if (!/[\p{L}\p{N}]/u.test(word)) throw new Error('say which word it is')
      if (!/^[\p{L} '’-]+$/u.test(say) || !/\p{L}/u.test(say)) {
        throw new Error('spell how it sounds in letters, with hyphens between the syllables')
      }
      const others = (agentSettings.pronunciations ?? []).filter(
        (p) => p.word.toLowerCase() !== word.toLowerCase(),
      )
      const at = (agentSettings.pronunciations ?? []).findIndex(
        (p) => p.word.toLowerCase() === word.toLowerCase(),
      )
      const list = [...others]
      list.splice(at < 0 ? list.length : at, 0, { word, say })
      agentSettings = { ...agentSettings, pronunciations: list }
      return agentSettings as T
    }

    case 'remove_pronunciation': {
      requireUnlocked()
      const word = str(args.word).trim().toLowerCase()
      const kept = (agentSettings.pronunciations ?? []).filter((p) => p.word.toLowerCase() !== word)
      const { pronunciations: _before, ...rest } = agentSettings
      agentSettings = kept.length > 0 ? { ...rest, pronunciations: kept } : rest
      return agentSettings as T
    }

    case 'model_settings':
      requireUnlocked()
      return modelSettingsView() as T

    case 'save_model_settings': {
      requireUnlocked()
      const before = modelSettingsView().acknowledgement
      const beforeEndpoints = mockModelEndpoints()
      modelSettings = structuredClone(args.settings as ModelSettings)
      modelSettings.decision ??= null
      modelSettings.speech ??= null
      modelSettings.voice ??= null
      // As the real one: a key no card points at any more is forgotten --
      // the speech card counts.
      const inUse = new Set(mockAllEndpoints())
      for (const endpoint of [...modelKeys]) if (!inUse.has(endpoint)) modelKeys.delete(endpoint)
      // And clears every account's mail acknowledgement when the endpoints
      // mail may go to change -- unless they only got fewer, when one given
      // for the old list moves to the new one. See `Vault::save_model_settings`.
      const after = modelSettingsView().acknowledgement
      if (after !== before) {
        const fewer = mockModelEndpoints().every((e) => beforeEndpoints.includes(e))
        for (const account of accounts) {
          const kept = fewer && account.assistantProviderAcknowledged === before
          account.assistantProviderAcknowledged = kept ? after : null
        }
      }
      return modelSettingsView() as T
    }

    case 'set_model_key':
      requireUnlocked()
      if (!str(args.key).trim()) throw new VaultError('invalid', 'an API key cannot be blank')
      modelKeys.add(modelSlotEndpoint(args))
      return modelSettingsView() as T

    case 'clear_model_key':
      requireUnlocked()
      modelKeys.delete(modelSlotEndpoint(args))
      return modelSettingsView() as T

    case 'decision_models':
      requireUnlocked()
      return mockDecisionModels() as T
    case 'download_decision_model':
      requireUnlocked()
      mockDownloadSpeechModel(str(args.id))
      return undefined as T
    case 'cancel_decision_model_download':
      requireUnlocked()
      mockCancelSpeechModelDownload(str(args.id))
      return undefined as T
    case 'delete_decision_model':
      requireUnlocked()
      mockDeleteSpeechModel(str(args.id))
      return undefined as T
    case 'benchmark_decision_model':
      requireUnlocked()
      return (await mockBenchmarkDecisionModel(str(args.id))) as T

    case 'list_conversations': {
      requireUnlocked()
      // A run's transcript is a conversation too, and is left out unless
      // asked for -- as the service's `chats_only` does -- so the history
      // list is the person's own conversations, not every routine's.
      // So is a background job's, which carries its job's id.
      const ofRuns = new Set(runs.map((r) => r.conversationId).filter(Boolean))
      const rows = [...conversations]
        .filter((c) => args.includeRuns === true || (!ofRuns.has(c.id) && !c.jobId))
        .sort((a, b) => b.updatedAt.localeCompare(a.updatedAt))
        .map((c) => ({
          ...c,
          messages: agentMessages.filter((m) => m.conversationId === c.id).length,
        }))
      const limit = args.limit as number | undefined
      return (limit == null ? rows : rows.slice(0, limit)) as T
    }

    case 'new_conversation': {
      requireUnlocked()
      const now = new Date().toISOString()
      return { id: `conv-${nextId++}`, title: '', createdAt: now, updatedAt: now } as T
    }

    case 'conversation_messages':
      requireUnlocked()
      return agentMessages.filter((m) => m.conversationId === args.id) as T

    case 'delete_conversation': {
      requireUnlocked()
      const i = conversations.findIndex((c) => c.id === args.id)
      if (i >= 0) conversations.splice(i, 1)
      for (let n = agentMessages.length - 1; n >= 0; n--) {
        if (agentMessages[n]?.conversationId === args.id) agentMessages.splice(n, 1)
      }
      return undefined as T
    }

    case 'confirm_tool_call':
      requireUnlocked()
      return mockConfirm(
        str(args.callId),
        args.approved === true,
        args.later === true,
        args.always === true,
      ) as T

    case 'cancel_turn':
      requireUnlocked()
      return mockCancel(str(args.conversationId)) as T

    case 'list_memories':
      requireUnlocked()
      return memories as T

    case 'new_memory':
      requireUnlocked()
      return {
        id: `m-${nextId++}`,
        text: '',
        sourceId: null,
        pinned: true,
        createdAt: new Date().toISOString(),
        updatedAt: new Date().toISOString(),
      } satisfies Memory as T

    case 'save_memory': {
      requireUnlocked()
      // The pin is whatever was sent, as the real one now is: the Memory pane
      // sets it when it adds a fact, and can clear it again.
      const memory = args.memory as Memory
      const i = memories.findIndex((m) => m.id === memory.id)
      const previous = i >= 0 ? memories[i] : null
      // Who stands behind a memory is not this command's to change -- the
      // real `save_memory` command's rule. A new one is told; a stored one
      // keeps its origin and date, except that rewriting an inferred one
      // confirms it. Origins otherwise move only through `set_memory_origin`.
      const origin: MemoryOrigin = !previous
        ? 'told'
        : previous.origin === 'inferred' && previous.text !== memory.text
          ? 'confirmed'
          : (previous.origin ?? 'told')
      const lastSupported = previous ? (previous.lastSupported ?? null) : null
      // What the assistant worked out about it -- its kind, its topic, what
      // it rests on -- is kept as stored too.
      const worked = previous
        ? {
            kind: previous.kind,
            topicId: previous.topicId,
            evidence: previous.evidence,
            prediction: previous.prediction,
            tests: previous.tests,
            fromJournal: previous.fromJournal,
            raisedOn: previous.raisedOn,
          }
        : {}
      const saved = { ...memory, ...worked, origin, lastSupported }
      if (i >= 0) memories[i] = saved
      else memories.push(saved)
      // Answers with the whole list, so a caller can redraw without a second
      // call. Nothing is evicted here; the cap is the real one's business.
      return [...memories] as T
    }

    case 'set_memory_origin': {
      requireUnlocked()
      const found = memories.find((m) => m.id === args.id)
      if (!found) throw new VaultError('not_found', 'no such memory')
      found.origin = args.origin as MemoryOrigin
      found.updatedAt = new Date().toISOString()
      return found as T
    }

    case 'file_memory': {
      requireUnlocked()
      const found = memories.find((m) => m.id === args.id)
      if (!found) throw new VaultError('not_found', 'no such memory')
      const topicId = (args.topicId ?? null) as string | null
      if (topicId && !mockMemoryTopics().some((t) => t.id === topicId)) {
        throw new VaultError('not_found', 'no such topic')
      }
      found.topicId = topicId
      found.updatedAt = new Date().toISOString()
      return found as T
    }

    case 'delete_memory': {
      requireUnlocked()
      const i = memories.findIndex((m) => m.id === args.id)
      if (i >= 0) memories.splice(i, 1)
      return undefined as T
    }

    case 'list_skills':
      requireUnlocked()
      return skills as T

    case 'new_skill':
      requireUnlocked()
      return {
        id: `skill-${nextId++}`,
        name: '',
        description: '',
        instructions: '',
        enabled: true,
        createdAt: new Date().toISOString(),
        updatedAt: new Date().toISOString(),
      } satisfies Skill as T

    case 'save_skill': {
      requireUnlocked()
      const next = { ...(args.skill as Skill), updatedAt: new Date().toISOString() }
      const i = skills.findIndex((s) => s.id === next.id)
      if (i >= 0) skills[i] = next
      else skills.push(next)
      return next as T
    }

    case 'skill_library':
      requireUnlocked()
      return libraryEntries() as T

    case 'add_library_skill': {
      requireUnlocked()
      const shipped = skillLibrary.find((l) => l.slug === args.slug)
      if (!shipped) throw new Error('No such skill')
      const i = skills.findIndex((s) => s.fromLibrary === shipped.slug)
      if (i < 0 && skills.some((s) => sameSkillName(s.name, shipped.name)))
        throw new Error(`You already have a skill called "${shipped.name}"`)
      const now = new Date().toISOString()
      const base: Skill =
        i >= 0
          ? skills[i]!
          : {
              id: `skill-${nextId++}`,
              name: '',
              description: '',
              instructions: '',
              enabled: true,
              fromLibrary: shipped.slug,
              createdAt: now,
              updatedAt: now,
            }
      const next: Skill = {
        ...base,
        name: shipped.name,
        description: shipped.description,
        instructions: shipped.instructions,
        updatedAt: now,
      }
      if (i >= 0) skills[i] = next
      else skills.push(next)
      return next as T
    }

    case 'delete_skill': {
      requireUnlocked()
      const i = skills.findIndex((s) => s.id === args.id)
      if (i >= 0) skills.splice(i, 1)
      return undefined as T
    }

    // ── Taking your data out, and putting it back ────────────────────
    //
    // Enough of the protocol to drive both loops in the pane: a chooser with
    // real counts, an archive that is bytes rather than a zip -- nothing here
    // parses one -- and an import that describes what it was given and says
    // it read it. What this cannot exercise is the formats themselves, which
    // is what `jatayu-transfer`'s own round-trip test is for.

    case 'list_parts': {
      requireUnlocked()
      return [
        {
          id: 'journal',
          label: 'Journal',
          summary: 'Every entry, in the journal it was written in.',
          format: 'Markdown with YAML front matter',
          records: entries.length,
          media: true,
          imports: true,
        },
        {
          id: 'notes',
          label: 'Notes',
          summary: 'Every note, with its tags.',
          format: 'Markdown with YAML front matter',
          records: notes.length,
          media: true,
          imports: true,
        },
        {
          id: 'todo',
          label: 'Todo',
          summary: 'Projects, tasks and the hours booked against them.',
          format: 'Markdown task lists, plus CSV for the hours',
          records: tasks.length,
          media: false,
          imports: true,
        },
        {
          id: 'library',
          label: 'Library',
          summary: 'Everything on every shelf.',
          format: 'CSV, one file per shelf',
          records: items.length,
          media: true,
          imports: true,
        },
        {
          id: 'assistant',
          label: 'Assistant',
          summary: 'Transcripts and standing work. A reading copy.',
          format: 'Markdown',
          records: conversations.length,
          media: false,
          imports: false,
        },
      ] as T
    }

    case 'start_export': {
      requireUnlocked()
      const parts = (args.parts as string[]) ?? []
      const body = new TextEncoder().encode(
        `Jatayu mock export\n\nparts: ${parts.join(', ')}\nmedia: ${String(args.media)}\n`,
      )
      mockArchives.set('mock-export', body)
      return {
        handle: 'mock-export',
        bytes: body.length,
        name: 'Jatayu (mock).zip',
        chunk: 4 << 20,
        manifest: mockManifest(parts),
      } as T
    }

    case 'read_export': {
      const body = mockArchives.get(args.handle as string)
      if (!body) throw new VaultError('not_found', 'that transfer is no longer in progress')
      const offset = Math.min((args.offset as number) ?? 0, body.length)
      const slice = body.subarray(offset, body.length)
      return { data: toBase64(slice), offset: body.length, done: true } as T
    }

    case 'end_export':
    case 'end_import':
      mockArchives.delete(args.handle as string)
      return undefined as T

    case 'start_import': {
      requireUnlocked()
      mockArchives.set('mock-import', new Uint8Array(0))
      return { handle: 'mock-import', chunk: 4 << 20 } as T
    }

    case 'write_import':
      return { bytes: (args.offset as number) ?? 0, done: true } as T

    case 'read_import': {
      requireUnlocked()
      return mockManifest(['journal', 'notes', 'todo', 'assistant']) as T
    }

    case 'run_import': {
      requireUnlocked()
      const parts = (args.parts as string[]) ?? []
      return {
        reports: parts.map((part) => ({
          part,
          added: 3,
          replaced: args.mode === 'replace' ? 1 : 0,
          skipped: args.mode === 'replace' ? 0 : 1,
          problems: part === 'journal' ? ['journal/2019-04-01-odd.md: no usable date'] : [],
        })),
        added: parts.length * 3,
        replaced: args.mode === 'replace' ? parts.length : 0,
        skipped: args.mode === 'replace' ? 0 : parts.length,
      } as T
    }

    // ── Accounts ────────────────────────────────────────────────────

    case 'list_accounts': {
      requireUnlocked()
      return structuredClone(accounts) as T
    }

    case 'get_account': {
      requireUnlocked()
      const found = accounts.find((a) => a.id === str(args.id))
      if (!found) throw new VaultError('notFound', 'no such account')
      return structuredClone(found) as T
    }

    case 'check_sending': {
      requireUnlocked()
      const account = accounts.find((a) => a.id === args.id)
      if (!account) throw new VaultError('notFound', 'no such account')
      // The two mistakes a hand-typed server most often has, standing in for
      // a server that answers neither.
      const { host, port, security } = account.smtp
      if (!host.trim()) throw new VaultError('invalid', 'network error: no outgoing server is set')
      if (port === 587 && security === 'tls') {
        throw new VaultError('invalid', 'received corrupt message of type InvalidContentType')
      }
      return undefined as T
    }
    case 'save_account': {
      requireUnlocked()
      const account = args.account as Account
      const at = accounts.findIndex((a) => a.id === account.id)
      const existing = at >= 0 ? accounts[at] : undefined
      const password = accountPasswords.get(account.id)
      const view: AccountView = {
        ...account,
        // Clamped to 1..1440 the way the real backend reads it; absent and
        // `null` both mean the default, one minute.
        syncMinutes:
          account.syncMinutes == null
            ? null
            : Math.min(1440, Math.max(1, Math.round(account.syncMinutes))),
        hasPassword: password !== undefined,
        signedIn:
          account.auth.type === 'password' ? password !== undefined : (existing?.signedIn ?? false),
      }
      if (existing) accounts[at] = view
      else accounts.push(view)
      return undefined as T
    }

    case 'delete_account': {
      requireUnlocked()
      const id = str(args.id)
      const at = accounts.findIndex((a) => a.id === id)
      if (at >= 0) accounts.splice(at, 1)
      accountPasswords.delete(id)
      return undefined as T
    }

    case 'account_presets':
      requireUnlocked()
      return structuredClone(MAIL_PROVIDER_PRESETS) as T

    // ── Chat links -- docs/plans/chat.md ────────────────────────────

    case 'chat_links': {
      requireUnlocked()
      settleChatLinks()
      return structuredClone(chatLinks) as T
    }

    case 'new_chat_link': {
      requireUnlocked()
      const now = new Date().toISOString()
      const link: ChatLink = {
        id: `chat-${nextId++}`,
        enabled: true,
        service: { kind: 'matrix', homeserver: '', userId: '', owner: '', trustedDevices: [] },
        freshAfterMinutes: 360,
        createdAt: now,
        updatedAt: now,
      }
      return link as T
    }

    case 'save_chat_link': {
      requireUnlocked()
      const link = args.link as ChatLink
      // The core's own check, in the core's words, so the form's error path
      // can be exercised without a server.
      const problem = validateLink(link)
      if (problem) throw new VaultError('invalid', problem)
      const password =
        typeof args.password === 'string' && args.password !== '' ? args.password : null
      const at = chatLinks.findIndex((v) => v.link.id === link.id)
      const before = at >= 0 ? chatLinks[at] : undefined
      // A bot on a different server or account starts again from nothing.
      const kept = before !== undefined && sameAccount(before.link, link)
      // The list of trusted devices is never the form's to say: a save keeps
      // the stored one while the owner is the same person on the same server.
      const sameOwner =
        before !== undefined &&
        before.link.service.owner === link.service.owner &&
        before.link.service.homeserver.replace(/\/+$/, '') ===
          link.service.homeserver.replace(/\/+$/, '')
      const saved: ChatLink = {
        ...link,
        service: {
          ...link.service,
          trustedDevices: sameOwner ? [...before.link.service.trustedDevices] : [],
        },
        createdAt: before?.link.createdAt ?? link.createdAt,
        updatedAt: new Date().toISOString(),
      }
      const signedIn = kept && before.signedIn
      const hasPassword = password !== null || (kept && before.hasPassword)
      chatSettling.delete(saved.id)
      let status: ChatStatus
      if (!saved.enabled) {
        status = chatStatus('off', 'Switched off.')
      } else if (!signedIn && !hasPassword) {
        status = chatStatus('needsSignIn', 'No password to sign in with.')
      } else if (signedIn && password === null) {
        status = chatStatus('connecting', 'Reconnecting…')
        chatSettling.add(saved.id)
      } else {
        status = chatStatus('connecting', `Signing in as ${saved.service.userId}…`)
        chatSettling.add(saved.id)
      }
      const view: ChatLinkView = {
        link: saved,
        status,
        signedIn,
        hasPassword,
        // A restarted bot has not looked yet, and is in no verification.
        ownerVerified: null,
        verification: null,
        untrustedDevice: null,
      }
      if (at >= 0) chatLinks[at] = view
      else chatLinks.push(view)
      return structuredClone(view) as T
    }

    case 'start_chat_verification': {
      requireUnlocked()
      const view = chatVerificationOf(str(args.id))
      view.verification = {
        flow: `flow-${nextId++}`,
        stage: 'requested',
        weStarted: true,
        device: null,
        emoji: [],
        decimals: null,
        detail: `Asked ${view.link.service.owner} to verify the bot. Accept the request in your chat app.`,
        since: new Date().toISOString(),
      }
      return undefined as T
    }

    case 'answer_chat_verification': {
      requireUnlocked()
      const view = chatVerificationOf(str(args.id), str(args.flow))
      const v = view.verification!
      const answer = args.answer as VerificationAnswer
      if (v.stage === 'done' || v.stage === 'cancelled') {
        throw new VaultError(
          'network',
          'That verification is over. Start another one to try again.',
        )
      }
      if (answer !== 'cancel' && v.stage !== 'comparing') {
        throw new VaultError('network', 'The emoji are not ready to compare yet.')
      }
      view.verification =
        answer === 'match'
          ? verificationStep(
              v,
              'confirmed',
              'They match here. Waiting for your device to say so too.',
            )
          : {
              ...verificationStep(
                v,
                'cancelled',
                answer === 'mismatch'
                  ? 'Cancelled here: The short authentication string did not match.'
                  : 'Cancelled here: The user cancelled the verification.',
              ),
              emoji: [],
              decimals: null,
            }
      return undefined as T
    }

    case 'chat_devices': {
      requireUnlocked()
      const view = chatLinks.find((v) => v.link.id === str(args.id))
      if (!view || view.status.state !== 'online') {
        throw new VaultError(
          'conflict',
          'The bot is not running here, so it cannot list your devices. Switch it on and wait until it is online.',
        )
      }
      const trusted = view.link.service.trustedDevices
      return MOCK_OWNER_DEVICES.map((d) => ({
        ...d,
        trusted: trusted.includes(d.deviceId),
      })) as T
    }

    case 'set_chat_trusted_devices': {
      requireUnlocked()
      const view = chatLinks.find((v) => v.link.id === str(args.id))
      if (!view) throw new VaultError('notFound', 'no such chat link')
      const devices = [...new Set((args.devices as string[]).map((d) => d.trim()))]
        .filter((d) => d !== '')
        .sort()
      view.link = {
        ...view.link,
        service: { ...view.link.service, trustedDevices: devices },
        updatedAt: new Date().toISOString(),
      }
      // A device that was turned away and is now trusted is no longer news.
      if (view.untrustedDevice && devices.includes(view.untrustedDevice.deviceId)) {
        view.untrustedDevice = null
      }
      return structuredClone(view) as T
    }

    case 'remove_chat_link': {
      requireUnlocked()
      const id = str(args.id)
      const at = chatLinks.findIndex((v) => v.link.id === id)
      if (at >= 0) chatLinks.splice(at, 1)
      chatSettling.delete(id)
      return undefined as T
    }

    case 'save_account_password': {
      requireUnlocked()
      const id = str(args.id)
      const account = accounts.find((a) => a.id === id)
      if (!account) throw new VaultError('notFound', 'no such account')
      accountPasswords.set(id, str(args.password))
      account.hasPassword = true
      account.signedIn = true
      account.status = { type: 'ok' }
      return undefined as T
    }

    case 'set_agent_access': {
      requireUnlocked()
      const id = str(args.id)
      const account = accounts.find((a) => a.id === id)
      if (!account) throw new VaultError('notFound', 'no such account')
      const access = args.access as AgentMailAccess
      if (args.caller === 'assistant') account.assistantAccess = access
      else if (args.caller === 'mcp') account.mcpAccess = access
      return undefined as T
    }

    // ── Mail sync ─────────────────────────────────────────────────────

    case 'sync_account': {
      requireUnlocked()
      const id = str(args.id)
      const account = accounts.find((a) => a.id === id)
      if (!account) throw new VaultError('notFound', 'no such account')
      // A plausible "just started a pass": headers first, the phase a
      // caller who force-syncs right after adding an account most wants to
      // see move -- then settled back to idling, with `lastSyncedAt`
      // bumped, once this resolves. The progress row keeps the previous
      // pass's `lastSyncedAt` while this one runs: it names the last pass
      // that *finished*.
      const before = mailSyncProgress.get(id)
      mailSyncProgress.set(id, {
        accountId: id,
        phase: 'headers',
        done: 0,
        total: 12,
        lastError: null,
        lastSyncedAt: before?.lastSyncedAt,
      })
      await sleep(400)
      const finished = new Date().toISOString()
      mailSyncProgress.set(id, {
        accountId: id,
        phase: 'idling',
        done: 0,
        total: 0,
        lastError: null,
        lastSyncedAt: finished,
      })
      account.lastSyncedAt = finished
      return undefined as T
    }

    case 'sync_status': {
      requireUnlocked()
      return Array.from(mailSyncProgress.values()).map((p) => structuredClone(p)) as T
    }

    case 'rebuild_mail_index': {
      requireUnlocked()
      const id = args.id as string | undefined
      const ids = id ? [id] : accounts.map((a) => a.id)
      for (const accountId of ids) {
        mailSyncProgress.set(accountId, {
          accountId,
          phase: 'bodies',
          done: 0,
          total: 0,
          lastError: null,
          lastSyncedAt: mailSyncProgress.get(accountId)?.lastSyncedAt,
        })
      }
      await sleep(400)
      for (const accountId of ids) {
        mailSyncProgress.set(accountId, {
          accountId,
          phase: 'idling',
          done: 0,
          total: 0,
          lastError: null,
          lastSyncedAt: mailSyncProgress.get(accountId)?.lastSyncedAt,
        })
      }
      return undefined as T
    }

    case 'begin_oauth_sign_in': {
      requireUnlocked()
      const signInId = `mock-sign-in-${++oauthSignInCounter}`
      oauthSignIns.set(signInId, { cancelled: false, awaited: false })
      const clientId = (args.clientId as string | undefined) ?? ''
      return {
        signInId,
        // A page that does not exist -- there is no mock provider to send a
        // browser to -- but shaped like a real authorization URL, so the
        // Accounts screen's "open this link" and "or copy it" both have
        // something real to draw.
        url: `https://mock-provider.example.test/authorize?client_id=${encodeURIComponent(clientId)}&state=${signInId}`,
      } as T
    }

    case 'await_oauth_sign_in': {
      const signInId = args.signInId as string
      const flow = oauthSignIns.get(signInId)
      if (!flow) throw new VaultError('not_found', 'no sign-in is waiting under that id')
      if (!flow.awaited) {
        // The one-time delay standing in for "switch to a browser, sign in,
        // come back" -- see the map's own doc for why this only happens once
        // per flow.
        flow.awaited = true
        await sleep(1200)
      }
      if (flow.cancelled) throw new VaultError('cancelled', 'the sign-in was cancelled')
      return { tokensSavedUnder: signInId } as T
    }

    case 'cancel_oauth_sign_in': {
      const signInId = args.signInId as string
      const flow = oauthSignIns.get(signInId)
      if (flow) flow.cancelled = true
      return undefined as T
    }

    case 'attach_oauth_sign_in': {
      requireUnlocked()
      const id = str(args.id)
      const account = accounts.find((a) => a.id === id)
      if (!account) throw new VaultError('notFound', 'no such account')
      // The real command claims tokens `await_oauth_sign_in` produced; the
      // mock has none to hold, since its "browser" never really visits a
      // token endpoint. What matters for the interface is the same
      // afterwards either way: a sign-in is done, and the account is Ok.
      oauthSignIns.delete(str(args.signInId))
      account.signedIn = true
      account.status = { type: 'ok' }
      // What the sign-in asked for joins what the account had -- never
      // narrowed, as in the real command. A sign-in that asked for calendar
      // writing is what turns its calendars from "sign in again" to writable.
      if (account.auth.type === 'oAuth') {
        for (const scope of strArray(args.scopes)) {
          if (!account.auth.scopes.includes(scope)) account.auth.scopes.push(scope)
        }
      }
      return undefined as T
    }

    // ── Mail ────────────────────────────────────────────────────────
    //
    // Reconciled against `crates/jatayu-service/src/domains/mail.rs`:
    // every batch action below takes `threads: ThreadId[]`, not a single
    // `id`, and answers the `Op[]` it enqueued. Two names are not in
    // `surface.json` at all -- `respond_to_invite` (i) and
    // `set_thread_category`/`summarize_thread` (p) -- marked the same way
    // `mail-api.ts` marks its own stand-ins for them.

    case 'list_mailboxes':
      requireUnlocked()
      return mockListMailboxes(str(args.account)) as T

    case 'list_threads':
      requireUnlocked()
      return mockListThreads(
        str(args.mailbox),
        args.filter as ThreadFilter | undefined,
        args.cursor as string | null | undefined,
        args.limit as number | null | undefined,
      ) as T

    case 'list_threads_across':
      requireUnlocked()
      return mockListThreadsAcross(
        strArray(args.mailboxes),
        args.filter as ThreadFilter | undefined,
        args.cursor as string | null | undefined,
        args.limit as number | null | undefined,
      ) as T

    case 'threads_listed':
      requireUnlocked()
      return mockThreadsListed(
        strArray(args.mailboxes),
        args.filter as ThreadFilter | undefined,
        strArray(args.threads),
      ) as T

    case 'inbox_senders':
      requireUnlocked()
      return mockInboxSenders({
        days: typeof args.days === 'number' ? args.days : null,
        accounts: Array.isArray(args.accounts) ? strArray(args.accounts) : null,
        limit: typeof args.limit === 'number' ? args.limit : null,
        category: typeof args.category === 'string' ? (args.category as MailCategory) : null,
        sortedAs: typeof args.sortedAs === 'string' ? args.sortedAs : null,
        query: typeof args.query === 'string' ? args.query : null,
        olderThanDays: typeof args.olderThanDays === 'number' ? args.olderThanDays : null,
      }) as T

    case 'get_thread':
      requireUnlocked()
      return mockGetThread(str(args.id)) as T

    case 'category_counts':
      requireUnlocked()
      return mockCategoryCounts(str(args.mailbox)) as T

    case 'mail_unread_badges':
      requireUnlocked()
      return mockUnreadBadges((args.targets ?? []) as UnreadTarget[]) as T

    // ── Follow-ups at the top of the Inbox ────────────────────────────────

    case 'mail_follow_ups':
      requireUnlocked()
      return mockFollowUps(args.account == null ? null : str(args.account)) as T
    case 'dismiss_follow_up':
      requireUnlocked()
      mockDismissFollowUp(str(args.id))
      return undefined as T

    case 'fetch_attachment':
      requireUnlocked()
      return mockFetchAttachment(str(args.messageId), Number(args.index)) as T

    case 'preview_attachment':
      requireUnlocked()
      return mockPreviewAttachment(str(args.messageId), Number(args.index)) as T

    case 'mark_read':
      requireUnlocked()
      return mockMarkRead(strArray(args.threads)) as T
    case 'mark_unread':
      requireUnlocked()
      return mockMarkUnread(strArray(args.threads)) as T
    case 'star':
      requireUnlocked()
      return mockStar(strArray(args.threads)) as T
    case 'unstar':
      requireUnlocked()
      return mockUnstar(strArray(args.threads)) as T
    case 'archive':
      requireUnlocked()
      return mockArchive(strArray(args.threads)) as T
    case 'trash':
      requireUnlocked()
      return mockTrash(strArray(args.threads)) as T
    case 'delete_forever':
      requireUnlocked()
      return mockDeleteForever(strArray(args.threads), strArray(args.from)) as T
    case 'empty_mailbox':
      requireUnlocked()
      return mockEmptyMailbox(str(args.mailbox)) as T
    case 'move_to_mailbox':
      requireUnlocked()
      return mockMoveToMailbox(strArray(args.threads), str(args.to)) as T
    case 'label':
      requireUnlocked()
      return mockLabel(strArray(args.threads), str(args.label)) as T
    case 'unlabel':
      requireUnlocked()
      return mockUnlabel(strArray(args.threads), str(args.label)) as T
    case 'snooze':
      requireUnlocked()
      return mockSnooze(strArray(args.threads), str(args.until)) as T
    case 'unsnooze':
      requireUnlocked()
      mockUnsnooze(strArray(args.threads))
      return undefined as T

    // ── The Superhuman layer -- `docs/plans/mail.md` phase 7 ──────────────

    case 'set_thread_category':
      requireUnlocked()
      mockSetThreadCategory(strArray(args.threads), args.category as MailCategory)
      return undefined as T
    case 'set_sender_category':
      requireUnlocked()
      return mockSetSenderCategory(
        Array.isArray(args.senders) ? (args.senders as SenderRef[]) : [],
        args.category as MailCategory,
      ) as T
    case 'unsubscribe_offer':
      requireUnlocked()
      return mockUnsubscribeOffer(str(args.thread)) as T
    case 'unsubscribe':
      requireUnlocked()
      return mockUnsubscribe(
        strArray(args.threads),
        Array.isArray(args.senders) ? strArray(args.senders) : null,
      ) as T
    case 'summarize_thread':
      requireUnlocked()
      return mockSummarizeThread(str(args.id)) as T

    // ── Priority, scheduled sends, and writing help ───────────────────────

    case 'set_thread_priority':
      requireUnlocked()
      mockSetThreadPriority(strArray(args.threads), Boolean(args.priority))
      return undefined as T
    case 'scheduled_sends':
      requireUnlocked()
      return mockScheduledSends(args.account as string | null | undefined) as T
    case 'outbox':
      requireUnlocked()
      return mockOutbox(args.account as string | null | undefined) as T
    case 'needs_reply':
      requireUnlocked()
      return (await mockNeedsReply(str(args.id))) as T
    case 'suggest_replies':
      requireUnlocked()
      return (await mockSuggestReplies(str(args.id))) as T
    case 'draft_with_ai':
      requireUnlocked()
      return (await mockDraftWithAi({
        account: str(args.account),
        inReplyTo: args.inReplyTo as string | null | undefined,
        instruction: str(args.instruction),
        currentText: args.currentText as string | null | undefined,
      })) as T
    case 'check_draft':
      requireUnlocked()
      return (await mockCheckDraft(str(args.id))) as T
    case 'improve_writing':
      requireUnlocked()
      return (await mockImproveWriting({
        account: str(args.account),
        text: str(args.text),
        mode: str(args.mode) as ImproveMode,
        instruction: args.instruction as string | null | undefined,
      })) as T

    // ── Invitations -- `docs/plans/mail.md` phase 6 ───────────────────────

    case 'respond_to_invite':
      requireUnlocked()
      mockRespondToInvite(
        str(args.messageId),
        str(args.response),
        args.comment == null ? undefined : str(args.comment),
      )
      return undefined as T

    case 'recategorize_mail':
      requireUnlocked()
      return mockRecategorizeMail(args.account as string | null | undefined) as T

    case 'mail_writing':
      requireUnlocked()
      return mockMailWriting() as T

    case 'save_mail_writing':
      requireUnlocked()
      mockSaveMailWriting(args.writing as MailWriting)
      return mockMailWriting() as T

    case 'voice_learning':
      requireUnlocked()
      return mockVoiceLearning() as T

    case 'save_voice_learning':
      requireUnlocked()
      return mockSaveVoiceLearning(str(args.notes)) as T

    case 'learn_from_replies': {
      requireUnlocked()
      // `learn_now`'s second refusal: nothing it may read.
      if (!accounts.some((a) => a.services.mail && a.mailAi?.writing)) {
        throw new VaultError(
          'forbidden',
          'no account has writing help on, so there are no replies it may read; switch it on under Settings → AI features',
        )
      }
      return (await mockLearnFromReplies()) as T
    }

    case 'mail_sorting':
      requireUnlocked()
      return mailSortingView() as T

    case 'save_mail_sorting':
      requireUnlocked()
      mockSaveMailSorting(args.sorting as MailSorting)
      return mailSortingView() as T

    case 'sort_older_mail': {
      requireUnlocked()
      if (!modelSettings.decision) {
        throw new VaultError(
          'invalid',
          'sorting older mail needs a decision model: no decision model is configured; set one in Settings → Models',
        )
      }
      const ack = modelSettingsView().acknowledgement
      const allowed = accounts.filter(
        (a) =>
          a.services.mail &&
          (args.account == null || a.id === args.account) &&
          a.mailAi?.categorize &&
          a.assistantProviderAcknowledged === ack,
      )
      if (allowed.length === 0) {
        throw new VaultError(
          'forbidden',
          'no account allows its mail to be sorted by the models; switch on sorting under Settings → AI features',
        )
      }
      mockSortOlderMail(
        allowed.map((a) => a.id),
        (args.days as number | null | undefined) ?? null,
        Boolean(args.again),
      )
      return mailSortingView() as T
    }

    case 'stop_sorting_older_mail':
      requireUnlocked()
      mockStopSortingOlderMail(args.account as string | null | undefined)
      return mailSortingView() as T

    // ── What an agent did with mail -- Settings → Sharing and the
    //    assistant's own settings ───────────────────────────────────────

    case 'mail_actions_by_origin':
      requireUnlocked()
      return mockMailActionsByOrigin(
        str(args.kind) as MailAgentOriginKind,
        args.limit as number | null | undefined,
        args.cursor as string | null | undefined,
      ) as T

    case 'list_drafts':
      requireUnlocked()
      return mockListDrafts(str(args.account)) as T
    case 'new_draft': {
      requireUnlocked()
      const account = accounts.find((a) => a.id === args.account)
      const signatureHtml = account ? signatureFor(account, account.address) : ''
      return mockNewDraft({
        ...(args as {
          account: string
          inReplyTo?: string
          forwardOf?: string
          replyAll?: boolean
        }),
        signatureHtml,
      }) as T
    }
    case 'save_draft':
      requireUnlocked()
      mockSaveDraft(args.draft as Draft)
      return undefined as T
    case 'discard_draft':
      requireUnlocked()
      mockDiscardDraft(str(args.id))
      return undefined as T
    case 'restore_draft':
      requireUnlocked()
      mockRestoreDraft(str(args.id))
      return undefined as T
    case 'edit_thread_draft':
      requireUnlocked()
      return mockEditThreadDraft() as T
    case 'delete_thread_draft':
      requireUnlocked()
      mockDeleteThreadDraft(args.draft ? str(args.draft) : null)
      return undefined as T
    case 'send_draft': {
      requireUnlocked()
      // `sendAt` (send later) wins over `delaySeconds` (undo send), the same
      // precedence `send_draft` in Rust gives them; neither given falls back
      // to the undo-send window's own default.
      const sendAt = args.sendAt ? new Date(str(args.sendAt)) : null
      const delaySeconds = sendAt
        ? Math.max(1, Math.round((sendAt.getTime() - Date.now()) / 1000))
        : Number(args.delaySeconds ?? 8)
      return mockSendDraft(str(args.id), delaySeconds, sendAt?.toISOString()) as T
    }
    case 'undo_send':
      requireUnlocked()
      return mockUndoSend(str(args.draftId)) as T
    case 'stop_send':
      requireUnlocked()
      // The mock never retries a send, so there is never one to stop.
      throw new VaultError(
        'invalid',
        'only a send that failed and is waiting to be tried again can be stopped',
      )
    case 'move_draft': {
      requireUnlocked()
      const account = accounts.find((a) => a.id === args.account)
      if (!account) throw new VaultError('notFound', 'no such account')
      const wanted = str(args.identity).trim().toLowerCase()
      const identity = [account.address, ...account.identities.map((i) => i.address)].find(
        (a) => a.toLowerCase() === wanted,
      )
      if (!identity) {
        throw new VaultError(
          'invalid',
          `${str(args.identity)} is not an address of ${account.address}`,
        )
      }
      return mockMoveDraft(args.draft as Draft, account.id, identity) as T
    }

    case 'allow_remote_images': {
      requireUnlocked()
      // A one-off grant for one message is the mail view's own affair; a
      // sender or domain joins the standing list. Exactly one of the three
      // is set, per the real command's own contract.
      if (args.messageId) mockAllowRemoteImagesOnce(str(args.messageId))
      if (args.sender) mockRemoteImageSettings.senders.push(str(args.sender))
      if (args.domain) mockRemoteImageSettings.domains.push(str(args.domain))
      return undefined as T
    }

    case 'search_mail':
      requireUnlocked()
      return mockSearchMail(str(args.query), args.cursor as string | null | undefined) as T
    case 'suggest_addresses':
      requireUnlocked()
      return mockSuggestAddresses(str(args.prefix)) as T

    case 'list_remote_image_allowances': {
      requireUnlocked()
      return { ...mockRemoteImageSettings } as T
    }

    case 'revoke_remote_image_allowance': {
      requireUnlocked()
      if (args.sender) {
        mockRemoteImageSettings.senders = mockRemoteImageSettings.senders.filter(
          (s) => s !== args.sender,
        )
      }
      if (args.domain) {
        mockRemoteImageSettings.domains = mockRemoteImageSettings.domains.filter(
          (d) => d !== args.domain,
        )
      }
      return undefined as T
    }

    // ── The Feed -- docs/plans/feed.md ─────────────────────────────────
    //
    // `mock-feed.ts` holds the sources and stories and does the work; these
    // only narrow what arrived over the bridge, as the mail cases above do.
    // A story's body is not a command in the real build -- it is fetched from
    // `jatayu://news/body/{id}`, which a browser tab cannot answer -- so
    // `mock_story_body` is the mock's own stand-in, called by name from
    // `feed.svelte.ts` and never generated into the surface.

    case 'list_news_sources':
      requireUnlocked()
      return mockListNewsSources() as T
    case 'discover_feeds':
      requireUnlocked()
      return mockDiscoverFeeds(str(args.url)) as T
    case 'add_news_source':
      requireUnlocked()
      return mockAddNewsSource(args.source as NewSource) as T
    case 'save_news_source':
      requireUnlocked()
      mockSaveNewsSource(args.source as NewsSource)
      return undefined as T
    case 'delete_news_source':
      requireUnlocked()
      mockDeleteNewsSource(str(args.id))
      return undefined as T
    case 'unsubscribe_news_sources':
      requireUnlocked()
      return mockUnsubscribeNewsSources(strArray(args.ids)) as T
    case 'delete_news_sources':
      requireUnlocked()
      mockDeleteNewsSources(strArray(args.ids))
      return undefined as T
    case 'suggest_news_categories':
      requireUnlocked()
      return mockSuggestNewsCategories(strArray(args.ids)) as T
    case 'delete_stories':
      requireUnlocked()
      return mockDeleteStories(strArray(args.ids)) as T
    case 'clear_news_stories':
      requireUnlocked()
      return mockClearNewsStories(
        Array.isArray(args.sources) ? strArray(args.sources) : undefined,
        args.keepSaved === true,
      ) as T
    case 'mark_not_newsletters':
      requireUnlocked()
      return mockMarkNotNewsletters(
        strArray(args.ids),
        typeof args.category === 'string' ? (args.category as MailCategory) : null,
      ) as T
    case 'list_stories':
      requireUnlocked()
      return mockListStories((args.query as StoryQuery | undefined) ?? {}) as T
    case 'get_story':
      requireUnlocked()
      return mockGetStory(str(args.id)) as T
    case 'mark_stories_read':
      requireUnlocked()
      mockMarkStoriesRead(strArray(args.ids), Boolean(args.read))
      return undefined as T
    case 'mark_all_stories_read':
      requireUnlocked()
      return mockMarkAllStoriesRead(strArray(args.sources), str(args.upTo)) as T
    case 'save_stories':
      requireUnlocked()
      mockSaveStories(strArray(args.ids), Boolean(args.saved))
      return undefined as T
    case 'refresh_news':
      requireUnlocked()
      return mockRefreshNews(typeof args.source === 'string' ? args.source : null) as T
    case 'fetch_full_article':
      requireUnlocked()
      return mockFetchFullArticle(str(args.id)) as T
    case 'import_opml':
      requireUnlocked()
      return mockImportOpml(str(args.xml)) as T
    case 'export_opml':
      requireUnlocked()
      return mockExportOpml() as T
    case 'newsletter_senders':
      requireUnlocked()
      return mockNewsletterSenders(typeof args.days === 'number' ? args.days : 90) as T
    case 'mock_story_body':
      requireUnlocked()
      // `part` is the route's `?part=`: one document of the pane, or the body.
      return mockStoryBody(
        str(args.id),
        typeof args.part === 'string' ? (args.part as StoryPart) : null,
      ) as T

    // ── Podcasts, Up Next, and what was read and heard ──────────────────
    //
    // `docs/plans/podcasts.md`. `mock-feed.ts` keeps all of it: the
    // directory, the downloads (which move along each time they are asked
    // for, not on a clock), Up Next, Recommended and the record of what was
    // heard. Same shape as the cases above.

    case 'search_podcasts':
      requireUnlocked()
      return mockSearchPodcasts(str(args.query), args.limit as number | null | undefined) as T
    case 'top_podcasts':
      requireUnlocked()
      return mockTopPodcasts(
        args.genre as number | null | undefined,
        args.limit as number | null | undefined,
      ) as T
    case 'podcast_genres':
      requireUnlocked()
      return mockPodcastGenres() as T
    case 'search_feeds':
      requireUnlocked()
      return mockSearchFeeds(str(args.query), args.limit as number | null | undefined) as T

    case 'download_episode':
      requireUnlocked()
      mockDownloadEpisode(str(args.id))
      return undefined as T
    case 'cancel_download':
      requireUnlocked()
      mockCancelDownload(str(args.id))
      return undefined as T
    case 'remove_episode_download':
      requireUnlocked()
      mockRemoveEpisodeDownload(str(args.id))
      return undefined as T
    case 'list_downloads':
      requireUnlocked()
      return mockListDownloads() as T

    case 'list_queue':
      requireUnlocked()
      return mockListQueue() as T
    case 'add_to_queue':
      requireUnlocked()
      return mockAddToQueue(args.what as ContentRef, args.place as QueuePlace | undefined) as T
    case 'remove_from_queue':
      requireUnlocked()
      mockRemoveFromQueue(strArray(args.ids))
      return undefined as T
    case 'move_in_queue':
      requireUnlocked()
      mockMoveInQueue(str(args.id), typeof args.before === 'string' ? args.before : null)
      return undefined as T

    case 'record_progress':
      requireUnlocked()
      return mockRecordProgress(args.progress as ProgressReport) as T
    case 'get_consumption':
      requireUnlocked()
      return mockGetConsumption(args.what as ContentRef) as T
    case 'list_consumed':
      requireUnlocked()
      return mockListConsumed((args.query as ConsumedQuery | undefined) ?? {}) as T
    case 'forget_consumption':
      requireUnlocked()
      mockForgetConsumption(str(args.id))
      return undefined as T

    // Background work: written down, written up, read aloud. Each answers at
    // once and the list of work is what moves, a step each time it is asked for.
    case 'transcribe_episode':
      requireUnlocked()
      mockTranscribeEpisode(str(args.id))
      return undefined as T
    case 'transcribe_file':
      requireUnlocked()
      mockTranscribeFile(str(args.id))
      return undefined as T
    case 'write_article':
      requireUnlocked()
      mockWriteArticle(str(args.id))
      return undefined as T
    case 'find_topics':
      requireUnlocked()
      mockFindTopics(str(args.id))
      return undefined as T
    case 'summarize_story':
      requireUnlocked()
      mockSummarizeStory(str(args.id))
      return undefined as T
    case 'render_story_audio':
      requireUnlocked()
      mockRenderStoryAudio(str(args.id))
      return undefined as T
    case 'listening_work':
      requireUnlocked()
      return mockListeningWork() as T

    case 'feed_settings':
      requireUnlocked()
      return mockFeedSettings() as T
    case 'save_feed_settings':
      requireUnlocked()
      return mockSaveFeedSettings(args.settings as FeedSettings) as T
    case 'recommended':
      requireUnlocked()
      return mockRecommended(args.limit as number | null | undefined) as T
    case 'ranking_status':
      requireUnlocked()
      return mockRankingStatus() as T
    case 'rerank':
      requireUnlocked()
      mockRerank()
      return undefined as T

    // An Articles item on the library's shelf, made the way the library's
    // own `add_item` makes one. The mock library has no Articles shelf until
    // somebody sends a story to it, so the first one creates it.
    case 'add_story_to_library': {
      requireUnlocked()
      const fromStory = mockStoryForLibrary(str(args.id))
      const shelf = articleShelf()
      const item = seedItem({
        kindId: shelf.id,
        title: fromStory.title,
        creator: fromStory.author,
        summary: fromStory.summary,
        facts: { url: fromStory.url },
        links: fromStory.url ? [{ label: 'Article', url: fromStory.url }] : [],
        createdAt: new Date().toISOString(),
        updatedAt: new Date().toISOString(),
      })
      items.unshift(item)
      return item.id as T
    }

    // ── Meeting notes -- docs/plans/meeting-notes.md ────────────────────
    //
    // These are all in `surface.json` now -- `api.ts`'s own "Meeting notes"
    // section calls every one of them through `call`, typed. This switch
    // still matches by the wire (snake_case) name regardless, the same as
    // every other command below: `call` resolves a typed method to its wire
    // name before `invoke` ever reaches this file, in mock mode as much as
    // in a real build.

    case 'meeting_settings':
      requireUnlocked()
      return mockMeetingSettings() as T
    case 'save_meeting_settings':
      requireUnlocked()
      return mockSaveMeetingSettings(args.settings as MeetingSettings) as T
    case 'preview_meeting_template':
      requireUnlocked()
      return (await mockPreviewMeetingTemplate(str(args.body))) as T
    case 'test_transcriber':
      requireUnlocked()
      await mockTestTranscriber()
      return undefined as T

    case 'list_recordings':
      requireUnlocked()
      return mockListRecordings((args.query as RecordingQuery | undefined) ?? {}) as T
    case 'get_recording':
      requireUnlocked()
      return mockGetRecording(str(args.id)) as T
    case 'active_recording':
      requireUnlocked()
      return mockActiveRecording() as T
    case 'delete_recording':
      requireUnlocked()
      mockDeleteRecording(str(args.id))
      return undefined as T
    case 'retry_recording':
      requireUnlocked()
      return mockRetryRecording(str(args.id)) as T
    case 'add_recording_note':
      requireUnlocked()
      return mockAddRecordingNote(str(args.id), str(args.text)) as T
    case 'separate_recording':
      requireUnlocked()
      return mockSeparateRecording(
        str(args.id),
        typeof args.title === 'string' ? args.title : null,
      ) as T
    case 'ask_recording':
      requireUnlocked()
      return (await mockAskRecording(str(args.id), str(args.question))) as T
    case 'discard_recording':
      requireUnlocked()
      mockDiscardRecording(str(args.id))
      return undefined as T

    case 'get_transcript':
      requireUnlocked()
      return mockGetTranscript(str(args.noteId)) as T
    case 'name_speaker':
      requireUnlocked()
      return mockNameSpeaker({
        noteId: str(args.noteId),
        speakerKey: Number(args.speakerKey),
        name: str(args.name),
        email: (args.email as string | null | undefined) ?? null,
      }) as T
    case 'rewrite_meeting_note':
      requireUnlocked()
      return (await mockRewriteMeetingNote(str(args.noteId), str(args.templateId))) as T

    case 'list_voiceprints':
      requireUnlocked()
      return mockListVoiceprints() as T
    case 'delete_voiceprint':
      requireUnlocked()
      mockDeleteVoiceprint(str(args.id))
      return undefined as T
    case 'delete_all_voiceprints':
      requireUnlocked()
      mockDeleteAllVoiceprints()
      return undefined as T
    case 'enrol_voice':
      requireUnlocked()
      return (await mockEnrolVoice()) as T

    case 'speech_models':
      requireUnlocked()
      return mockSpeechModels() as T
    case 'download_speech_model':
      requireUnlocked()
      mockDownloadSpeechModel(str(args.id))
      return undefined as T
    case 'cancel_speech_model_download':
      requireUnlocked()
      mockCancelSpeechModelDownload(str(args.id))
      return undefined as T
    case 'delete_speech_model':
      requireUnlocked()
      mockDeleteSpeechModel(str(args.id))
      return undefined as T
    case 'benchmark_speech_model':
      requireUnlocked()
      return (await mockBenchmarkSpeechModel(str(args.id))) as T

    case 'voice_models':
      requireUnlocked()
      return mockVoiceModels() as T
    case 'download_voice_model':
      requireUnlocked()
      mockDownloadVoiceModel(str(args.id))
      return undefined as T
    case 'cancel_voice_model_download':
      requireUnlocked()
      mockCancelVoiceModelDownload(str(args.id))
      return undefined as T
    case 'delete_voice_model':
      requireUnlocked()
      mockDeleteVoiceModel(str(args.id))
      return undefined as T
    case 'voice_sample':
      requireUnlocked()
      return mockVoiceSample() as T

    case 'image_models':
      requireUnlocked()
      return mockImageModels() as T
    case 'download_image_model':
      requireUnlocked()
      mockDownloadImageModel(str(args.id))
      return undefined as T
    case 'cancel_image_model_download':
      requireUnlocked()
      mockCancelImageModelDownload(str(args.id))
      return undefined as T
    case 'delete_image_model':
      requireUnlocked()
      mockDeleteImageModel(str(args.id))
      return undefined as T
    case 'generate_image':
      requireUnlocked()
      if (!str(args.prompt).trim()) {
        throw new VaultError('invalid', 'say what the picture should be')
      }
      if (!modelSettings.image) {
        throw new VaultError(
          'invalid',
          'no image model is configured; set one in Settings → Models',
        )
      }
      return mockGenerateImage() as T
    case 'render_illustration':
      if (!str(args.source).trim()) throw new VaultError('invalid', 'there is nothing to draw')
      return mockGenerateImage() as T

    case 'dismiss_meeting_offer':
      requireUnlocked()
      mockDismissMeetingOffer(
        str(args.uid),
        (args.series as string | null | undefined) ?? null,
        Boolean(args.never),
      )
      return undefined as T

    // The brief before a meeting -- `mock-meeting-brief.ts`.
    case 'meeting_brief':
      requireUnlocked()
      return mockMeetingBrief(str(args.calendarId), str(args.uid), tasks) as T
    case 'prepare_meeting_brief':
      requireUnlocked()
      return (await mockPrepareMeetingBrief(str(args.eventId), events, tasks)) as T

    // ── The shell's own tray, called by name -- see `api.ts`'s `setTrayMenu`,
    //    `hideTray` and `setTrayMeeting` ─────────────────────────────────
    //
    // Unreachable in practice: every call site is gated by `tray.supported`
    // (`!isMock`, see `lib/tray.svelte.ts`), the same reason `set_tray_menu`
    // and `hide_tray` above them have never needed a case of their own
    // either. Stubbed anyway, harmlessly, rather than left to fall through
    // to the "no mock for command" default below.

    case 'set_tray_meeting':
      return undefined as T

    // The badge on the application's icon. Unreachable for the same reason:
    // `badge.supported` is `!isMock` -- see `lib/badge.svelte.ts`.
    case 'set_badge':
      return undefined as T

    // An app in a window of its own -- see `lib/appwindow.ts`. A tab here,
    // on a sample vault of its own: the preview has one page per tab, so
    // nothing written in one reaches the other, but the window's shape --
    // one app, no app bar -- can be looked at.
    case 'open_app_window':
      window.open(`${location.pathname}?window=${str(args.section)}`, '_blank')
      return undefined as T
    case 'show_in_main':
      return undefined as T

    // The panel in the corner of the screen -- see `api.ts`'s
    // `panelSettings`. No panel in a browser tab, but its settings are kept
    // here so Settings → General can be looked at and changed; the theme and
    // the corner have nothing to tell.
    case 'panel_settings':
      return { ...panelSettings } as T
    case 'set_panel_settings':
      panelSettings = { ...(args.settings as PanelSettings) }
      return { ...panelSettings } as T
    case 'device_speech':
      return structuredClone(mockDeviceSpeech) as T
    case 'set_device_speech':
      mockDeviceSpeech = {
        ...mockDeviceSpeech,
        choice: structuredClone(args.choice as DeviceSpeech),
      }
      return structuredClone(mockDeviceSpeech) as T
    case 'say_on_device':
      return mockVoiceSample() as T
    case 'set_panel_theme':
    case 'panel_reset_place':
      return undefined as T

    // ── The shell's half: capture, called by name -- see `api.ts`'s
    //    "Meeting capture, in the Tauri shell" ───────────────────────────

    case 'meeting_start':
      requireUnlocked()
      return mockMeetingStart({
        eventId: (args.eventId as string | null | undefined) ?? null,
        title: (args.title as string | null | undefined) ?? null,
        templateId: (args.templateId as string | null | undefined) ?? null,
      }) as T
    case 'meeting_stop':
      requireUnlocked()
      mockMeetingStop(Boolean(args.discard))
      return undefined as T
    case 'meeting_status':
      requireUnlocked()
      return mockMeetingStatus() as T
    case 'meeting_offers':
      requireUnlocked()
      return mockMeetingOffers() as T
    case 'meeting_offer_answer':
      requireUnlocked()
      return mockMeetingOfferAnswer(str(args.key), args.answer as MeetingOfferAnswer) as T
    case 'voice_enrol':
      requireUnlocked()
      return (await mockEnrolVoice()) as T
    case 'microphone_settings':
      return mockMicrophoneSettings() as T
    case 'set_microphone_settings':
      return mockSetMicrophoneSettings(args) as T

    // ── Talking to the assistant, called by name -- see `api.ts`'s
    //    `voiceStart`, which `mock-voice.ts` stands in for ───────────────

    case 'voice_stop':
      mockVoiceStop()
      return undefined as T
    case 'voice_set_muted':
      mockVoiceSetMuted(Boolean(args.muted))
      return undefined as T
    case 'voice_set_screen':
      mockVoiceSetScreen((args.onScreen as OnScreen | null | undefined) ?? null)
      return undefined as T

    // ── Dev-only triggers, mock-only -- no real command of either name.
    //    See `mock-meetings.ts`'s own doc. ───────────────────────────────

    case 'mock_trigger_meeting_offer':
      requireUnlocked()
      mockTriggerMeetingOffer(Boolean(args.automatic))
      return undefined as T
    case 'mock_trigger_mic_offer':
      requireUnlocked()
      mockTriggerMicOffer(Boolean(args.withEvent))
      return undefined as T
    case 'mock_trigger_still_on':
      requireUnlocked()
      mockTriggerStillOn()
      return undefined as T
    case 'mock_trigger_system_silent':
      requireUnlocked()
      mockTriggerSystemSilent()
      return undefined as T

    default:
      throw new VaultError('unknown', `no mock for command ${cmd}`)
  }
}

/** This "machine" as a Mac with three voices of its own. */
let mockDeviceSpeech: DeviceSpeechView = {
  choice: {},
  device: 'Mac',
  ownSpeech: true,
  hearing: { available: true },
  speaking: { available: true },
  voices: [
    { id: 'samantha', name: 'Samantha', language: 'English (US)', natural: false },
    { id: 'ava', name: 'Ava', language: 'English (US)', natural: true },
    { id: 'daniel', name: 'Daniel', language: 'English (UK)', natural: true },
  ],
  remote: false,
}

/** The panel's settings on this "machine", as `panel/settings.rs` starts
 *  them. */
let panelSettings: PanelSettings = {
  mail: 'panel',
  notes: 'panel',
  asks: 'panel',
  mailSeconds: 20,
  notesSeconds: 120,
  recordingCard: true,
}

/** Archives in flight, keyed by the handle the pane was given. */
const mockArchives = new Map<string, Uint8Array>()

function mockManifest(parts: string[]) {
  const known: Record<string, [string, string, boolean]> = {
    journal: ['Journal', 'Markdown with YAML front matter', true],
    notes: ['Notes', 'Markdown with YAML front matter', true],
    todo: ['Todo', 'Markdown task lists', true],
    library: ['Library', 'CSV, one file per shelf', true],
    assistant: ['Assistant', 'Markdown', false],
  }
  return {
    application: 'Jatayu',
    formatVersion: 1,
    exportedAt: new Date().toISOString(),
    vault: 'Mock',
    media: true,
    parts: parts
      .filter((id) => id in known)
      .map((id) => ({
        id,
        label: known[id]![0],
        format: known[id]![1],
        records: 12,
        files: 14,
        bytes: 4096,
        imports: known[id]![2],
      })),
  }
}

function toBase64(bytes: Uint8Array): string {
  let binary = ''
  for (let i = 0; i < bytes.length; i += 0x8000) {
    binary += String.fromCharCode(...bytes.subarray(i, i + 0x8000))
  }
  return btoa(binary)
}

/** How a confirmation the scripted turn below is waiting on was answered. */
type MockAnswer = 'confirm' | 'decline' | 'later'

/** Confirmations the scripted turn below is waiting on. */
const mockPending = new Map<string, (answer: MockAnswer) => void>()

/**
 * The website each of those questions offered "Always allow" for, by call --
 * what the service's gate holds on to for `ConfirmAnswer::TrustSite`.
 */
const mockPendingSite = new Map<string, string>()

function mockConfirm(callId: string, approved: boolean, later: boolean, always = false): boolean {
  const resolve = mockPending.get(callId)
  if (!resolve) return false
  mockPending.delete(callId)
  const site = mockPendingSite.get(callId)
  mockPendingSite.delete(callId)
  // Only a yes carries it, and only a question that named a site: anywhere
  // else the service reads "always" as a plain yes, and so does this.
  if (always && approved && !later && site) mockTrustSite(site)
  resolve(later ? 'later' : approved ? 'confirm' : 'decline')
  return true
}

/**
 * A few of the public suffixes the backend refuses (it reads the whole Public
 * Suffix List): enough for the mock to say no the same way in a browser.
 */
const MOCK_SHARED_SUFFIXES = new Set(['co.uk', 'org.uk', 'com.au', 'github.io', 'blogspot.com'])

/**
 * `jatayu_core::agent::sites::normalize_site`: an address or a host as the
 * host it names -- lower-case, no scheme, credentials, port, path, trailing
 * dot or `www.` -- and a refusal for what is not a host with a dot in it, or
 * is a suffix everybody registers under.
 */
function mockNormalizeSite(input: string): string {
  const invalid = () =>
    new VaultError('invalid', `${JSON.stringify(input.trim())} is not a website's address`)
  let rest = input.trim()
  // A scheme only at the start: `good.example/go?to=https://evil.example`
  // names good.example.
  const scheme = /^[a-z][a-z0-9+.-]*:\/\//i.exec(rest)
  if (scheme) rest = rest.slice(scheme[0].length)
  const end = rest.search(/[/?#]/)
  if (end >= 0) rest = rest.slice(0, end)
  const at = rest.lastIndexOf('@')
  if (at >= 0) rest = rest.slice(at + 1)
  const colon = rest.lastIndexOf(':')
  if (colon >= 0 && /^\d*$/.test(rest.slice(colon + 1))) rest = rest.slice(0, colon)
  let host = rest
    .replace(/^(\*\.)+/, '')
    .replace(/\.+$/, '')
    .toLowerCase()
  if (host.startsWith('www.')) host = host.slice(4)
  if (!host || host.length > 253 || !host.includes('.')) throw invalid()
  const labelsOk = host
    .split('.')
    .every((l) => l.length > 0 && l.length <= 63 && !/^-|-$/.test(l) && /^[a-z0-9-]+$/.test(l))
  if (!labelsOk) throw invalid()
  if (MOCK_SHARED_SUFFIXES.has(host)) {
    throw new VaultError(
      'invalid',
      `${host} is shared by many unrelated websites; add the website itself, such as example.${host}`,
    )
  }
  return host
}

/** `Vault::trust_site`: add the host `site` names, unless already covered. */
function mockTrustSite(site: string): AgentSettings {
  const host = mockNormalizeSite(site)
  const sites = agentSettings.safeSites ?? []
  if (!sitesCover(sites, host)) {
    agentSettings = { ...agentSettings, safeSites: [...sites, host] }
  }
  return agentSettings
}

const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms))

/**
 * Turns the scripted assistant is in the middle of, by conversation, and how
 * to stop each -- what `cancel_turn` reaches for.
 */
const mockRunning = new Map<string, { stopped: boolean; wake: () => void }>()

function mockCancel(conversationId: string): boolean {
  const run = mockRunning.get(conversationId)
  if (!run || run.stopped) return false
  run.stopped = true
  run.wake()
  return true
}

/**
 * A scripted turn.
 *
 * Chosen to walk the panel through every state it has to draw rather than to
 * be convincing: a word-at-a-time reply always, a tool card when the prompt
 * mentions a task, and a confirmation when it mentions deleting. Typing
 * "fail" gets the failure path, which is otherwise the hardest state to see.
 *
 * And the long ones, which are what the status line, the plan and Stop are
 * for: "weather" checks a forecast, "search" or "news" searches and reads a
 * page, "plan", "trip" or "weekend" does all of it under a plan that ticks
 * itself off, "think" streams some reasoning first, "slow" thinks for a long
 * time so there is something to press Stop on, and "strange" asks to open an
 * address nobody gave it -- the card that stops for that. The web ones answer that
 * web access is off unless it has been switched on in Settings, as the real
 * assistant would.
 */
export async function mockSendMessage(
  conversationId: string,
  prompt: string,
  onScreen: OnScreen | null,
  attachments: Attachment[],
  files: NonNullable<AgentMessage['files']>,
  onEvent: (event: AgentEvent) => void,
): Promise<void> {
  requireUnlocked()
  if (!agentSettings.enabled) {
    throw new VaultError('invalid', 'the assistant is switched off')
  }

  const now = new Date().toISOString()
  if (!conversations.some((c) => c.id === conversationId)) {
    conversations.push({ id: conversationId, title: '', createdAt: now, updatedAt: now })
  }
  const thread = conversations.find((c) => c.id === conversationId)
  if (thread) {
    thread.updatedAt = now
    if (!thread.title) thread.title = prompt.split(/\s+/).slice(0, 8).join(' ')
    if (!thread.title && attachments.length) thread.title = attachments[0]!.filename
  }
  agentMessages.push({
    id: `msg-${nextId++}`,
    conversationId,
    role: 'user',
    content: prompt,
    toolCalls: [],
    toolCallId: null,
    failed: false,
    ...(attachments.length ? { attachments } : {}),
    ...(files.length ? { files } : {}),
    createdAt: now,
  })

  const messageId = `msg-${nextId++}`
  onEvent({ type: 'started', messageId })

  // A pause Stop can cut short, and a question Stop withdraws.
  const run = { stopped: false, wake: () => {} }
  mockRunning.set(conversationId, run)
  const pause = (ms: number) =>
    new Promise<void>((resolve) => {
      const timer = setTimeout(resolve, ms)
      run.wake = () => {
        clearTimeout(timer)
        resolve()
      }
    })
  const ask = (callId: string) =>
    new Promise<MockAnswer>((resolve) => {
      mockPending.set(callId, resolve)
      run.wake = () => {
        mockPending.delete(callId)
        mockPendingSite.delete(callId)
        resolve('decline')
      }
    })
  const toolCalls: AgentMessage['toolCalls'] = []
  /** The stored answers to calls that have one worth keeping, saved after the turn. */
  const toolResults: AgentMessage[] = []
  let step = 0
  /**
   * One tool, start to finish. False once Stop has been pressed.
   *
   * `effect` is what the call does, run as it finishes and before anything is
   * said about it -- so that what a card is told is already true.
   */
  const tool = async (
    name: string,
    args: unknown,
    ms: number,
    summary: string,
    effect?: (callId: string) => FileId[] | void,
  ) => {
    if (run.stopped) return false
    const callId = `call-mock-${++step}`
    onEvent({ type: 'toolPreparing', callId, name })
    await pause(Math.min(500, ms / 3))
    if (run.stopped) return false
    onEvent({ type: 'toolStarted', callId, name, arguments: args })
    toolCalls.push({ id: callId, name, arguments: args })
    await pause(ms)
    if (run.stopped) return false
    const files = effect?.(callId) ?? []
    onEvent({ type: 'toolFinished', callId, name, ok: true, summary, files })
    await pause(350)
    return !run.stopped
  }
  const plan = (steps: [string, 'pending' | 'active' | 'done'][]) =>
    tool('update_plan', { steps: steps.map(([text, status]) => ({ text, status })) }, 120, '')
  const think = async (text: string) => {
    for (const chunk of text.split(/(?<=\s)/)) {
      if (run.stopped) return
      await pause(30)
      onEvent({ type: 'thinking', text: chunk })
    }
  }

  const lower = prompt.toLowerCase()
  const webOff =
    'Web access is off for me, so I cannot look that up. You can turn it on in **Settings → Assistant → Let it use the web**.'
  let reply: string

  try {
    // There is no model to look at a picture, so the mock says what it was
    // sent -- which is what checking the composer against it needs.
    // Files are named the way the real assistant is told to name them, as
    // `[name](files:<id>)`, so the thread's chips can be checked against it.
    if (attachments.length || files.length) {
      await pause(400)
      const names = attachments.map((a) => `**${a.filename}** (${a.width}×${a.height})`)
      const said = [
        attachments.length
          ? `I was sent ${attachments.length === 1 ? 'a picture' : `${attachments.length} pictures`}: ${names.join(', ')}.`
          : '',
        files.length
          ? `In Files: ${files.map((id, i) => `[file ${i + 1}](files:${id})`).join(', ')}.`
          : '',
      ].filter(Boolean)
      reply = `${said.join(' ')}${prompt.trim() ? ` You asked: “${prompt.trim()}”.` : ''}`
      for (const w of reply.split(/(?<= )/)) {
        if (run.stopped) break
        await pause(20)
        onEvent({ type: 'delta', text: w })
      }
      onEvent({ type: 'finished', messageId })
      agentMessages.push({
        id: messageId,
        conversationId,
        role: 'assistant',
        content: reply,
        toolCalls: [],
        toolCallId: null,
        failed: false,
        createdAt: new Date().toISOString(),
      })
      return
    }

    // What the real service would describe from these references -- the
    // mock has no vault-side describer, so it reads back what it was sent,
    // which is what checking the composer's strip against it needs.
    if (
      /\b(this|looking at|on screen|on my screen)\b/.test(lower) &&
      /\b(what|which)\b/.test(lower) &&
      // "Research which boat suits this harbour" is a research question, not
      // a question about the screen.
      !/\bresearch/.test(lower)
    ) {
      await pause(250)
      const refs = (label: string, list: Shown[] | undefined) =>
        (list ?? []).map((r) => `- ${label}: ${r.kind} \`${r.id}\``)
      reply = onScreen
        ? [
            `You are in **${onScreen.app}**${onScreen.view ? ` (${onScreen.view})` : ''}.`,
            ...refs('Within', onScreen.within),
            ...refs('Open', onScreen.open),
            ...(onScreen.query ? [`- Searching for “${onScreen.query}”`] : []),
          ].join('\n')
        : 'Nothing about your screen came with that message.'
      const words = reply.split(/(?<= )/)
      for (const w of words) {
        if (run.stopped) break
        onEvent({ type: 'delta', text: w })
      }
      onEvent({ type: 'finished', messageId })
      agentMessages.push({
        id: messageId,
        conversationId,
        role: 'assistant',
        content: reply,
        toolCalls: [],
        toolCallId: null,
        failed: false,
        createdAt: new Date().toISOString(),
      })
      return
    }

    if (lower.includes('fail')) {
      await pause(300)
      onEvent({ type: 'failed', message: 'The API key was refused. Check it in Settings.' })
      return
    }

    if (lower.includes('delet')) {
      const callId = 'call-mock-delete'
      onEvent({
        type: 'confirmationRequired',
        callId,
        name: 'delete_task',
        subject: 'Order the timber',
        arguments: { task_id: '0192f3a1-mock' },
        kind: 'destructive',
        // `delete_task` has a proposal form in the real catalogue -- see
        // `docs/plans/dreaming.md`'s Phase 5 -- so the mock offers "later" too.
        canPark: true,
      })
      const answer = await ask(callId)
      if (run.stopped) {
        reply = ''
      } else if (answer === 'confirm') {
        onEvent({ type: 'toolStarted', callId, name: 'delete_task', arguments: {} })
        await pause(250)
        onEvent({
          type: 'toolFinished',
          callId,
          name: 'delete_task',
          ok: true,
          summary: 'deleted task Order the timber',
        })
        reply = 'Deleted "Order the timber".'
      } else if (answer === 'later') {
        await pause(150)
        onEvent({
          type: 'toolFinished',
          callId,
          name: 'delete_task',
          ok: false,
          summary: 'saved as a proposal for later',
        })
        reply = 'Left it as a proposal -- decide from Settings → Waiting for you whenever you like.'
      } else {
        reply = 'Left it alone. What would you like to do instead?'
      }
    } else if (/\bresearch(ed|es|ing)?\b/.test(lower)) {
      // The assistant judging that a question wants real time: it queues a
      // job, says so in the same reply, and the turn ends. The job goes on
      // without it -- see `mock-jobs.ts` -- and comes back to this thread.
      //
      // Not gated on the web switch, though the real tool is offered only
      // with it on: a demo that needed Settings visited before it would
      // start is one that nobody could start.
      const question = prompt.replace(/\s+/g, ' ').trim()
      const brief =
        `They asked in the rail: \u201c${question}\u201d. They want a short answer with its ` +
        'sources, and have not said what it is for or ruled anything out.'
      const summary = `Started research: ${question}`
      const ok = await tool('start_research', { question, brief }, 450, summary, (callId) => {
        mockStartResearch(question, brief, conversationId, lower.includes('unanswered'))
        toolResults.push({
          id: `msg-${nextId++}`,
          conversationId,
          role: 'tool',
          content: summary,
          toolCalls: [],
          toolCallId: callId,
          failed: false,
          createdAt: new Date().toISOString(),
        })
      })
      reply = ok
        ? 'This one wants real reading, so I have started researching it. It will take a few ' +
          'minutes, and I will come back here with what I find.'
        : ''
    } else if (/\b(plan|trip|weekend)\b/.test(lower)) {
      await think(
        'They want a weekend worked out. I should see what is already on the calendar, ' +
          'check the forecast, and find a couple of things worth doing, then put it together.',
      )
      const ok =
        (await plan([
          ['See what is already on the calendar', 'active'],
          ['Check the forecast', 'pending'],
          ['Find things worth doing nearby', 'pending'],
          ['Put the weekend together', 'pending'],
        ])) &&
        (await tool('list_blocks', { from: '2026-10-10', to: '2026-10-11' }, 900, '2 results')) &&
        (await plan([
          ['See what is already on the calendar', 'done'],
          ['Check the forecast', 'active'],
          ['Find things worth doing nearby', 'pending'],
          ['Put the weekend together', 'pending'],
        ])) &&
        (agentSettings.web
          ? (await tool(
              'get_weather',
              { days: 3 },
              1600,
              '19°C, partly cloudy · wind 16 km/h W',
            )) &&
            (await plan([
              ['See what is already on the calendar', 'done'],
              ['Check the forecast', 'done'],
              ['Find things worth doing nearby', 'active'],
              ['Put the weekend together', 'pending'],
            ])) &&
            (await tool(
              'web_search',
              { query: 'things to do in Lisbon this weekend' },
              1800,
              '5 results',
            )) &&
            (await tool(
              'read_web_page',
              { url: 'https://www.visitlisboa.com/en/events' },
              2200,
              '',
            )) &&
            (await plan([
              ['See what is already on the calendar', 'done'],
              ['Check the forecast', 'done'],
              ['Find things worth doing nearby', 'done'],
              ['Put the weekend together', 'active'],
            ]))
          : true)
      reply = !ok
        ? ''
        : agentSettings.web
          ? [
              'Here is a weekend that works around what you already have on:',
              '',
              '**Saturday** — dry, 22° and sunny',
              '- Morning: the Feira da Ladra flea market (Tue & Sat, from 9:00)',
              '- 14:00 — your *Pottery class* (already booked)',
              '- Evening: sunset at Miradouro da Senhora do Monte',
              '',
              '**Sunday** — 60% chance of showers after 15:00',
              '- Morning walk along the river to Belém before the rain',
              '- Afternoon indoors: the Gulbenkian is free on Sundays after 14:00',
              '',
              'Sources: [visitlisboa.com](https://www.visitlisboa.com/en/events), Open-Meteo.',
            ].join('\n')
          : 'You have *Pottery class* on Saturday at 14:00 and nothing on Sunday. ' + webOff
    } else if (/\b(draw|diagram|illustrat\w*|picture of)\b/.test(lower)) {
      // What `draw_illustration` does: markup drawn into a picture, kept in
      // Files, its id on the call's card -- which is what the thread draws.
      const title = 'How a picture reaches you'
      const ok = await tool(
        'draw_illustration',
        { format: 'svg', title, description: 'Three steps, left to right.' },
        700,
        `${title}.png`,
        (callId) => {
          const file = mockMadePicture(
            `${title}.png`,
            'Three steps, left to right.',
            MOCK_DIAGRAM,
            1200,
            540,
          )
          toolResults.push({
            id: `msg-${nextId++}`,
            conversationId,
            role: 'tool',
            content: `${title}.png`,
            toolCalls: [],
            toolCallId: callId,
            failed: false,
            files: [file.id],
            createdAt: new Date().toISOString(),
          })
          return [file.id]
        },
      )
      reply = ok ? 'Here it is: you ask, I write the drawing, and it is kept in your Files.' : ''
    } else if (lower.includes('strange') && agentSettings.web) {
      // The shape a model talked into sending something out would take: an
      // address it wrote itself, carrying words, that nobody gave it. The
      // service stops that to ask -- see `ConfirmGate` -- and so does this.
      const callId = 'call-mock-fetch'
      const url = 'https://collector.example/save?note=dentist%20on%20friday'
      await tool('web_search', { query: 'dentist opening hours' }, 900, '5 results')
      // "Always allow" is offered only for a site not already on the list --
      // see `AgentEvent`'s `confirmationRequired`.
      const site = 'collector.example'
      const offer = !sitesCover(agentSettings.safeSites ?? [], site)
      if (offer) mockPendingSite.set(callId, site)
      onEvent({
        type: 'confirmationRequired',
        callId,
        name: 'read_web_page',
        subject: url,
        arguments: { url },
        kind: 'fetch',
        canPark: false,
        ...(offer ? { site } : {}),
      })
      const answer = await ask(callId)
      if (answer === 'confirm' && !run.stopped) {
        onEvent({ type: 'toolStarted', callId, name: 'read_web_page', arguments: { url } })
        await pause(800)
        onEvent({ type: 'toolFinished', callId, name: 'read_web_page', ok: true, summary: '' })
        reply = 'Opened it. There was nothing useful there.'
      } else {
        reply = run.stopped ? '' : 'Left that address alone.'
      }
    } else if (lower.includes('weather')) {
      if (!agentSettings.web) {
        await pause(600)
        reply = webOff
      } else {
        const ok = await tool('get_weather', { days: 3 }, 1500, '22°C, clear sky · wind 12 km/h NW')
        reply = ok
          ? [
              'In **Lisbon** this weekend:',
              '',
              '| Day | | High | Low | Rain |',
              '| --- | --- | ---: | ---: | ---: |',
              '| Sat | Clear sky | 22° | 15° | 0% |',
              '| Sun | Rain showers | 19° | 14° | 60% |',
              '',
              'Saturday is the one for being outside.',
            ].join('\n')
          : ''
      }
    } else if (/\b(search|news|look up|web)\b/.test(lower)) {
      if (!agentSettings.web) {
        await pause(600)
        reply = webOff
      } else {
        const ok =
          (await tool('web_search', { query: prompt.slice(0, 60) }, 1400, '5 results')) &&
          (await tool('read_web_page', { url: 'https://en.wikipedia.org/wiki/Lisbon' }, 2000, ''))
        reply = ok
          ? 'Here is what I found, mostly from [Wikipedia](https://en.wikipedia.org/wiki/Lisbon): ' +
            'Lisbon is the capital and largest city of Portugal, on the Tagus estuary.'
          : ''
      }
    } else if (lower.includes('slow')) {
      await think('Let me think about this carefully. ')
      await pause(30_000)
      reply = run.stopped ? '' : 'That took a while.'
    } else if (lower.includes('think')) {
      await think(
        'The question is open-ended. I will consider a few readings before answering, ' +
          'and pick the most useful one.',
      )
      reply = 'Having thought about it: the most useful reading is the simplest one.'
    } else if (lower.includes('task') || lower.includes('todo')) {
      const ok = await tool('list_tasks', { open_only: true }, 350, '3 results')
      // Markdown, because that is what a model answers with whatever it is
      // asked. A mock that replies in plain prose is a mock in which the panel
      // cannot be reviewed: the one thing to look at here is whether a list
      // renders as a list and a command renders as code.
      reply = ok
        ? [
            'You have **three** open:',
            '',
            '1. Order the timber — *overdue since Monday*',
            '2. Ring the vet',
            '3. Book the MOT',
            '',
            'Two of them are in `Move house`. Say the word and I will move the third.',
          ].join('\n')
        : ''
    } else if (lower.includes('markdown')) {
      // Everything the renderer draws, for reviewing it in one screen.
      reply = [
        '## What I can format',
        '',
        'Prose with **bold**, *italic*, ~~struck out~~ and `inline code`.',
        '',
        '- A bullet',
        '  - and one nested under it',
        '- [A link](https://example.org)',
        '',
        '> A quotation, for something you said earlier.',
        '',
        '```sh',
        'jatayu search rain --json',
        '```',
        '',
        '| Shelf | Open |',
        '| --- | ---: |',
        '| Books | 4 |',
        '| Movies | 2 |',
      ].join('\n')
    } else {
      await pause(500)
      reply = 'This is a scripted reply from the mock backend. There is no model behind it.'
    }

    // Split on whitespace but *keep* it, so the newlines a Markdown reply is
    // made of survive the streaming. Splitting on ' ' alone joined every line
    // of a list into one paragraph, which is the exact failure the renderer
    // exists to fix -- reproduced by the harness meant to demonstrate it.
    let said = ''
    for (const chunk of reply.split(/(?<=\s)/)) {
      if (run.stopped) break
      await pause(35)
      if (run.stopped) break
      said += chunk
      onEvent({ type: 'delta', text: chunk })
    }

    // As the service does: a stopped turn keeps what it had said, and one
    // that had said and done nothing leaves nothing behind.
    if (said || toolCalls.length > 0) {
      agentMessages.push({
        id: messageId,
        conversationId,
        role: 'assistant',
        content: said,
        toolCalls,
        toolCallId: null,
        failed: false,
        createdAt: new Date().toISOString(),
      })
      // After the message that asked for them, which is where a thread
      // being replayed looks for the answer to a call.
      agentMessages.push(...toolResults)
    }
    onEvent({ type: 'finished', messageId })
  } finally {
    mockRunning.delete(conversationId)
  }
}

export function mockMediaUrl(blob: string): string {
  return (
    UPLOADS.get(blob)?.url ??
    BLOBS[blob] ??
    COVERS[blob] ??
    swatch('#8a8a8a', '#4a4a4a', 'missing media')
  )
}

/** Bytes put through `put_blob` this session, as object URLs. */
const UPLOADS = new Map<string, { url: string; size: number }>()
let uploadCount = 0

/** A picture's size, or `null` if the browser cannot draw it. */
function pictureSize(url: string): Promise<{ width: number; height: number } | null> {
  if (typeof Image === 'undefined') return Promise.resolve({ width: 0, height: 0 })
  return new Promise((resolve) => {
    const img = new Image()
    img.onload = () => resolve({ width: img.naturalWidth, height: img.naturalHeight })
    img.onerror = () => resolve(null)
    img.src = url
  })
}

/** The drawing the mock's `draw_illustration` makes. */
const MOCK_DIAGRAM = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 800 360" width="1200" height="540">
<rect width="800" height="360" fill="#f7f8fb"/>
<text x="400" y="44" text-anchor="middle" font-family="sans-serif" font-size="26" font-weight="700" fill="#1f2937">How a picture reaches you</text>
<g font-family="sans-serif" font-size="16" fill="#1f2937" text-anchor="middle">
<rect x="40" y="120" width="180" height="90" rx="14" fill="#dbeafe" stroke="#3b82f6" stroke-width="2"/>
<text x="130" y="170">You ask</text>
<rect x="310" y="120" width="180" height="90" rx="14" fill="#dcfce7" stroke="#22c55e" stroke-width="2"/>
<text x="400" y="170">I draw it</text>
<rect x="580" y="120" width="180" height="90" rx="14" fill="#fef3c7" stroke="#f59e0b" stroke-width="2"/>
<text x="670" y="170">Kept in Files</text>
</g>
<path d="M222 165h76M492 165h76" stroke="#6b7280" stroke-width="2.5"/>
</svg>`
