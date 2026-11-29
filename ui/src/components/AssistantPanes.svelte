<script lang="ts">
  // The assistant's standing work, as four tabs of Settings.
  //
  // What it did, what it is standing by to do, what it remembers, and what is
  // waiting for an answer. These were the Assistant app's four panes; the app
  // is the conversation now, and these are things set up once and looked
  // over now and then -- which is what Settings is for. Everything a routine
  // *made* -- a note, a task, a block of time -- is still in the app that
  // owns it, because that is where you were going to look for it anyway.
  // What is here is only what has no other home.
  //
  // Opening a run's transcript leaves Settings for the Assistant app, where
  // the run is drawn as the conversation it was.

  import { onDestroy } from 'svelte'
  import { assistant, type Pane } from '../lib/assistant.svelte'
  import { agent } from '../lib/agent.svelte'
  import { api } from '../lib/api'
  import { isLive, isWatch, jobs } from '../lib/jobs.svelte'
  import { models } from '../lib/models.svelte'
  import { app } from '../lib/state.svelte'
  import { DECLINE_REASONS, proposals, recordAs } from '../lib/proposals.svelte'
  import { library } from '../lib/library.svelte'
  import { menu } from '../lib/menu.svelte'
  import { panels } from '../lib/panels.svelte'
  import { details } from '../lib/phone.svelte'
  import { SEP, tidyMenu, type MenuItem } from '../lib/menu'
  import { relativeTime } from '../lib/format'
  import { renderMarkdown } from '../lib/markdown'
  import { focusOnMount } from '../lib/focus'
  import { closesOnBack } from '../lib/phone.svelte'
  import {
    DREAM_SCOPE_LABELS,
    groupMemories,
    monthlySchedule,
    ordinal,
    PROPOSAL_KIND_LABELS,
  } from '../lib/dream'
  import { COACH_ROUTINE_NAME, isBriefRoutine, isCoachRoutine } from '../lib/brief'
  import { PROPOSAL_KINDS } from '../lib/types'
  import type {
    BriefKind,
    DeclineReason,
    ModelTier,
    Outcome,
    Proposal,
    RoutineInfo,
    RoutineRun,
    Trigger,
    Weekday,
    ChatLinkView,
  } from '../lib/types'
  import ConfirmDialog from './ConfirmDialog.svelte'
  import EmptyState from './EmptyState.svelte'
  import Icon from './Icon.svelte'
  import Loading from './Loading.svelte'
  import JobCard from './JobCard.svelte'
  import ProposalGhost from './ProposalGhost.svelte'
  import SkillProposalPreview from './SkillProposalPreview.svelte'

  let { pane }: { pane: Pane } = $props()

  // Loaded when a tab appears rather than when the store is imported, so a
  // vault whose owner never opens these never pays for the queries -- and
  // again each time Settings opens, so coming back is never stale.
  void assistant.start()

  // Showing a tab is what marks it read. See `show`.
  $effect(() => {
    void assistant.show(pane)
  })

  let adding = $state(false)
  let draftMemory = $state('')
  let editingMemory = $state<string | null>(null)
  let memoryDraft = $state('')
  let pendingForget = $state<{ id: string; text: string } | null>(null)

  // A proposal saved somewhere else's store, from in here, does not come back
  // as a change event this window raises itself -- see `onAccepted` on
  // `proposals.svelte.ts`. Memory is the one record this app also owns, so it
  // is the one store this view has to reload for itself.
  const unsubscribeMemoryAccepted = proposals.onAccepted('memory', async () => {
    assistant.memories = await api.memories()
  })
  onDestroy(unsubscribeMemoryAccepted)

  const DAYS: { value: Weekday; label: string }[] = [
    { value: 'mon', label: 'M' },
    { value: 'tue', label: 'T' },
    { value: 'wed', label: 'W' },
    { value: 'thu', label: 'T' },
    { value: 'fri', label: 'F' },
    { value: 'sat', label: 'S' },
    { value: 'sun', label: 'S' },
  ]

  const OUTCOME_WORDS: Record<Outcome, string> = {
    running: 'Running',
    done: 'Done',
    failed: 'Could not run',
    skipped: 'Skipped',
  }

  // Watches that are still looking get a heading of their own: they are the
  // work that is never "done" while the page is read, and one a person came
  // to check on. A watch that has stopped is history, and sits with the rest.
  const watching = $derived(jobs.watching)
  const otherJobs = $derived(jobs.jobs.filter((j) => !(isWatch(j) && isLive(j))))

  const editing = $derived(assistant.editing)
  // A routine being written takes the place of the list; on a phone, back is Cancel.
  closesOnBack(
    () => pane === 'routines' && editing !== null,
    () => assistant.cancelEdit(),
  )
  const schedule = $derived(editing?.trigger.type === 'schedule' ? editing.trigger : null)
  const editingIsDream = $derived(editing?.kind?.type === 'dream')

  /** A chat link as a person would name it: the service, and who it answers. */
  function chatName(view: ChatLinkView | undefined): string {
    const service = view?.link.service
    return service?.kind === 'matrix' ? `Matrix, to ${service.owner}` : 'your chat'
  }

  const chosenChat = $derived(
    assistant.chatLinks.find((v) => v.link.id === editing?.delivery?.chat) ??
      assistant.chatLinks[0],
  )

  const sendingAccount = $derived(
    assistant.mailAccounts.find((a) => a.id === editing?.delivery?.email) ??
      assistant.mailAccounts[0],
  )

  /** Send the result to a chat, or stop. Asking and calling go with it:
   *  there is nowhere else to do either. */
  function setChat(on: boolean) {
    if (!editing) return
    const delivery = (editing.delivery ??= { ask: false, call: false })
    const first = assistant.chatLinks.find((v) => v.link.enabled) ?? assistant.chatLinks[0] ?? null
    delivery.chat = on ? (first?.link.id ?? null) : null
    if (!on) {
      delivery.ask = false
      delivery.call = false
    }
  }

  function setEmail(on: boolean) {
    if (!editing) return
    const delivery = (editing.delivery ??= { ask: false, call: false })
    delivery.email = on ? (assistant.mailAccounts[0]?.id ?? null) : null
  }

  // What the routine editor's model and steps are measured against: the
  // models as Settings → Models has them, and the assistant's own ceiling.
  void agent.loadSettings()
  void models.load()

  const TIERS: ModelTier[] = ['large', 'medium', 'small']
  const TIER_LABELS: Record<ModelTier, string> = {
    large: 'Large',
    medium: 'Medium',
    small: 'Small',
  }

  /** A tier as the model picker lists it: its name and the model it is set
   *  to, or what happens when it is not set up. */
  function tierLabel(tier: ModelTier): string {
    const settings = models.settings
    const config = tier === 'medium' ? settings?.medium : settings?.[tier]
    const model = config?.model.trim()
    if (model) return `${TIER_LABELS[tier]} — ${model}`
    if (tier === 'large') return 'Large — not set up, runs on Medium'
    if (tier === 'small') return 'Small — not set up'
    return TIER_LABELS[tier]
  }

  const defaultSteps = $derived(agent.settings?.maxSteps ?? 24)

  /** Medium is the default, and is stored as no choice at all. */
  function setModel(tier: ModelTier) {
    if (editing) editing.model = tier === 'medium' ? null : tier
  }

  /** Empty is the assistant's own ceiling. */
  function setSteps(raw: string) {
    if (!editing) return
    const steps = Math.round(Number(raw))
    editing.maxSteps =
      raw.trim() === '' || !Number.isFinite(steps) ? null : Math.min(100, Math.max(1, steps))
  }

  /** One line for where a run's result went, and where it could not. */
  function deliveredWords(run: RoutineRun): { ok: string; failed: string[] } {
    const went: string[] = []
    const failed: string[] = []
    for (const d of run.delivered ?? []) {
      const where = d.to === 'chat' ? 'chat' : 'email'
      if (d.ok) went.push(d.to === 'chat' ? `sent to ${d.detail}` : `emailed to ${d.detail}`)
      else failed.push(`Not sent by ${where}: ${d.detail}`)
    }
    const ok = went.join(' · ')
    return { ok: ok ? ok.charAt(0).toUpperCase() + ok.slice(1) : '', failed }
  }

  // The dreams sit above the routines a person wrote, under their own
  // heading -- see `docs/plans/dreaming.md`'s routines-pane phase. The
  // briefs have a heading of their own too, and no editor here: what they
  // cover and where they go is Settings → Briefs' to say, and the routine
  // editor would offer a name, a prompt and an "ask me" that a brief does
  // not have. See `docs/plans/briefs.md`.
  const dreamRoutines = $derived(assistant.routines.filter((r) => r.kind?.type === 'dream'))
  const briefRoutines = $derived(assistant.routines.filter(isBriefRoutine))
  // The coach's nightly thinking is the application's too: made and switched
  // in Settings → Coach, never deleted from here.
  const coachRoutines = $derived(assistant.routines.filter(isCoachRoutine))
  const customRoutines = $derived(
    assistant.routines.filter(
      (r) => r.kind?.type !== 'dream' && !isBriefRoutine(r) && !isCoachRoutine(r),
    ),
  )

  /** A brief's kind, as the pill beside its name says it. */
  const BRIEF_PILLS: Record<BriefKind, string> = {
    morning: 'Morning',
    evening: 'Evening',
    weekly: 'Weekly',
    podcast: 'Daily podcast',
  }

  // However the editor came to be holding a brief, it is the wrong place for
  // one: Settings → Briefs is where it is edited, so that is where it goes.
  $effect(() => {
    if (editing && isBriefRoutine(editing)) {
      assistant.cancelEdit()
      panels.openSettings('briefs')
    } else if (editing && isCoachRoutine(editing)) {
      assistant.cancelEdit()
      panels.openSettings('coach')
    }
  })

  /** A routine's trigger, in words -- overriding the service's `when` for the
   *  one shape it cannot yet say. See `monthlySchedule`. */
  function whenLabel(routine: RoutineInfo): string {
    return monthlySchedule(routine.trigger) ?? routine.when
  }

  // ── Memory, in the three groups it is drawn in ──────────────────────────

  const memoryGroups = $derived(groupMemories(assistant.memories))
  const memoryProposals = $derived(proposals.forKind('memory'))

  const confirmNoticed = (id: string) => assistant.answerNoticed(id, 'confirmed')
  const rejectNoticed = (id: string) => assistant.answerNoticed(id, 'rejected')

  async function restoreRejected(id: string) {
    await api.setMemoryOrigin(id, 'confirmed')
    assistant.memories = await api.memories()
  }

  // ── "Waiting for you" ────────────────────────────────────────────────────

  let answered = $state<Proposal[]>([])
  let loadingAnswered = $state(false)

  /** The last seven days of answered proposals, for the reading underneath
   *  the pending list. Its own load rather than folded into `assistant.start`,
   *  since nothing else in this app wants it. */
  async function loadAnswered() {
    loadingAnswered = true
    try {
      const madeSince = new Date(Date.now() - 7 * 24 * 60 * 60 * 1000).toISOString()
      answered = await proposals.query({
        states: ['accepted', 'declined', 'expired'],
        madeSince,
        limit: 50,
      })
    } finally {
      loadingAnswered = false
    }
  }

  $effect(() => {
    if (pane === 'proposals') void loadAnswered()
  })

  /** Where a proposal's own record would be opened, once it is real. A
   *  memory or a routine stays in Settings; everything else belongs to
   *  whichever app owns the record, so Settings closes to show it. */
  function openAbout(p: Proposal) {
    const leave = (section: 'todo' | 'calendar' | 'notes' | 'mail') => {
      panels.closeSettings()
      void app.goTo(section)
    }
    switch (p.kind) {
      case 'task':
        leave('todo')
        break
      case 'block':
        leave('calendar')
        break
      case 'note':
        leave('notes')
        break
      case 'mail':
        leave('mail')
        break
      case 'memory':
        assistant.setPane('memory')
        break
      case 'routine':
        assistant.setPane('routines')
        break
      case 'skill':
        panels.openSettings('skills')
        break
      case 'log': {
        panels.closeSettings()
        const value = recordAs(p, 'log')
        void app.goTo('library').then((went) => {
          if (went && value && !value.newContact) void library.open(value.log.itemId)
        })
        break
      }
    }
  }

  function outcomeWord(p: Proposal): string {
    const o = p.outcome
    if (o.type === 'accepted') return o.edited ? 'Accepted, edited' : 'Accepted'
    if (o.type === 'declined') return 'Declined'
    if (o.type === 'expired') return 'Expired'
    return ''
  }

  function outcomeAt(p: Proposal): string {
    return p.outcome.type === 'pending' ? '' : p.outcome.at
  }

  function reasonLabel(reason?: DeclineReason | null): string {
    if (!reason) return ''
    if (reason.type === 'other') return reason.text
    return DECLINE_REASONS.find((d) => d.reason.type === reason.type)?.label ?? ''
  }

  function setTime(at: string) {
    if (editing && editing.trigger.type === 'schedule') editing.trigger = { ...editing.trigger, at }
  }

  function setLead(minutes: number) {
    if (!editing || editing.trigger.type !== 'beforeEvent') return
    editing.trigger = { ...editing.trigger, leadMinutes: Math.max(5, Math.round(minutes)) }
  }

  function toggleDay(day: Weekday) {
    if (!editing || editing.trigger.type !== 'schedule') return
    const days = editing.trigger.days.includes(day)
      ? editing.trigger.days.filter((d) => d !== day)
      : [...editing.trigger.days, day]
    editing.trigger = { ...editing.trigger, days }
  }

  /** What a trigger the editor cannot draw says for itself. */
  function triggerWords(t: Trigger): string {
    if (t.type === 'beforeEvent') return `${t.leadMinutes} minutes before a meeting`
    if (t.type === 'taskDue') return 'Before a task falls due'
    return 'Only when you ask'
  }

  /**
   * Show a run's transcript, as a conversation in the Assistant app.
   *
   * Every tool it called and every word it said, one click from the summary.
   * That transcript is what stands in for a review queue: what the assistant
   * did is auditable rather than pre-approved. It used to open in the rail;
   * the page has the room for a run's whole list of steps, and the rail is
   * not on screen while Settings is.
   */
  async function openRun(run: RoutineRun) {
    const thread = run.conversationId
    if (!thread) return
    assistant.openRun = run.id
    panels.closeSettings()
    // Loaded first, because loading opens the latest conversation when none
    // is open; the run's own thread is then put on screen over the top.
    await agent.load()
    if (await app.goTo('assistant')) {
      details.open('assistant')
      await agent.openThread(thread)
    }
  }

  function runMenu(run: RoutineRun): MenuItem[] {
    return tidyMenu([
      {
        label: 'Open the transcript',
        icon: 'quote',
        disabled: !run.conversationId,
        run: () => void openRun(run),
      },
      SEP,
      {
        label: 'Remove from the log',
        icon: 'trash',
        danger: true,
        run: () => void assistant.removeRun(run.id),
      },
    ])
  }

  function commitMemory() {
    const text = draftMemory
    draftMemory = ''
    adding = false
    void assistant.remember(text)
  }

  function commitRewrite(id: string) {
    const memory = assistant.memories.find((m) => m.id === id)
    const text = memoryDraft
    editingMemory = null
    memoryDraft = ''
    if (memory) void assistant.rewrite(memory, text)
  }

  async function forget() {
    const target = pendingForget
    pendingForget = null
    if (target) await assistant.forget(target.id)
  }
