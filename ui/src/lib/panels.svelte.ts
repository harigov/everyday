// Which window-level panel is open.
//
// Three pieces of state that belong to the window rather than to any one
// app, and that more than one thing needs to set: the app bar opens
// settings, so does a shortcut, and so does the assistant's own "not set up
// yet" screen. Passing a callback down three component trees to say so is
// how a boolean ends up existing twice.
//
// Deliberately not part of `app`: nothing here survives anything or touches
// the vault. Settings *does* have to be cleared when the vault locks, though
// -- it used to be a dialog that simply unmounted along with everything else
// behind the lock screen, but it is a page drawn in the panes now, the way
// any other app is (see `App.svelte`), and relying on an incidental unmount
// to also forget which tab was open is how somebody unlocks and lands back
// in Settings instead of whatever they were doing before. `App.svelte`
// clears it explicitly with `app.onLock`.

import { api } from './api'
import { pinned } from './appwindow'

/**
 * The settings page's tabs.
 *
 * A list as well as a type, for the one caller that cannot be typed: a
 * window of one app asking the main window to open Settings at a tab, which
 * arrives as a string over the shell. See `appwindow.ts`.
 */
export const SETTINGS_TABS = [
  'general',
  'profile',
  'accounts',
  // Which model each size of work runs on -- application settings, not the
  // assistant's, though the assistant is the main thing that asks one.
  'models',
  // What the models are used for, for the whole application: mail's
  // categorising and drafting, the small model's quick asks, writing help
  // and voice typing anywhere on this computer. See AiFeaturesPanel.
  'ai',
  // The categories a decision model sorts mail into -- under AI features,
  // with the switch that turns categorising on.
  'sorting',
  // What the person says about how mail is written for them, beside it.
  'writing',
  'assistant',
  // The assistant's standing work, drawn under its own tab -- see
  // `assistant.svelte.ts`'s `Pane`, which is these four by name.
  'runs',
  'routines',
  // The morning, evening and weekly briefs: routines the application owns,
  // edited here rather than in Routines -- see BriefSettingsPanel and
  // `docs/plans/briefs.md`.
  'briefs',
  'memory',
  'proposals',
  // Not one of `assistant.svelte.ts`'s four panes -- skills are managed only
  // from Settings, never drawn in the Assistant app's own nav -- so it gets
  // its own branch in `SettingsView.svelte` rather than joining `Pane`.
  'skills',
  // The assistant reached from a chat app on another device -- bot accounts
  // on a server the person runs, listed and edited in `ChatLinksPanel`.
  'chat',
  // The Plaid keys a person brings for Money -- see `docs/plans/money.md`.
  'money',
  // This computer's screen time -- whether it records, what it is called,
  // the GNOME and browser extensions -- and the vault's retention. See
  // `docs/plans/screentime.md`.
  'screentime',
  // Where the files folder is, which apps keep their files sealed in the
  // vault, how long the trash keeps what is in it, and bringing older
  // pictures in. See `docs/plans/files.md`.
  'files',
  // What the Feed does with podcasts -- what downloads, how long it is kept,
  // when it is transcribed -- how Recommended is ranked, Up Next and the
  // player. See FeedSettingsPanel and `docs/plans/podcasts.md`.
  'feed',
  // Where health data comes from -- the phone's automations, an Apple
  // export -- how it is shown, and the food database key. See
  // `docs/plans/health.md`.
  'health',
  'meetings',
  // The shapes an entry, a note or a meeting's notes start from -- one list
  // for all three. See TemplatesPanel.
  'templates',
  // Settings for the Contacts shelf's catch-ups -- see KeepInTouchPanel.
  'keepintouch',
  // The other services the assistant may use through their MCP servers, and
  // what it may do with each of their tools -- see ConnectionsPanel.
  'connections',
  // Everything the assistant tells the person, from every source, through
  // one router: what needs an answer, what was said lately, the standing
  // requests ("keep me posted by voice until I'm back") and how each source
  // reaches them. See NoticesPanel and `docs/plans/notices.md`.
  'notices',
  // Sealed copies of the vault, to a folder or a bucket, on a schedule --
  // beside Data, which is the vault's contents taken out unsealed. See
  // BackupPanel.
  'backup',
  'data',
  // What was deleted lately and can still be put back, from every app. See
  // RecentlyDeleted.
  'trash',
  'vault',
  // Administering a server that holds several people's vaults: who is on it,
  // invitations, devices, the shared models, backups and usage. Drawn only on
  // a connection to such a server from a computer that holds an
  // administrator's token -- see `admin.svelte.ts`.
  'server',
] as const
export type SettingsTab = (typeof SETTINGS_TABS)[number]

export function isSettingsTab(raw: string | null | undefined): raw is SettingsTab {
  return SETTINGS_TABS.includes(raw as SettingsTab)
}

class Panels {
  /** Which settings tab is showing, or `null` when the dialog is closed. */
  settings = $state<SettingsTab | null>(null)
  /**
   * A part of that tab to show first -- "sharing" in Vault, say -- for
   * whatever opened it to name; the tab takes it and clears it. `null` is
   * the tab's own choice.
   */
  settingsPart = $state<string | null>(null)
  /** The keyboard shortcut sheet. */
  shortcuts = $state(false)
  /**
   * The command palette.
   *
   * Its own flag rather than a mode of the shortcut sheet, though the two read
   * the same table. The sheet answers "what can I press"; the palette answers
   * "do this thing", and one of them is a reference and the other is a verb.
   */
  palette = $state(false)

  openSettings(tab: SettingsTab = 'general', part: string | null = null) {
    // A window of one app has no Settings of its own: the main window comes
    // forward with them open. See `appwindow.ts`.
    if (pinned) {
      void api.showInMain({ settings: tab, part }).catch(() => {})
      return
    }
    this.shortcuts = false
    this.palette = false
    this.settingsPart = part
    this.settings = tab
  }

  openPalette() {
    this.shortcuts = false
    this.palette = true
  }

  closePalette() {
    this.palette = false
  }

  closeSettings() {
    this.settings = null
  }

  toggleShortcuts() {
    this.palette = false
    this.shortcuts = !this.shortcuts
  }

  /**
   * Set while the help sheet is asking which shortcuts apply.
   *
   * Without it the sheet is empty of everything interesting. Nearly every
   * binding is gated on "no dialog is over the window", the sheet *is* a
   * dialog, and so the one screen whose entire job is to list the shortcuts
   * was the one screen on which none of them applied. It listed the five
   * with a modifier and nothing else.
   *
   * Deliberately *not* `$state`, and that is not an optimisation. The sheet
   * raises this while it is rendering its rows, and writing reactive state
   * from inside a render is what Svelte answers with
   * `effect_update_depth_exceeded` -- which does not merely fail to draw the
   * sheet: it takes the whole reactive graph down with it, so every button
   * in the window stops responding until the app is reloaded. Nothing draws
   * from this flag, so nothing needs to be told when it moves.
   */
  listing = false

  /**
   * Is anything modal on screen?
   *
   * Settings does not count any more -- it is a page, not a dialog, so it
   * must not stop the app-switching keys or the palette the way a real
   * dialog does. Only the shortcut sheet is left here, and only while it is
   * not the one asking this question itself (`panels.listing`); see
   * `shortcuts.svelte.ts`'s own `dialogOpen`, which is what the shortcut
   * handler actually asks, for the rest of what counts -- the confirmation
   * sheets and the like that this store has never known about.
   */
  get modal(): boolean {
    return this.shortcuts && !this.listing
  }
}

export const panels = new Panels()
