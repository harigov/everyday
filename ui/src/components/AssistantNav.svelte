<script lang="ts">
  // The Assistant app's half of the sidebar: the conversations.
  //
  // It held the four panes and the routines, which are in Settings now; what
  // a sidebar beside a conversation is for is the other conversations. The
  // current one is highlighted, and the list is grouped by when each was
  // last spoken in, because "the one from yesterday" is how anybody goes
  // looking for one.
  //
  // Rows sit above the list, and only when they have something to say:
  // what the routines did since anybody looked, what is waiting for an
  // answer, and the notices that need one. They are the other half of the
  // count on the app bar -- pressing Assistant because of a number has to
  // lead somewhere the number can be cleared -- and they open the Settings
  // tab that holds it. "Needs you" is the notices router's: questions and
  // decisions from any source, the agents it follows among them, answered
  // under Settings → Notices.

  import { onMount } from 'svelte'
  import { threadGroups } from '../lib/agent'
  import { agent } from '../lib/agent.svelte'
  import { assistant, type Pane } from '../lib/assistant.svelte'
  import { jobs } from '../lib/jobs.svelte'
  import { viaTitle } from '../lib/chat'
  import { menu } from '../lib/menu.svelte'
  import { notices } from '../lib/notices.svelte'
  import { SEP, tidyMenu, type MenuItem } from '../lib/menu'
  import { panels } from '../lib/panels.svelte'
  import { details } from '../lib/phone.svelte'
  import { proposals } from '../lib/proposals.svelte'
  import { app } from '../lib/state.svelte'
  import type { ConversationSummary } from '../lib/types'
  import ConfirmDialog from './ConfirmDialog.svelte'
  import Symbol from './Symbol.svelte'

  let pendingDelete = $state<ConversationSummary | null>(null)

  // The "Needs you" count is kept current while the sidebar is on screen:
  // notices are polled, not pushed, so something has to be looking.
  onMount(() => notices.use())
  // Less the questions on screen right now: this row sits under "While you
  // were away", and a card in front of them is not something they missed.
  const needsYou = $derived(notices.awayCount)

  const groups = $derived(threadGroups(agent.threads))
  /** "What it did", unseen: routine runs and background jobs, which are
   *  listed together there. Jobs do not need routines to exist. */
  const didUnseen = $derived(
    (app.supportsRoutines ? assistant.unseen : 0) + (app.supportsJobs ? jobs.unseen : 0),
  )

  /**
   * A conversation chosen from the list. On a phone it is shown over the list
   * (see `details`), at once rather than when it has loaded, so the screen
   * answers the tap; a reply being written into the one on screen is not
   * interrupted by choosing another, as on a desktop, where the row does
   * nothing until it has finished.
   */
  function open(thread: ConversationSummary) {
    if (agent.busy && thread.id !== agent.conversationId) return
    assistant.pane = null
    void agent.openThread(thread.id)
    details.open('assistant')
  }

  /** A fresh conversation, with the caret in its box once it is on screen. */
  function start() {
    assistant.pane = null
    void agent.startThread()
    details.open('assistant')
  }

  /**
   * One of the standing tabs, beside the conversations. It opens in this app
   * and the row stays selected; only from a place that is not the app does it
   * go to Settings (see `setPane`).
   */
  function openPane(pane: Pane) {
    assistant.setPane(pane)
    if (assistant.pane === pane) details.open('assistant')
  }

  function threadMenu(thread: ConversationSummary): MenuItem[] {
    return tidyMenu([
      {
        label: 'Open',
        icon: 'quote',
        disabled: agent.busy,
        run: () => open(thread),
      },
      SEP,
      {
        label: 'Delete conversation…',
        icon: 'trash',
        danger: true,
        disabled: agent.busy && thread.id === agent.conversationId,
        run: () => (pendingDelete = thread),
      },
    ])
  }

  function navMenu(): MenuItem[] {
    return tidyMenu([
      {
        label: 'New conversation',
        icon: 'plus',
        hint: 'C',
        disabled: agent.busy,
        run: start,
      },
      SEP,
      { label: 'Routines', icon: 'clock', run: () => openPane('routines') },
      { label: 'What it remembers', icon: 'sparkle', run: () => openPane('memory') },
      {
        label: 'Assistant settings',
        icon: 'settings',
        run: () => panels.openSettings('assistant'),
      },
    ])
  }

  async function remove() {
    const thread = pendingDelete
    pendingDelete = null
    if (!thread) return
    const shown = thread.id === agent.conversationId
    await agent.deleteThread(thread.id)
    // Deleting the open conversation starts a fresh one in its place, which
    // the thread page would follow into (see `AssistantView`); what a phone
    // wants after a delete is the list it was deleted from.
    if (shown) details.close('assistant')
  }
</script>

