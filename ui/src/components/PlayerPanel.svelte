<script lang="ts">
  // The player, opened out: a video's picture, the large controls, a scrubber
  // drawn in the episode's topics and ads, speed and volume, "Mark played",
  // and below them the topics to jump between and Up Next to play from,
  // reorder and clear. On the desktop a panel standing over the right edge of
  // the window rather than a dialog: nothing behind it is blocked, no focus is
  // trapped, and what is playing goes on whatever is done in the app beside it.
  //
  // On a phone it is the whole screen, over the top bar and the bar of apps --
  // a "Now playing" sheet, as a phone's own players have: a chevron to put it
  // away and a menu at the top, the artwork large, the title, the topic, the
  // scrubber, large controls, one row of labelled smaller ones, and the topics
  // or Up Next under them, the whole sheet scrolling as one. No volume there:
  // a page cannot set it on an iPhone, and a phone has buttons of its own for
  // it. "Mark played", "Stop" and the typed conversation are in the menu, so
  // nothing floats over the list.
  //
  // It draws no media element. The one the window has is `PlayerHost`'s, and
  // for a film it is laid over `picture` -- the empty box below, handed up
  // with a binding -- which is why that box is not inside the scrolling part
  // on either: a film that is fixed to the window cannot scroll with a list.
  // On a phone it stays at the top while the rest scrolls under it.
  //
  // Escape closes it, but only with the keyboard in it. A panel that took
  // Escape from the whole window would close when somebody meant to leave
  // Settings or drop a selection, and one is always an Escape away from
  // either.
  //
  // "Ask about this" pauses what is playing and starts a spoken conversation
  // with the assistant (`voice.askAboutPlaying`). The round button in the
  // desktop panel's corner (and "Chat about this" in a phone's menu) is the
  // same offer typed: the window's own assistant button is under this panel,
  // and what is playing goes with every message anyway (`player.playingAt`),
  // so it only has to open the conversation. The assistant's rail is where
  // either is drawn, which is under this panel's place, so both put the panel
  // away.
  //
  // Topics and ads come from `topics` (`topics.svelte.ts`), which reads them
  // off the episode's story: the topic playing under the title, the scrubber's
  // stretches, Skip ad while one plays, previous and next topic beside the
  // large controls, and the Topics list beside Up Next.
  //
  // The sleep timer (`sleep.svelte.ts`) is set from here: a menu of the
  // usual lengths, "when this one ends" and a length of one's own.

  import { onMount } from 'svelte'
  import { agent } from '../lib/agent.svelte'
  import { thumbnailUrl } from '../lib/api'
  import { files } from '../lib/files.svelte'
  import { focusOnMount } from '../lib/focus'
  import type { IconName } from '../lib/icons'
  import { menu } from '../lib/menu.svelte'
  import { SEP, tidyMenu, type MenuItem } from '../lib/menu'
  import { closesOnBack, phone } from '../lib/phone.svelte'
  import { PLAYER_SPEEDS, player } from '../lib/player.svelte'
  import { dropBefore, formatDuration, formatRemaining } from '../lib/podcast'
  import type { QueueEntryId, QueueItem, Topic } from '../lib/types'
  import { sleep } from '../lib/sleep.svelte'
  import { app } from '../lib/state.svelte'
  import { topics } from '../lib/topics.svelte'
  import { upnext } from '../lib/upnext.svelte'
  import { voice } from '../lib/voice.svelte'
  import Icon from './Icon.svelte'
  import Loading from './Loading.svelte'
  import Scrubber from './Scrubber.svelte'
  import SubTabs from './SubTabs.svelte'
  import Symbol from './Symbol.svelte'
  import TopicList from './TopicList.svelte'

  interface Props {
    /** The box a film is laid over: only drawn for one. */
    picture?: HTMLElement | null
  }
  let { picture = $bindable(null) }: Props = $props()

  // Up Next is read again whenever the panel opens: it is cheap, and what the
  // feeds added while it was shut is then in it.
  onMount(() => void upnext.load())

  /** Where the keyboard was when the panel opened, to go back to. */
  const opener = typeof document !== 'undefined' ? document.activeElement : null

  function close() {
    player.expanded = false
    if (opener instanceof HTMLElement && opener.isConnected) opener.focus()
  }

  // Over the app for as long as it is open, so a phone's back button puts it
  // away rather than leaving the app.
  closesOnBack(
    () => phone.on,
    () => {
      player.expanded = false
    },
  )

  const current = $derived(player.current)
  /** Asking is on offer where it can be done at all. */
  const askable = $derived(voice.available && agent.supported)

  /** Open the conversation about what is playing, typed. */
  async function chatAbout() {
    player.expanded = false
    // The Assistant app draws the thread over the whole window, with no rail.
    if (!agent.open && app.section !== 'assistant') await agent.toggle()
  }

  function sleepMenu(e: MouseEvent) {
    if (menu.at) {
      menu.close()
      return
    }
    menu.show(e, sleep.menu(!!current))
  }
  const sleepLabel = $derived(
    sleep.endsAt !== null
      ? `Sleep timer, ${sleep.label} left`
      : sleep.atEnd
        ? 'Sleep timer, at the end of this one'
        : 'Sleep timer',
  )
  const sleepTitle = $derived(
    sleep.on ? 'Sleep timer: change or turn it off' : 'Stop playing after a while',
  )

  /** The speeds as a menu under the button, as the top bar's pill has them. */
  function speedMenu(e: MouseEvent) {
    if (menu.at) {
      menu.close()
      return
    }
    const box = (e.currentTarget as HTMLElement).getBoundingClientRect()
    menu.showAt(
      box.left,
      box.bottom + 4,
      PLAYER_SPEEDS.map((s) => ({
        label: `${s}×`,
        checked: player.speed === s,
        run: () => player.setSpeed(s),
      })),
    )
  }

  /** A phone's menu at the top: what the desktop panel has as buttons and
   *  the round one in its corner. */
  function moreMenu(e: MouseEvent) {
    if (menu.at) {
      menu.close()
      return
    }
    const box = (e.currentTarget as HTMLElement).getBoundingClientRect()
    menu.showAt(
      box.right,
      box.bottom + 4,
      tidyMenu([
        { label: 'Mark played', icon: 'tick', run: () => void player.finish() },
        topics.canFind && {
          label: 'Find topics',
          icon: 'list',
          run: () => void topics.find(),
        },
        agent.supported && {
          label: 'Chat about this',
          icon: 'wing',
          run: () => void chatAbout(),
        },
        SEP,
        { label: 'Stop', icon: 'stop', run: stop },
      ]),
    )
  }

  const back = $derived(upnext.settings?.skipBackS ?? 15)
  const forward = $derived(upnext.settings?.skipForwardS ?? 30)
  /** A reading aloud moves by sentences, having no length to move in. */
  const backLabel = $derived(player.reading ? 'Back a sentence' : `Back ${back} seconds`)
  const forwardLabel = $derived(
    player.reading ? 'Forward a sentence' : `Forward ${forward} seconds`,
  )

  /** Where the scrubber is while it is being dragged, or `null`. */
  let scrub = $state<number | null>(null)
  const duration = $derived(player.durationMs || current?.durationMs || 0)

  // ── Topics and ads ───────────────────────────────────────────────────

  const segments = $derived(topics.segments(duration))
  /** There are topics to step between. A reading has none, and moves by sentences. */
  const topical = $derived(topics.list.length > 0 && !player.reading)

  /** The topic at `ms`: the last to begin by then. */
  function topicAt(ms: number): Topic | null {
    let found: Topic | null = null
    for (const t of topics.list) {
      if (t.startMs > ms) break
      found = t
    }
    return found
  }

  /** The topic under the hand while scrubbing, which is where it will land;
   *  otherwise the one playing. */
  const shownTopic = $derived(scrub !== null ? topicAt(scrub) : topics.topic)

  /** "0:42": an ad's time left, rounded up, so it never says 0:00 while it plays. */
  function clock(ms: number): string {
    return formatDuration(Math.ceil(ms / 1000) * 1000)
  }

  // ── Topics | Up Next ─────────────────────────────────────────────────

  type Section = 'topics' | 'upnext'
  /** Topics are offered for an episode, whatever has become of them so far. */
  const topicsOffered = $derived(topics.state !== 'none')
  const playingKey = $derived(current ? `${current.what.type}:${current.what.id}` : '')
  /** What was chosen, and for what: a new episode starts from the default again. */
  let chosen = $state<{ key: string; section: Section } | null>(null)
  /** Topics when there are some to show, Up Next otherwise, unless one was chosen. */
  const section = $derived<Section>(
    !topicsOffered
      ? 'upnext'
      : chosen?.key === playingKey
        ? chosen.section
        : topics.list.length > 0
          ? 'topics'
          : 'upnext',
  )
  function choose(next: Section) {
    chosen = { key: playingKey, section: next }
  }
  const tabs = $derived<{ id: Section; label: string; count?: number }[]>([
    { id: 'topics', label: 'Topics', count: topics.list.length },
    { id: 'upnext', label: 'Up Next', count: upnext.items.length },
  ])

  let lower = $state<HTMLElement | null>(null)

  function smooth(): ScrollBehavior {
    return matchMedia('(prefers-reduced-motion: reduce)').matches ? 'auto' : 'smooth'
  }

  /** Bring the list below into view: on a phone it is further down the sheet. */
  function toList() {
    lower?.scrollIntoView({ block: 'start', behavior: smooth() })
  }

  /** The topic line pressed: the topics, open and in view. */
  function showTopics() {
    choose('topics')
    if (phone.on) {
      requestAnimationFrame(toList)
      return
    }
    // The list is always in view beside the desktop's controls; the keyboard
    // goes to its tab.
    requestAnimationFrame(() =>
      lower?.querySelector<HTMLElement>('[role="tab"][data-tab="topics"]')?.focus(),
    )
  }

  // ── Picture ──────────────────────────────────────────────────────────

  /** A picture that would not load is not tried again. */
  let broken = $state<string | null>(null)
  const artwork = $derived(current?.artwork && current.artwork !== broken ? current.artwork : null)

  const glyph = $derived<IconName>(
    current?.kind === 'video' ? 'film' : current?.what.type === 'file' ? 'music' : 'podcast',
  )

  function onkeydown(e: KeyboardEvent) {
    if (e.key === 'Escape') {
      e.preventDefault()
      e.stopPropagation()
      close()
      return
    }
    // The panel's own keys, only when nothing inside it has the keyboard: a
    // button takes Space, a slider takes the arrows.
    if (e.target !== e.currentTarget || e.ctrlKey || e.metaKey || e.altKey) return
    if (e.key === ' ') {
      e.preventDefault()
      player.toggle()
    } else if (e.key === 'ArrowLeft') {
      e.preventDefault()
      player.skip(-back)
    } else if (e.key === 'ArrowRight') {
      e.preventDefault()
      player.skip(forward)
    }
  }

  function setVolume(volume: number) {
    // Moving the slider is wanting to hear it.
    if (player.muted && volume > 0) player.toggleMute()
    player.setVolume(volume)
  }

  // ── Up Next ──────────────────────────────────────────────────────────

  /** What a row says besides its title: the show, how long, how far. */
  function meta(item: QueueItem): string {
    const seen = upnext.progressOf(item.entry.what) ?? item.consumption
    const total = item.entry.durationMs ?? item.play?.durationMs ?? seen?.durationMs ?? 0
    const parts: string[] = []
    if (player.isPlaying(item.entry.what)) parts.push('Playing')
    else if (player.isCurrent(item.entry.what)) parts.push('Paused')
    const source = item.sourceTitle || item.entry.source
    if (source) parts.push(source)
    if (seen?.finished) parts.push('Played')
    else if (total > 0) {
      const at = seen?.positionMs ?? 0
      parts.push(at > 0 ? formatRemaining(at, total) : formatDuration(total))
    }
    return parts.join(' · ')
  }

  /** The state of an episode that has to be downloaded before it plays. */
  function fetching(item: QueueItem): { text: string; failed: boolean } | null {
    const status = item.story ? upnext.downloadOf(item.story.id) : undefined
    if (status?.state === 'failed') {
      const why = status.error ? `: ${status.error}` : ''
      return { text: `Download failed${why}`, failed: true }
    }
    if (status?.state === 'downloading') {
      const share = status.total ? ` ${Math.round((status.received / status.total) * 100)}%` : ''
      return { text: `Downloading${share}`, failed: false }
    }
    if (status?.state === 'waiting') return { text: 'Waiting to download', failed: false }
    return item.downloading ? { text: 'Downloading', failed: false } : null
  }

  function rowIcon(item: QueueItem): IconName {
    if (item.entry.mode === 'watch') return 'film'
    if (item.entry.mode === 'listen') return item.entry.what.type === 'story' ? 'podcast' : 'music'
    return 'book'
  }

  /** What pressing a row does, in a word: an article is heard, not played. */
  function verb(item: QueueItem): string {
    return item.play ? 'Play' : 'Listen to'
  }

  // Reordering. Dragging a row, and for the keyboard and anybody who would
  // rather not drag, the arrows on each. Both end in `upnext.move`, which
  // takes the entry and the one it goes in front of -- none for the end.

  let dragging = $state<QueueEntryId | null>(null)
  let over = $state<{ id: QueueEntryId; after: boolean } | null>(null)

  function dragStart(e: DragEvent, id: QueueEntryId) {
    dragging = id
    if (!e.dataTransfer) return
    e.dataTransfer.effectAllowed = 'move'
    // WebKit starts no drag without something to carry.
    e.dataTransfer.setData('text/plain', id)
  }

  function dragOver(e: DragEvent, id: QueueEntryId) {
    if (dragging === null) return
    e.preventDefault()
    if (e.dataTransfer) e.dataTransfer.dropEffect = 'move'
    const box = (e.currentTarget as HTMLElement).getBoundingClientRect()
    const after = e.clientY > box.top + box.height / 2
    if (over?.id !== id || over.after !== after) over = { id, after }
  }

  function drop(e: DragEvent) {
    e.preventDefault()
    const moving = dragging
    const target = over
    dragging = null
    over = null
    if (moving === null || target === null) return
    const ids = upnext.items.map((i) => i.entry.id)
    const before = dropBefore(ids, moving, target.id, target.after)
    if (before !== undefined) void upnext.move(moving, before)
  }

  function endDrag() {
    dragging = null
    over = null
  }

  function moveUp(index: number) {
    const above = upnext.items[index - 1]
    const item = upnext.items[index]
    if (above && item) void upnext.move(item.entry.id, above.entry.id)
  }

  function moveDown(index: number) {
    const item = upnext.items[index]
    if (!item || index >= upnext.items.length - 1) return
    void upnext.move(item.entry.id, upnext.items[index + 2]?.entry.id ?? null)
  }

  /**
   * What a row's arrows and cross do, as a menu: on a phone they are one
   * button -- or a long press on the row -- and not three small ones that
   * would leave the title a sliver.
   */
  function rowMenu(item: QueueItem, at: number): MenuItem[] {
    return tidyMenu([
      { label: 'Move up', disabled: at === 0, run: () => moveUp(at) },
      { label: 'Move down', disabled: at === upnext.items.length - 1, run: () => moveDown(at) },
      SEP,
      {
        label: 'Take it out of Up Next',
        icon: 'close',
        run: () => void upnext.remove(item.entry.id),
      },
    ])
  }

  /** Stop what is playing and put the panel away: the top bar's own stop is not drawn on a phone. */
  function stop() {
    player.stop()
    close()
  }
