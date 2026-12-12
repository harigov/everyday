<script lang="ts">
  // Goals, grouped under the areas they belong to, in the todo app.
  //
  // This was a pane of the Overview, which was the wrong address for it in a
  // way that was only obvious once the Overview stopped being four fixed
  // screens. A goal is what work is *for*: the projects and tasks that make
  // it happen are one click away in this app, "File under" on a project's
  // menu points at it, and reading how a goal is going means reading what is
  // open under it. Keeping it in the reporting app meant leaving the place
  // where the work is to look at the reason for the work.
  //
  // The areas it groups by are not edited here. They are defined once, in
  // Settings under About You, because an area is a fact about the person that
  // four different apps file things under -- not this pane's data.

  import { friendlyDate, formatMinutes, plural } from '../lib/format'
  import { menu } from '../lib/menu.svelte'
  import { SEP, tidyMenu, type MenuItem } from '../lib/menu'
  import { goalAreaItems, goalStatusItems } from '../lib/menus'
  import { details, phone } from '../lib/phone.svelte'
  import { inTopBar } from '../lib/topbar.svelte'
  import { GOAL_STATUS_LABELS as STATUS_LABELS } from '../lib/labels'
  import { panels } from '../lib/panels.svelte'
  import { purpose } from '../lib/purpose.svelte'
  import { todo } from '../lib/todo.svelte'
  import { app } from '../lib/state.svelte'
  import { activityName } from '../lib/health'
  import {
    FORECAST_LABELS,
    WORKOUT_ACTIVITIES,
    WORKOUT_MEASURES,
    latestForecast,
    workoutsName,
  } from '../lib/goal-drive'
  import { focusOnMount } from '../lib/focus'
  import type {
    AreaId,
    Activity,
    Goal,
    GoalId,
    GoalStatus,
    QuickBackfillPick,
    Target,
    Tracker,
    WorkoutMeasure,
  } from '../lib/types'
  import { api } from '../lib/api'
  import { ask, quick, slot } from '../lib/quick.svelte'
  import { library } from '../lib/library.svelte'
  import { screentime } from '../lib/screentime.svelte'
  import { rowName } from '../lib/screentime'
  import { targets } from '../lib/targets.svelte'
  import { tracking } from '../lib/tracking.svelte'
  import {
    describeProgress,
    HEALTH_MEASURES,
    healthMeasure,
    healthSource,
    isDayReading,
    isManual,
  } from '../lib/tracker'
  import Suggestions from './Suggestions.svelte'
  import ConfirmDialog from './ConfirmDialog.svelte'
  import EmptyState from './EmptyState.svelte'
  import GoalDrive from './GoalDrive.svelte'
  import Icon from './Icon.svelte'
  import Meter from './Meter.svelte'
  import TargetEditor from './TargetEditor.svelte'
  import TrackerIcon from './TrackerIcon.svelte'

  let newGoal = $state<Record<string, string>>({})
  let pendingDelete = $state<{ id: string; title: string } | null>(null)

  const goal = $derived(purpose.selected ? purpose.goal(purpose.selected) : undefined)

  const areaChoices = $derived(goal ? purpose.areasFor(goal) : [])

  /**
   * Move the open goal to the area just picked, or put the select back if
   * the save is refused -- it shows the pick before anything is written.
   */
  async function moveGoal(select: HTMLSelectElement) {
    const target = goal
    if (!target || target.areaId === select.value) return
    if (!(await purpose.saveGoal({ ...$state.snapshot(target), areaId: select.value }))) {
      select.value = target.areaId
    }
  }
  const activity = $derived(goal ? (purpose.activity.get(goal.id) ?? null) : null)

  async function add(areaId: AreaId) {
    const title = (newGoal[areaId] ?? '').trim()
    if (!title) return
    newGoal = { ...newGoal, [areaId]: '' }
    await create(areaId, title)
  }

  /** Write a goal under an area, select it, and ask for its proposals. */
  async function create(areaId: AreaId, title: string): Promise<Goal | null> {
    const made = await purpose.addGoal(areaId, title)
    if (!made) return null
    purpose.selected = made.id

    // Two things at once, both proposals against a goal that already exists.
    //
    // The wording, because "get fitter" is not a goal and "run 10k without
    // stopping" is -- and the difference is what makes it possible to tell
    // whether you got there.
    //
    // And the backfill, because a goal written today has nothing pointing at
    // it: its activity chart is empty and it looks abandoned on the day it
    // was made. Matching it against tasks that have no purpose yet is what
    // makes the balance report useful in week one rather than month three.
    void ask('purpose.goal', () => api.quickGoalWording({ title, areaId })).then((better) => {
      if (better && better !== title) wording = { goalId: made.id, text: better }
    })
    void backfill(made.id)
    return made
  }

  // ── a goal typed without an area ─────────────────────────────────────
  //
  // A goal cannot exist without an area, so unlike a task it cannot be saved
  // first and filed a second later: the title is sent for a suggestion, and
  // whatever comes back -- an area, a new area to make, or no idea -- ends
  // with the person's own say or a note that says where it went.

  let topTitle = $state('')
  let finding = $state(false)
  /** What is waiting on the person: the typed title, and why we are asking. */
  let asking = $state<{ title: string; newArea: string | null; why: string } | null>(null)
  /** Where the last goal went, so it can be moved. Fades by itself. */
  let placed = $state<{ goalId: GoalId } | null>(null)
  let placedTimer: ReturnType<typeof setTimeout> | undefined

  $effect(() => () => clearTimeout(placedTimer))

  function clearPlaced() {
    clearTimeout(placedTimer)
    placed = null
  }

  async function placeGoal(areaId: AreaId, title: string) {
    const made = await create(areaId, title)
    if (!made) {
      // Not written, and the title is still wanted.
      topTitle = title
      return
    }
    asking = null
    placed = { goalId: made.id }
    clearTimeout(placedTimer)
    placedTimer = setTimeout(() => (placed = null), 8000)
  }

  async function addTop() {
    const title = topTitle.trim()
    if (!title || finding) return
    clearPlaced()
    asking = null
    finding = true
    const answer = await purpose.suggestArea(title)
    finding = false
    if (answer?.type === 'area' && purpose.area(answer.areaId)) {
      topTitle = ''
      await placeGoal(answer.areaId, title)
    } else if (answer?.type === 'newArea' && answer.name.trim()) {
      asking = { title, newArea: answer.name.trim(), why: '' }
    } else {
      asking = { title, newArea: null, why: answer?.type === 'unsure' ? answer.why.trim() : '' }
    }
  }

  async function makeAreaFor(name: string, title: string) {
    const area = await purpose.addArea(name)
    if (!area) return
    topTitle = ''
    await placeGoal(area.id, title)
  }

  function chooseAreaFor(event: MouseEvent, title: string) {
    const areas = purpose.activeAreas
    menu.show(
      event,
      areas.length === 0
        ? [{ label: 'No areas yet', disabled: true }]
        : areas.map((a) => ({
            label: a.name,
            dot: a.color,
            run: () => {
              topTitle = ''
              void placeGoal(a.id, title)
            },
          })),
    )
  }

  function moveMenu(event: MouseEvent) {
    const g = placed ? purpose.goal(placed.goalId) : undefined
    if (g) menu.show(event, goalAreaItems(g))
  }

  const placedGoal = $derived(placed ? purpose.goal(placed.goalId) : undefined)
  const placedArea = $derived(placedGoal ? purpose.area(placedGoal.areaId) : undefined)

  // ── proposals against a goal just written ────────────────────────────

  let wording = $state<{ goalId: GoalId; text: string } | null>(null)
  let backfillPicks = $state<QuickBackfillPick[]>([])
  let backfillChips = $state<{ key: string; label: string }[]>([])
  const backfillSlot = slot<QuickBackfillPick[]>()

  async function backfill(goalId: GoalId) {
    await backfillSlot.run(
      'purpose.backfill',
      () => api.quickGoalBackfill(goalId),
      (picks) => {
        backfillPicks = picks ?? []
        backfillChips = backfillPicks.map((p) => ({ key: p.taskId, label: p.title }))
      },
    )
  }

  /** File one existing task under the open goal. The ordinary patch. */
  function acceptBackfill(taskId: string) {
    const target = purpose.selected
    if (!target) return
    todo.patch(taskId, {
      purpose: { type: 'goal', id: target },
    })
  }

  /** The goal whose title is being edited in the rail, if any. */
  let renamingId = $state<GoalId | null>(null)
  let renameDraft = $state('')

  function startRename(target: Goal) {
    renameDraft = target.title
    renamingId = target.id
    purpose.selected = target.id
  }

  async function commitRename() {
    const target = goal
    const title = renameDraft.trim()
    renamingId = null
    if (!target || !title || title === target.title) return
    await purpose.saveGoal({ ...$state.snapshot(target), title })
  }

  function goalMenu(target: Goal): MenuItem[] {
    return tidyMenu([
      {
        label: 'Open goal',
        icon: 'target',
        run: () => todo.setScope({ kind: 'goal', id: target.id }),
      },
      {
        label: 'Targets and notes',
        icon: 'pencil',
        disabled: purpose.selected === target.id,
        run: () => (purpose.selected = target.id),
      },
      { label: 'Rename…', icon: 'pencil', run: () => startRename(target) },
      SEP,
      { label: 'Area', icon: 'compass', items: goalAreaItems(target) },
      { label: 'Status', icon: 'flag', items: goalStatusItems(target) },
      SEP,
      {
        label: 'Delete goal…',
        icon: 'trash',
        danger: true,
        run: () => (pendingDelete = { id: target.id, title: target.title }),
      },
    ])
  }

  // ── targets ──────────────────────────────────────────────────────────
  //
  // A goal measures itself through the trackers filed under it. What this
  // section adds is the other direction: starting from the goal, pick what
  // to count -- time filed under it, things finished off a shelf, a tracker
  // you already keep, or a new one -- and say how much of it, per what.
  // Behind "time on this goal" and "books finished" is a derived tracker the
  // core works out for itself; the section never says so, because from here
  // it is a target, not a tracker.

  const measured = $derived(goal ? targets.trackersOf(goal.id) : [])
  const measures = $derived(goal ? targets.measuresOf(goal.id) : [])

  /** The tracker whose targets are open for editing, if any. */
  let editingTargets = $state<string | null>(null)
  /**
   * What its editor shows: the saved targets plus any still being written.
   * Only the ones with a number are saved, on every change, so a row just
   * added is not dropped by the save before anybody has typed into it.
   */
  let editDraft = $state<Target[]>([])

  function toggleEditing(tracker: Tracker) {
    if (editingTargets === tracker.id) {
      editingTargets = null
      return
    }
    editDraft = structuredClone($state.snapshot(tracker.targets ?? []))
    editingTargets = tracker.id
  }

  /** The add form: what to count, and the targets drafted for it. */
  let adding = $state<{
    measure: string
    name: string
    unit: string
    /** For a workouts measure: one activity, or `''` for every one. */
    activity: string
    workout: WorkoutMeasure
    draft: Target[]
  } | null>(null)

  $effect(() => {
    // A new goal selected is a different form.
    void purpose.selected
    adding = null
    editingTargets = null
  })

  /** A shelf in its own words: "Books: read", "Restaurants: been". */
  function shelfWords(shelf: { name: string; verbs: { done: string } }): string {
    return `${shelf.name}: ${shelf.verbs.done.toLowerCase()}`
  }

  /** Manual trackers not already filed under this goal: "use one I keep". */
  const reusable = $derived(
    goal
      ? tracking.loggable.filter((t) => !(t.purpose?.type === 'goal' && t.purpose.id === goal.id))
      : [],
  )

  /** The apps and sites a goal can be measured by: the most used, by key. */
  const screenItems = $derived(
    app.supportsScreenTime
      ? [...screentime.apps]
          .filter((r) => !r.label?.ignored)
          .sort((a, b) => b.recentSecs - a.recentSecs)
          .slice(0, 15)
      : [],
  )

  /** A screen-time measure's source: `screen`, `screen:cat:<id>`, `screen:item:<key>`. */
  function screenSource(m: string): Extract<Tracker['source'], { type: 'screenTime' }> {
    if (m.startsWith('screen:cat:')) {
      return { type: 'screenTime', category: m.slice('screen:cat:'.length) }
    }
    if (m.startsWith('screen:item:')) {
      return { type: 'screenTime', item: m.slice('screen:item:'.length) }
    }
    return { type: 'screenTime' }
  }

  function startAdding() {
    if (library.kinds.length === 0) void library.refreshKinds()
    if (app.supportsScreenTime) void screentime.ensureLabels()
    adding = {
      measure: 'time',
      name: '',
      unit: 'min',
      activity: '',
      workout: 'sessions',
      draft: [{ min: null, max: null, per: 'week', tally: 'value' }],
    }
  }

  function workoutsSource(): Extract<Tracker['source'], { type: 'workouts' }> {
    return {
      type: 'workouts',
      activity: (adding?.activity || null) as Activity | null,
      measure: adding?.workout ?? 'sessions',
    }
  }

  function workoutUnit(): string {
    return WORKOUT_MEASURES.find((w) => w.id === adding?.workout)?.unit ?? ''
  }

  /** The shape the draft is being written against, for the editor's words. */
  const addingShape = $derived.by((): Pick<Tracker, 'kind' | 'unit' | 'source'> => {
    const m = adding?.measure ?? 'time'
    if (m === 'time') return { kind: 'amount', unit: 'min', source: { type: 'time' } }
    if (m.startsWith('finished:')) return { kind: 'amount', unit: '', source: { type: 'finished' } }
    if (m === 'screen' || m.startsWith('screen:'))
      return { kind: 'amount', unit: 'min', source: screenSource(m) }
    if (m === 'workouts') {
      return { kind: 'amount', unit: workoutUnit(), source: workoutsSource() }
    }
    if (m === 'tasksDone') return { kind: 'amount', unit: '', source: { type: 'tasksDone' } }
    const health = healthMeasure(m)
    if (health) return { kind: 'amount', unit: health.unit, source: healthSource(health) }
    if (m.startsWith('tracker:')) {
      const t = tracking.tracker(m.slice('tracker:'.length))
      if (t) return t
    }
    return { kind: 'amount', unit: adding?.unit ?? '', source: { type: 'manual' } }
  })

  /**
   * Bring the draft's tallies in line with what is being counted.
   *
   * The editor shows a fixed word for a derived measure or a check, but the
   * draft keeps whatever tally was picked before the switch -- so "days",
   * chosen against a tracker kept by hand and then carried onto time filed
   * under the goal, would save as "60 days a week".
   */
  function fitTallies(draft: Target[], shape: Pick<Tracker, 'kind' | 'source'>): Target[] {
    const derived = !!shape.source && shape.source.type !== 'manual'
    const tally =
      derived || shape.kind === 'scale' ? 'value' : shape.kind === 'check' ? 'days' : null
    return tally ? draft.map((t) => ({ ...t, tally })) : draft
  }

  /**
   * Bring the draft's periods in line with what is being counted: a health
   * reading that is a value of its day -- an average, a last reading, a
   * share in range -- is only ever counted "a day", and a week of them does
   * not add up to anything.
   */
  function fitPeriods(draft: Target[], shape: Pick<Tracker, 'source'>): Target[] {
    return isDayReading(shape) ? draft.map((t) => ({ ...t, per: 'day' as const })) : draft
  }

  const ready = $derived(
    !!adding &&
      adding.draft.some((t) => t.min != null || t.max != null) &&
      (adding.measure !== 'new' || adding.name.trim() !== ''),
  )

  async function commitAdding() {
    const form = adding
    const g = goal
    if (!form || !g || !ready) return
    const draft = fitPeriods(
      fitTallies(
        form.draft.filter((t) => t.min != null || t.max != null),
        addingShape,
      ),
      addingShape,
    )
    const health = healthMeasure(form.measure)
    const filed = { type: 'goal' as const, id: g.id }

    if (form.measure.startsWith('tracker:')) {
      const existing = tracking.tracker(form.measure.slice('tracker:'.length))
      if (!existing) return
      await tracking.saveTracker({
        ...$state.snapshot(existing),
        purpose: filed,
        targets: [...(existing.targets ?? []), ...draft],
      })
    } else {
      let name: string
      let source: Tracker['source'] = { type: 'manual' }
      let icon = 'target'
      if (form.measure === 'time') {
        name = `Time on ${g.title}`
        source = { type: 'time' }
        icon = 'clock'
      } else if (form.measure.startsWith('finished:')) {
        const kindId = form.measure.slice('finished:'.length) || null
        const shelf = kindId ? library.kinds.find((k) => k.id === kindId) : null
        name = shelf ? shelfWords(shelf) : 'Things finished'
        source = { type: 'finished', kindId }
        icon = 'trophy'
      } else if (form.measure === 'screen' || form.measure.startsWith('screen:cat:')) {
        const category = screentime.categoryOf(form.measure.slice('screen:cat:'.length) || null)
        name = category ? `Screen time: ${category.name}` : 'Screen time'
        source = screenSource(form.measure)
        icon = 'stopwatch'
      } else if (form.measure.startsWith('screen:item:')) {
        // An app or site is measured by its key, so resetting or deleting
        // its label never changes what the goal counts.
        const key = form.measure.slice('screen:item:'.length)
        const row = screentime.apps.find((r) => r.key === key)
        if (!row) return
        name = `Time on ${rowName(row)}`
        source = { type: 'screenTime', item: key }
        icon = 'stopwatch'
      } else if (form.measure === 'workouts') {
        const source_ = workoutsSource()
        name = workoutsName(source_.activity)
        source = source_
        icon = 'run'
      } else if (form.measure === 'tasksDone') {
        name = `Tasks finished for ${g.title}`
        source = { type: 'tasksDone' }
        icon = 'check'
      } else if (health) {
        // A metric's day, counted one way: steps summed, resting heart rate
        // averaged, glucose as a share in range.
        name = health.name
        source = healthSource(health)
        icon = health.icon
      } else {
        name = form.name.trim()
      }
      const made = await tracking.addTracker(name, 'amount')
      if (!made) return
      await tracking.saveTracker({
        ...$state.snapshot(made),
        icon,
        unit:
          form.measure === 'new'
            ? form.unit.trim()
            : form.measure.startsWith('screen')
              ? 'min'
              : form.measure === 'workouts'
                ? workoutUnit()
                : health
                  ? health.unit
                  : made.unit,
        source,
        purpose: filed,
        targets: draft,
      })
    }
    adding = null
    await targets.refresh()
  }

  async function saveTargets(tracker: Tracker, next: Target[]) {
    editDraft = next
    await tracking.saveTracker({
      ...$state.snapshot(tracker),
      targets: next.filter((t) => t.min != null || t.max != null),
    })
    await targets.refresh()
  }

  /**
   * Stop measuring the goal by this tracker.
   *
   * A derived tracker exists only to measure, and holds nothing that is not
   * worked out afresh from blocks or the library, so it goes. A tracker you
   * record by hand keeps its history and its targets and is only unfiled.
   */
  async function stopMeasuring(tracker: Tracker) {
    if (isManual(tracker)) {
      await tracking.saveTracker({ ...$state.snapshot(tracker), purpose: null })
    } else {
      await tracking.deleteTracker(tracker.id)
    }
    editingTargets = null
    await targets.refresh()
  }

  // ── A phone's top bar ────────────────────────────────────────────────
  //
  // The list of goals, or the goal opened over it, whose own name stays at
  // the head of its page: pressing that is how it is renamed.

  let topField = $state<HTMLInputElement | null>(null)

  inTopBar(() =>
    goal && details.isOpen('todo')
      ? { back: { label: 'Goals', run: () => details.close('todo') } }
      : {
          title: 'Goals',
          detail: plural(purpose.openGoals.length, 'open goal'),
          actions: [
            purpose.areas.some((r) => !r.archived) && {
              id: 'add',
              label: 'New goal',
              icon: 'plus',
              primary: true,
              run: () => topField?.focus(),
            },
          ],
          more: paneMenu,
        },
  )

  /** The pane itself, where there is no goal under the pointer. */
  function paneMenu(): MenuItem[] {
    return tidyMenu([
      {
        label: 'Edit areas in Settings',
        icon: 'compass',
        run: () => panels.openSettings('profile'),
      },
      { label: 'Back to the tasks', icon: 'list', run: () => todo.setScope({ kind: 'all' }) },
    ])
  }
