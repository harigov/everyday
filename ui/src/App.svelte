<script lang="ts">
  import { untrack } from 'svelte'
  import { api, isWeb, mobileShell, onSaveAndClose } from './lib/api'
  import { closesOnBack, details, phone } from './lib/phone.svelte'
  import { appleKeyboard } from './lib/platform'
  import { keysLabel } from './lib/keys'
  // The stores, then the components, rather than the two interleaved.
  //
  // Importing a store is also what *constructs* it, and construction is what
  // registers its lock and flush hooks with `app`. So every app's store is
  // named here even when this file has nothing else to say to it -- those are
  // the side-effect imports below, and they are the reason a lock writes out a
  // half-typed note belonging to an app this component never mentions.
  //
  // App bar order first, then what every app shares, then the window's own.
  import { app } from './lib/state.svelte'
  import { APPS } from './lib/apps'
  import { pinned } from './lib/appwindow'
  import './lib/notes.svelte'
  import { todo } from './lib/todo.svelte'
  import { calendar } from './lib/calendar.svelte'
  import { library } from './lib/library.svelte'
  import './lib/mail.svelte'
  import { feed } from './lib/feed.svelte'
  import './lib/player.svelte'
  import './lib/upnext.svelte'
  import { money } from './lib/money.svelte'
  import { screentime } from './lib/screentime.svelte'
  import { files } from './lib/files.svelte'
  import { health, type HealthQuestion } from './lib/health.svelte'
  import { phoneSync } from './lib/phonesync.svelte'
  import { assistant } from './lib/assistant.svelte'
  import { proposals } from './lib/proposals.svelte'
  import { purpose } from './lib/purpose.svelte'
  import { quick } from './lib/quick.svelte'
  import { reader } from './lib/reader.svelte'
  import { tracking } from './lib/tracking.svelte'
  import { agent } from './lib/agent.svelte'
  import { live } from './lib/live.svelte'
  import { meetings } from './lib/meetings.svelte'
  import { menu } from './lib/menu.svelte'
  import { notify } from './lib/notify.svelte'
  import { panels } from './lib/panels.svelte'
  import { hintFor, shortcuts } from './lib/shortcuts.svelte'
  import { sidebar } from './lib/sidebar.svelte'
  import { tray } from './lib/tray.svelte'
  import { badge } from './lib/badge.svelte'
  // And the stores that only a view reaches. The views are loaded when first
  // shown (`lib/views.svelte.ts`); their stores are constructed here all the
  // same, for the reason above.
  import './lib/backup.svelte'
  import './lib/chat.svelte'
  import './lib/connections.svelte'
  import './lib/dictation.svelte'
  import './lib/transfer.svelte'
  import { hearWheelWhen } from './lib/wheel'
  import { reloadForNewBuild, views, type ViewKey } from './lib/views.svelte'
  import AppBar from './components/AppBar.svelte'
  import BottomBar from './components/BottomBar.svelte'
  import Sidebar from './components/Sidebar.svelte'
  // Each app's view, Settings and the shortcut sheet are not imported here:
  // they are loaded when first shown. See `lib/views.svelte.ts`.
  import LockScreen from './components/LockScreen.svelte'
  import RecoveryCode from './components/RecoveryCode.svelte'
  import Setup from './components/Setup.svelte'
  import Onboarding from './components/onboarding/Onboarding.svelte'
  import ErrorScreen from './components/ErrorScreen.svelte'
  import Logo from './components/Logo.svelte'
  import Notices from './components/Notices.svelte'
  import Toasts from './components/Toasts.svelte'
  import IncomingCall from './components/IncomingCall.svelte'
  import { startCallsAndNotifications } from './lib/calls.svelte'
  import { push } from './lib/push.svelte'
  import MailSendUndo from './components/MailSendUndo.svelte'
  import ContextMenu from './components/ContextMenu.svelte'
  import ChoiceDialog from './components/ChoiceDialog.svelte'
  import ProofDialog from './components/ProofDialog.svelte'
  import ChatPanel from './components/ChatPanel.svelte'
  import Symbol from './components/Symbol.svelte'
  import MeetingOfferBanner from './components/MeetingOfferBanner.svelte'
  import PlayerHost from './components/PlayerHost.svelte'
  import TopBar from './components/TopBar.svelte'
  import WindowControls from './components/WindowControls.svelte'

  void app.start()
  // The app it opens on, fetched while the vault is still being opened.
  // `start` has chosen it already: that part of it runs before its first
  // await.
  views.stage = app.section
  void views.ensure(app.section)
  // Let the Rust shell speak. Its background work -- refreshing subscribed
  // calendars on a timer -- previously had nowhere to report to but the log.
  //
  // The main window's alone, as are the tray, the badge, the assistant's rail
  // and meeting offers: one of each per process, and a window of one
  // app (`appwindow.ts`) posting every notification a second time is two of
  // it.
  if (!pinned) notify.listenToShell()
  // The web app on a phone: its service worker for notifications, and a
  // call or a conversation a tapped notification opened it on. The desktop
  // and phone apps hear calls through the shell's own events instead.
  if (!pinned && isWeb) startCallsAndNotifications(() => push.register())
  // A toast can be quoting an entry title or a project name, which are
  // decrypted contents of the vault. They go when the key does, for the same
  // reason the search index does.
  app.onLock(() => notify.clear())
  // And for the same reason: an open menu is quoting the row it was raised
  // on -- an entry title, a project name -- and those are vault contents.
  app.onLock(() => menu.close(false))
  // Settings is a page in the panes now rather than a dialog that used to
  // simply vanish with everything else behind the lock screen, so closing it
  // has to be said here -- otherwise `panels.settings` survives the lock
  // unchanged and whoever unlocks lands back in Settings instead of back in
  // whatever app they had open. See `panels.svelte.ts`'s own note.
  app.onLock(() => panels.closeSettings())
  // A peeking sidebar is drawn over whatever was open, and an unlock should
  // not find it still out.
  app.onLock(() => sidebar.hide())

  // Notice writes that happened somewhere else. On a local vault that is this
  // window's own commands and it already knows; under server mode it is another
  // machine, and this is what keeps a list from going stale under somebody's
  // cursor.
  live.start()

  if (!pinned) {
    // Put the quick actions in the menu bar, and keep them in step with the
    // vault from here on. What is in it is a filtered view over the one
    // action table, so there is nothing for an app to register first.
    tray.start()

    // The number on the Dock or taskbar icon, if one has been chosen in
    // Settings. The shell counts it; this only tells the shell what to count.
    badge.start()

    // Whether the assistant's rail was showing is remembered across launches:
    // it is a panel somebody either works with or does not, and reopening it
    // every session is as wrong as closing it every session. What it holds is
    // loaded by the panel itself -- see `ensureLoaded`, which also covers the
    // rail still being open after a lock cleared everything behind it.
    // Not on a phone, where the assistant covers the screen: opening the
    // app should not open on a conversation because one was open last time.
    if (!phone.on) agent.restore()
  }

  // A phone's back button closes, in turn, whatever is over the app. See
  // `phone.svelte.ts`.
  closesOnBack(
    () => panels.settings !== null,
    () => panels.closeSettings(),
  )
  closesOnBack(
    () => phone.on && sidebar.peeking,
    () => sidebar.hide(),
  )
  closesOnBack(
    () => phone.on && agent.open && app.section !== 'assistant',
    () => void agent.toggle(),
  )
  // On a phone the assistant's panel covers the app it was opened over, so
  // choosing another app puts it away: it is about the app that was there.
  // (On a desktop it is a rail beside every app and stays.)
  let shownSection = app.section
  $effect(() => {
    const section = app.section
    if (section === shownSection) return
    shownSection = section
    if (phone.on && untrack(() => agent.open)) void agent.toggle()
  })

  // What the sidebar and the stage draw: the app chosen, once its view has
  // loaded, with the one being left kept on screen until then -- a moment at
  // most, see `views.follow`. The app bar and the title follow `app.section`
  // itself, at once.
  $effect.pre(() => {
    const section = app.section
    return untrack(() => views.follow(section))
  })
  const stage = $derived(views.stage)

  /**
   * On web access, reload to pick up the build the server now has; false
   * when this is not web access, or a reload has been tried for this build
   * already. See `reloadForNewBuild`.
   */
  function reloadStale(): boolean {
    return isWeb && reloadForNewBuild(() => app.flushAll())
  }

  /** What the button under a view that could not be loaded does. Asking for
   *  the same chunk again cannot help a page older than the build serving
   *  it, and a browser may answer from the failure it remembers anyway. */
  function retryView(key: ViewKey) {
    if (isWeb) void app.flushAll().then(() => location.reload())
    else views.retry(key)
  }

  // A document being read, Settings and the shortcut sheet are loaded the
  // first time they are asked for, like the apps.
  $effect(() => {
    if (!reader.open) return
    void views.ensure('reader').then(() => {
      if (!reader.open || views.view('reader')) return
      // The reader could not be loaded. Its close buttons are in the part
      // that did not arrive, so it is closed here, or the app it was opened
      // from would stay hidden behind it until the vault locked.
      reader.close()
      if (reloadStale()) return
      notify.error(
        'The reader could not be loaded',
        isWeb ? { action: { label: 'Reload', run: () => retryView('reader') } } : {},
      )
    })
  })
  $effect(() => {
    if (panels.settings !== null) void views.ensure('settings')
  })
  $effect(() => {
    if (panels.shortcuts) void views.ensure('shortcuts')
  })
  const viewKey = $derived<ViewKey>(reader.open && stage === reader.host ? 'reader' : stage)
  // Until the reader has loaded, the app it was opened from goes on showing
  // -- and if it cannot be, until the reader has been closed.
  const View = $derived(
    views.view(viewKey) ?? (viewKey === 'reader' ? views.view(stage) : undefined),
  )
  const Settings = $derived(panels.settings !== null ? views.view('settings') : undefined)
  const Shortcuts = $derived(panels.shortcuts ? views.view('shortcuts') : undefined)

  // A tab on web access can outlive the build that served it, and then
  // cannot load the apps it had not opened yet: it reloads, once, for what
  // is in front of somebody -- not for an app fetched ahead (`views.warm`).
  const unloaded = $derived(
    (!View && views.failed(viewKey)) ||
      (panels.settings !== null && views.failed('settings')) ||
      (panels.shortcuts && views.failed('shortcuts')),
  )
  $effect(() => {
    if (unloaded) untrack(reloadStale)
  })

  // Once the first app has drawn, the ones used most lately are fetched in
  // the window's idle moments, so switching to them waits on nothing.
  $effect(() => {
    if (app.screen === 'main' && views.view(stage)) untrack(() => views.warm(stage))
  })

  // Something opened from an app's list, over it: back shows the list.
  closesOnBack(
    () => panels.settings === null && details.isOpen(app.section),
    () => details.close(app.section),
  )

  // Areas and goals, loaded once the vault is open and reloaded after every
  // unlock.
  //
  // Here rather than inside `state.svelte.ts`, which is where the unlock
  // itself happens: the purpose store reads `app`, so a store `app` also
  // read would be a cycle, and a cycle between two modules that both
  // construct singletons at import time is how a screen ends up blank with
  // one line in the console. This component already imports every store and
  // is where the app-level wiring belongs.
  //
  // Five unrelated places need these to draw a *name* — the picker, the
  // "File under" submenu on four different records, the todo list's
  // group-by, and every purpose chip — so loading on first use would show
  // up as a submenu that is empty the first time it is opened.
  $effect(() => {
    if (app.screen !== 'main') return
    void purpose.load()
    // The vault's trackers, and — on a vault written before they became
    // records — the one migration that cannot be a SQL step, since the old
    // definitions are inside a sealed journal payload no migration can read.
    void tracking.load()
    // Only the number, not the three lists behind it. The app bar draws it in
    // every app, so it must not cost a query per app; the Assistant app loads
    // the rest when it is opened.
    void assistant.refreshCount()
    // The other half of that same badge -- see `proposals.svelte.ts` and the
    // app bar, which adds the two together.
    void proposals.refreshCount()
    // Which quick asks are on. Every capture box in the application reads
    // this to decide whether to offer anything, so loading it on first use
    // would mean the first shelf, the first task and the first note of every
    // session silently got no suggestion.
    void quick.load()
    // The recording pill and the offer banner both need to hear from the
    // shell before either has anything to show; `capabilities.notes` is not
    // known until `app.status` has loaded, which is why this waits for
    // `main` rather than running at import time the way `live.start()` does.
    // A window of one app hears the recording too, not the offers: see
    // `start` itself.
    meetings.start()
    // The phone's own half, on the phone app alone (nothing anywhere else):
    // where its app usage, focus guard and health data stand, and the
    // listener that asks for a sync each time the app comes back to the
    // front. Installed once; asked again after each unlock, since a
    // permission may have been taken away in the system's settings meanwhile.
    void phoneSync.load()
  })

  // Each app tints the window with the accent of whatever it has selected:
  // the journal you are in, the project you are looking at, the shelf you are
  // browsing, or -- for the apps that span every one of those at once -- the
  // vault's own accent.
  //
  // `apps.ts`'s own `accent` per app, rather than a table kept here: that
  // used to be a chain of ternaries with a fallback on the end, which had
  // grown a clause per app and quietly gave any new one the *journal's*
  // accent, which is the one answer that is wrong everywhere.
  const accent = $derived(
    APPS[app.section].accent({ app, todo, library, feed, money, screentime, files, health }),
  )

  // Health's question is the one not already shaped for `ChoiceDialog`: it
  // has one yes and, sometimes, a second ("Delete with its results"), where
  // Money's and Screen time's carry their own `options` and `cancel`. Each
  // answer takes the question down before it runs, whatever the store does
  // after.
  function healthOptions(q: HealthQuestion) {
    const answer = (run: () => Promise<void>) => () => {
      health.question = null
      return run()
    }
    const options = [{ label: q.confirm, danger: true, run: answer(q.run) }]
    if (q.alternative) {
      options.push({ label: q.alternative.label, danger: true, run: answer(q.alternative.run) })
    }
    return options
  }

  // Each app's sidebar folds on its own -- see `sidebar.svelte.ts` -- and a
  // peek belongs to the app it was raised over, so changing app (or opening
  // Settings over it) puts one away.
  // Always, on a phone: there the sidebar is a drawer, out over the app when
  // the top bar's button opens it. See `Sidebar.svelte`.
  const folded = $derived(stage !== 'overview' && (phone.on || sidebar.folded(stage)))
  $effect(() => {
    void app.section
    void panels.settings
    sidebar.hide()
  })

  // Whether the round assistant button is out, which is also what the toasts
  // need to know so they can stand above it rather than on it. Kept on a
  // phone even with the Assistant in the bottom bar: the tab opens the
  // Assistant app, the button a conversation about what is on screen here,
  // and that is the one way to ask about it. Scrolling lists leave room for
  // it at their end (`--fab-clear`).
  const fabShown = $derived(
    !pinned &&
      app.screen === 'main' &&
      agent.supported &&
      !agent.open &&
      app.section !== 'assistant' &&
      panels.settings === null,
  )
  $effect(() => {
    document.documentElement.toggleAttribute('data-fab', fabShown)
    return () => document.documentElement.removeAttribute('data-fab')
  })

  // The button wears the open app's tint, which is not one colour: an app's
  // own `--app-<id>` is drawn light on a dark theme, while a journal's,
  // project's or shelf's colour is whatever was picked, usually dark and
  // saturated. `--fg-on-accent` is right only against `--accent`, so the
  // icon is chosen against the colour actually drawn -- white or dark ink,
  // whichever reads better -- each time the tint or the theme changes.
  let fab = $state<HTMLButtonElement | null>(null)
  let fabInk = $state<string | undefined>(undefined)
  $effect(() => {
    void accent
    void app.shown
    if (!fab) return
    fabInk = inkOn(getComputedStyle(fab).backgroundColor) ?? undefined
  })

  /** White or near-black, whichever has the more contrast on `colour`; null
   *  for a colour the engine cannot draw. A canvas reads any CSS colour --
   *  hex, `oklch()`, a resolved `var()` -- back as plain RGB. */
  function inkOn(colour: string): string | null {
    const g = document.createElement('canvas').getContext('2d')
    if (!g || !colour) return null
    g.fillStyle = colour
    g.fillRect(0, 0, 1, 1)
    const [r = 0, gr = 0, b = 0, a = 0] = g.getImageData(0, 0, 1, 1).data
    if (a === 0) return null
    const lin = (v: number) => {
      const c = v / 255
      return c <= 0.03928 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4
    }
    const lum = 0.2126 * lin(r) + 0.7152 * lin(gr) + 0.0722 * lin(b)
    // #16110a, the dark ink, has a luminance of about 0.006.
    return 1.05 / (lum + 0.05) >= (lum + 0.05) / 0.056 ? '#fff' : '#16110a'
  }

  // What the window is called, for the task switcher and for telling the
  // windows of one app apart from the main one and from each other.
  $effect(() => {
    const open = panels.settings !== null ? 'Settings' : APPS[app.section].label
    document.title = app.screen === 'main' ? `${open} — Jatayu` : 'Jatayu'
  })

  // A rough guess at the first-run wait: past a few seconds on the boot
  // screen, say what it is doing and offer another way out.
  let bootSlow = $state(false)
  $effect(() => {
    bootSlow = false
    if (app.screen !== 'loading') return
    const t = setTimeout(() => (bootSlow = true), 8000)
    return () => clearTimeout(t)
  })

  /**
   * The window's one keyboard handler.
   *
   * It used to be a switch over five modifier combinations here, and a
   * second `<svelte:window>` handler inside `CalendarView` for seven bare
   * letters. Both are now rows in `lib/shortcuts.svelte.ts`, which is the
   * only place a shortcut is declared and the only thing that decides
   * whether one applies -- so a help sheet has somewhere to read from, and
   * two apps cannot quietly claim the same key.
   */
  function onKeydown(e: KeyboardEvent) {
    app.touch()
    shortcuts.press(e)
  }

  /**
   * Write everything outstanding, then let the window close.
   *
   * The shell cancels the close and waits for this, because the old approach
   * -- firing the flushes from `beforeunload` and letting the close proceed
   * -- did not work. A flush is an async round trip to the backend and it
   * lost the race against teardown essentially every time, so up to
   * `AUTOSAVE_MS` of typing went with the window.
   *
   * Two attempts. The first failure is usually the transient kind -- a vault
   * that has just auto-locked, a database busy for a moment -- and the retry
   * costs milliseconds. If the second fails too the shell closes us on its
   * own timer regardless; the alternative is an app that refuses to quit.
   */
  onSaveAndClose(async () => {
    for (let attempt = 0; attempt < 2; attempt++) {
      await app.flushAll()
      if (!app.saveFailing) break
    }
    await api.readyToClose().catch(() => {})
  })

  // Still worth doing on a plain unload -- a dev reload, a webview the shell
  // did not close itself. It cannot be awaited here, so it is a second line
  // of defence behind the handshake above rather than the mechanism.
  function onBeforeUnload() {
    void app.flushAll()
  }

  // A phone puts a page away -- another app, the screen locked -- and may end
  // it there without a word: an iPhone never says `beforeunload`. So what is
  // outstanding, where the player and the reader are among it, is written
  // down as the page goes out of sight and as it is put away. Fired and
  // forgotten, as above; on web access those last reports go with
  // `keepalive` (`web.ts`), so they arrive however the page ends.
  function onPageHide() {
    void app.flushAll()
  }
  function onVisibilityChange() {
    if (document.visibilityState === 'hidden') void app.flushAll()
  }

  // A wheel is somebody being there too (see the window's listeners below),
  // but heard only once the screen timer is half gone: a wheel listener on
  // the window, even a passive one, makes the webview wait for this script
  // before it scrolls anything. See `lib/wheel.ts`.
  $effect(() =>
    hearWheelWhen(
      () => app.wheelWanted(),
      () => app.touch(),
    ),
  )
