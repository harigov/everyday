<script lang="ts">
  // Settings → Notices: everything the assistant tells the person, from
  // every source, through one router. See `docs/plans/notices.md`.
  //
  // Four tabs, by the question being asked. Needs you: what is waiting on an
  // answer, answerable here as well as wherever it reached them. Recent:
  // everything lately, newest first, with where each went and how it ended.
  // Standing requests: what they asked for that keeps holding. How you're
  // reached: being away, each source's choices and the hourly limit.
  //
  // Not a pane of the Assistant app (its panes are pinned to four), and not
  // the window's own banners -- those are `Notices.svelte`, which is about
  // the window, not the person.
  //
  // Looking clears, but only looking. A notice drawn under Needs you or
  // Recent is marked seen while the window is in front and the person has
  // just done something in it -- chosen the tab, come back to the window,
  // pressed a key or a button -- and never because a poll redrew the list:
  // a page left open behind an editor is drawn for nobody. The router stops
  // carrying a must-reach notice on to the chat and a call once it is seen,
  // so one that may be escalating is never marked here by being drawn; an
  // answer settles it, or the row's "Got it". The store keeps itself current
  // by polling while this or the rail is on screen.

  import { onMount, untrack } from 'svelte'
  import { mayEscalate } from '../lib/notices'
  import { notices, POLL_MS } from '../lib/notices.svelte'
  import { windowInFront } from '../lib/notify.svelte'
  import { panels } from '../lib/panels.svelte'
  import type { Notice } from '../lib/types'
  import EmptyState from './EmptyState.svelte'
  import Loading from './Loading.svelte'
  import NoticesPrefs from './NoticesPrefs.svelte'
  import NoticesRow from './NoticesRow.svelte'
  import NoticesStanding from './NoticesStanding.svelte'
  import SubTabs from './SubTabs.svelte'

  type Sub = 'needs' | 'recent' | 'standing' | 'reach'
  const SUBS: readonly Sub[] = ['needs', 'recent', 'standing', 'reach']

  let sub = $state<Sub>('needs')

  // Opened at a part of the page -- the Assistant's "Needs you" row lands on
  // Needs you, "how you're reached" from elsewhere on its own tab.
  $effect(() => {
    const part = panels.settingsPart
    if (part && (SUBS as readonly string[]).includes(part)) {
      sub = part as Sub
      panels.settingsPart = null
    }
  })

  // Read now, and kept current while this page is on screen.
  onMount(() => notices.use())

  /** What waits on the person, most pressing first. */
  const waiting = $derived(notices.needing)
  /** Everything kept, newest first -- whether it needs them or not. */
  const recent = $derived(
    [...notices.notices].sort((a: Notice, b: Notice) => b.createdAt.localeCompare(a.createdAt)),
  )
  const standing = $derived(notices.standing.length)

  const tabs = $derived<{ id: Sub; label: string; count?: number }[]>([
    { id: 'needs', label: 'Needs you', count: waiting.length },
    { id: 'recent', label: 'Recent' },
    { id: 'standing', label: 'Standing requests', count: standing },
    { id: 'reach', label: 'How you’re reached' },
  ])

  /** The last answer given under Needs you, and what came of it: the row
   *  itself has left the list by then. */
  let answered = $state<string | null>(null)

  function onanswered(label: string, outcome: string) {
    answered = outcome ? `Answered “${label}”. ${outcome}` : `Answered “${label}”.`
  }

  /**
   * When the person last did something in this window: opened this page,
   * pressed a key or a button, brought the window to the front. A list that
   * lands more than a poll after it is a redraw nobody asked for. Plain, not
   * state: a key press alone is no reason to look again.
   */
  let usedAt = Date.now()
  /** Moves when the window comes to the front again, which is a reason to look. */
  let fronted = $state(0)

  onMount(() => {
    const used = () => (usedAt = Date.now())
    const front = () => {
      used()
      fronted += 1
    }
    const quiet = { capture: true, passive: true } as const
    window.addEventListener('keydown', used, quiet)
    window.addEventListener('pointerdown', used, quiet)
    window.addEventListener('focus', front)
    return () => {
      window.removeEventListener('keydown', used, quiet)
      window.removeEventListener('pointerdown', used, quiet)
      window.removeEventListener('focus', front)
    }
  })

  // Looking clears. Only what is drawn is marked, never "everything", so a
  // notice that arrived while this was being read stays new; and only while
  // somebody is looking, never a notice that may be escalating.
  $effect(() => {
    void fronted
    if (sub !== 'needs' && sub !== 'recent') return
    const shown = sub === 'needs' ? waiting : recent
    const settings = notices.settings
    const unseen = shown.filter((n) => !n.seen && !mayEscalate(n, settings)).map((n) => n.id)
    if (unseen.length === 0) return
    untrack(() => {
      if (!windowInFront() || Date.now() - usedAt > POLL_MS) return
      void notices.markSeen(unseen)
    })
  })
</script>

<SubTabs {tabs} bind:value={sub} label="Notices sections" />

{#if sub === 'needs'}
  <section>
    <p class="hint">
      Questions and decisions waiting on you, from the assistant and the helpers it follows. An
      answer given here counts the same as one given aloud, in your chat or on the panel; the first
      one wins. One that is answered somewhere else says where.
    </p>
    {#if answered}<p class="said" role="status">{answered}</p>{/if}
    {#if !notices.loaded}
      <Loading />
    {:else if waiting.length === 0}
      <EmptyState lead="Nothing needs you." centred={false}>
        {#snippet note()}
          When something needs an answer it waits here, as well as wherever it reached you.
        {/snippet}
      </EmptyState>
    {:else}
      <ul class="rows">
        {#each waiting as n (n.id)}
          <NoticesRow notice={n} {onanswered} />
        {/each}
      </ul>
    {/if}
  </section>
{:else if sub === 'recent'}
  <section>
    <p class="hint">
      What Jatayu told you lately, from every source, with where it went and how it ended.
    </p>
    {#if !notices.loaded}
      <Loading />
    {:else if recent.length === 0}
      <EmptyState lead="Nothing yet." centred={false}>
        {#snippet note()}
          What the assistant, your routines and the helpers it follows tell you is listed here.
        {/snippet}
      </EmptyState>
    {:else}
      <ul class="rows">
        {#each recent as n (n.id)}
          <NoticesRow notice={n} recent />
        {/each}
      </ul>
    {/if}
  </section>
{:else if sub === 'standing'}
  <NoticesStanding />
{:else}
  <NoticesPrefs />
{/if}

<style>
  section {
    display: flex;
    flex-direction: column;
    gap: var(--sp-3);
    min-width: 0;
  }
  .said {
    margin: 0;
    font-size: var(--text-sm);
    color: var(--fg-muted);
  }
  .rows {
    display: grid;
    gap: var(--sp-2);
    margin: 0;
    padding: 0;
    list-style: none;
  }
</style>
