<script lang="ts">
  // Handing a goal to the assistant, and seeing where it stands.
  //
  // Not driven, it is one calm card and a button. Driven, it is the stage and
  // the forecast the assistant last gave, what it was told (why, rhythm), this
  // week as the vault counts it, the latest review and what changes, and the
  // few things the owner decides: how hard to push, pause, stop. The plan
  // itself is a note, opened where notes are; the assistant rewrites it.

  import { untrack } from 'svelte'
  import { api } from '../lib/api'
  import { agent } from '../lib/agent.svelte'
  import { app } from '../lib/state.svelte'
  import { notes } from '../lib/notes.svelte'
  import { purpose } from '../lib/purpose.svelte'
  import { formatMinutes, friendlyDate, plural } from '../lib/format'
  import { FORECAST_LABELS, STAGE_LABELS, kickoffMessage, talkMessage } from '../lib/goal-drive'
  import type { Drive, Goal, GoalProgress, Push } from '../lib/types'
  import ConfirmDialog from './ConfirmDialog.svelte'
  import Icon from './Icon.svelte'
  import Loading from './Loading.svelte'

  /** Open the assistant on a new thread and say something in it. */
  async function talkAbout(message: string): Promise<boolean> {
    if (!agent.supported) return false
    if (app.section !== 'assistant' && !agent.open) await agent.toggle()
    await agent.ensureLoaded()
    await agent.startThread()
    return agent.send(message, null)
  }

  let { goal }: { goal: Goal } = $props()

  const drive = $derived(goal.drive ?? null)
  const writable = $derived(app.status?.writable !== false)

  const PUSHES: { id: Push | 'same'; label: string }[] = [
    { id: 'same', label: 'Usual' },
    { id: 'gentle', label: 'Gentle' },
    { id: 'steady', label: 'Steady' },
    { id: 'firm', label: 'Firm' },
  ]

  let progress = $state<GoalProgress | null>(null)
  let loading = $state(false)
  let failed = $state(false)
  let seq = 0

  // The numbers are the vault's, asked for again when the goal, its stage or
  // its reviews change -- the assistant writes a review while this is open.
  $effect(() => {
    const id = goal.id
    void drive?.stage
    void drive?.reviews?.length
    if (!drive || drive.stage === 'finished') {
      progress = null
      return
    }
    const mine = ++seq
    loading = true
    failed = false
    api
      .goalProgress(id)
      .then((p) => {
        if (mine === seq) progress = p
      })
      .catch(() => {
        if (mine === seq) failed = true
      })
      .finally(() => {
        if (mine === seq) loading = false
      })
  })

  // The two sentences are edited in place and saved when the field is left.
  // The assistant writes them too, during the kickoff conversation beside
  // this card, so a field nobody has touched follows what is stored; one
  // being edited keeps the owner's words.
  let why = $state('')
  let rhythm = $state('')
  let stored = { goal: '', why: '', rhythm: '' }
  $effect(() => {
    const now = { goal: goal.id, why: drive?.why ?? '', rhythm: drive?.rhythm ?? '' }
    untrack(() => {
      const other = now.goal !== stored.goal
      if (other || why === stored.why) why = now.why
      if (other || rhythm === stored.rhythm) rhythm = now.rhythm
      stored = now
    })
  })

  let allReviews = $state(false)
  let stopping = $state(false)
  let busy = $state(false)

  const reviews = $derived([...(drive?.reviews ?? [])].reverse())
  const latest = $derived(reviews[0] ?? null)
  const earlier = $derived(reviews.slice(1))

  async function start() {
    if (busy) return
    busy = true
    try {
      if (await purpose.driveGoal(goal.id, true)) await talkAbout(kickoffMessage(goal))
    } finally {
      busy = false
    }
  }

  async function change(patch: Partial<Drive>) {
    if (!drive) return
    await purpose.setDrive(goal.id, { ...$state.snapshot(drive), ...patch })
  }

  async function saveWords() {
    if (!drive || (why === drive.why && rhythm === drive.rhythm)) return
    why = why.trim()
    rhythm = rhythm.trim()
    await change({ why, rhythm })
  }

  async function stop() {
    stopping = false
    await purpose.driveGoal(goal.id, false)
  }

  async function openPlan() {
    const id = drive?.planNoteId
    if (id && (await app.goTo('notes'))) await notes.openNote(id)
  }

  const pushNow = $derived<Push | 'same'>(drive?.push ?? 'same')

  function week(p: GoalProgress): string[] {
    const out: string[] = []
    if (p.sessionsPlanned > 0) {
      out.push(`${p.sessionsDone} of ${plural(p.sessionsPlanned, 'session')}`)
      out.push(`${formatMinutes(p.minutesDone)} of ${formatMinutes(p.minutesPlanned)}`)
    } else {
      out.push('No sessions in the calendar yet')
    }
    out.push(`${plural(p.tasksDoneThisWeek, 'task')} finished, ${p.openTasks} open`)
    return out
  }

  function left(weeks: number): string {
    if (weeks < 0) return 'Past its horizon'
    if (weeks === 0) return 'Under a week left'
    return `${plural(weeks, 'week')} left`
  }