</script>

<!-- A landmark with the keyboard's Escape on it, not a dialog: see the header.
     Focus is moved in so Escape works the moment it opens. -->
<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<aside
  class="panel frost"
  class:asks={agent.supported && !phone.on}
  class:film={!!current && player.video}
  class:cover={!!current && !player.video}
  aria-label="Player"
  tabindex="-1"
  use:focusOnMount
  {onkeydown}
>
  {#if phone.on}
    <!-- The way out first, where a thumb and the keyboard both find it. -->
    <header class="head">
      <button class="tool" aria-label="Close the player" title="Close" onclick={close}>
        <span class="down"><Icon name="chevron" size={22} weight={1.8} /></span>
      </button>
      <h2 class="caption">
        {#if current?.source}
          <span class="sr-only">Now playing:</span> {current.source}
        {:else}
          {current ? 'Now playing' : 'Player'}
        {/if}
      </h2>
      {#if current}
        <button
          class="tool"
          data-menu-trigger
          aria-haspopup="menu"
          aria-label="More"
          title="More"
          onclick={moreMenu}
        >
          <Icon name="more" size={22} />
        </button>
      {:else}
        <span class="tool" aria-hidden="true"></span>
      {/if}
    </header>
  {:else}
    <header class="head">
      <h2 class="pane-title">{current ? 'Now playing' : 'Player'}</h2>
      <button class="tool" aria-label="Close the player" title="Close (Esc)" onclick={close}>
        <Icon name="close" size={16} />
      </button>
    </header>
  {/if}

  {#if current && player.video}
    <!-- Empty: the window's film is laid over it. See `PlayerHost`. -->
    <div class="picture" bind:this={picture} aria-hidden="true"></div>
  {/if}

  <div class="body scroll">
    {#if current}
      <div class="now">
        {#if !player.video}
          <div class="art">
            {#if artwork}
              <img src={artwork} alt="" onerror={() => (broken = artwork)} />
            {:else}
              <Icon name={glyph} size={phone.on ? 72 : 28} weight={phone.on ? 1.6 : 1.3} />
            {/if}
          </div>
        {/if}
        <div class="titles">
          <h3 class="title">{current.title}</h3>
          {#if current.source}<span class="source">{current.source}</span>{/if}
          {#if shownTopic}
            <button
              class="topic"
              title="Show the topics"
              aria-label="{shownTopic.title}: show the topics"
              onclick={showTopics}
            >
              <Icon name="list" size={13} weight={1.7} />
              <span class="topic-name">{shownTopic.title}</span>
            </button>
          {/if}
        </div>
      </div>

      {#if player.error}
        <p class="error" role="alert">
          {player.error}
          {#if files.canPickNatively && current.what.type === 'file'}
            <button class="link" onclick={() => void files.openExternally(current.fileId)}>
              Open in another program
            </button>
          {/if}
        </p>
      {/if}

      <div class="scrubber">
        <Scrubber
          positionMs={player.positionMs}
          durationMs={duration}
          {segments}
          disabled={player.reading}
          onseek={(ms: number) => player.seek(ms)}
          onscrub={(ms: number | null) => (scrub = ms)}
        >
          {#if topics.ad}
            <button
              class="btn btn-sm btn-primary skip-ad"
              aria-label="Skip the ad, {clock(topics.adLeftMs)} left"
              onclick={() => topics.skipAd()}
            >
              Skip ad · <span class="tabular">{clock(topics.adLeftMs)}</span>
              <Icon name="chevron" size={13} weight={2} />
            </button>
          {:else if topics.skipped}
            <span class="skipped" role="status">
              Ad skipped ·
              <button class="link" onclick={() => topics.undoSkip()}>Play it</button>
            </span>
          {/if}
        </Scrubber>
      </div>

      <div class="transport" class:busy={player.buffering} class:topical>
        {#if topical}
          <button
            class="step"
            aria-label="Previous topic"
            title="Previous topic"
            onclick={() => topics.previous()}
          >
            <svg viewBox="0 0 24 24" class="draw" aria-hidden="true">
              <path d="M19 5.5v13L9 12Z" /><path d="M5 5v14" />
            </svg>
          </button>
        {/if}
        <button
          class="skip"
          aria-label={backLabel}
          title={backLabel}
          onclick={() => player.skip(-back)}
        >
          <Icon name="skip-back" size={phone.on ? 34 : 26} weight={phone.on ? 1.6 : 1.4} />
          {#if !player.reading}<span class="secs" aria-hidden="true">{back}</span>{/if}
        </button>
        <button
          class="play"
          aria-label={player.playing ? 'Pause' : 'Play'}
          title={player.playing ? 'Pause' : 'Play'}
          aria-busy={player.buffering}
          onclick={() => player.toggle()}
        >
          <Icon
            name={player.playing ? 'pause' : 'play'}
            size={phone.on ? 30 : 24}
            weight={1.6}
            filled
          />
        </button>
        <button
          class="skip"
          aria-label={forwardLabel}
          title={forwardLabel}
          onclick={() => player.skip(forward)}
        >
          <Icon name="skip-forward" size={phone.on ? 34 : 26} weight={phone.on ? 1.6 : 1.4} />
          {#if !player.reading}<span class="secs" aria-hidden="true">{forward}</span>{/if}
        </button>
        {#if topical}
          <button
            class="step"
            aria-label="Next topic"
            title="Next topic"
            disabled={topics.index >= topics.list.length - 1}
            onclick={() => topics.next()}
          >
            <svg viewBox="0 0 24 24" class="draw" aria-hidden="true">
              <path d="M5 5.5v13l10-6.5Z" /><path d="M19 5v14" />
            </svg>
          </button>
        {/if}
      </div>

      {#if phone.on}
        <!-- One row of the smaller controls, each a word under its sign. -->
        <div class="controls">
          <button
            class="control"
            data-menu-trigger
            aria-haspopup="menu"
            aria-label="Speed {player.speed}×, change"
            title="Speed"
            onclick={speedMenu}
          >
            <span class="sign speed">{player.speed}×</span>
            <span class="word">Speed</span>
          </button>
          <button
            class="control"
            class:on={sleep.on}
            data-menu-trigger
            aria-haspopup="menu"
            aria-label={sleepLabel}
            title={sleepTitle}
            onclick={sleepMenu}
          >
            <span class="sign"><Icon name="moon" size={22} /></span>
            <span class="word tabular">
              {sleep.endsAt !== null ? sleep.label : sleep.atEnd ? 'At the end' : 'Sleep'}
            </span>
          </button>
          {#if askable}
            <button
              class="control"
              disabled={voice.active}
              aria-label="Ask about this"
              title={voice.active
                ? 'You are talking to the assistant'
                : 'Pause this and ask the assistant about it, out loud'}
              onclick={() => void voice.askAboutPlaying()}
            >
              <span class="sign"><Icon name="mic" size={22} /></span>
              <span class="word">Ask</span>
            </button>
          {/if}
          <button
            class="control"
            aria-label={section === 'topics' ? 'Show the topics' : 'Show Up Next'}
            onclick={toList}
          >
            <span class="sign"><Icon name="list" size={22} /></span>
            <span class="word">{section === 'topics' ? 'Topics' : 'Up Next'}</span>
          </button>
        </div>
      {:else}
        <div class="extras">
          <div class="speeds" role="group" aria-label="Speed">
            {#each PLAYER_SPEEDS as s (s)}
              <button
                class="chip"
                class:on={player.speed === s}
                aria-pressed={player.speed === s}
                onclick={() => player.setSpeed(s)}
              >
                {s}×
              </button>
            {/each}
          </div>
          <div class="volume">
            <button
              class="tool"
              aria-label={player.muted ? 'Unmute' : 'Mute'}
              aria-pressed={player.muted}
              title={player.muted ? 'Unmute' : 'Mute'}
              onclick={() => player.toggleMute()}
            >
              <Icon
                name={player.muted || player.volume === 0 ? 'volume-off' : 'volume'}
                size={17}
              />
            </button>
            <input
              class="level"
              type="range"
              min="0"
              max="1"
              step="0.05"
              value={player.muted ? 0 : player.volume}
              aria-label="Volume"
              oninput={(e) => setVolume(Number(e.currentTarget.value))}
            />
          </div>
          <button
            class="btn btn-sm btn-outline"
            title="Mark it played and go on to the next"
            onclick={() => void player.finish()}
          >
            <Icon name="tick" size={14} /> Mark played
          </button>
          <button
            class="btn btn-sm btn-outline"
            class:on={sleep.on}
            data-menu-trigger
            aria-haspopup="menu"
            title={sleepTitle}
            aria-label={sleepLabel}
            onclick={sleepMenu}
          >
            <Icon name="moon" size={14} />
            {#if sleep.endsAt !== null}
              <span class="tabular">{sleep.label}</span>
            {:else if sleep.atEnd}
              At the end
            {:else}
              Sleep
            {/if}
          </button>
          {#if askable}
            <button
              class="btn btn-sm btn-outline"
              disabled={voice.active}
              title={voice.active
                ? 'You are talking to the assistant'
                : 'Pause this and ask the assistant about it, out loud'}
              onclick={() => void voice.askAboutPlaying()}
            >
              <Icon name="mic" size={14} /> Ask about this
            </button>
          {/if}
        </div>
      {/if}
    {:else}
      <p class="hint idle">
        Nothing is playing. Press play on anything below, or on an episode, a recording or a film.
      </p>
    {/if}

    <section
      class="lower"
      bind:this={lower}
      aria-label={section === 'topics' ? 'Topics' : 'Up Next'}
    >
      {#if topicsOffered}
        <div class="lower-head">
          <SubTabs {tabs} bind:value={() => section, choose} label="Topics or Up Next" />
        </div>
      {:else}
        <div class="lower-head">
          <h3 class="eyebrow">Up Next</h3>
          {#if upnext.items.length > 0}<span class="count">{upnext.items.length}</span>{/if}
        </div>
      {/if}

      {#if section === 'topics'}
        <TopicList />
      {:else}
        {#if upnext.error}
          <p class="error" role="alert">
            {upnext.error}
            <button class="link" onclick={() => void upnext.load()}>Try again</button>
          </p>
        {/if}

        {#if upnext.items.length === 0}
          {#if upnext.loading}
            <Loading label="Loading Up Next" />
          {:else}
            <p class="hint empty">
              Nothing is queued. Add episodes, articles and files from the Feed, the Library or
              Files.
            </p>
          {/if}
        {:else}
          <ul class="rows scroll">
            {#each upnext.items as item, i (item.entry.id)}
              {@const entry = item.entry}
              {@const seen = upnext.progressOf(entry.what) ?? item.consumption}
              {@const download = fetching(item)}
              {@const art = item.file ? thumbnailUrl(item.file) : null}
              <li
                class="row list-row"
                class:sel={player.isCurrent(entry.what)}
                class:dragging={dragging === entry.id}
                class:before={over?.id === entry.id && !over.after}
                class:after={over?.id === entry.id && over.after}
                draggable={!phone.on}
                oncontextmenu={phone.on ? (e) => menu.show(e, rowMenu(item, i)) : undefined}
                ondragstart={(e) => dragStart(e, entry.id)}
                ondragover={(e) => dragOver(e, entry.id)}
                ondrop={drop}
                ondragend={endDrag}
              >
                <span class="grip" aria-hidden="true"><Icon name="grip" size={14} /></span>
                <button
                  class="main"
                  title="{verb(item)} {entry.title}"
                  aria-label="{verb(item)} {entry.title}"
                  onclick={() => void player.playItem(item)}
                >
                  <span class="thumb">
                    {#if art}
                      <img src={art} alt="" />
                    {:else}
                      <Icon name={rowIcon(item)} size={16} weight={1.4} />
                    {/if}
                  </span>
                  <span class="text">
                    <span class="name">{entry.title}</span>
                    <span class="line">{meta(item)}</span>
                    {#if download}
                      <span class="line fetch" class:failed={download.failed}>{download.text}</span>
                    {/if}
                    {#if seen && !seen.finished && seen.progress > 0}
                      <span
                        class="bar"
                        role="progressbar"
                        aria-label="Played"
                        aria-valuemin="0"
                        aria-valuemax="100"
                        aria-valuenow={Math.round(seen.progress * 100)}
                      >
                        <span style:width="{Math.round(seen.progress * 100)}%"></span>
                      </span>
                    {/if}
                  </span>
                </button>
                {#if download?.failed && item.story}
                  <button
                    class="icon-btn"
                    aria-label="Try the download again"
                    title="Try the download again"
                    onclick={() => void upnext.download(item.story!.id)}
                  >
                    <Icon name="refresh" size={14} />
                  </button>
                {/if}
                <button
                  class="icon-btn more phone-only"
                  data-menu-trigger
                  aria-label="More for {entry.title}"
                  aria-haspopup="menu"
                  aria-expanded={menu.at !== null}
                  onclick={(e) => (menu.at ? menu.close() : menu.show(e, rowMenu(item, i)))}
                >
                  <Icon name="more" size={18} />
                </button>
                <div class="actions">
                  <button
                    class="icon-btn up"
                    aria-label="Move {entry.title} up"
                    title="Move up"
                    disabled={i === 0}
                    onclick={() => moveUp(i)}
                  >
                    <Icon name="chevron" size={14} />
                  </button>
                  <button
                    class="icon-btn down"
                    aria-label="Move {entry.title} down"
                    title="Move down"
                    disabled={i === upnext.items.length - 1}
                    onclick={() => moveDown(i)}
                  >
                    <Icon name="chevron" size={14} />
                  </button>
                  <button
                    class="icon-btn"
                    aria-label="Remove {entry.title} from Up Next"
                    title="Remove from Up Next"
                    onclick={() => void upnext.remove(entry.id)}
                  >
                    <Icon name="close" size={14} />
                  </button>
                </div>
              </li>
            {/each}
          </ul>
        {/if}
      {/if}
    </section>
  </div>

  <!-- The window's own assistant button, standing in its corner of the
       panel, since the panel is over the window's. A phone has it in the
       menu at the top instead, where it covers nothing. -->
  {#if agent.supported && !phone.on}
    <button
      class="ask-float"
      title="Ask the assistant about what is playing"
      aria-label="Ask the assistant about what is playing"
      onclick={() => void chatAbout()}
    >
      <Symbol name="wing" size={22} />
    </button>
  {/if}
</aside>

<style>
  /* Over the right edge, under the top bar, above the apps and the assistant's
     button (30) and under a menu, a sheet or a toast. `frost` needs the
     position and the layer. */
  .panel {
    position: fixed;
    z-index: 45;
    top: calc(var(--topbar-h) + var(--sp-2));
    right: var(--sp-3);
    bottom: var(--sp-3);
    display: flex;
    flex-direction: column;
    width: min(400px, calc(100vw - var(--sp-6)));
    border: 1px solid var(--border);
    border-radius: var(--radius-lg);
    box-shadow: var(--shadow-lg);
    outline: none;
    overflow: hidden;
    animation: arrive var(--med) var(--ease);
  }
  @keyframes arrive {
    from {
      opacity: 0;
    }
  }

  .head {
    flex: none;
    display: flex;
    align-items: center;
    gap: var(--sp-2);
    padding: var(--sp-3) var(--sp-3) var(--sp-2) var(--sp-4);
  }
  .head .pane-title {
    flex: 1;
    min-width: 0;
    margin: 0;
  }

  .tool {
    flex: none;
    display: grid;
    place-items: center;
    width: 30px;
    height: 30px;
    border-radius: var(--radius-pill);
    color: var(--fg-muted);
    transition:
      background var(--fast) var(--ease),
      color var(--fast) var(--ease);
  }
  .tool:hover {
    background: var(--bg-hover);
    color: var(--fg);
  }

  /* The film is drawn over this. 16:9 by its width, and no taller than a
     third of the window so the controls and Up Next stay on screen. */
  .picture {
    flex: none;
    box-sizing: border-box;
    width: calc(100% - var(--sp-4) * 2);
    max-height: 34vh;
    margin: 0 var(--sp-4) var(--sp-3);
    aspect-ratio: 16 / 9;
  }

  /* Everything under the heading (and the film): the controls, then the
     lists, which take the rest. It scrolls only on a window too short for
     them; the lists scroll on their own. */
  .body {
    flex: 1;
    min-height: 0;
    display: flex;
    flex-direction: column;
  }

  .now {
    flex: none;
    display: flex;
    align-items: center;
    gap: var(--sp-3);
    padding: 0 var(--sp-4) var(--sp-3);
  }
  .art {
    flex: none;
    display: grid;
    place-items: center;
    width: 84px;
    height: 84px;
    overflow: hidden;
    border-radius: var(--radius);
    background: var(--bg-sunken);
    color: var(--fg-subtle);
  }
  .art img {
    width: 100%;
    height: 100%;
    object-fit: cover;
  }
  .titles {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 2px;
    min-width: 0;
  }
  .title {
    margin: 0;
    display: -webkit-box;
    overflow: hidden;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 3;
    line-clamp: 3;
    font-size: var(--text-md);
    font-weight: 650;
    line-height: var(--leading-tight);
    overflow-wrap: anywhere;
  }
  .source {
    max-width: 100%;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: var(--text-sm);
    color: var(--fg-subtle);
  }
  /* The topic playing: a line in the accent that opens the topics. */
  .topic {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    max-width: 100%;
    margin-top: 2px;
    padding: 0;
    border-radius: var(--radius-sm);
    color: var(--accent);
    font-size: var(--text-sm);
    font-weight: 550;
    text-align: left;
  }
  .topic :global(svg) {
    flex: none;
  }
  .topic-name {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .topic:hover .topic-name {
    text-decoration: underline;
  }

  .error {
    flex: none;
    margin: 0 var(--sp-4) var(--sp-3);
    padding: var(--sp-2) var(--sp-3);
    border-radius: var(--radius-sm);
    background: color-mix(in oklab, var(--danger) 12%, transparent);
    color: var(--danger);
    font-size: var(--text-sm);
    font-weight: 500;
  }
  .link {
    margin-left: var(--sp-1);
    color: inherit;
    font-size: inherit;
    text-decoration: underline;
  }

  .scrubber {
    flex: none;
    padding: 0 var(--sp-4);
  }
  .level {
    width: 100%;
    margin: 0;
    accent-color: var(--accent);
  }
  .tabular {
    font-variant-numeric: tabular-nums;
  }

  /* Skip ad: the accent's pill between the times, where it comes and goes
     without moving the controls under it. */
  .skip-ad {
    gap: 4px;
    padding: 0 var(--sp-2) 0 var(--sp-3);
    font-weight: 650;
  }
  .skipped {
    display: inline-flex;
    align-items: baseline;
    gap: 2px;
    white-space: nowrap;
    color: var(--fg-subtle);
  }
  .skipped .link {
    color: var(--accent);
    font-weight: 600;
  }

  .transport {
    flex: none;
    display: flex;
    align-items: center;
    justify-content: center;
    gap: var(--sp-6);
    padding: var(--sp-2) var(--sp-4) var(--sp-3);
  }
  .transport.topical {
    gap: var(--sp-4);
  }
  .skip,
  .step {
    position: relative;
    display: grid;
    place-items: center;
    width: 44px;
    height: 44px;
    border-radius: var(--radius-pill);
    color: var(--fg-muted);
    transition:
      background var(--fast) var(--ease),
      color var(--fast) var(--ease);
  }
  .skip:hover,
  .step:hover:not(:disabled) {
    background: var(--bg-hover);
    color: var(--fg);
  }
  /* Previous and next topic: quieter than the skips they stand beside. */
  .step {
    width: 36px;
    height: 36px;
    color: var(--fg-subtle);
  }
  .step:disabled {
    opacity: 0.35;
  }
  .draw {
    display: block;
    width: 18px;
    height: 18px;
    fill: currentColor;
    stroke: currentColor;
    stroke-width: 2;
    stroke-linecap: round;
    stroke-linejoin: round;
  }
  /* The seconds, in the middle of the arrow. */
  .secs {
    position: absolute;
    inset: 0;
    display: grid;
    place-items: center;
    padding-top: 1px;
    font-size: 9px;
    font-weight: 700;
    font-variant-numeric: tabular-nums;
  }
  .play {
    flex: none;
    display: grid;
    place-items: center;
    width: 56px;
    height: 56px;
    border-radius: 50%;
    background: var(--accent);
    color: var(--fg-on-accent);
    box-shadow: var(--shadow-sm);
    transition:
      background var(--fast) var(--ease),
      scale var(--fast) var(--ease);
  }
  .play:hover {
    background: var(--accent-hover);
  }
  .play:active {
    scale: 0.96;
  }
  /* Waiting for data: the button breathes rather than being replaced by a
     spinner that would move the controls. */
  .transport.busy .play {
    animation: breathe 1s ease-in-out infinite;
  }
  @keyframes breathe {
    50% {
      opacity: 0.55;
    }
  }

  .extras {
    flex: none;
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: var(--sp-2) var(--sp-3);
    padding: 0 var(--sp-4) var(--sp-3);
  }
  .speeds {
    display: flex;
    flex-wrap: wrap;
    gap: 3px;
    padding: 3px;
    border-radius: var(--radius);
    background: var(--bg-sunken);
  }
  .chip {
    height: 24px;
    padding: 0 var(--sp-2);
    border-radius: var(--radius-sm);
    font-size: var(--text-xs);
    font-weight: 600;
    font-variant-numeric: tabular-nums;
    color: var(--fg-subtle);
    transition:
      background var(--fast) var(--ease),
      color var(--fast) var(--ease);
  }
  .chip:hover {
    color: var(--fg);
  }
  .chip.on {
    background: var(--bg-raised);
    color: var(--fg);
    box-shadow: var(--shadow-sm);
  }
  .volume {
    display: flex;
    align-items: center;
    gap: var(--sp-1);
    min-width: 0;
    flex: 1 1 8rem;
  }
  .idle {
    flex: none;
    margin: 0;
    padding: var(--sp-2) var(--sp-4) var(--sp-4);
  }
  /* The timer set, in the accent, as a chip that is on. */
  .extras .btn.on {
    color: var(--accent);
    border-color: color-mix(in oklab, var(--accent) 45%, var(--border));
  }

  /* A phone's row of smaller controls: each its sign over a word, sharing
     the width evenly. */
  .controls {
    flex: none;
    display: grid;
    grid-auto-flow: column;
    grid-auto-columns: minmax(0, 1fr);
    gap: var(--sp-1);
    padding: 0 var(--sp-4) var(--sp-4);
  }
  .control {
    display: grid;
    justify-items: center;
    align-content: center;
    gap: 3px;
    min-width: 0;
    min-height: 56px;
    padding: var(--sp-1) 2px;
    border-radius: var(--radius-lg);
    color: var(--fg-muted);
    transition:
      background var(--fast) var(--ease),
      color var(--fast) var(--ease);
  }
  .control:active {
    background: var(--bg-active);
  }
  .control:disabled {
    opacity: 0.45;
  }
  .control.on {
    color: var(--accent);
  }
  .sign {
    display: grid;
    place-items: center;
    height: 24px;
  }
  .sign.speed {
    font-size: var(--text-md);
    font-weight: 700;
    font-variant-numeric: tabular-nums;
    letter-spacing: -0.01em;
  }
  .word {
    max-width: 100%;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: var(--text-xs);
    font-weight: 550;
  }

  /* Topics or Up Next take what is left, and are the only part that scrolls. */
  .lower {
    flex: 1;
    min-height: 7rem;
    display: flex;
    flex-direction: column;
    border-top: 1px solid var(--border);
  }
  .lower-head {
    flex: none;
    display: flex;
    align-items: center;
    gap: var(--sp-2);
    padding: var(--sp-3) var(--sp-4) var(--sp-1);
  }
  .lower-head .eyebrow {
    margin: 0;
  }
  .lower-head :global(.subtabs) {
    margin: 0;
  }
  .count {
    font-size: var(--text-xs);
    color: var(--fg-faint);
    font-variant-numeric: tabular-nums;
  }
  .empty {
    margin: 0;
    padding: var(--sp-2) var(--sp-4) var(--sp-4);
  }

  .rows {
    flex: 1;
    min-height: 0;
    margin: 0;
    padding: var(--sp-1) 0 var(--sp-3);
    overflow-y: auto;
    list-style: none;
  }
  /* The last of a list scrolls clear of the round assistant button. */
  .panel.asks .rows,
  .panel.asks .lower :global(.topic-list) {
    padding-bottom: calc(var(--fab-size) + var(--sp-6));
  }
  /* The window's assistant button, in the panel's corner: the same size,
     colour and shadow, so it reads as the same offer. */
  .ask-float {
    position: absolute;
    right: var(--sp-4);
    bottom: var(--sp-4);
    z-index: 2;
    display: grid;
    place-items: center;
    width: var(--fab-size);
    height: var(--fab-size);
    border-radius: 50%;
    background: var(--accent);
    color: var(--fg-on-accent);
    box-shadow: var(--shadow-lg);
    transition:
      scale var(--fast) var(--ease),
      box-shadow var(--fast) var(--ease);
  }
  .ask-float:hover {
    scale: 1.06;
  }
  .ask-float:active {
    scale: 0.97;
  }
  .row {
    display: flex;
    align-items: center;
    gap: var(--sp-1);
    padding: var(--sp-1) var(--sp-1) var(--sp-1) 0;
  }
  .row.dragging {
    opacity: 0.45;
  }
  /* Where a dropped row would land: a line along the edge it goes against. */
  .row.before::before,
  .row.after::after {
    content: '';
    position: absolute;
    left: var(--sp-2);
    right: var(--sp-2);
    height: 2px;
    border-radius: 1px;
    background: var(--accent);
  }
  .row.before::before {
    top: -1px;
  }
  .row.after::after {
    bottom: -1px;
  }
  .grip {
    flex: none;
    display: grid;
    place-items: center;
    width: 16px;
    color: var(--fg-faint);
    cursor: grab;
  }
  .main {
    flex: 1;
    display: flex;
    align-items: center;
    gap: var(--sp-3);
    min-width: 0;
    padding: var(--sp-1) 0;
    text-align: left;
  }
  .thumb {
    flex: none;
    display: grid;
    place-items: center;
    width: 38px;
    height: 38px;
    overflow: hidden;
    border-radius: var(--radius-sm);
    background: var(--bg-sunken);
    color: var(--fg-subtle);
  }
  .thumb img {
    width: 100%;
    height: 100%;
    object-fit: cover;
  }
  .text {
    display: flex;
    flex-direction: column;
    gap: 1px;
    min-width: 0;
  }
  .name {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: var(--text-sm);
    font-weight: 600;
  }
  .line {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: var(--text-xs);
    color: var(--fg-subtle);
  }
  .line.fetch {
    color: var(--accent);
  }
  .line.fetch.failed {
    color: var(--danger);
  }
  .bar {
    display: block;
    height: 2px;
    margin-top: 3px;
    border-radius: 1px;
    background: var(--bg-active);
    overflow: hidden;
  }
  .bar span {
    display: block;
    height: 100%;
    background: var(--accent);
  }

  .actions {
    flex: none;
    display: flex;
    gap: 0;
  }
  .icon-btn {
    flex: none;
    display: grid;
    place-items: center;
    width: 26px;
    height: 26px;
    border-radius: var(--radius-sm);
    color: var(--fg-faint);
  }
  .icon-btn:hover:not(:disabled) {
    background: var(--bg-hover);
    color: var(--fg);
  }
  .icon-btn:disabled {
    opacity: 0.3;
  }
  /* The chevron points right; these turn it up and down. */
  .icon-btn.up :global(svg) {
    transform: rotate(-90deg);
  }
  .icon-btn.down :global(svg) {
    transform: rotate(90deg);
  }

  /* ── On a phone ──────────────────────────────────────────────────────── */

  /* The whole screen: over the top bar, whose pill is this opened out, and
     over the bar of apps (62) -- at the layer the assistant takes the screen
     at, under a sheet (65), a menu or a toast. Its edges kept clear of the
     status bar, the notch and the gesture bar; the accent washes down from
     the top a little, as a phone's players colour theirs by the artwork. */
  :global([data-phone]) .panel {
    z-index: 63;
    inset: 0;
    width: auto;
    padding: var(--safe-top) var(--safe-right) 0 var(--safe-left);
    border: none;
    border-radius: 0;
    box-shadow: none;
    background:
      linear-gradient(180deg, color-mix(in oklab, var(--accent) 11%, transparent), transparent 55%),
      var(--float);
    animation: rise var(--med) var(--ease);
  }
  @keyframes rise {
    from {
      opacity: 0;
      translate: 0 32px;
    }
  }
  /* Nothing shows through a sheet over the whole screen, and a blur of it
     redrawn under every frame of a scroll is what a phone feels. */
  :global([data-phone]) .panel::before {
    -webkit-backdrop-filter: none;
    backdrop-filter: none;
  }

  /* Put away, what is playing, more: a chevron that points the way it goes. */
  :global([data-phone]) .head {
    display: grid;
    grid-template-columns: 44px minmax(0, 1fr) 44px;
    gap: var(--sp-2);
    min-height: 52px;
    padding: var(--sp-1) var(--sp-3);
  }
  :global([data-phone]) .tool {
    width: 44px;
    height: 44px;
  }
  .down {
    display: grid;
    rotate: 90deg;
  }
  .caption {
    margin: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    text-align: center;
    font-size: var(--text-sm);
    font-weight: 600;
    color: var(--fg-muted);
  }

  /* The film's box, kept at the top while the rest scrolls under it. */
  :global([data-phone]) .picture {
    max-height: 36svh;
    margin-top: var(--sp-2);
  }

  /* One scroller for the whole sheet, its foot clear of the gesture bar. */
  :global([data-phone]) .body {
    overflow-y: auto;
    overscroll-behavior: contain;
    padding-bottom: calc(var(--safe-bottom) + var(--sp-8));
  }

  /* The artwork large and centred, the words under it. */
  :global([data-phone]) .now {
    flex-direction: column;
    align-items: stretch;
    gap: var(--sp-5);
    padding: var(--sp-3) var(--sp-6) var(--sp-4);
    text-align: center;
  }
  :global([data-phone]) .art {
    --art: min(calc(100vw - var(--safe-left) - var(--safe-right) - var(--sp-6) * 2), 40svh);
    align-self: center;
    width: var(--art);
    height: var(--art);
    border-radius: var(--radius-xl);
    box-shadow: var(--shadow-lg);
    background: linear-gradient(
      145deg,
      color-mix(in oklab, var(--accent) 12%, var(--bg-sunken)),
      var(--bg-sunken)
    );
    color: color-mix(in oklab, var(--accent) 45%, var(--fg-faint));
  }
  :global([data-phone]) .titles {
    align-items: center;
    gap: var(--sp-1);
  }
  :global([data-phone]) .title {
    -webkit-line-clamp: 2;
    line-clamp: 2;
    font-size: var(--text-lg);
  }
  :global([data-phone]) .source {
    font-size: var(--text-base);
  }
  :global([data-phone]) .topic {
    justify-content: center;
    min-height: 32px;
    margin-top: var(--sp-2);
    padding: 0 var(--sp-3);
    border-radius: var(--radius-pill);
    background: color-mix(in oklab, var(--accent) 11%, transparent);
  }
  :global([data-phone]) .topic:hover .topic-name {
    text-decoration: none;
  }
  :global([data-phone]) .topic:active {
    background: color-mix(in oklab, var(--accent) 18%, transparent);
  }
  :global([data-phone]) .error {
    margin: 0 var(--sp-6) var(--sp-3);
  }
  :global([data-phone]) .scrubber {
    padding: 0 var(--sp-6);
  }
  :global([data-phone]) .skipped {
    font-size: var(--text-sm);
  }
  :global([data-phone]) .skipped .link {
    display: inline-grid;
    place-items: center;
    min-height: 34px;
  }

  /* Large controls: play the largest, the skips a thumb's width, previous
     and next topic smaller at the ends. Narrow enough for 360 pixels with
     all five. */
  :global([data-phone]) .transport {
    gap: clamp(var(--sp-4), 8vw, var(--sp-10));
    padding: var(--sp-2) var(--sp-4) var(--sp-4);
  }
  :global([data-phone]) .transport.topical {
    gap: clamp(6px, 3.2vw, var(--sp-6));
  }
  :global([data-phone]) .skip {
    width: 56px;
    height: 56px;
    color: var(--fg);
  }
  :global([data-phone]) .secs {
    padding-top: 2px;
    font-size: 11px;
  }
  :global([data-phone]) .play {
    width: 72px;
    height: 72px;
    box-shadow: var(--shadow);
  }
  :global([data-phone]) .step {
    width: 44px;
    height: 44px;
    color: var(--fg-muted);
  }
  :global([data-phone]) .draw {
    width: 20px;
    height: 20px;
  }

  /* Topics or Up Next, as part of the sheet: no scroller of their own, and
     two halves of one control to choose between them. */
  :global([data-phone]) .lower {
    flex: none;
    min-height: 0;
    margin-top: var(--sp-2);
    scroll-margin-top: 0;
  }
  :global([data-phone]) .lower-head {
    padding: var(--sp-4) var(--sp-4) var(--sp-2);
  }
  :global([data-phone]) .lower-head :global(.subtabs) {
    margin: 0;
  }
  :global([data-phone]) .lower-head :global(.subtabs .filter) {
    flex: 1 1 0;
    justify-content: center;
  }
  :global([data-phone]) .rows {
    flex: none;
    overflow: visible;
  }
  :global([data-phone]) .idle {
    padding: var(--sp-4) var(--sp-6);
    text-align: center;
  }

  /* Up Next: the title, the one button for the rest, and no handle -- a
     drag needs a pointer. */
  :global([data-phone]) .grip,
  :global([data-phone]) .actions {
    display: none;
  }
  :global([data-phone]) .row {
    min-height: 56px;
    padding: var(--sp-1) 0 var(--sp-1) var(--sp-4);
  }
  :global([data-phone]) .icon-btn {
    width: 44px;
    height: 44px;
  }
  :global([data-phone]) .row .icon-btn.more {
    opacity: 1;
    color: var(--fg-subtle);
  }

  /* On its side there are three or four hundred pixels of height: the
     artwork goes beside the rest, staying put while it scrolls, so the
     controls are on the first screen; a film takes the left and the rest
     scrolls on the right. (`cover`: the artwork's box is drawn, which it is
     for anything loaded that is not a film.) */
  @media (max-height: 500px) {
    :global([data-phone]) .panel.cover .body {
      display: grid;
      grid-template-columns: auto minmax(0, 1fr);
      align-content: start;
      column-gap: var(--sp-6);
      padding-inline: var(--sp-6);
    }
    :global([data-phone]) .panel.cover .now {
      display: contents;
    }
    :global([data-phone]) .panel.cover .art {
      --art: min(40vw, calc(100svh - var(--safe-top) - var(--safe-bottom) - 52px - var(--sp-8)));
      position: sticky;
      top: 0;
      grid-column: 1;
      grid-row: 1 / span 12;
      align-self: start;
      margin-top: var(--sp-2);
    }
    :global([data-phone]) .panel.cover .body > :not(.now),
    :global([data-phone]) .panel.cover .titles {
      grid-column: 2;
    }
    :global([data-phone]) .panel.cover .titles {
      align-items: flex-start;
      padding-top: var(--sp-2);
      text-align: left;
    }
    :global([data-phone]) .panel.cover .scrubber,
    :global([data-phone]) .panel.cover .controls {
      padding-inline: 0;
    }
    :global([data-phone]) .panel.cover .error {
      margin-inline: 0;
    }

    :global([data-phone]) .panel.film {
      display: grid;
      grid-template-columns: minmax(0, 5fr) minmax(0, 4fr);
      grid-template-rows: auto minmax(0, 1fr);
    }
    :global([data-phone]) .panel.film .head {
      grid-column: 1 / -1;
    }
    :global([data-phone]) .panel.film .picture {
      grid-column: 1;
      grid-row: 2;
      align-self: start;
      width: auto;
      max-height: 100%;
      margin: 0 var(--sp-2) var(--sp-3) var(--sp-4);
    }
    :global([data-phone]) .panel.film .body {
      grid-column: 2;
      grid-row: 2;
    }
    :global([data-phone]) .play {
      width: 64px;
      height: 64px;
    }
  }
</style>