</script>

<div class="pane">
  <!-- A phone has these in its top bar: `inTopBar`, above. -->
  <header class="top desktop-only">
    <div class="pane-titles">
      <h1 class="pane-title"><Icon name="target" size={15} /> Goals</h1>
      <span class="pane-sub">{plural(purpose.openGoals.length, 'open goal')}</span>
    </div>
  </header>

  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div class="scroll goals" oncontextmenu={(e) => menu.show(e, paneMenu())}>
    {#if purpose.areas.filter((r) => !r.archived).length === 0}
      <!-- Areas are never written for somebody. A list of what a life is made
         of is a claim, and an application that filled it in would be telling
         its owner who they are. -->
      <EmptyState lead="Nothing here yet, because nobody has said what your life is made of">
        {#snippet icon()}<Icon name="compass" size={28} />{/snippet}
        {#snippet note()}
          An <em>area</em> is a part of your life — Family, Work, Health. A <em>goal</em> is something
          you want in one of them, and it is what a project or an hour gets filed under. Areas are set
          up once, in Settings.
        {/snippet}
        {#snippet action()}
          <button class="btn btn-primary" onclick={() => panels.openSettings('profile')}>
            Set up your areas
          </button>
        {/snippet}
      </EmptyState>
    {:else}
      <div
        class="topadd tucked"
        class:out={topTitle.trim() !== '' || finding || asking !== null || !!placedGoal}
      >
        <input
          bind:this={topField}
          class="newgoal topnew"
          data-newgoal-top
          placeholder="New goal…"
          aria-label="New goal, in whichever area fits"
          disabled={finding}
          bind:value={topTitle}
          oninput={() => {
            clearPlaced()
            asking = null
          }}
          onkeydown={(e) => {
            if (e.key === 'Enter') void addTop()
            if (e.key === 'Escape') asking = null
          }}
        />
        {#if finding}
          <p class="note" role="status">Finding an area…</p>
        {:else if asking}
          <div class="ask" role="group" aria-label="Where this goal goes">
            {#if asking.newArea}
              <p class="note">
                None of your areas fits. Make a new area, “{asking.newArea}”, for it?
              </p>
            {:else}
              <p class="note">
                Which area is this for?{#if asking.why}
                  <span class="why">{asking.why}</span>{/if}
              </p>
            {/if}
            <div class="asked">
              {#if asking.newArea}
                <button
                  class="btn btn-primary"
                  onclick={() => asking && void makeAreaFor(asking.newArea ?? '', asking.title)}
                  >Make area</button
                >
              {/if}
              <button
                class={asking.newArea ? 'btn' : 'btn btn-primary'}
                onclick={(e) => asking && chooseAreaFor(e, asking.title)}>Choose an area</button
              >
              <button class="btn" onclick={() => (asking = null)}>Cancel</button>
            </div>
          </div>
        {:else if placedGoal}
          <p class="note" role="status">
            Added to {placedArea?.icon ?? ''}
            {placedArea?.name ?? 'an area'}.
            <button class="linkbtn" onclick={moveMenu}>Move</button>
          </p>
        {/if}
      </div>
      {#each purpose.byArea as group (group.area.id)}
        <div class="areagroup">
          <button
            class="areahead"
            aria-expanded={!purpose.collapsed.has(group.area.id)}
            onclick={() => purpose.toggleArea(group.area.id)}
          >
            <span
              class="disclose"
              class:shut={purpose.collapsed.has(group.area.id)}
              aria-hidden="true"><Icon name="chevron" size={12} /></span
            >
            <span class="dot" style="background: {group.area.color}"></span>
            <span class="glyph">{group.area.icon}</span>
            <span class="rname">{group.area.name}</span>
            <span class="num">{plural(group.goals.length, 'goal')}</span>
          </button>

          {#if !purpose.collapsed.has(group.area.id)}
            <ul class="plain">
              {#each group.goals as row (row.goal.id)}
                <li>
                  <button
                    class="goalrow"
                    class:sel={purpose.selected === row.goal.id}
                    class:closed={row.goal.status === 'done' || row.goal.status === 'dropped'}
                    aria-current={purpose.selected === row.goal.id ? 'true' : undefined}
                    oncontextmenu={(e) => menu.show(e, goalMenu(row.goal))}
                    onclick={() =>
                      // A row toggles its rail on a desktop; on a phone the
                      // goal's page is shown over the list, and this opens it.
                      (purpose.selected =
                        !phone.on && purpose.selected === row.goal.id ? null : row.goal.id)}
                  >
                    <Icon name="target" size={14} />
                    <span class="gname">{row.goal.title}</span>
                    {#if row.goal.status !== 'active'}
                      <span class="tag">{STATUS_LABELS[row.goal.status]}</span>
                    {/if}
                    {#if row.goal.drive && row.goal.drive.stage !== 'finished'}
                      {@const forecast = latestForecast(row.goal)}
                      <span
                        class="drivemark {forecast ?? ''}"
                        title={forecast
                          ? `The assistant is driving this: ${FORECAST_LABELS[forecast].toLowerCase()}`
                          : 'The assistant is driving this'}
                      >
                        <Icon name="wing" size={11} />
                        {forecast ? FORECAST_LABELS[forecast] : 'Driven'}
                      </span>
                    {/if}
                    {#if row.activity}
                      <span class="num">
                        {#if row.activity.actualMinutes > 0}
                          {formatMinutes(row.activity.actualMinutes)}
                        {/if}
                        {#if row.activity.openTasks > 0}
                          · {row.activity.openTasks} open
                        {/if}
                      </span>
                      <span class="when">
                        {row.activity.lastTouched
                          ? friendlyDate(row.activity.lastTouched.slice(0, 10))
                          : 'never touched'}
                      </span>
                    {/if}
                  </button>
                </li>
              {/each}
            </ul>

            <input
              class="newgoal"
              data-newgoal={group.area.id}
              placeholder="Something you want under {group.area.name}…"
              value={newGoal[group.area.id] ?? ''}
              oninput={(e) => (newGoal = { ...newGoal, [group.area.id]: e.currentTarget.value })}
              onkeydown={(e) => {
                if (e.key === 'Enter') void add(group.area.id)
              }}
            />
          {/if}
        </div>
      {/each}
    {/if}
  </div>
</div>

{#if goal}
  <!-- The detail rail, on the right, as this app's task detail is. -->
  <aside class="detail scroll">
    <header>
      {#if renamingId === goal.id}
        <input
          class="titleedit"
          aria-label="Goal name"
          bind:value={renameDraft}
          use:focusOnMount
          onblur={commitRename}
          onkeydown={(e) => {
            if (e.key === 'Enter') void commitRename()
            if (e.key === 'Escape') renamingId = null
          }}
        />
      {:else}
        <h2>
          <button class="titlebtn" title="Rename this goal" onclick={() => startRename(goal)}
            >{goal.title}</button
          >
        </h2>
      {/if}
      <button
        class="quiet desktop-only"
        aria-label="Close"
        title="Close"
        onclick={() => (purpose.selected = null)}
      >
        <Icon name="close" size={15} />
      </button>
    </header>

    <!-- "Get fitter" is not a goal; "run 10k without stopping" is. Offered
         against a goal that already exists, so declining costs nothing. -->
    {#if wording && wording.goalId === goal.id}
      <Suggestions
        scope={goal.id}
        items={[{ key: 'w', label: wording.text }]}
        label="Or:"
        onaccept={() => {
          void purpose.saveGoal({ ...$state.snapshot(goal), title: wording!.text })
          wording = null
        }}
        ondismiss={() => (wording = null)}
      />
    {/if}

    <!-- A goal written today points at nothing, so its chart is empty and it
         looks abandoned on the day it was made. These are tasks with no
         purpose yet that it might already cover. -->
    <Suggestions
      scope={goal.id}
      items={backfillChips}
      label="Already this?"
      onaccept={acceptBackfill}
      ondismiss={() => backfillSlot.dismiss(() => (backfillChips = []))}
    />

    {#if quick.enabled('purpose.backfill') && backfillChips.length === 0}
      <button class="mini-quick" onclick={() => void backfill(goal.id)}>
        <Icon name="sparkle" size={12} />
        Find work this already covers
      </button>
    {/if}

    <!-- Which part of a life it sits under. A goal is moved here, or from
         its menu anywhere it is listed; nothing filed under it moves with it
         or needs to, since everything points at the goal. -->
    <label class="eyebrow lab" for="g-area">Area</label>
    <select
      id="g-area"
      value={goal.areaId}
      disabled={!app.status?.writable}
      onchange={(e) => moveGoal(e.currentTarget)}
    >
      {#if !purpose.area(goal.areaId)}
        <!-- An area that has gone: said, rather than shown as the first one. -->
        <option value={goal.areaId} disabled>No area</option>
      {/if}
      {#each areaChoices as a (a.id)}
        <option value={a.id}>{a.icon} {a.name}{a.archived ? ' (retired)' : ''}</option>
      {/each}
    </select>

    <label class="eyebrow lab" for="g-status">Status</label>
    <select
      id="g-status"
      value={goal.status}
      onchange={(e) =>
        purpose.saveGoal({
          ...$state.snapshot(goal),
          status: e.currentTarget.value as GoalStatus,
        })}
    >
      {#each Object.entries(STATUS_LABELS) as [id, label] (id)}
        <option value={id}>{label}</option>
      {/each}
    </select>

    <label class="eyebrow lab" for="g-horizon">Horizon</label>
    <input
      id="g-horizon"
      type="date"
      value={goal.horizon ?? ''}
      onchange={(e) =>
        purpose.saveGoal({
          ...$state.snapshot(goal),
          horizon: e.currentTarget.value || null,
        })}
    />
    <p class="dim small">
      Soft, deliberately. Nothing is ever overdue against a goal and nothing is notified — a horizon
      that nagged would make it a task.
    </p>

    <label class="eyebrow lab" for="g-notes">What done looks like</label>
    <textarea
      id="g-notes"
      rows="4"
      value={goal.notes}
      onchange={(e) => purpose.saveGoal({ ...$state.snapshot(goal), notes: e.currentTarget.value })}
    ></textarea>

    <GoalDrive {goal} />

    <h3>Targets</h3>
    {#if measured.length === 0 && !adding}
      <p class="dim small">
        How you would know it is happening: an hour or two a week on it, twelve books this year, no
        more than an hour of TV a day.
      </p>
    {/if}
    {#each measured as tracker (tracker.id)}
      {@const mine = measures.filter((m) => m.tracker.id === tracker.id)}
      <div class="measure">
        <div class="mhead">
          <TrackerIcon name={tracker.icon} color={tracker.color} size={16} />
          <span class="mname">{tracker.name}</span>
          <button
            class="quiet"
            title="Edit targets"
            aria-label="Edit targets for {tracker.name}"
            onclick={() => toggleEditing(tracker)}
          >
            <Icon name="pencil" size={13} />
          </button>
        </div>
        {#each mine as m, i (i)}
          {@const words = describeProgress(tracker, m.progress)}
          <Meter
            label={words.line}
            value={words.ratio}
            color={words.over ? 'var(--danger)' : tracker.color}
            note={words.status ?? undefined}
          />
        {/each}
        {#if mine.length === 0 && editingTargets !== tracker.id}
          <p class="dim small">Filed here, with nothing asked of it yet.</p>
        {/if}
        {#if editingTargets === tracker.id}
          <div class="edit">
            <TargetEditor
              {tracker}
              targets={editDraft}
              onchange={(next: Target[]) => saveTargets(tracker, next)}
            />
            <button class="link-danger" onclick={() => stopMeasuring(tracker)}>
              {isManual(tracker) ? 'Unfile from this goal' : 'Stop measuring this'}
            </button>
          </div>
        {/if}
      </div>
    {/each}

    {#if adding}
      <div class="adding">
        <label class="eyebrow lab" for="t-measure">Count</label>
        <select
          id="t-measure"
          value={adding.measure}
          onchange={(e) => {
            if (!adding) return
            adding.measure = e.currentTarget.value
            adding.draft = fitPeriods(fitTallies(adding.draft, addingShape), addingShape)
          }}
        >
          <option value="time">Time filed under this goal</option>
          {#each library.kinds as shelf (shelf.id)}
            <option value="finished:{shelf.id}">{shelfWords(shelf)}</option>
          {/each}
          <option value="finished:">Anything finished, on any shelf</option>
          {#if app.supportsScreenTime}
            <option value="screen">Screen time (all)</option>
            {#each screentime.categories as c (c.id)}
              <option value="screen:cat:{c.id}">Screen time: {c.name}</option>
            {/each}
            {#each screenItems as r (r.key)}
              <option value="screen:item:{r.key}">Screen time on {rowName(r)}</option>
            {/each}
          {/if}
          {#if app.supportsHealth}
            <option value="workouts">Workouts from Health</option>
          {/if}
          <option value="tasksDone">Tasks finished</option>
          {#if app.supportsHealth}
            {#each HEALTH_MEASURES as h (h.id)}
              <option value="health:{h.id}">Health: {h.name}</option>
            {/each}
          {/if}
          {#each reusable as t (t.id)}
            <option value="tracker:{t.id}">{t.name}</option>
          {/each}
          <option value="new">Something new…</option>
        </select>
        {#if adding.measure === 'workouts'}
          <label class="eyebrow lab" for="t-activity">Activity</label>
          <select
            id="t-activity"
            value={adding.activity}
            onchange={(e) => {
              if (adding) adding.activity = e.currentTarget.value
            }}
          >
            <option value="">Any workout</option>
            {#each WORKOUT_ACTIVITIES as a (a)}
              <option value={a}>{activityName(a)}</option>
            {/each}
          </select>
          <label class="eyebrow lab" for="t-count">What to count</label>
          <select
            id="t-count"
            value={adding.workout}
            onchange={(e) => {
              if (!adding) return
              adding.workout = e.currentTarget.value as WorkoutMeasure
              adding.draft = fitPeriods(fitTallies(adding.draft, addingShape), addingShape)
            }}
          >
            {#each WORKOUT_MEASURES as w (w.id)}
              <option value={w.id}>{w.label}</option>
            {/each}
          </select>
          <p class="dim small">
            Counted on the day each workout started, from what Health has recorded.
          </p>
        {:else if adding.measure === 'tasksDone'}
          <p class="dim small">
            Tasks you finish under this goal, counted on the day you finish them.
          </p>
        {/if}
        {#if adding.measure === 'new'}
          <div class="pair">
            <input placeholder="What, e.g. TV" aria-label="Name" bind:value={adding.name} />
            <input class="unit" placeholder="min" aria-label="Unit" bind:value={adding.unit} />
          </div>
        {/if}
        {#if adding.measure.startsWith('tracker:')}
          {@const t = tracking.tracker(adding.measure.slice('tracker:'.length))}
          {#if t?.purpose?.type === 'goal'}
            <p class="dim small">
              It counts towards “{purpose.label(t.purpose)}” now, and moves here.
            </p>
          {/if}
        {/if}
        <div class="draft">
          <TargetEditor
            tracker={addingShape}
            targets={adding.draft}
            addLabel="Another target"
            onchange={(next: Target[]) => adding && (adding.draft = next)}
          />
        </div>
        <div class="formfoot">
          <button class="btn btn-primary" disabled={!ready} onclick={commitAdding}>Add</button>
          <button class="btn" onclick={() => (adding = null)}>Cancel</button>
        </div>
      </div>
    {:else if tracking.enabled}
      <button class="mini-quick" onclick={startAdding}>
        <Icon name="plus" size={12} />
        Add a target
      </button>
    {/if}

    {#if activity}
      <h3>Against it</h3>
      <ul class="tally">
        {#if activity.actualMinutes > 0}<li>
            {formatMinutes(activity.actualMinutes)} recorded
          </li>{/if}
        {#if activity.openTasks > 0}<li>{plural(activity.openTasks, 'task')} open</li>{/if}
        {#if activity.doneTasks > 0}<li>{plural(activity.doneTasks, 'task')} finished</li>{/if}
        {#if activity.projects > 0}<li>
            <button
              class="link"
              onclick={() => todo.setScope({ kind: 'goal', id: goal.id })}
              title="The projects filed under this goal"
              >{plural(activity.projects, 'project')}</button
            >
          </li>{/if}
        {#if activity.entries > 0}<li>{plural(activity.entries, 'entry', 'entries')}</li>{/if}
        {#if activity.readings > 0}<li>{plural(activity.readings, 'reading')}</li>{/if}
        {#if activity.items > 0}<li>{plural(activity.items, 'thing')} on a shelf</li>{/if}
      </ul>
      {#if activity.openTasks === 0 && activity.actualMinutes === 0 && activity.entries === 0 && activity.readings === 0 && measured.length === 0}
        <p class="dim small">
          Nothing points at this yet. File a project, an hour or a tracker under it and it starts
          adding up.
        </p>
      {/if}
    {/if}

    <button
      class="btn btn-ghost-danger danger"
      disabled={!app.status?.writable}
      onclick={() => (pendingDelete = { id: goal.id, title: goal.title })}
    >
      Delete goal
    </button>
  </aside>
{/if}

{#if pendingDelete}
  <ConfirmDialog
    title={'Delete “' + pendingDelete.title + '”?'}
    detail="Nothing filed under it is deleted. Projects, tasks, hours and entries that pointed at it stop being counted towards any goal. It goes to Recently deleted first, where it can be put back."
    confirmLabel="Delete goal"
    onconfirm={() => {
      const doomed = pendingDelete
      pendingDelete = null
      if (doomed) void purpose.deleteGoal(doomed.id)
    }}
    oncancel={() => (pendingDelete = null)}
  />
{/if}

<style>
  .mini-quick {
    display: inline-flex;
    align-items: center;
    gap: var(--sp-1);
    align-self: flex-start;
    margin-bottom: var(--sp-2);
    padding: 2px var(--sp-2);
    border: 1px solid var(--border);
    border-radius: var(--radius-pill);
    background: none;
    color: var(--fg-subtle);
    font: inherit;
    font-size: var(--text-xs);
    cursor: pointer;
  }

  .mini-quick:hover {
    border-color: var(--border-strong);
    color: var(--fg-muted);
  }

  .pane {
    display: flex;
    flex: 1;
    min-width: 0;
    flex-direction: column;
  }

  .top {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--sp-3);
    flex: none;
    height: var(--header-h);
    padding: 0 var(--sp-4);
  }

  .goals {
    flex: 1;
    min-width: 0;
    padding: var(--sp-4);
  }

  .areagroup {
    max-width: var(--page-w);
    margin-bottom: var(--sp-6);
  }

  .areahead {
    display: flex;
    align-items: center;
    gap: var(--sp-2);
    width: 100%;
    padding: var(--sp-2) 0;
    text-align: left;
    color: var(--fg);
    font-size: var(--text-md);
    font-weight: 600;
  }

  /* Points down while open and right when the area is folded away. */
  .disclose {
    display: grid;
    flex: none;
    color: var(--fg-faint);
    transition: rotate var(--fast) var(--ease);
  }
  .disclose.shut {
    rotate: -90deg;
  }

  .dot {
    flex: none;
    width: 8px;
    height: 8px;
    border-radius: 50%;
  }

  .glyph {
    font-size: var(--text-base);
    line-height: 1;
  }

  .rname {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .num,
  .when {
    flex: none;
    color: var(--fg-faint);
    font-size: var(--text-sm);
    font-variant-numeric: tabular-nums;
  }

  .plain {
    display: flex;
    flex-direction: column;
    gap: 1px;
    margin: 0;
    padding: 0;
    list-style: none;
  }

  .goalrow {
    display: flex;
    align-items: center;
    gap: var(--sp-2);
    width: 100%;
    min-height: var(--row-h);
    padding: 0 var(--sp-2);
    border-radius: var(--radius-sm);
    color: var(--fg-muted);
    text-align: left;
    font-size: var(--text-base);
  }
  .goalrow:hover {
    background: var(--bg-hover);
    color: var(--fg);
  }
  .goalrow.sel {
    background: var(--bg-active);
    color: var(--fg);
  }
  /* A finished goal is a fact worth keeping and not a thing to act on. */
  .goalrow.closed .gname {
    opacity: 0.55;
    text-decoration: line-through;
  }

  .gname {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .tag {
    flex: none;
    padding: 1px 6px;
    border-radius: var(--radius-pill);
    background: var(--bg-active);
    color: var(--fg-subtle);
    font-size: var(--text-xs);
    font-weight: 600;
  }

  .topadd {
    margin-bottom: var(--sp-3);
  }
  .topnew {
    margin-top: 0;
  }
  .topadd .note {
    margin: var(--sp-1) 0 0;
    color: var(--fg-muted);
    font-size: var(--text-sm);
  }
  .topadd .why {
    display: block;
    color: var(--fg-faint);
  }
  .asked {
    display: flex;
    flex-wrap: wrap;
    gap: var(--sp-2);
    margin-top: var(--sp-2);
  }
  .linkbtn {
    border: none;
    background: none;
    padding: 0;
    color: var(--accent);
    font: inherit;
    cursor: pointer;
  }
  .linkbtn:hover {
    text-decoration: underline;
  }

  .newgoal {
    width: 100%;
    height: var(--row-h);
    margin-top: var(--sp-1);
    padding: 0 var(--sp-2);
    border: 1px dashed var(--border);
    border-radius: var(--radius-sm);
    background: none;
    color: var(--fg);
    font: inherit;
    font-size: var(--text-base);
  }
  .newgoal:focus {
    outline: none;
    border-style: solid;
    border-color: var(--accent);
    background: var(--bg-raised);
  }

  /* ── The rail ───────────────────────────────────────────────────── */

  .detail {
    flex: none;
    width: var(--detail-w);
    padding: var(--sp-4);
    border-left: 1px solid var(--border);
    background: var(--bg-panel);
  }

  .detail header {
    display: flex;
    align-items: flex-start;
    gap: var(--sp-2);
    margin-bottom: var(--sp-4);
  }

  .detail h2 {
    flex: 1;
    margin: 0;
    font-size: var(--text-md);
    font-weight: 650;
    line-height: var(--leading-tight);
  }

  .detail h3 {
    margin: var(--sp-5) 0 var(--sp-2);
    color: var(--fg-faint);
    font-size: var(--text-xs);
    font-weight: 650;
    letter-spacing: 0.05em;
    text-transform: uppercase;
  }

  /* The title is the rename affordance, and reads as a heading. */
  .titlebtn {
    max-width: 100%;
    padding: 0;
    color: inherit;
    font: inherit;
    text-align: left;
    cursor: text;
  }
  .detail input.titleedit {
    flex: 1;
    min-width: 0;
    padding: 2px var(--sp-2);
    font-size: var(--text-md);
    font-weight: 650;
  }

  .drivemark {
    display: inline-flex;
    align-items: center;
    gap: 3px;
    flex: none;
    padding: 0 var(--sp-2);
    border-radius: var(--radius-pill);
    background: var(--bg-hover);
    color: var(--fg-muted);
    font-size: var(--text-xs);
    white-space: nowrap;
  }
  .drivemark.onTrack {
    background: color-mix(in oklab, var(--success) 18%, var(--bg-hover));
    color: var(--fg);
  }
  .drivemark.atRisk {
    background: color-mix(in oklab, var(--warning) 22%, var(--bg-hover));
    color: var(--fg);
  }
  .drivemark.offTrack {
    background: color-mix(in oklab, var(--danger) 18%, var(--bg-hover));
    color: var(--fg);
  }

  .quiet {
    display: grid;
    place-items: center;
    width: 24px;
    height: 24px;
    border-radius: var(--radius-sm);
    color: var(--fg-faint);
  }
  .quiet:hover {
    background: var(--bg-hover);
    color: var(--fg);
  }

  /* `.eyebrow` supplies the type; this is the label's place above its control. */
  .lab {
    display: block;
    margin: var(--sp-4) 0 var(--sp-1);
  }

  .detail select,
  .detail input,
  .detail textarea {
    width: 100%;
    padding: var(--sp-2);
    border: 1px solid var(--border);
    border-radius: var(--radius-sm);
    background: var(--bg);
    color: var(--fg);
    font: inherit;
    font-size: var(--text-base);
  }
  .detail textarea {
    resize: vertical;
    line-height: var(--leading-normal);
  }

  .tally {
    display: flex;
    flex-direction: column;
    gap: 2px;
    margin: 0;
    padding-left: var(--sp-4);
    color: var(--fg-muted);
    font-size: var(--text-sm);
  }

  /* The projects line in the tally leads to them, so it reads as a link. */
  .link {
    color: inherit;
    font: inherit;
    text-decoration: underline;
    text-decoration-color: var(--border-strong);
    text-underline-offset: 2px;
  }
  .link:hover {
    color: var(--fg);
    text-decoration-color: currentColor;
  }

  .dim {
    color: var(--fg-faint);
  }
  .small {
    font-size: var(--text-xs);
    line-height: var(--leading-normal);
  }

  /* The shared ghost-danger button, set to the rail's width. */
  .danger {
    width: 100%;
    margin-top: var(--sp-6);
  }

  /* ── Targets ────────────────────────────────────────────────────── */

  .measure {
    display: flex;
    flex-direction: column;
    gap: var(--sp-2);
    margin-bottom: var(--sp-4);
  }
  .mhead {
    display: flex;
    align-items: center;
    gap: var(--sp-2);
  }
  .mname {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: var(--text-sm);
    font-weight: 600;
  }
  .edit,
  .adding {
    display: flex;
    flex-direction: column;
    gap: var(--sp-2);
    padding: var(--sp-3);
    border: 1px solid var(--border);
    border-radius: var(--radius-sm);
    background: var(--bg);
  }
  .adding {
    margin-bottom: var(--sp-2);
  }
  .adding .lab {
    margin-top: 0;
  }
  .pair {
    display: flex;
    gap: var(--sp-2);
  }
  .detail .pair .unit {
    width: 5rem;
    flex: none;
  }
  .formfoot {
    display: flex;
    gap: var(--sp-2);
  }
  .link-danger {
    align-self: flex-start;
    color: var(--fg-subtle);
    font-size: var(--text-xs);
    text-decoration: underline;
    text-underline-offset: 2px;
  }
  .link-danger:hover {
    color: var(--danger);
  }

  /* ── On a phone ──────────────────────────────────────────────────────── */

  /* The goal's rail is a page over the list of goals, the whole of the stage,
     scrolling its own length; the way back is in the top bar. */
  :global([data-phone]) .detail {
    position: absolute;
    inset: 0;
    z-index: 3;
    width: auto;
    padding: 0 var(--sp-4) var(--fab-clear);
    border-left: none;
  }
  :global([data-phone]) .detail header {
    align-items: center;
    margin: 0 0 var(--sp-2);
    padding: var(--sp-1) 0;
  }
  :global([data-phone]) .detail h2 {
    font-size: var(--text-lg);
  }
  :global([data-phone]) .quiet {
    width: 44px;
    height: 44px;
  }
  :global([data-phone]) .detail select,
  :global([data-phone]) .detail input,
  :global([data-phone]) .detail textarea {
    min-height: 44px;
    font-size: max(16px, var(--text-base));
  }
  :global([data-phone]) .detail textarea {
    min-height: 96px;
  }
  :global([data-phone]) .mini-quick {
    min-height: 40px;
    padding: 0 var(--sp-3);
    font-size: var(--text-sm);
  }
  :global([data-phone]) .danger {
    height: 48px;
    font-size: var(--text-base);
  }
  :global([data-phone]) .titlebtn {
    min-height: 44px;
  }
  :global([data-phone]) .link,
  :global([data-phone]) .link-danger {
    display: inline-block;
    padding: var(--sp-2) 0;
  }
  :global([data-phone]) .tally {
    gap: 0;
    font-size: var(--text-base);
  }

  /* The list of goals: a row is a finger tall and may take two lines -- its
     name, and under it what has been done against it. */
  :global([data-phone]) .goals {
    padding: var(--sp-2) var(--sp-3) var(--fab-clear);
  }
  :global([data-phone]) .areahead {
    min-height: 44px;
  }
  :global([data-phone]) .goalrow {
    flex-wrap: wrap;
    min-height: 48px;
    row-gap: 0;
    padding: var(--sp-2) var(--sp-2);
  }
  :global([data-phone]) .goalrow .gname {
    flex: 1 1 8rem;
    white-space: normal;
  }
  :global([data-phone]) .goalrow .num,
  :global([data-phone]) .goalrow .when {
    font-size: var(--text-xs);
  }
  :global([data-phone]) .newgoal {
    height: 44px;
  }
</style>