</script>

{#if !drive || drive.stage === 'finished'}
  <section class="drive card" aria-labelledby="drive-offer">
    <h3 id="drive-offer">
      <Icon name="wing" size={14} />
      {drive ? 'The assistant drove this' : 'Let the assistant drive this'}
    </h3>
    <p class="about">
      It makes a plan with you, puts the sessions in your calendar, checks in, and tells you
      honestly each week how it is going.
    </p>
    {#if drive && reviews.length > 0}
      <p class="small dim">
        Finished with {plural(reviews.length, 'review')}. The last forecast was
        {FORECAST_LABELS[reviews[0]!.forecast].toLowerCase()}.
      </p>
    {/if}
    <div class="row">
      <button
        class="btn btn-primary"
        disabled={!writable || !agent.supported || busy}
        onclick={() => void start()}
      >
        {drive ? 'Drive it again' : 'Let the assistant drive this'}
      </button>
    </div>
  </section>
{:else}
  <section class="drive card" aria-labelledby="drive-head">
    <header class="head">
      <h3 id="drive-head"><Icon name="wing" size={14} /> The assistant is driving this</h3>
      <span class="pills">
        <span class="pill stage">{STAGE_LABELS[drive.stage]}</span>
        {#if latest}
          <span class="pill {latest.forecast}">{FORECAST_LABELS[latest.forecast]}</span>
        {/if}
      </span>
    </header>

    {#if drive.stage === 'kickoff' && !drive.planNoteId}
      <p class="about">
        Waiting for the conversation where you agree why, how often and how hard. Nothing goes in
        your calendar until then.
      </p>
      <div class="row">
        <button
          class="btn btn-primary"
          disabled={!agent.supported}
          onclick={() => void talkAbout(kickoffMessage(goal))}
        >
          Start the conversation
        </button>
      </div>
    {/if}

    <label class="eyebrow lab" for="drive-why">Why it matters</label>
    <textarea
      id="drive-why"
      rows="2"
      bind:value={why}
      disabled={!writable}
      placeholder="In your own words."
      onblur={() => void saveWords()}
    ></textarea>

    <label class="eyebrow lab" for="drive-rhythm">Rhythm</label>
    <textarea
      id="drive-rhythm"
      rows="1"
      bind:value={rhythm}
      disabled={!writable}
      placeholder="Three runs a week, the long one on Sunday."
      onblur={() => void saveWords()}
      onkeydown={(e) => {
        if (e.key !== 'Enter') return
        e.preventDefault()
        e.currentTarget.blur()
      }}
    ></textarea>

    {#if drive.stage !== 'kickoff' || drive.planNoteId}
      <h4 class="eyebrow lab">This week</h4>
      {#if loading && !progress}
        <Loading />
      {:else if failed && !progress}
        <p class="small dim" role="status">Could not work out the week just now.</p>
      {:else if progress}
        <ul class="week">
          {#each week(progress) as line (line)}<li>{line}</li>{/each}
          {#each progress.measures as m (m.trackerId)}
            <li>
              <b>{m.name}</b>: {m.line}{#if m.standing}
                <span class="dim"> · {m.standing}</span>{/if}
            </li>
          {/each}
          {#if progress.weeksLeft != null}<li>{left(progress.weeksLeft)}</li>{/if}
        </ul>
      {/if}
    {/if}

    {#if latest}
      <h4 class="eyebrow lab">Latest review · {friendlyDate(latest.on)}</h4>
      <p class="review">{latest.summary}</p>
      {#if latest.next}
        <p class="review next"><b>Next week:</b> {latest.next}</p>
      {/if}
      {#if earlier.length > 0}
        <button
          class="linkbtn"
          aria-expanded={allReviews}
          onclick={() => (allReviews = !allReviews)}
        >
          {allReviews ? 'Hide earlier reviews' : `Earlier reviews (${earlier.length})`}
        </button>
        {#if allReviews}
          <ol class="earlier">
            {#each earlier as r (r.on)}
              <li>
                <span class="when">{friendlyDate(r.on)}</span>
                <span class="pill {r.forecast}">{FORECAST_LABELS[r.forecast]}</span>
                <p class="review">{r.summary}</p>
                {#if r.next}<p class="review next"><b>Then:</b> {r.next}</p>{/if}
              </li>
            {/each}
          </ol>
        {/if}
      {/if}
    {/if}

    <span class="eyebrow lab" id="drive-push">How hard to push on this goal</span>
    <div class="seg-group" role="radiogroup" aria-labelledby="drive-push">
      {#each PUSHES as p (p.id)}
        <button
          class="seg-opt"
          class:on={pushNow === p.id}
          role="radio"
          aria-checked={pushNow === p.id}
          disabled={!writable}
          onclick={() => void change({ push: p.id === 'same' ? null : p.id })}
        >
          {p.label}
        </button>
      {/each}
    </div>

    <div class="row actions">
      {#if drive.planNoteId}
        <button class="btn" onclick={() => void openPlan()}>Open the plan</button>
      {/if}
      {#if agent.supported}
        <button class="btn" onclick={() => void talkAbout(talkMessage(goal))}>Talk about it</button>
      {/if}
      {#if drive.stage === 'paused'}
        <button
          class="btn"
          disabled={!writable}
          onclick={() => void change({ stage: drive.planNoteId ? 'underWay' : 'kickoff' })}
        >
          Resume
        </button>
      {:else}
        <button class="btn" disabled={!writable} onclick={() => void change({ stage: 'paused' })}>
          Pause
        </button>
      {/if}
      <button class="btn btn-ghost-danger" disabled={!writable} onclick={() => (stopping = true)}>
        Stop driving
      </button>
    </div>
  </section>
{/if}

{#if stopping}
  <ConfirmDialog
    title={'Stop driving “' + goal.title + '”?'}
    detail="The assistant stops planning sessions and checking in. The plan note and the reviews stay where they are, and you can hand it back later."
    confirmLabel="Stop driving"
    onconfirm={() => void stop()}
    oncancel={() => (stopping = false)}
  />
{/if}

<style>
  .card {
    display: flex;
    flex-direction: column;
    gap: var(--sp-2);
    margin: var(--sp-4) 0 var(--sp-2);
    padding: var(--sp-3);
    border: 1px solid var(--border);
    border-radius: var(--radius);
    background: var(--bg-raised);
  }
  .head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--sp-2);
    flex-wrap: wrap;
  }
  h3 {
    display: flex;
    align-items: center;
    gap: var(--sp-2);
    margin: 0;
    font-size: var(--text-base);
    font-weight: 600;
  }
  .about {
    margin: 0;
    color: var(--fg-muted);
    font-size: var(--text-sm);
    line-height: var(--leading-normal);
  }
  .small {
    margin: 0;
    font-size: var(--text-xs);
    line-height: var(--leading-normal);
  }
  .dim {
    color: var(--fg-faint);
  }
  .lab {
    display: block;
    margin: var(--sp-2) 0 0;
  }
  textarea {
    width: 100%;
    padding: var(--sp-2);
    border: 1px solid var(--border);
    border-radius: var(--radius-sm);
    background: var(--bg);
    color: var(--fg);
    font: inherit;
    font-size: var(--text-base);
  }
  textarea {
    field-sizing: content;
    resize: none;
    line-height: var(--leading-normal);
  }
  .row {
    display: flex;
    flex-wrap: wrap;
    gap: var(--sp-2);
  }
  .actions {
    margin-top: var(--sp-2);
  }
  .pills {
    display: inline-flex;
    gap: var(--sp-1);
  }
  .pill {
    padding: 1px var(--sp-2);
    border-radius: var(--radius-pill);
    background: var(--bg-hover);
    color: var(--fg-muted);
    font-size: var(--text-xs);
    font-weight: 600;
    white-space: nowrap;
  }
  .pill.onTrack {
    background: color-mix(in oklab, var(--success) 18%, var(--bg-hover));
    color: var(--fg);
  }
  .pill.atRisk {
    background: color-mix(in oklab, var(--warning) 22%, var(--bg-hover));
    color: var(--fg);
  }
  .pill.offTrack {
    background: color-mix(in oklab, var(--danger) 18%, var(--bg-hover));
    color: var(--fg);
  }
  .week {
    display: flex;
    flex-direction: column;
    gap: 2px;
    margin: 0;
    padding-left: var(--sp-4);
    color: var(--fg-muted);
    font-size: var(--text-sm);
  }
  .review {
    margin: 0;
    color: var(--fg-muted);
    font-size: var(--text-sm);
    line-height: var(--leading-normal);
  }
  .review.next {
    color: var(--fg);
  }
  .linkbtn {
    align-self: flex-start;
    color: var(--fg-subtle);
    font-size: var(--text-sm);
    text-decoration: underline;
    text-underline-offset: 2px;
  }
  .linkbtn:hover {
    color: var(--fg);
  }
  .earlier {
    display: flex;
    flex-direction: column;
    gap: var(--sp-3);
    margin: 0;
    padding: 0;
    list-style: none;
  }
  .earlier .when {
    margin-right: var(--sp-2);
    color: var(--fg-faint);
    font-size: var(--text-xs);
  }
</style>