</script>

<!-- The three that mean somebody is there. `touch` defers the screen lock and,
     on the machine holding the vault, the timer that forgets its key -- so
     every app has to be able to say so, not just the two with an editor in
     them. A press and a wheel cover the apps nobody types prose into:
     dragging a block, working the board, reading down a long entry. The
     wheel's is in the script above, since it cannot be on all the time. -->
<svelte:window
  onkeydown={onKeydown}
  onpointerdown={(e: PointerEvent) => {
    app.touch()
    shortcuts.pointerDown(e.target)
  }}
  onbeforeunload={onBeforeUnload}
  onpagehide={onPageHide}
/>
<svelte:document onvisibilitychange={onVisibilityChange} />

<!-- An app's view, or Settings, that could not be loaded. On web access that
     is most likely a page older than the build now serving it. -->
{#snippet unloadedView(label: string, key: ViewKey)}
  <div class="failed" role="alert">
    <p>Something went wrong showing {label}.</p>
    {#if isWeb}
      <p>Jatayu may have been updated since this page was opened.</p>
    {/if}
    <button class="btn" onclick={() => retryView(key)}>
      {isWeb ? 'Reload the page' : 'Try again'}
    </button>
  </div>
{/snippet}

<!-- Outside the screen switch on purpose: a notification is a fact about
     the application, so it has to arrive on the lock screen and the error
     screen too. Those are the moments something has gone wrong. -->
<Toasts />
<!-- A call ringing the person's phone: over everything, as a phone's own
     call screen is. See `lib/calls.svelte.ts`. -->
<IncomingCall />
<!-- Beside the toasts for the same reason: it is a fact about a message that
     is going out, which outlives leaving the Mail app. -->
<MailSendUndo />
<!-- Also outside the screen switch, and mounted once: there is one context
     menu in the window, and every list opens it through the store. -->
<ContextMenu />
<!-- The password, when a server asks for it again before a change that would
     outlast a paired desktop (see `lib/proof.svelte.ts`). -->
<ProofDialog />
<!-- A calendar event dragged somewhere that has to ask first: which of a
     series it means, or whether its guests are to be told. Here rather than
     in the calendar, because the server can answer after you have gone to
     another app, and a question nobody can see would leave the move waiting
     for ever. It names the event and the new time, so it reads anywhere. -->
{#if calendar.moveQuestion}
  {@const q = calendar.moveQuestion}
  <ChoiceDialog title={q.title} detail={q.detail} options={q.options} oncancel={q.cancel} />
{/if}
<!-- Money's "are you sure": disconnecting a bank, deleting an account, a
     category or transactions typed in. Asked by the store (`money.question`)
     rather than by whichever component pressed the button, so every way to
     the same act -- a menu, a key, the detail pane -- asks the same thing. It
     names what goes, so it reads anywhere. -->
{#if money.question}
  {@const q = money.question}
  <ChoiceDialog title={q.title} detail={q.detail} options={q.options} oncancel={q.cancel} />
{/if}

<!-- Screen time's "are you sure": forgetting an app's or a site's history,
     deleting a category or a stretch of recorded time. Asked by the store
     (`screentime.question`), as Money's is. -->
{#if screentime.question}
  {@const q = screentime.question}
  <ChoiceDialog title={q.title} detail={q.detail} options={q.options} oncancel={q.cancel} />
{/if}

<!-- The Files app's: deleting for good, emptying the trash, forgetting files
     that went missing, deleting an album. Asked by the store
     (`files.question`), so every way to the same act -- a menu, a key, the
     inspector -- asks the same thing. Trashing does not ask: the trash is
     the undo. -->
{#if files.question}
  {@const q = files.question}
  <ChoiceDialog
    title={q.title}
    detail={q.body}
    options={[{ label: q.confirm, danger: q.danger, run: () => files.answer(true) }]}
    oncancel={() => files.answer(false)}
  />
{/if}

<!-- Health's "are you sure": forgetting a stretch of readings, deleting a
     medication, a condition, a meal or a document. Asked by the store
     (`health.question`), as Money's and Screen time's are, and naming what
     goes, so it reads anywhere. -->
{#if health.question}
  {@const q = health.question}
  <ChoiceDialog
    title={q.title}
    detail={q.body}
    options={healthOptions(q)}
    oncancel={() => (health.question = null)}
  />
{/if}

<div class="app" style="--journal-accent: {accent}">
  {#if app.screen !== 'main'}
    <!-- The window's title bar on the screens that have no top bar. Off
         macOS the window has none of its own, so without this strip the
         lock screen could be neither moved nor closed. -->
    <div class="titlebar" data-tauri-drag-region>
      <WindowControls />
    </div>
  {/if}
  {#if app.screen === 'loading'}
    <div class="boot" role="status">
      <div class="mark"><Logo size={40} tile /></div>
      <p class="boot-text">
        {app.remote ? `Connecting to ${app.remote.name}…` : 'Opening your vault…'}
      </p>
      {#if bootSlow}
        <!-- A fresh start, not a second `start()` beside the one still
             waiting: two bootstraps racing would let the slower one move
             the screen after the person had chosen where to go. -->
        <div class="boot-slow">
          <p>This is taking longer than usual.</p>
          <div class="boot-actions">
            <button class="btn" onclick={() => location.reload()}>Try again</button>
          </div>
        </div>
      {/if}
    </div>
  {:else if app.screen === 'error'}
    <ErrorScreen />
  {:else if app.screen === 'setup'}
    <Setup />
  {:else if app.screen === 'onboarding'}
    <Onboarding />
  {:else if app.screen === 'locked'}
    <LockScreen />
  {:else if app.screen === 'recovery' && app.recovery}
    <RecoveryCode code={app.recovery.code} onDone={() => app.finishRecovery()} />
  {:else}
    <!-- Above the panes, not inside one: a conflict or a read-only vault is
         a fact about the whole window, and it must be visible whichever app
         is open. -->
    <div class="shell">
      <!-- First, above the notices: it is the window's title bar as well as
           the bar that searches it: the window controls sit over its
           left end on macOS, and are drawn at its right end elsewhere. -->
      <TopBar />
      <Notices />
      <!-- A phone records nothing, so is offered nothing to record. -->
      {#if !pinned && !mobileShell && app.canShow('notes')}
        <MeetingOfferBanner />
      {/if}
      <div
        class="panes"
        class:pinned
        style:--app={panels.settings === null ? `var(--app-${stage})` : undefined}
      >
        <!-- A window of one app has nothing to switch between. A phone
             switches from the bar along the bottom, below. -->
        {#if !pinned && !phone.on}
          <AppBar />
        {/if}
        <!-- Settings stands in the place the current app's own sidebar and
             view would fill, not over them -- see `SettingsView.svelte`'s
             header comment for why it moved here. It draws its own
             sidebar-shaped nav of tabs, so none of the apps' is shown
             underneath, and `app.section` is left exactly as it was: closing
             Settings (the X, Escape, or choosing a different app) returns to
             whatever was open before. -->
        {#if Settings}
          <Settings />
        {:else if panels.settings !== null && views.failed('settings')}
          <div class="shell-stage">
            {@render unloadedView('Settings', 'settings')}
          </div>
        {:else}
          <!-- The Overview has no sidebar. Its half used to be the widget
               catalogue, a column spent on every visit on a list somebody
               reads when rearranging; that is the Add button's dialog now,
               and the page gets the width. -->
          {#if stage !== 'overview'}
            <!-- Folded, the sidebar is out of the row and a strip along the
                 app's left edge stands in for it: resting the pointer there
                 draws it over the app for a quick choice. The fold button in
                 the strip above does the same. -->
            {#if folded && phone.on && sidebar.peeking}
              <!-- Behind a phone's drawer, over the bars too: a tap
                   outside it puts it away. -->
              <div class="scrim drawer" aria-hidden="true" onclick={() => sidebar.hide()}></div>
            {:else if folded && !phone.on}
              <div
                class="edge"
                aria-hidden="true"
                onpointerenter={(e) => {
                  if (e.pointerType === 'mouse') sidebar.reach()
                }}
                onpointerleave={() => sidebar.release()}
              ></div>
            {/if}
            <Sidebar {folded} />
          {/if}
          <!-- The open app, on the stage: one panel of the frame, the
               sidebar beside it another. See `.shell-stage` in app.css. -->
          <div class="shell-stage">
            <!-- A document being read stands in the place of the open app's
                 view: the sidebar and the assistant's rail stay either side
                 of it. -->
            <!-- One view failing to draw is that view's trouble, not the
                 window's: without this a single thrown error in a render
                 blanks the whole app with nothing to press. -->
            {#key stage}
              <svelte:boundary
                onerror={(e) => console.error(`${APPS[stage].label} failed to draw`, e)}
              >
                {#if View}
                  <View />
                {:else if views.failed(viewKey)}
                  {@render unloadedView(APPS[stage].label, viewKey)}
                {:else}
                  <!-- Its view has not loaded yet, past the moment the last
                       app was kept on screen for it. -->
                  <div class="stage-loading" aria-hidden="true"></div>
                {/if}
                {#snippet failed(_error, reset)}
                  <div class="failed" role="alert">
                    <p>Something went wrong showing {APPS[stage].label}.</p>
                    <button class="btn" onclick={reset}>Try again</button>
                  </div>
                {/snippet}
              </svelte:boundary>
            {/key}
          </div>
        {/if}
        <!-- Last in the row, so it is the right-hand rail whichever app is
             open: the assistant works on every one of them. Except its own,
             where the conversation already has the whole window -- the rail
             there would be the same thread again, narrower. Whether it was
             open is kept, so leaving the Assistant app brings it back. -->
        {#if !pinned && agent.open && agent.supported && app.section !== 'assistant'}
          <ChatPanel />
        {/if}

        <!-- The way in, in the corner of whatever is open.
             It was a button at the foot of the app bar, filed with Settings
             and Lock, and that put it with the vault's controls -- which is
             the one thing it is not. It acts on the app you are looking at,
             about the thing you have selected in it, so it belongs over that
             app rather than in the column that switches between them. In the
             corner it is also findable without being read: a round button in
             the bottom right of a window is the most conventional gesture in
             software, and this is the feature least likely to be discovered
             by anybody hunting through a bar of grey labels. -->
        <!-- Not over Settings either: its corner is where a tab's Save is
             pinned (see `SettingsView.svelte`'s `.save` rule), and there is
             nothing selected on a settings page for it to ask about. -->
        {#if fabShown}
          <button
            class="float"
            bind:this={fab}
            style:color={fabInk}
            onclick={() => void agent.toggle()}
            title="Assistant ({keysLabel(hintFor('assistant:open') ?? 'a', appleKeyboard)})"
            aria-label="Open the assistant"
          >
            <!-- The assistant is Jatayu: its wing, filled, reads at this size where
                 the line drawing reads as a leaf. -->
            <Symbol name="wing" size={22} />
          </button>
        {/if}
      </div>
      {#if !pinned && phone.on}
        <BottomBar />
      {/if}
    </div>

    <!-- The window's one media element, and the player's panel: outside the
         pane switch, so changing app never takes it down and what is playing
         goes on. Only here, once the vault is open -- what it plays is files
         from it -- and gone with the lock, which stops it. -->
    <PlayerHost />

    <!-- Over everything, and outside the pane switch: the shortcut sheet is
         the window's, not any one app's. Settings used to be drawn here
         too, the same way, when it was a dialog; it is one of the panes
         now, with `AppBar` beside it, so it is up inside `.panes` above. -->
    {#if Shortcuts}
      <Shortcuts />
    {/if}

    <!-- What has been pressed, while a sequence is half finished. Small, in
         the corner, and gone in a second: without it, `g` is a keystroke
         that appears to have done nothing. -->
    {#if shortcuts.pending.length > 0}
      <div class="chord" aria-hidden="true">
        {shortcuts.pending.join(' ').toUpperCase()} …
      </div>
    {/if}
  {/if}
</div>

<style>
  .app {
    height: 100%;
  }
  /* Over the screen rather than above it, so each screen keeps its whole
     height and centres its card in the window as before. Transparent: the
     screen's own background runs up to the window's edge. */
  .titlebar {
    position: fixed;
    top: 0;
    left: 0;
    right: 0;
    z-index: 40;
    display: flex;
    align-items: center;
    justify-content: flex-end;
    height: var(--topbar-h);
    padding-right: var(--sp-2);
  }
  /* A column, so a notice takes the height it needs and the panes take the
     rest -- rather than the notice overlaying the interface or pushing it
     off the bottom of the window. */
  .shell {
    display: flex;
    flex-direction: column;
    height: 100%;
  }
  /* The frame's panels in a row: the app bar, the sidebar, the stage the
     open app stands on (`.shell-stage` in app.css, `--surface` -- a step lighter
     than the sidebar and the app bar, which are the margin around the page,
     not more page), and the assistant's rail. No background of its own: the
     window's backdrop shows between the panels when a theme sets them apart
     by `--shell-gap`, and is the frame's colour when it does not. The gap
     runs along the right and the bottom too; the app bar needs none on the
     left, and a window of one app, which has no app bar, takes it there. */
  .panes {
    position: relative;
    display: flex;
    flex: 1;
    min-height: 0;
    gap: var(--shell-gap);
    padding: 0 var(--shell-gap) var(--shell-gap) 0;
    /* How far in from the window's edge the sidebar starts, for what is
       placed over the row rather than in it: the folded sidebar and the
       strip that brings it back. */
    --bar-w: var(--appbar-w);
  }
  .panes.pinned {
    padding-left: var(--shell-gap);
    --bar-w: 0px;
  }

  /* Where a folded sidebar is found again: a strip of the app's left edge,
     beside the app bar, a little wider than a pointer is likely to rest on
     by accident on its way somewhere else. Drawn under the sidebar it
     raises, so once that is out the pointer is over the sidebar itself. */
  .edge {
    position: absolute;
    top: 0;
    bottom: 0;
    left: calc(var(--bar-w) + var(--shell-gap));
    width: 10px;
    z-index: 35;
  }
  .scrim.drawer {
    z-index: 63;
  }
  .stage-loading {
    height: 100%;
    flex: 1;
  }

  /* Above the panes and clear of the window's edge. `fixed` rather than
     absolute inside a pane: every one of the panes scrolls, and a button that
     scrolled away with the list would not be the standing offer it is meant
     to be. */
  .float {
    position: fixed;
    right: var(--sp-6);
    bottom: var(--sp-6);
    z-index: 30;
    display: grid;
    place-items: center;
    width: var(--fab-size);
    height: var(--fab-size);
    border-radius: 50%;
    background: var(--journal-accent, var(--accent));
    color: var(--fg-on-accent);
    box-shadow: var(--shadow-lg);
    transition:
      scale var(--fast) var(--ease),
      box-shadow var(--fast) var(--ease);
  }
  /* With the keyboard up the room above it is for what is being typed, and
     the corner is where an editor's last line and its tools are. */
  :global(:root[data-keyboard]) .float {
    display: none;
  }
  /* Above a phone's bottom bar, in the thumb's corner of the app. */
  :global([data-phone]) .float {
    right: calc(var(--sp-4) + var(--safe-right));
    bottom: calc(var(--bottombar-h) + var(--safe-bottom) + var(--sp-4));
  }
  .float:hover {
    scale: 1.06;
  }
  .float:active {
    scale: 0.97;
  }

  /* At the top, under the strip: the bottom edge is where the toasts and
     the mail send-undo stand, and a pending key sequence lasts a second, so
     it must never sit on either. */
  .chord {
    position: fixed;
    left: 50%;
    top: calc(var(--topbar-h) + var(--sp-3));
    translate: -50% 0;
    z-index: 50;
    padding: var(--sp-2) var(--sp-4);
    border-radius: var(--radius-pill);
    background: var(--float);
    border: 1px solid var(--border);
    box-shadow: var(--shadow);
    font-size: var(--text-sm);
    font-weight: 650;
    letter-spacing: 0.08em;
    color: var(--fg-muted);
  }

  .boot {
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: var(--sp-3);
    height: 100%;
    text-align: center;
  }
  .boot-text {
    margin: 0;
    font-size: var(--text-sm);
    color: var(--fg-muted);
  }
  .boot-slow {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: var(--sp-3);
    font-size: var(--text-sm);
    color: var(--fg-muted);
  }
  .boot-slow p {
    margin: 0;
  }
  .boot-actions {
    display: flex;
    gap: var(--sp-2);
  }
  /* Where the open app was: said calmly, centred in the stage. */
  .failed {
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: var(--sp-3);
    height: 100%;
    padding: var(--sp-6);
    text-align: center;
    color: var(--fg-muted);
  }
  .failed p {
    margin: 0;
  }
  .mark {
    animation: pulse 1.6s ease-in-out infinite;
  }
  @keyframes pulse {
    0%,
    100% {
      opacity: 0.3;
    }
    50% {
      opacity: 1;
    }
  }
</style>
