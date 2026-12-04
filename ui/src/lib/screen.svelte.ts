// What is on screen right now, and what the bar at the top searches.
//
// Two questions every app answers for itself through `apps.ts` -- see
// `AppModule.onScreen` and `AppModule.search` -- asked from the one module
// that may import every store to hand them over. `apps.ts` cannot (see its
// header on the import cycle that would close), and neither the composer
// nor the bar should have to know which stores exist.
//
// Settings is the one thing answered here rather than by an app: it is drawn
// where the open app would be, not over it, so while it is showing the app
// underneath is not on screen at all -- even though `app.section` still
// names it, so that closing Settings goes back there.

import { APPS, type AppDeps, type AppSearch } from './apps'
import { calendar } from './calendar.svelte'
import { feed } from './feed.svelte'
import { files } from './files.svelte'
import { health } from './health.svelte'
import { library } from './library.svelte'
import { mail } from './mail.svelte'
import { money } from './money.svelte'
import { notes } from './notes.svelte'
import type { Seen, Showing } from './onscreen'
import { overview } from './overview.svelte'
import { panels, type SettingsTab } from './panels.svelte'
import { player } from './player.svelte'
import { reader } from './reader.svelte'
import { screentime } from './screentime.svelte'
import { app } from './state.svelte'
import { todo } from './todo.svelte'
import type { OnScreenApp } from './types'

const deps: AppDeps = {
  app,
  notes,
  todo,
  calendar,
  library,
  mail,
  feed,
  money,
  screentime,
  files,
  health,
  overview,
}

/** Each Settings tab, as the model is told it. Not the drawn labels, which
 *  live with their icons in `SettingsView.svelte`; these only need to say
 *  which page it is. */
const SETTINGS_PAGES: Record<SettingsTab, string> = {
  general: 'the General tab',
  profile:
    'the About you tab, their profile, areas, what matters to them this month, week and today, and the days the assistant leaves them be',
  accounts: 'the Accounts tab',
  briefs: 'the Briefs tab, when each brief comes, what it covers and where it goes',
  sorting: 'the Mail sorting tab, the categories their mail is sorted into',
  writing: 'the Mail writing tab, how they want mail written for them to sound',
  models: 'the Models tab, which model each kind of work runs on',
  ai: 'the AI features tab, what the models are used for: mail sorting and drafting, the quick asks in each app, writing help and voice typing',
  notices:
    'the Notices tab, what needs their answer, what they were told lately, their standing requests and how each source reaches them',
  assistant:
    "the Assistant tab, the assistant's own settings, including dreaming and whether, when and how hard it reaches out to them",
  runs: "the list of what the assistant did on its own, with today's contacts and its next look",
  routines: "the assistant's routines",
  memory: 'what the assistant remembers about them, and its picture of their life',
  proposals: 'the proposals waiting for them to accept or decline',
  skills: "the assistant's skills",
  chat: 'the Chat tab, where the assistant is reached from a chat app',
  money: 'the Money tab, where the keys for linking banks through Plaid are kept',
  screentime:
    'the Screen time tab, whether this computer records which app or site is in use, and how',
  files:
    'the Files tab, where the files folder is, which apps keep their files encrypted, and how long the trash keeps them',
  feed: 'the Feed tab, what podcasts download and keep, how Recommended is ranked, and the player',
  health:
    'the Health tab, where health data comes from and the units and goals it is shown against',
  meetings: 'the Meetings tab',
  templates:
    'the Templates tab, the shapes their journal entries, notes and meeting notes start from',
  keepintouch: 'the Keeping in touch tab, how often to keep up with people',
  connections:
    'the Connections tab, the services (Slack, Linear, GitHub, …) the assistant can use and what each tool may do',
  backup: 'the Backup tab, where sealed copies of the vault go and how the last one went',
  data: 'the Data tab, import and export',
  trash: 'the Recently deleted tab, what they deleted lately and can still put back',
  vault: 'the Vault tab',
  server:
    "the Server tab, for whoever runs a shared server: the people on it, their devices, the shared models and each person's use of them",
}

/** `list` with every reference already in `told` taken out, and the rest
 *  recorded there: one record named by two lists is told once. */
function untold(list: Seen[] | undefined, told: Set<string>): Seen[] {
  return (list ?? []).filter((s) => {
    const key = `${s.kind}:${s.id}`
    if (told.has(key)) return false
    told.add(key)
    return true
  })
}

/**
 * What the app says it shows, with the document in the reader added to it.
 *
 * The reader is on the stage over whichever app it was opened from, so it is
 * not any one app's to describe -- Files, the library and the assistant's own
 * page all open it. What is open comes first, most specific first: the
 * document, then whatever the app itself had open. The item it was opened
 * from goes with what holds it, outermost first, unless the app already has
 * it open. Where in the document they are rides along as `reader`.
 */
function withReader(showing: Showing): Showing {
  const at = reader.at
  if (at === null || !reader.shown) return showing
  const mine = reader.showing
  const told = new Set<string>()
  const open = untold([...(mine.open ?? []), ...(showing.open ?? [])], told)
  const within = untold([...(showing.within ?? []), ...(mine.within ?? [])], told)
  return { ...showing, open, within, reader: at }
}

/**
 * Which app is in front of them, and what it shows.
 *
 * What is playing goes with every app, Settings included: a recording is
 * what they are talking about whichever page it is playing under. It is the
 * player's to say, not an app's -- the player outlives each of them -- so it
 * is added here, as the reader is.
 */
export function onScreenNow(): { app: OnScreenApp; showing: Showing } {
  const playing = player.playingAt()
  if (panels.settings !== null) {
    return { app: 'settings', showing: { view: SETTINGS_PAGES[panels.settings], playing } }
  }
  return { app: app.section, showing: { ...withReader(APPS[app.section].onScreen(deps)), playing } }
}

/** What the bar searches: the open app's own search, or `null` -- Settings
 *  included, which has nothing to search. */
export function searchNow(): AppSearch | null {
  if (panels.settings !== null) return null
  return APPS[app.section].search(deps)
}