<nav class="scroll side-nav" oncontextmenu={(e) => menu.show(e, navMenu())}>
  <button class="side-row new" onclick={start} disabled={agent.busy || !agent.ready}>
    <span class="side-icon"><Symbol name="plus" size={17} /></span>
    <span class="side-text">New conversation</span>
  </button>

  {#if didUnseen > 0 || (app.supportsProposals && proposals.unseen > 0) || needsYou > 0}
    <div class="side-head"><span class="eyebrow">While you were away</span></div>
    <!-- Badged counts: these rows are here only because something is
         unseen, and they are the app bar's count broken down -- the number
         somebody pressed Assistant to find. -->
    {#if didUnseen > 0}
      <button
        class="side-row"
        class:sel={assistant.pane === 'runs'}
        aria-current={assistant.pane === 'runs' ? 'page' : undefined}
        onclick={() => openPane('runs')}
      >
        <span class="side-icon"><Symbol name="inbox" size={17} /></span>
        <span class="side-text">What it did</span>
        <span class="side-count strong">{didUnseen}</span>
      </button>
    {/if}
    {#if app.supportsProposals && proposals.unseen > 0}
      <button
        class="side-row"
        class:sel={assistant.pane === 'proposals'}
        aria-current={assistant.pane === 'proposals' ? 'page' : undefined}
        onclick={() => openPane('proposals')}
      >
        <span class="side-icon"><Symbol name="tick" size={17} /></span>
        <span class="side-text">Waiting for you</span>
        <span class="side-count strong">{proposals.unseen}</span>
      </button>
    {/if}
    {#if needsYou > 0}
      <!-- Not a pane of this app: its panes are the four standing ones. It
           opens Settings at the notices that need an answer. -->
      <button class="side-row" onclick={() => panels.openSettings('notices', 'needs')}>
        <span class="side-icon"><Symbol name="bell" size={17} /></span>
        <span class="side-text">Needs you</span>
        <span class="side-count strong">{needsYou}</span>
      </button>
    {/if}
  {/if}

  {#each groups as group (group.label)}
    <div class="side-head"><span class="eyebrow">{group.label}</span></div>
    {#each group.threads as thread (thread.id)}
      <button
        class="side-row"
        class:sel={assistant.pane === null && thread.id === agent.conversationId}
        onclick={() => open(thread)}
        oncontextmenu={(e) => {
          e.stopPropagation()
          menu.show(e, threadMenu(thread))
        }}
        title={thread.title || 'Untitled'}
      >
        <span class="side-text">{thread.title || 'Untitled'}</span>
        <!-- A thread somebody started from a chat app rather than in the
             rail. The sidebar's own muted count style is the whole of the
             marker: it says where the thread came from, not that it needs
             anything. -->
        {#if thread.via}
          <span class="side-count" title={viaTitle(thread.via)}>{thread.via.service}</span>
        {/if}
      </button>
    {/each}
  {:else}
    <p class="hint">Conversations you have with it are kept here.</p>
  {/each}
</nav>

<footer class="foot">
  <button
    class="side-row"
    class:sel={assistant.pane === 'routines' || assistant.pane === 'memory'}
    onclick={() => openPane('routines')}
  >
    <span class="side-icon"><Symbol name="clock" size={16} /></span>
    <span class="side-text">Routines and memory</span>
  </button>
</footer>

{#if pendingDelete}
  <ConfirmDialog
    title="Delete this conversation?"
    detail={'“' +
      (pendingDelete.title || 'Untitled') +
      '” and everything said in it will be removed. Anything it made — notes, tasks — is left alone. A conversation of your own goes to Recently deleted, where it can be put back; the record of a routine run or a job does not.'}
    confirmLabel="Delete conversation"
    onconfirm={remove}
    oncancel={() => (pendingDelete = null)}
  />
{/if}

<style>
  /* The headings, rows, counts and selection are the shared sidebar's --
     see app.css's "Sidebars". What is the assistant's own: the New row, and
     the foot under the list. */

  /* New conversation: the one row here that makes something rather than
     going somewhere, so it is drawn in full ink rather than the rows'
     muted grey. */
  .side-row.new {
    color: var(--fg);
    font-weight: 550;
  }
  /* Not while a reply is still coming in, or before there is a model to
     talk to -- and no hover then, which would say it could be pressed. */
  .side-row.new:disabled {
    opacity: 0.5;
    background: none;
  }

  .hint {
    padding: var(--sp-4) var(--sp-3);
    color: var(--fg-faint);
    font-size: var(--text-sm);
  }

  /* Under the list rather than in it, and quieter than it: the way into
     Settings, not one of the conversations. Inset by the same amount as the
     list above, so its row lines up with theirs. */
  .foot {
    flex: none;
    padding: var(--sp-2) var(--sp-3);
    border-top: 1px solid var(--border);
  }

  .foot .side-row {
    color: var(--fg-subtle);
    font-size: var(--text-sm);
  }
</style>