</script>

<div class="panes">
  {#if (pane === 'routines' && app.supportsRoutines && !editing) || pane === 'memory' || assistant.loading}
    <header class="head">
      {#if assistant.loading}<Loading />{/if}
      <span class="spacer"></span>
      {#if pane === 'routines' && app.supportsRoutines && !editing}
        <button class="btn btn-primary" onclick={() => void assistant.draft()}>New routine</button>
      {:else if pane === 'memory'}
        <button class="btn btn-primary" onclick={() => (adding = true)}>Add a fact</button>
      {/if}
    </header>
  {/if}

  <div class="body">
    {#if pane === 'runs'}
      {#if assistant.runs.length === 0 && jobs.jobs.length === 0}
        <EmptyState lead="{agent.displayName} has not done anything yet">
          {#snippet icon()}<Icon name="sparkle" size={34} weight={1.4} />{/snippet}
          {#snippet note()}
            Set up a routine and it will start turning up here on its own. Whatever it makes — a
            note, a task, an hour set aside — goes to the app that owns it.
            {#if jobs.enabled}
              A question that needs more than a few searches is taken away and worked on in the
              background, and so is something to keep an eye on. They turn up here too.
            {/if}
          {/snippet}
          {#snippet action()}
            {#if app.supportsRoutines}
              <button class="btn btn-primary" onclick={() => assistant.setPane('routines')}>
                Set one up
              </button>
            {/if}
          {/snippet}
        </EmptyState>
      {:else}
        {#if jobs.jobs.length > 0}
          <!-- Work it took away to do, beside what its routines did. Above
               them because there is little of it and it is the part that is
               still moving: a job or a watch is the one thing on this page
               that can be going while it is read. -->
          {#if watching.length > 0}
            <p class="lead heading">Watching</p>
            {#each watching as job (job.id)}
              <JobCard {job} onremove={() => void jobs.remove(job.id)} />
            {/each}
          {/if}
          {#if otherJobs.length > 0}
            <p class="lead heading">Background work</p>
            {#each otherJobs as job (job.id)}
              <JobCard {job} onremove={() => void jobs.remove(job.id)} />
            {/each}
          {/if}
          {#if assistant.runs.length > 0}
            <p class="lead heading">Routine runs</p>
          {/if}
        {/if}
        {#each assistant.runs as run (run.id)}
          <article
            class="card"
            class:unseen={!run.seen}
            oncontextmenu={(e) => menu.show(e, runMenu(run))}
          >
            <header class="cardhead">
              <span class="name">{run.routineName}</span>
              <span class="pill {run.outcome}">{OUTCOME_WORDS[run.outcome]}</span>
              <span class="spacer"></span>
              <span class="dim">{relativeTime(run.startedAt)}</span>
            </header>

            {#if run.reason}
              <p class="reason">{run.reason}</p>
            {/if}

            {#if run.summary}
              <!-- Safe by construction, and checked: `renderMarkdown` escapes
                   the text before it converts any of it, so every angle
                   bracket that comes back was written by that module. The
                   same argument the rail makes, with the same tests behind it
                   in `scripts/markdown.test.mjs`. -->
              <!-- eslint-disable-next-line svelte/no-at-html-tags -->
              <div class="said">{@html renderMarkdown(run.summary)}</div>
            {/if}

            {#if run.delivered?.length}
              {@const words = deliveredWords(run)}
              {#if words.ok}<p class="hint">{words.ok}</p>{/if}
              {#each words.failed as line, i (i)}
                <p class="reason">{line}</p>
              {/each}
            {/if}

            {#if run.conversationId}
              <footer class="cardfoot">
                <button class="link" onclick={() => void openRun(run)}>
                  What it did, step by step
                </button>
                {#if run.steps > 0}
                  <span class="dim">· {run.steps} {run.steps === 1 ? 'step' : 'steps'}</span>
                {/if}
              </footer>
            {/if}
          </article>
        {/each}
      {/if}
    {:else if pane === 'routines'}
      {#if editing}
        <section class="editor">
          <label class="field-row">
            <span class="eyebrow">Name</span>
            <input class="field" placeholder="Morning brief" bind:value={editing.name} />
          </label>

          <label class="field-row">
            <span class="eyebrow">{editingIsDream ? 'Anything to add' : 'What it should do'}</span>
            <textarea
              class="field area"
              rows="6"
              placeholder={editingIsDream
                ? 'Pay particular attention to how the garden is doing.'
                : 'Look at what is due today and leave me a note with the three things that matter.'}
              bind:value={editing.instructions}
            ></textarea>
            <span class="hint">
              {#if editingIsDream}
                Added to what the dream is already asked to do. It still decides for itself what is
                worth a proposal.
              {:else}
                This is the whole prompt. Nothing about the moment you wrote it survives, so say
                what to look at and what to leave behind.
              {/if}
            </span>
          </label>

          {#if schedule}
            <div class="field-row">
              <span class="eyebrow">When</span>
              <div class="when">
                <input
                  class="field time"
                  type="time"
                  value={schedule.at}
                  oninput={(e) => setTime(e.currentTarget.value)}
                />
                {#if schedule.dayOfMonth != null}
                  <span class="dim">On the {ordinal(schedule.dayOfMonth)} of the month</span>
                {:else}
                  <div class="days">
                    {#each DAYS as d, i (i)}
                      <button
                        class="day"
                        class:on={schedule.days.includes(d.value)}
                        title={d.value}
                        onclick={() => toggleDay(d.value)}
                      >
                        {d.label}
                      </button>
                    {/each}
                  </div>
                {/if}
              </div>
              <span class="hint">
                {#if schedule.dayOfMonth != null}
                  Once a month, on the {ordinal(schedule.dayOfMonth)}.
                {:else}
                  No day chosen means every day.
                {/if}
                If it misses its moment by more than {editing.graceMinutes} minutes it is recorded as
                skipped rather than run late.
              </span>
            </div>
          {:else if editing.trigger.type === 'beforeEvent'}
            <div class="field-row">
              <span class="eyebrow">When</span>
              <div class="when">
                <input
                  class="field mins"
                  type="number"
                  min="5"
                  max="1440"
                  step="5"
                  value={editing.trigger.leadMinutes}
                  oninput={(e) => setLead(Number(e.currentTarget.value))}
                />
                <span class="hint">minutes before a meeting starts</span>
              </div>
              <span class="hint">
                Once per meeting, checked every minute. A meeting the machine was asleep for is
                missed rather than prepared for afterwards.
              </span>
            </div>
          {:else}
            <div class="field-row">
              <span class="eyebrow">When</span>
              <p class="hint">{triggerWords(editing.trigger)}</p>
            </div>
          {/if}

          <label class="field-row">
            <span class="eyebrow">Grace</span>
            <input
              class="field mins"
              type="number"
              min="0"
              max="20160"
              step="5"
              bind:value={editing.graceMinutes}
            />
            <span class="hint">
              Minutes past its moment it will still run. Missed by more than this, the run is
              recorded as skipped rather than late.
            </span>
          </label>

          <div class="field-row">
            <span class="eyebrow">How it runs</span>
            <div class="when">
              <select
                class="field model"
                aria-label="Model"
                value={editing.model ?? 'medium'}
                onchange={(e) => setModel(e.currentTarget.value as ModelTier)}
              >
                {#each TIERS as tier (tier)}
                  <option value={tier}>{tierLabel(tier)}</option>
                {/each}
              </select>
              <input
                class="field mins"
                type="number"
                min="1"
                max="100"
                aria-label="Most steps"
                placeholder={String(defaultSteps)}
                value={editing.maxSteps ?? ''}
                oninput={(e) => setSteps(e.currentTarget.value)}
              />
              <span class="hint">steps at most</span>
            </div>
            <span class="hint">
              Which model it is asked on, from Settings → Models, and how many steps — each one a
              turn that may read or change something — it may take before it stops. Left empty, it
              gets the assistant's own {defaultSteps}.
            </span>
          </div>

          {#if !editingIsDream}
            <div class="field-row">
              <span class="eyebrow">When it is done</span>
              <span class="hint">
                Every run is kept here, under What it did. It can also come to you:
              </span>
              <label class="toggle">
                <input
                  type="checkbox"
                  checked={!!editing.delivery?.chat}
                  disabled={assistant.chatLinks.length === 0 && !editing.delivery?.chat}
                  onchange={(e) => setChat(e.currentTarget.checked)}
                />
                <span>
                  <b>In your chat</b>
                  <small>
                    {#if assistant.chatLinks.length === 0}
                      Set up a chat link in Settings, under Chat, to have it sent to your phone.
                    {:else}
                      Sent on {chatName(chosenChat)}. Reply there and it carries on from what it
                      did.
                    {/if}
                  </small>
                </span>
              </label>
              {#if editing.delivery?.chat && assistant.chatLinks.length > 1}
                <select class="field sub" bind:value={editing.delivery.chat}>
                  {#each assistant.chatLinks as view (view.link.id)}
                    <option value={view.link.id}>{chatName(view)}</option>
                  {/each}
                </select>
              {/if}
              {#if editing.delivery?.chat}
                <label class="toggle sub">
                  <input type="checkbox" bind:checked={editing.delivery.ask} />
                  <span>
                    <b>Ask me there when it needs me</b>
                    <small>
                      Before it deletes or sends anything, and when only you can answer. With no
                      answer in half an hour it saves the change for later, or makes its best guess
                      and says so.
                    </small>
                  </span>
                </label>
                <label class="toggle sub">
                  <input type="checkbox" bind:checked={editing.delivery.call} />
                  <span>
                    <b>Call me with it</b>
                    <small>
                      Your phone rings, the assistant tells you, and you can ask it anything about
                      it. If you don't pick up, it's sent as a message instead.
                    </small>
                  </span>
                </label>
              {/if}
              <label class="toggle">
                <input
                  type="checkbox"
                  checked={!!editing.delivery?.email}
                  disabled={assistant.mailAccounts.length === 0 && !editing.delivery?.email}
                  onchange={(e) => setEmail(e.currentTarget.checked)}
                />
                <span>
                  <b>By email</b>
                  <small>
                    {#if sendingAccount}
                      From {sendingAccount.address} to itself.
                    {:else}
                      Add a mail account to have it emailed to you.
                    {/if}
                  </small>
                </span>
              </label>
              {#if editing.delivery?.email && assistant.mailAccounts.length > 1}
                <select class="field sub" bind:value={editing.delivery.email}>
                  {#each assistant.mailAccounts as account (account.id)}
                    <option value={account.id}>{account.address}</option>
                  {/each}
                </select>
              {/if}
            </div>
          {/if}

          <label class="toggle">
            <input type="checkbox" bind:checked={editing.enabled} />
            <span>
              <b>Switched on</b>
              <small>Turn this off to stop it without losing what it says.</small>
            </span>
          </label>

          <footer class="editorfoot">
            <button class="btn" onclick={() => assistant.cancelEdit()}>Cancel</button>
            <span class="spacer"></span>
            <button
              class="btn btn-primary"
              disabled={!editing.name.trim() || !editing.instructions.trim()}
              onclick={() => void assistant.save()}
            >
              Save
            </button>
          </footer>
        </section>
      {:else if assistant.routines.length === 0}
        <section class="templates">
          <p class="lead">
            A routine is a time and an instruction in your own words. Start from one of these, or
            write your own — every word of them can be changed.
          </p>
          {#each assistant.templates as t (t.name)}
            <button
              class="template"
              disabled={!t.available}
              onclick={() => void assistant.draft(t)}
            >
              <span class="tname">{t.name}</span>
              <span class="tnote">{t.note}</span>
              {#if !t.available}
                <span class="tnote dim">Needs a calendar in this vault.</span>
              {/if}
            </button>
          {/each}
        </section>
      {:else}
        {#snippet routineCard(routine: RoutineInfo)}
          {@const isDream = routine.kind?.type === 'dream'}
          {@const isBrief = routine.kind?.type === 'brief'}
          {@const isCoach = routine.kind?.type === 'coach'}
          <article
            class="card"
            class:off={!routine.enabled}
            oncontextmenu={(e) => menu.show(e, [])}
          >
            <header class="cardhead">
              <span class="name">{isCoach ? COACH_ROUTINE_NAME : routine.name}</span>
              {#if !routine.enabled}<span class="tag">Off</span>{/if}
              {#if isDream && routine.kind?.type === 'dream'}
                <span class="pill dream">{DREAM_SCOPE_LABELS[routine.kind.scope]}</span>
              {:else if routine.kind?.type === 'brief'}
                <span class="pill dream">{BRIEF_PILLS[routine.kind.brief]}</span>
              {/if}
              <span class="spacer"></span>
              <span class="dim">{whenLabel(routine)}</span>
              {#if routine.model && routine.model !== 'medium'}
                <span class="dim">· {TIER_LABELS[routine.model]}</span>
              {/if}
              {#if routine.delivery?.chat || routine.delivery?.email}
                <span class="dim">
                  · {[
                    routine.delivery?.chat &&
                      [routine.delivery.call ? 'call' : 'chat', routine.delivery.ask && 'asks']
                        .filter(Boolean)
                        .join(', '),
                    routine.delivery?.email && 'email',
                  ]
                    .filter(Boolean)
                    .join(' and ')}
                </span>
              {/if}
            </header>
            {#if routine.instructions}<p class="said">{routine.instructions}</p>{/if}
            <footer class="cardfoot">
              {#if isCoach}
                <!-- Set up and switched on and off in Settings → Coach, and
                     never deleted: it is the application's own routine. -->
                <button class="link" onclick={() => panels.openSettings('coach')}>
                  Edit in Coach
                </button>
                <button class="link" onclick={() => void assistant.runNow(routine.id)}>
                  Run now
                </button>
              {:else if isBrief}
                <!-- Switched on and off there too, beside what it covers:
                     a brief is never deleted, only switched off. -->
                <button class="link" onclick={() => panels.openSettings('briefs')}>
                  Edit in Briefs
                </button>
                <button class="link" onclick={() => void assistant.runNow(routine.id)}>
                  Run now
                </button>
              {:else}
                <button class="link" onclick={() => assistant.edit(routine)}>Edit</button>
                <button class="link" onclick={() => void assistant.runNow(routine.id)}>
                  Run now
                </button>
                <button
                  class={routine.enabled ? 'link' : 'btn btn-sm btn-outline'}
                  onclick={() => void assistant.toggle(routine)}
                >
                  {routine.enabled ? 'Switch off' : 'Switch on'}
                </button>
              {/if}
              <button class="link" onclick={() => assistant.toggleExpanded(routine.id)}>
                {assistant.expanded === routine.id ? 'Hide runs' : 'Runs'}
              </button>
              <span class="spacer"></span>
              {#if routine.lastRunAt}
                <span class="dim">last ran {relativeTime(routine.lastRunAt)}</span>
              {:else}
                <span class="dim">never run</span>
              {/if}
            </footer>
            {#if assistant.expanded === routine.id}
              <div class="runlog">
                {#each assistant.logFor(routine.id) as run (run.id)}
                  <div class="runrow">
                    <span class="pill {run.outcome}">{OUTCOME_WORDS[run.outcome]}</span>
                    <span class="dim">{relativeTime(run.startedAt)}</span>
                    {#if isDream}
                      <!-- Lazy, and only for a dream: the count is a query per
                           row, and only a dream's runs are ever worth asking
                           about proposals -- see docs/plans/dreaming.md. -->
                      {#await proposals.query({ runId: run.id })}
                        <span class="dim">…</span>
                      {:then rows}
                        {#if rows.length > 0}
                          <span class="dim">
                            {rows.length}
                            {rows.length === 1 ? 'proposal' : 'proposals'}
                          </span>
                        {/if}
                      {/await}
                    {/if}
                    {#if run.conversationId}
                      <button class="link" onclick={() => void openRun(run)}>Transcript</button>
                    {/if}
                  </div>
                {:else}
                  <p class="hint">Nothing has run yet.</p>
                {/each}
              </div>
            {/if}
          </article>
        {/snippet}

        <!-- Accounts and Memory both open with a sentence saying what the
             list below is; a populated Routines list had none. -->
        <p class="lead">
          A routine is a time and an instruction in your own words, run on its own and logged below.
        </p>

        {#if dreamRoutines.length > 0}
          <p class="lead heading">Dreams</p>
          {#each dreamRoutines as routine (routine.id)}
            {@render routineCard(routine)}
          {/each}
        {/if}
        {#if briefRoutines.length > 0}
          <p class="lead heading">Briefs</p>
          <p class="lead">
            Made by the app when a brief is switched on, and set up under
            <button class="link" onclick={() => panels.openSettings('briefs')}>Briefs</button>.
          </p>
          {#each briefRoutines as routine (routine.id)}
            {@render routineCard(routine)}
          {/each}
        {/if}
        {#if coachRoutines.length > 0}
          <p class="lead heading">Coach</p>
          <p class="lead">
            Made by the app, and set up under
            <button class="link" onclick={() => panels.openSettings('coach')}>Coach</button>.
          </p>
          {#each coachRoutines as routine (routine.id)}
            {@render routineCard(routine)}
          {/each}
        {/if}
        <!-- Under a heading of their own once there is one above them, or
             they would read as more of the dreams, briefs or the coach. -->
        {#if customRoutines.length > 0 && (dreamRoutines.length > 0 || briefRoutines.length > 0 || coachRoutines.length > 0)}
          <p class="lead heading">Your routines</p>
        {/if}
        {#each customRoutines as routine (routine.id)}
          {@render routineCard(routine)}
        {/each}
      {/if}
    {:else if pane === 'memory'}
      <p class="lead">
        Short facts it keeps between conversations, and reads at the start of every one. Anything
        that will not change — your name, where you live — belongs in
        <button class="link" onclick={() => panels.openSettings('profile')}>About you</button>
        instead.
      </p>

      {#if adding}
        <input
          class="field"
          placeholder="Plans the week on Sunday evening"
          bind:value={draftMemory}
          use:focusOnMount
          onblur={commitMemory}
          onkeydown={(e) => {
            if (e.key === 'Enter') commitMemory()
            if (e.key === 'Escape') {
              draftMemory = ''
              adding = false
            }
          }}
        />
      {/if}

      <p class="lead heading">What you've told it</p>
      {#if memoryGroups.told.length === 0 && !adding}
        <p class="hint">Nothing yet. It will remember things as you talk to it.</p>
      {/if}
      {#each memoryGroups.told as memory (memory.id)}
        <div class="memory">
          {#if editingMemory === memory.id}
            <input
              class="field"
              bind:value={memoryDraft}
              use:focusOnMount
              onblur={() => commitRewrite(memory.id)}
              onkeydown={(e) => {
                if (e.key === 'Enter') commitRewrite(memory.id)
                if (e.key === 'Escape') editingMemory = null
              }}
            />
          {:else}
            <button
              class="memtext"
              onclick={() => {
                editingMemory = memory.id
                memoryDraft = memory.text
              }}
            >
              {memory.text}
            </button>
            <button
              class="pinbtn"
              class:on={memory.pinned}
              title={memory.pinned ? 'It may forget this to make room' : 'Keep this'}
              onclick={() => void assistant.togglePinned(memory)}
            >
              <Icon name="pin" size={13} />
            </button>
            <button
              class="link"
              onclick={() => (pendingForget = { id: memory.id, text: memory.text })}
            >
              Forget
            </button>
          {/if}
        </div>
      {/each}

      {#if memoryGroups.noticed.length > 0 || memoryProposals.length > 0}
        <p class="lead heading">What it has noticed</p>
        <p class="hint">
          Noticed by a dream, not told to it. It may be wrong — say so, and it stops assuming it.
        </p>
        {#each memoryProposals as p (p.id)}
          <ProposalGhost proposal={p} confirm={true} color="var(--accent)">
            {recordAs(p, 'memory')?.text ?? p.caption}
          </ProposalGhost>
        {/each}
        {#each memoryGroups.noticed as memory (memory.id)}
          <div class="memory noticed">
            {#if editingMemory === memory.id}
              <input
                class="field"
                bind:value={memoryDraft}
                use:focusOnMount
                onblur={() => commitRewrite(memory.id)}
                onkeydown={(e) => {
                  if (e.key === 'Enter') commitRewrite(memory.id)
                  if (e.key === 'Escape') editingMemory = null
                }}
              />
            {:else}
              <button
                class="memtext"
                onclick={() => {
                  editingMemory = memory.id
                  memoryDraft = memory.text
                }}
              >
                {memory.text}
              </button>
              {#if memory.lastSupported}
                <span class="dim">last seen {relativeTime(memory.lastSupported)}</span>
              {/if}
              <button class="link" onclick={() => void confirmNoticed(memory.id)}>
                That’s right
              </button>
              <button class="link" onclick={() => void rejectNoticed(memory.id)}>Not true</button>
            {/if}
          </div>
        {/each}
      {/if}

      {#if memoryGroups.unassumed.length > 0}
        <p class="lead heading">What it won’t assume</p>
        <p class="hint">Struck out, and kept — so a later dream cannot learn them again.</p>
        {#each memoryGroups.unassumed as memory (memory.id)}
          <div class="memory rejected">
            <span class="memtext">{memory.text}</span>
            <button class="link" onclick={() => void restoreRejected(memory.id)}>Restore</button>
            <button
              class="link"
              onclick={() => (pendingForget = { id: memory.id, text: memory.text })}
            >
              Delete
            </button>
          </div>
        {/each}
      {/if}
    {:else}
      <!-- "Waiting for you": every pending proposal, grouped by kind, and a
           short history of what has been answered lately. -->
      {#if proposals.pending.length === 0}
        <EmptyState lead="Nothing waiting">
          {#snippet icon()}<Icon name="tick" size={34} weight={1.4} />{/snippet}
          {#snippet note()}
            Work it prepared but did not do turns up here — a task, a block of time, something it
            has noticed — until you accept or decline it.
          {/snippet}
        </EmptyState>
      {:else}
        {#each PROPOSAL_KINDS as kind (kind)}
          {@const rows = proposals.forKind(kind)}
          {#if rows.length > 0}
            <p class="lead heading">{PROPOSAL_KIND_LABELS[kind]}</p>
            {#each rows as p (p.id)}
              {#if kind === 'skill'}
                <ProposalGhost proposal={p} color="var(--accent)" onopen={() => openAbout(p)}>
                  <SkillProposalPreview proposal={p} />
                </ProposalGhost>
              {:else}
                <ProposalGhost proposal={p} color="var(--accent)" onopen={() => openAbout(p)} />
              {/if}
            {/each}
          {/if}
        {/each}
      {/if}

      <p class="lead heading">Recently answered</p>
      {#if loadingAnswered}
        <Loading />
      {:else if answered.length === 0}
        <p class="hint">Nothing in the last seven days.</p>
      {:else}
        {#each answered as p (p.id)}
          <div class="answered">
            <span class="memtext">{p.caption}</span>
            <span class="dim">{outcomeWord(p)}</span>
            {#if p.outcome.type === 'declined' && p.outcome.reason}
              <span class="dim">{reasonLabel(p.outcome.reason)}</span>
            {/if}
            {#if outcomeAt(p)}
              <span class="dim">{relativeTime(outcomeAt(p))}</span>
            {/if}
          </div>
        {/each}
      {/if}
    {/if}
  </div>
</div>

{#if pendingForget}
  <ConfirmDialog
    title="Forget this?"
    detail={'“' + pendingForget.text + '” will be removed. This cannot be undone.'}
    confirmLabel="Forget"
    onconfirm={forget}
    oncancel={() => (pendingForget = null)}
  />
{/if}

<style>
  .panes {
    display: flex;
    flex-direction: column;
    gap: var(--sp-3);
    min-width: 0;
  }

  .head {
    display: flex;
    align-items: center;
    gap: var(--sp-2);
  }

  .spacer {
    flex: 1;
  }

  .dim {
    color: var(--fg-faint);
    font-size: var(--text-sm);
  }

  .body {
    display: grid;
    align-content: start;
    gap: var(--sp-3);
    min-width: 0;
  }

  .lead {
    color: var(--fg-muted);
    font-size: var(--text-sm);
    line-height: 1.55;
  }

  .card {
    display: grid;
    gap: var(--sp-2);
    padding: var(--sp-4);
    border: 1px solid var(--border);
    border-radius: var(--radius);
    background: var(--bg);
  }

  .card.unseen {
    border-color: color-mix(in oklab, var(--accent) 45%, var(--border));
  }

  /* Off is said in words and in quieter text, not by fading the whole card:
     the links on it are still what somebody came to press, and must read at
     full contrast. */
  .card.off .name,
  .card.off .said {
    color: var(--fg-muted);
  }

  .cardhead,
  .cardfoot {
    display: flex;
    align-items: center;
    gap: var(--sp-3);
  }

  .name {
    font-weight: 600;
  }

  .pill {
    padding: 1px var(--sp-2);
    border-radius: var(--radius-pill);
    background: var(--bg-hover);
    color: var(--fg-muted);
    font-size: var(--text-xs);
  }

  .pill.failed {
    background: color-mix(in oklab, var(--danger) 18%, var(--bg-hover));
    color: var(--fg);
  }

  .pill.done {
    background: color-mix(in oklab, var(--accent) 16%, var(--bg-hover));
    color: var(--fg);
  }

  .reason {
    color: var(--fg-muted);
    font-size: var(--text-sm);
  }

  .said {
    color: var(--fg);
    font-size: var(--text-base);
    line-height: 1.55;
  }

  .said :global(p + p) {
    margin-top: var(--sp-2);
  }

  .said :global(ul),
  .said :global(ol) {
    margin: var(--sp-2) 0 var(--sp-2) var(--sp-4);
  }

  .link {
    color: var(--accent);
    font-size: var(--text-sm);
  }

  .link:hover {
    text-decoration: underline;
  }

  .editor,
  .templates {
    display: grid;
    gap: var(--sp-4);
    padding: var(--sp-4);
    border: 1px solid var(--border);
    border-radius: var(--radius);
    background: var(--bg);
  }

  .field-row {
    display: grid;
    gap: var(--sp-2);
  }

  .area {
    resize: vertical;
    font-family: inherit;
    line-height: 1.5;
  }

  .hint {
    color: var(--fg-faint);
    font-size: var(--text-xs);
    line-height: 1.5;
  }

  .when {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--sp-3);
  }

  .time {
    width: 8rem;
  }

  /* The model picker: as wide as a model's name, not the whole row, so the
     step limit sits beside it. */
  .model {
    width: auto;
    max-width: 24rem;
  }

  /* The lead-minutes box on a `beforeEvent` trigger. Named for what it is
     rather than `lead`, which this stylesheet already uses for the paragraph
     that introduces a pane -- two rules of that name in one file, and the
     narrower of them won, so every explanatory paragraph in this app was
     drawn in an eighty-pixel column. */
  .mins {
    width: 5rem;
  }

  .days {
    display: flex;
    gap: 4px;
  }

  .day {
    width: 28px;
    height: 28px;
    border-radius: var(--radius-sm);
    background: var(--bg-hover);
    color: var(--fg-muted);
    font-size: var(--text-xs);
    font-weight: 600;
  }

  .day.on {
    background: var(--accent);
    color: var(--fg-on-accent);
  }

  .toggle {
    display: flex;
    align-items: flex-start;
    gap: var(--sp-3);
  }

  .toggle small {
    display: block;
    color: var(--fg-faint);
    font-size: var(--text-xs);
  }

  /* What belongs to the choice above it: asking goes with the chat, and which
     link or account sits under the box that turned it on. */
  .sub {
    margin-left: calc(13px + var(--sp-3));
  }

  select.sub {
    justify-self: start;
    width: auto;
    min-width: 16rem;
    max-width: calc(100% - 13px - var(--sp-3));
  }

  .editorfoot {
    display: flex;
    align-items: center;
    gap: var(--sp-3);
  }

  .template {
    display: grid;
    gap: 2px;
    padding: var(--sp-3);
    border: 1px solid var(--border);
    border-radius: var(--radius-sm);
    text-align: left;
  }

  .template:hover:not(:disabled) {
    background: var(--bg-hover);
  }

  .template:disabled {
    opacity: 0.5;
  }

  .tname {
    font-weight: 600;
  }

  .tnote {
    color: var(--fg-faint);
    font-size: var(--text-sm);
  }

  .memory {
    display: flex;
    align-items: center;
    gap: var(--sp-2);
    padding: var(--sp-2) 0;
    border-bottom: 1px solid var(--border);
  }

  .memtext {
    flex: 1;
    color: var(--fg);
    font-size: var(--text-base);
    text-align: left;
  }

  .memtext:hover {
    text-decoration: underline dotted;
  }

  .pinbtn {
    display: grid;
    place-items: center;
    width: 22px;
    height: 22px;
    border-radius: var(--radius-sm);
    color: var(--fg-faint);
  }

  .pinbtn.on {
    background: var(--bg-active);
    color: var(--fg);
  }

  /* A group heading in the memory list and the "Waiting for you" pane --
     the same weight as `.lead` but a touch heavier, so it reads as a label
     rather than another sentence of explanation. */
  .heading {
    margin-top: var(--sp-2);
    color: var(--fg);
    font-size: var(--text-sm);
    font-weight: 600;
  }

  .memory.noticed .memtext,
  .memory.rejected .memtext {
    opacity: 0.8;
  }

  .memory.rejected .memtext {
    text-decoration: line-through;
    text-decoration-color: var(--fg-faint);
  }

  /* The dream's scope, beside its name. Its own colour would be one too many
     -- this reuses the same muted pill every outcome word already draws. */
  .pill.dream {
    background: color-mix(in oklab, var(--accent) 14%, var(--bg-hover));
    color: var(--fg-muted);
  }

  .runlog {
    display: grid;
    gap: var(--sp-1);
    padding-top: var(--sp-2);
    border-top: 1px solid var(--border);
  }

  .runrow {
    display: flex;
    align-items: center;
    gap: var(--sp-3);
  }

  .answered {
    display: flex;
    align-items: baseline;
    gap: var(--sp-3);
    padding: var(--sp-2) 0;
    border-bottom: 1px solid var(--border);
    font-size: var(--text-sm);
  }

  .answered .memtext {
    flex: 1;
    color: var(--fg);
  }

  /* ── A phone ──────────────────────────────────────────────────────────
     One column, and an action under a card is a finger's height: the
     links in a card's foot, a memory's own buttons, a proposal's two
     answers. */
  :global([data-phone]) .cardhead,
  :global([data-phone]) .runrow,
  :global([data-phone]) .answered,
  :global([data-phone]) .editorfoot {
    flex-wrap: wrap;
  }
  :global([data-phone]) .cardfoot {
    flex-wrap: wrap;
    gap: 0 var(--sp-1);
    margin-inline: calc(var(--sp-2) * -1);
  }
  :global([data-phone]) .cardfoot .link,
  :global([data-phone]) .runrow .link,
  :global([data-phone]) .memory .link {
    display: inline-flex;
    align-items: center;
    min-height: 44px;
    padding: 0 var(--sp-2);
    font-size: var(--text-base);
  }
  :global([data-phone]) .cardfoot .dim {
    padding: 0 var(--sp-2);
  }
  :global([data-phone]) .memory {
    flex-wrap: wrap;
    gap: 0 var(--sp-1);
  }
  :global([data-phone]) .memtext {
    flex: 1 1 100%;
    min-height: 44px;
    padding: var(--sp-2) 0;
  }
  :global([data-phone]) .memory .dim {
    flex: 1;
  }
  :global([data-phone]) .pinbtn {
    width: 44px;
    height: 44px;
  }
  :global([data-phone]) .days {
    width: 100%;
  }
  :global([data-phone]) .day {
    flex: 1;
    min-width: 0;
    height: 44px;
  }
  :global([data-phone]) .template {
    min-height: 56px;
  }
  :global([data-phone]) .editor,
  :global([data-phone]) .templates {
    padding: var(--sp-3);
    /* One column as wide as the card and no wider: left to its content, the
       column took the widest row's -- the clock field, which WebKit gives
       seconds -- and the card ran off the screen's edge. */
    grid-template-columns: minmax(0, 1fr);
  }
  /* A proposal's answers on a line of their own, as wide as they need: the
     card is the width of the screen, and beside a caption two buttons left it
     a few letters. Over the component's own rule, which only does this in a
     column under 280px. */
  :global([data-phone]) .panes :global(.proposal:not(.compact) .answers) {
    flex-basis: 100%;
    justify-content: flex-end;
    gap: var(--sp-2);
  }
  :global([data-phone]) .panes :global(.proposal .answers > button) {
    min-height: 44px;
    padding: 0 var(--sp-4);
    font-size: var(--text-sm);
  }
  :global([data-phone]) .panes :global(.proposal .open),
  :global([data-phone]) .panes :global(.proposal .caption),
  :global([data-phone]) .panes :global(.proposal .why) {
    white-space: normal;
  }
  :global([data-phone]) .panes :global(.proposal .open) {
    min-height: 44px;
    padding: var(--sp-1) 0;
  }
  /* What the Overview and Assistant pass added beside it: the card's own
     padding, the head's spacer dropped when it wraps, the "more" links at a
     finger's height, and fields sized to the column. */
  :global([data-phone]) .card {
    padding: var(--sp-3);
  }
  :global([data-phone]) .cardhead .spacer {
    display: none;
  }
  :global([data-phone]) .panes .more {
    display: inline-flex;
    align-items: center;
    min-height: 44px;
    padding: 0 var(--sp-2);
  }
  :global([data-phone]) .time,
  :global([data-phone]) .mins {
    width: 100%;
    max-width: 10rem;
  }
  :global([data-phone]) .model {
    width: 100%;
    max-width: none;
  }
  :global([data-phone]) select.sub {
    min-width: 0;
    width: calc(100% - 13px - var(--sp-3));
  }
  :global([data-phone]) .toggle {
    min-height: 44px;
    align-items: center;
  }
</style>
