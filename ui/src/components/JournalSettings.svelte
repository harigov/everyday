<script lang="ts">
  // A journal's settings, and the place tracking is specified.
  //
  // Journals had no settings screen at all before this: a name at creation,
  // and a right-click to delete. That was tolerable while a journal was a
  // name and a colour, and stopped being tolerable the moment it also
  // carried the answer to "what am I recording here".
  //
  // The tracker list is the heart of it, and the design constraint was that
  // adding one must not feel like filling in a form. So there are two ways
  // in: a shelf of ready-made trackers that are one click each, and a name
  // field for everything else, with the fiddly fields (unit, step, goal)
  // appearing only once the kind that needs them has been chosen.

  import { untrack } from 'svelte'
  import { api } from '../lib/api'
  import { agent } from '../lib/agent.svelte'
  import { app } from '../lib/state.svelte'
  import { panels } from '../lib/panels.svelte'
  import { templates } from '../lib/templates.svelte'
  import { todayIso } from '../lib/time'
  import { tracking } from '../lib/tracking.svelte'
  import { describeTarget, isManual } from '../lib/tracker'
  import { defaultKarma, signed } from '../lib/karma'
  import { KIND_COPY, TRACKER_PRESETS, fromPreset } from '../lib/tracker-presets'
  import { TRACKER_ICON_GROUPS } from '../lib/tracker-icons'
  import { focusOnMount, trapFocus } from '../lib/focus'
  import { closesOnBack } from '../lib/phone.svelte'
  import { DEFAULT_COLORS, colorName } from '../lib/colors'
  import type {
    Journal,
    JournalTemplates,
    Target,
    TemplateRule,
    Tracker,
    TrackerKind,
    When,
  } from '../lib/types'
  import { TRACKER_KINDS } from '../lib/types'
  import Icon from './Icon.svelte'
  import TrackerIcon from './TrackerIcon.svelte'
  import ConfirmDialog from './ConfirmDialog.svelte'
  import TargetEditor from './TargetEditor.svelte'

  let { journal, onclose }: { journal: Journal; onclose: () => void } = $props()

  /**
   * The journal as edited here, taken once and deliberately not re-taken.
   *
   * Every committed change is written straight through with `save`, which
   * refreshes the store and hands this component a new `journal` prop --
   * and following that back into the draft would overwrite whatever is
   * half-typed in the field beside it. `untrack` says that is on purpose.
   */
  let draft = $state<Journal>(untrack(() => structuredClone($state.snapshot(journal))))

  /** The tracker being edited, or a freshly minted one being added. */
  let editing = $state<Tracker | null>(null)

  /** The Karma a tracker can be set to: a few steps either way, and the
   *  value it already has if somebody set an odd one elsewhere. */
  const KARMA_STEPS = [20, 10, 5, 0, -5, -10, -20, -50]
  function karmaChoices(current: number | null | undefined): number[] {
    return current == null || KARMA_STEPS.includes(current)
      ? KARMA_STEPS
      : [...KARMA_STEPS, current].sort((a, b) => b - a)
  }

  /** "Earns 5 a day it is kept", "Costs 20 a day it happens", "Nothing". */
  function karmaChoice(k: number): string {
    if (k > 0) return `Earns ${signed(k)} a day it is kept`
    if (k < 0) return `Costs ${signed(k)} a day it happens`
    return 'Nothing either way'
  }
  let adding = $state(false)
  let pickingIcon = $state(false)
  let newName = $state('')
  let pendingDelete = $state<Tracker | null>(null)
  let pendingJournalDelete = $state(false)
  let showArchived = $state(false)

  const enabled = $derived(app.status?.capabilities?.trackers === true)
  /**
   * Every tracker in the vault, not just this journal's.
   *
   * A tracker is a vault record now, so this dialog is two things at once:
   * where a tracker is defined, and where a journal says which chips it
   * draws. The second is `shown`, the tick beside each row.
   */
  const live = $derived(tracking.loggable)
  const archived = $derived(tracking.trackers.filter((t) => t.archived && isManual(t)))

  const PALETTE = [
    '#e11d48',
    '#f97316',
    '#f59e0b',
    '#16a34a',
    '#0d9488',
    '#0284c7',
    '#4f46e5',
    '#9333ea',
    '#db2777',
    '#78716c',
  ]

  /** A journal with no name is nothing to pick from the sidebar: emptied, the
   *  field goes back to what it was rather than saving a blank. */
  /** What to call each tracker colour, for a screen reader and a tooltip. */
  const PALETTE_NAMES: Record<string, string> = {
    '#e11d48': 'Red',
    '#f97316': 'Orange',
    '#f59e0b': 'Amber',
    '#16a34a': 'Green',
    '#0d9488': 'Teal',
    '#0284c7': 'Blue',
    '#4f46e5': 'Indigo',
    '#9333ea': 'Purple',
    '#db2777': 'Pink',
    '#78716c': 'Stone',
  }

  async function saveName() {
    if (!draft.name.trim()) {
      draft.name = journal.name
      return
    }
    await save()
  }

  async function save() {
    draft.updatedAt = new Date().toISOString()
    await app.saveJournal($state.snapshot(draft))
  }

  // ── Templates ─────────────────────────────────────────────────────────
  //
  // Which template a new day's entry starts from: a default, and rules for
  // particular days, tried in order. The templates themselves are edited in
  // Settings → Templates; this only chooses among them, the way the Meetings
  // tab chooses a recording's. See `jatayu_core::template::JournalTemplates`.

  void templates.load()

  function openAssistantSettings() {
    onclose()
    panels.openSettings('assistant')
  }

  const WEEKDAYS: [number, string, string][] = [
    [1, 'M', 'Monday'],
    [2, 'T', 'Tuesday'],
    [3, 'W', 'Wednesday'],
    [4, 'T', 'Thursday'],
    [5, 'F', 'Friday'],
    [6, 'S', 'Saturday'],
    [7, 'S', 'Sunday'],
  ]
  const MONTH_NAMES = [
    'January',
    'February',
    'March',
    'April',
    'May',
    'June',
    'July',
    'August',
    'September',
    'October',
    'November',
    'December',
  ]
  const NTH: [number, string][] = [
    [1, 'First'],
    [2, 'Second'],
    [3, 'Third'],
    [4, 'Fourth'],
    [5, 'Fifth'],
    [-1, 'Last'],
  ]
  const WHEN_KINDS: { kind: When['kind']; label: string }[] = [
    { kind: 'weekdays', label: 'Days of the week' },
    { kind: 'everyWeeks', label: 'Every few weeks' },
    { kind: 'monthDay', label: 'Day of the month' },
    { kind: 'nthWeekday', label: 'Weekday of the month' },
    { kind: 'yearDay', label: 'Date each year' },
  ]

  const jt = $derived<JournalTemplates>(draft.templates ?? {})
  const rules = $derived<TemplateRule[]>(jt.rules ?? [])

  /** Templates offered for the journal, plus `current` if it is not one. */
  function choices(current: string | null | undefined) {
    const offered = templates.for('journal')
    const extra = templates.byId(current)
    return extra && !offered.includes(extra) ? [...offered, extra] : offered
  }

  async function setTemplates(next: JournalTemplates) {
    const tidy: JournalTemplates = {}
    if (next.default) tidy.default = next.default
    if (next.rules?.length) tidy.rules = next.rules
    draft.templates = tidy.default || tidy.rules ? tidy : undefined
    await save()
  }

  function freshWhen(kind: When['kind']): When {
    switch (kind) {
      case 'weekdays':
        return { kind, days: [7] }
      case 'everyWeeks':
        return { kind, every: 2, from: todayIso(), days: [5] }
      case 'monthDay':
        return { kind, day: 1 }
      case 'nthWeekday':
        return { kind, nth: 1, day: 1 }
      case 'yearDay':
        return { kind, month: 12, day: 31 }
    }
  }

  function addRule() {
    // Only one offered for the journal: a meeting template's text is
    // instructions to a model, and no day should start with those unasked.
    const first = templates.for('journal')[0]
    if (!first) return
    void setTemplates({
      ...jt,
      rules: [...rules, { when: freshWhen('weekdays'), template: first.id }],
    })
  }

  function setRule(i: number, rule: TemplateRule) {
    void setTemplates({ ...jt, rules: rules.map((r, j) => (j === i ? rule : r)) })
  }

  function removeRule(i: number) {
    void setTemplates({ ...jt, rules: rules.filter((_, j) => j !== i) })
  }

  function moveRule(i: number, by: -1 | 1) {
    const j = i + by
    if (j < 0 || j >= rules.length) return
    const next = rules.slice()
    ;[next[i], next[j]] = [next[j]!, next[i]!]
    void setTemplates({ ...jt, rules: next })
  }

  /** Days with `d` flipped. A rule on no days at all is refused by the core. */
  function flipDay(days: number[], d: number, allowNone: boolean): number[] | null {
    const next = days.includes(d) ? days.filter((x) => x !== d) : [...days, d].sort((a, b) => a - b)
    return next.length || allowNone ? next : null
  }

  function clampInt(raw: string, min: number, max: number, fallback: number): number {
    const n = Math.round(Number(raw))
    return Number.isFinite(n) ? Math.min(max, Math.max(min, n)) : fallback
  }

  function ordinal(n: number): string {
    if (n % 100 >= 11 && n % 100 <= 13) return 'th'
    return ['th', 'st', 'nd', 'rd'][n % 10] ?? 'th'
  }

  function openTemplates() {
    onclose()
    panels.openSettings('templates')
  }

  /** Does this journal draw a chip for it? */
  function shown(id: string): boolean {
    return draft.shownTrackers.includes(id)
  }

  /**
   * Start or stop drawing a chip, without touching the tracker itself.
   *
   * The whole of what is still a per-journal setting. Everything else about
   * a tracker belongs to the vault, which is why hiding one here keeps its
   * definition and every reading it ever made.
   */
  async function toggleShown(id: string) {
    draft.shownTrackers = shown(id)
      ? draft.shownTrackers.filter((held) => held !== id)
      : [...draft.shownTrackers, id]
    await save()
  }

  async function upsert(tracker: Tracker) {
    await tracking.saveTracker(tracker)
  }

  /** Mint a tracker in the backend, which is where ids and clocks live. */
  async function mint(name: string, kind: TrackerKind): Promise<Tracker | null> {
    try {
      const tracker = await api.newTracker(name, kind)
      tracker.sortOrder = tracking.trackers.length
      return tracker
    } catch {
      app.error = 'The tracker could not be created.'
      return null
    }
  }

  async function addPreset(preset: (typeof TRACKER_PRESETS)[number]) {
    const minted = await mint(preset.name, preset.kind)
    if (!minted) return
    await upsert(fromPreset(minted, preset))
    // Made here, so it is drawn here. Adding a tracker from a journal's own
    // settings and then having to tick it on would be a form with a step
    // in it that is never the answer.
    await toggleShown(minted.id)
  }

  async function addNamed() {
    const name = newName.trim()
    if (!name) return
    newName = ''
    const minted = await mint(name, 'check')
    if (!minted) return
    // A colour that is not already in the row, so a new chip is
    // distinguishable from the one beside it without being chosen.
    minted.color = PALETTE[tracking.trackers.length % PALETTE.length]!
    minted.icon = 'check'
    await upsert(minted)
    await toggleShown(minted.id)
    // A *copy* to edit. Handing over the object that is in the draft makes
    // Cancel a lie -- every keystroke would already have landed -- and
    // clearing the name and cancelling would leave a nameless tracker that
    // the next save silently drops, orphaning any readings it had made.
    editing = structuredClone(minted)
    adding = true
  }

  /**
   * A number, or the fallback.
   *
   * Emptying a `type="number"` field makes Svelte's binding write `null`,
   * and `Tracker.scale_max` and `default_value` are plain `f64`s in the
   * core -- `serde(default)` covers a *missing* key, not an explicit null,
   * so the whole `save_journal` would be refused. Every numeric field this
   * form owns comes back through here on its way out.
   */
  function sane(value: number | null | undefined, fallback: number): number {
    return typeof value === 'number' && Number.isFinite(value) && value > 0 ? value : fallback
  }

  async function commitEdit() {
    if (!editing) return
    const tracker = $state.snapshot(editing)
    if (!tracker.name.trim()) return
    tracker.scaleMax = Math.min(sane(tracker.scaleMax, 10), 100)
    tracker.defaultValue = sane(tracker.defaultValue, 1)
    // A target left without a number is one nobody finished writing.
    tracker.targets = (tracker.targets ?? []).filter((t) => t.min != null || t.max != null)
    // A check has nothing to measure, so it keeps no unit, and counts days.
    if (tracker.kind === 'check') {
      tracker.unit = ''
      tracker.defaultValue = 1
      tracker.targets = tracker.targets.map((t) => ({ ...t, tally: 'days' }))
    }
    tracker.updatedAt = new Date().toISOString()
    await upsert(tracker)
    editing = null
    adding = false
    pickingIcon = false
  }

  function setKind(kind: TrackerKind) {
    if (!editing) return
    editing.kind = kind
    // Sensible companions rather than a blank field: a dose without a unit
    // records numbers nobody can interpret a year later.
    if (kind === 'dose' && !editing.unit) editing.unit = 'mg'
    if (kind === 'amount' && !editing.unit) editing.unit = 'min'
    if (kind === 'check') editing.unit = ''
  }

  async function toggleArchived(tracker: Tracker) {
    await upsert({ ...tracker, archived: !tracker.archived, updatedAt: new Date().toISOString() })
  }

  /**
   * Archive from inside the editor, and close it.
   *
   * The flag has to travel on the copy being edited rather than straight
   * into the draft: `Done` writes that copy back wholesale, so archiving
   * beneath it and then confirming would restore the tracker it had just
   * retired.
   */
  async function archiveFromEditor() {
    if (!editing) return
    editing.archived = !editing.archived
    await commitEdit()
  }

  async function toggleCalendar(tracker: Tracker) {
    await upsert({
      ...tracker,
      onCalendar: !tracker.onCalendar,
      updatedAt: new Date().toISOString(),
    })
  }

  async function move(tracker: Tracker, by: -1 | 1) {
    const order = live.slice()
    const i = order.findIndex((t) => t.id === tracker.id)
    const j = i + by
    if (i < 0 || j < 0 || j >= order.length) return
    ;[order[i], order[j]] = [order[j]!, order[i]!]
    for (const [n, t] of order.entries()) await upsert({ ...t, sortOrder: n })
  }

  async function reallyDelete() {
    const tracker = pendingDelete
    pendingDelete = null
    if (!tracker) return
    await tracking.deleteTracker(tracker.id)
    // The id stays in this journal's list and is skipped when the strip is
    // built. Rewriting six journals to tidy one array is a great deal of
    // writing to avoid a lookup that already has to handle a miss.
  }

  /**
   * The line under a tracker's name: what it records, in its own terms.
   *
   * Says the unit rather than the kind where the two differ, because "Doses
   * in mg" tells you what a reading will look like and "Took this much"
   * only tells you which of four buttons was pressed.
   */
  function describe(tracker: Tracker): string {
    const first = tracker.targets?.[0]
    const goal = first ? ` · ${describeTarget(tracker, first)}` : ''
    switch (tracker.kind) {
      case 'check':
        return `Done, or not yet${goal}`
      case 'dose':
        return `Doses in ${tracker.unit || 'units'}${goal}`
      case 'scale':
        return `Severity out of ${tracker.scaleMax}${goal}`
      default:
        return `${tracker.unit ? `Counted in ${tracker.unit}` : 'A number'}${goal}`
    }
  }

  function deleteDetail(tracker: Tracker): string {
    return (
      `Every reading of “${tracker.name}” goes with it, to Recently deleted, where it can be put back. ` +
      'To stop recording it but keep the history, archive it instead.'
    )
  }

  // A phone's back button is its Escape: the icon picker, then an open rule,
  // then the sheet.
  closesOnBack(
    () => true,
    () => {
      if (pickingIcon) pickingIcon = false
      else if (editing) editing = null
      else if (!pendingDelete && !pendingJournalDelete) onclose()
    },
  )
</script>

{#snippet dayPicker(days: number[], allowNone: boolean, set: (days: number[]) => void)}
  <div class="days" role="group" aria-label="Days of the week">
    {#each WEEKDAYS as [n, short, long] (n)}
      <button
        class="day"
        class:on={days.includes(n)}
        aria-pressed={days.includes(n)}
        aria-label={long}
        title={long}
        onclick={() => {
          const next = flipDay(days, n, allowNone)
          if (next) set(next)
        }}>{short}</button
      >
    {/each}
  </div>
{/snippet}

<svelte:window
  onkeydown={(e: KeyboardEvent) => {
    if (e.key !== 'Escape') return
    if (pickingIcon) pickingIcon = false
    else if (editing) editing = null
    else if (!pendingDelete && !pendingJournalDelete) onclose()
  }}
/>

<!-- svelte-ignore a11y_no_static_element_interactions, a11y_click_events_have_key_events -->
<div class="scrim phone-fit" onclick={onclose}></div>
<div
  class="sheet wide phone-fit"
  role="dialog"
  aria-modal="true"
  aria-label="Journal settings"
  use:trapFocus
>
  <header class="head">
    <span class="glyph" style="--c: {draft.color}">{draft.icon}</span>
    <h2>{draft.name || 'Journal settings'}</h2>
    <button class="x" aria-label="Close" title="Close" onclick={onclose}
      ><Icon name="close" size={16} /></button
    >
  </header>

  <div class="body scroll">
    <!-- ── The journal itself ──────────────────────────────────────── -->
    <section>
      <div class="row two">
        <label class="lbl">
          Name
          <input class="text" bind:value={draft.name} use:focusOnMount onchange={saveName} />
        </label>
        <label class="lbl narrow">
          Symbol (an emoji)
          <input class="text mid" bind:value={draft.icon} onchange={save} maxlength="4" />
        </label>
      </div>

      <label class="lbl">
        Description
        <input
          class="text"
          bind:value={draft.description}
          onchange={save}
          placeholder="What goes in here"
        />
      </label>

      <div class="lbl">
        Colour
        <div class="swatches" role="radiogroup" aria-label="Colour">
          {#each DEFAULT_COLORS as c (c)}
            <button
              class="swatch"
              class:on={draft.color.toLowerCase() === c.toLowerCase()}
              style="--c: {c}"
              role="radio"
              aria-checked={draft.color.toLowerCase() === c.toLowerCase()}
              aria-label={colorName(c)}
              title={colorName(c)}
              onclick={() => {
                draft.color = c
                void save()
              }}
            ></button>
          {/each}
        </div>
      </div>
    </section>

    <!-- ── The assistant ───────────────────────────────────────────── -->
    {#if agent.supported}
      <section>
        <h3>The assistant</h3>
        <label class="check-row">
          <input
            type="checkbox"
            checked={draft.assistantLearns ?? false}
            onchange={(e) => {
              draft.assistantLearns = e.currentTarget.checked
              void save()
            }}
          />
          <span>
            <b>The assistant may learn from this journal</b>
            <small>
              While it dreams, it reads new pages, and remembers patterns with the page they came
              from. It never quotes them back to you or to anyone else. Off until you turn it on,
              and you can turn it off again at any time.
            </small>
          </span>
        </label>
        {#if agent.settings?.learnFromJournals === false}
          <p class="hint">
            Learning from journals is switched off for all of them, so this does nothing yet.
            <button class="inline" onclick={openAssistantSettings}
              >Change it in the assistant's settings</button
            >
          </p>
        {/if}
      </section>
    {/if}

    <!-- ── Template ────────────────────────────────────────────────── -->
    {#if templates.enabled}
      <section>
        <h3>Template</h3>
        <p class="hint">
          What a new day's entry starts with. The first rule that matches the day wins; any other
          day starts from the default.
          <button class="inline" onclick={openTemplates}>Edit templates</button>
        </p>

        <label class="lbl">
          {rules.length ? 'Any other day' : 'Every day'}
          <select
            class="text"
            value={jt.default ?? ''}
            onchange={(e) => void setTemplates({ ...jt, default: e.currentTarget.value || null })}
          >
            <option value="">A blank page</option>
            {#each choices(jt.default) as t (t.id)}
              <option value={t.id}>{t.name}</option>
            {/each}
          </select>
        </label>

        {#if rules.length}
          <ul class="rules">
            {#each rules as rule, i (i)}
              {@const w = rule.when}
              <li class="rule">
                <div class="when">
                  <select
                    class="text"
                    aria-label="When"
                    value={w.kind}
                    onchange={(e) =>
                      setRule(i, {
                        ...rule,
                        when: freshWhen(e.currentTarget.value as When['kind']),
                      })}
                  >
                    {#each WHEN_KINDS as k (k.kind)}
                      <option value={k.kind}>{k.label}</option>
                    {/each}
                  </select>

                  {#if w.kind === 'weekdays'}
                    {@render dayPicker(w.days, false, (days) =>
                      setRule(i, { ...rule, when: { ...w, days } }),
                    )}
                  {:else if w.kind === 'everyWeeks'}
                    <div class="params">
                      every
                      <input
                        class="text num"
                        type="number"
                        min="1"
                        max="52"
                        aria-label="Weeks apart"
                        value={w.every}
                        onchange={(e) =>
                          setRule(i, {
                            ...rule,
                            when: { ...w, every: clampInt(e.currentTarget.value, 1, 52, w.every) },
                          })}
                      />
                      weeks, counting from the week of
                      <input
                        class="text date"
                        type="date"
                        aria-label="Counting from"
                        value={w.from}
                        onchange={(e) =>
                          e.currentTarget.value &&
                          setRule(i, { ...rule, when: { ...w, from: e.currentTarget.value } })}
                      />
                    </div>
                    {@render dayPicker(w.days, true, (days) =>
                      setRule(i, { ...rule, when: { ...w, days } }),
                    )}
                  {:else if w.kind === 'monthDay'}
                    <div class="params">
                      <select
                        class="text"
                        aria-label="Day of the month"
                        value={w.day}
                        onchange={(e) =>
                          setRule(i, {
                            ...rule,
                            when: { ...w, day: Number(e.currentTarget.value) },
                          })}
                      >
                        {#each Array.from({ length: 31 }, (_, n) => n + 1) as n (n)}
                          <option value={n}>The {n}{ordinal(n)}</option>
                        {/each}
                        <option value={-1}>The last day</option>
                      </select>
                    </div>
                  {:else if w.kind === 'nthWeekday'}
                    <div class="params">
                      <select
                        class="text"
                        aria-label="Which one"
                        value={w.nth}
                        onchange={(e) =>
                          setRule(i, {
                            ...rule,
                            when: { ...w, nth: Number(e.currentTarget.value) },
                          })}
                      >
                        {#each NTH as [n, label] (n)}<option value={n}>{label}</option>{/each}
                      </select>
                      <select
                        class="text"
                        aria-label="Weekday"
                        value={w.day}
                        onchange={(e) =>
                          setRule(i, {
                            ...rule,
                            when: { ...w, day: Number(e.currentTarget.value) },
                          })}
                      >
                        {#each WEEKDAYS as [n, , long] (n)}<option value={n}>{long}</option>{/each}
                      </select>
                    </div>
                  {:else if w.kind === 'yearDay'}
                    <div class="params">
                      <select
                        class="text"
                        aria-label="Month"
                        value={w.month}
                        onchange={(e) => {
                          const month = Number(e.currentTarget.value)
                          const last = new Date(2024, month, 0).getDate()
                          setRule(i, { ...rule, when: { ...w, month, day: Math.min(w.day, last) } })
                        }}
                      >
                        {#each MONTH_NAMES as name, m (name)}<option value={m + 1}>{name}</option
                          >{/each}
                      </select>
                      <input
                        class="text num"
                        type="number"
                        min="1"
                        max={new Date(2024, w.month, 0).getDate()}
                        aria-label="Day"
                        value={w.day}
                        onchange={(e) =>
                          setRule(i, {
                            ...rule,
                            when: {
                              ...w,
                              day: clampInt(
                                e.currentTarget.value,
                                1,
                                new Date(2024, w.month, 0).getDate(),
                                w.day,
                              ),
                            },
                          })}
                      />
                    </div>
                  {/if}
                </div>

                <div class="use">
                  <span class="dim">start from</span>
                  <select
                    class="text"
                    aria-label="Template"
                    value={rule.template}
                    onchange={(e) => setRule(i, { ...rule, template: e.currentTarget.value })}
                  >
                    {#if !templates.byId(rule.template)}
                      <option value={rule.template}>A deleted template</option>
                    {/if}
                    {#each choices(rule.template) as t (t.id)}
                      <option value={t.id}>{t.name}</option>
                    {/each}
                  </select>
                  <button
                    class="mini"
                    aria-label="Move up"
                    title="Move up"
                    disabled={i === 0}
                    onclick={() => moveRule(i, -1)}
                  >
                    <span class="up"><Icon name="chevron" size={13} /></span>
                  </button>
                  <button
                    class="mini"
                    aria-label="Move down"
                    title="Move down"
                    disabled={i === rules.length - 1}
                    onclick={() => moveRule(i, 1)}
                  >
                    <span class="down"><Icon name="chevron" size={13} /></span>
                  </button>
                  <button
                    class="mini"
                    aria-label="Remove rule"
                    title="Remove rule"
                    onclick={() => removeRule(i)}
                  >
                    <Icon name="close" size={13} />
                  </button>
                </div>
              </li>
            {/each}
          </ul>
        {/if}

        {#if templates.loaded && templates.for('journal').length === 0}
          <p class="hint">
            No template is offered for the journal yet.
            <button class="inline" onclick={openTemplates}>Make one</button>
          </p>
        {:else}
          <button
            class="btn btn-outline"
            disabled={templates.for('journal').length === 0}
            onclick={addRule}
          >
            <Icon name="plus" size={13} /> Add a rule for some days
          </button>
        {/if}
      </section>
    {/if}

    <!-- ── Tracking ────────────────────────────────────────────────── -->
    {#if enabled}
      <section>
        <h3>Tracking</h3>
        <p class="hint">
          Anything you want to record beside an entry — a habit, a dose, a symptom, a number.
          Trackers belong to the vault rather than to one journal, so the tick beside each says
          whether <em>this</em> journal offers its chip. Unticking one keeps it and every reading it has
          ever made.
        </p>

        {#if live.length}
          <ul class="trackers">
            {#each live as tracker, i (tracker.id)}
              <li class="tracker" class:off={!shown(tracker.id)}>
                <button
                  class="ghost tick"
                  class:on={shown(tracker.id)}
                  role="switch"
                  aria-checked={shown(tracker.id)}
                  title={shown(tracker.id)
                    ? `Shown on ${draft.name}`
                    : `Not shown on ${draft.name}`}
                  onclick={() => toggleShown(tracker.id)}
                >
                  <Icon name={shown(tracker.id) ? 'check' : 'circle'} size={15} />
                </button>
                <TrackerIcon name={tracker.icon} color={tracker.color} size={30} />
                <div class="what">
                  <span class="tname">{tracker.name}</span>
                  <span class="sub">{describe(tracker)}</span>
                </div>
                <button
                  class="ghost"
                  class:on={tracker.onCalendar}
                  title={tracker.onCalendar ? 'Shown on the calendar' : 'Not shown on the calendar'}
                  aria-pressed={tracker.onCalendar}
                  onclick={() => toggleCalendar(tracker)}
                >
                  <Icon name="calendar" size={15} />
                </button>
                <div class="order">
                  <button
                    class="ghost tiny"
                    aria-label="Move up"
                    title="Move up"
                    disabled={i === 0}
                    onclick={() => move(tracker, -1)}
                  >
                    <span class="up"><Icon name="chevron" size={13} /></span>
                  </button>
                  <button
                    class="ghost tiny"
                    aria-label="Move down"
                    title="Move down"
                    disabled={i === live.length - 1}
                    onclick={() => move(tracker, 1)}
                  >
                    <span class="down"><Icon name="chevron" size={13} /></span>
                  </button>
                </div>
                <button
                  class="ghost"
                  aria-label="Edit"
                  title="Edit"
                  onclick={() => {
                    editing = structuredClone($state.snapshot(tracker))
                    adding = false
                  }}
                >
                  <Icon name="settings" size={15} />
                </button>
              </li>
            {/each}
          </ul>
        {/if}

        <!-- The editor, inline rather than a second dialog: what is being
             changed stays visible in the list behind it. -->
        {#if editing}
          <div class="editor" style="--c: {editing.color}">
            <div class="row">
              <button
                class="iconbtn"
                aria-label="Choose an icon"
                title="Choose an icon"
                onclick={() => (pickingIcon = !pickingIcon)}
              >
                <TrackerIcon name={editing.icon} color={editing.color} size={38} />
              </button>
              <input class="text" bind:value={editing.name} placeholder="What are you recording?" />
            </div>

            {#if pickingIcon}
              <div class="picker scroll">
                {#each TRACKER_ICON_GROUPS as group (group.label)}
                  <p class="glabel">{group.label}</p>
                  <div class="icons">
                    {#each group.icons as name (name)}
                      <button
                        class="pick"
                        class:on={editing.icon === name}
                        aria-label={name}
                        onclick={() => {
                          if (editing) editing.icon = name
                          pickingIcon = false
                        }}
                      >
                        <TrackerIcon {name} color={editing.color} size={30} />
                      </button>
                    {/each}
                  </div>
                {/each}
              </div>
            {/if}

            <div class="kinds">
              {#each TRACKER_KINDS as kind (kind)}
                <button
                  class="kind"
                  class:on={editing.kind === kind}
                  title={KIND_COPY[kind].hint}
                  onclick={() => setKind(kind)}
                >
                  <span class="klabel">{KIND_COPY[kind].label}</span>
                  <span class="khint">{KIND_COPY[kind].hint}</span>
                </button>
              {/each}
            </div>

            <div class="swatches">
              {#each PALETTE as c (c)}
                <button
                  class="swatch"
                  class:on={editing.color.toLowerCase() === c}
                  style="--c: {c}"
                  aria-label={PALETTE_NAMES[c] ?? c}
                  title={PALETTE_NAMES[c] ?? c}
                  onclick={() => editing && (editing.color = c)}
                ></button>
              {/each}
            </div>

            {#if editing.kind !== 'check'}
              <div class="row three">
                {#if editing.kind !== 'scale'}
                  <label class="lbl narrow">
                    Unit
                    <input class="text mid" bind:value={editing.unit} placeholder="mg" />
                  </label>
                  <label class="lbl narrow">
                    Usual
                    <input
                      class="text mid"
                      type="number"
                      min="0"
                      step="any"
                      bind:value={editing.defaultValue}
                    />
                  </label>
                {:else}
                  <label class="lbl narrow">
                    Worst is
                    <input
                      class="text mid"
                      type="number"
                      min="1"
                      max="100"
                      bind:value={editing.scaleMax}
                    />
                  </label>
                {/if}
              </div>
            {/if}

            <!-- A reading nothing else measures is taken by asking. The
                 assistant asks it on the day; the answer is the reading. -->
            {#if isManual(editing) && agent.supported}
              <label class="lbl">
                The assistant asks
                <input
                  class="text"
                  value={editing.question ?? ''}
                  placeholder="How was the evening with the kids, 0 to 5?"
                  onchange={(e) => {
                    if (editing) editing.question = e.currentTarget.value.trim() || null
                  }}
                />
                <small class="hint">
                  Optional. The question it asks to take this reading on the day, then it records
                  your answer. Leave it empty and it never asks.
                </small>
              </label>
            {/if}

            <!-- What it is meant to come to. A habit is "at least 3 days a
                 week"; a limit is "at most 60 min a day". Empty is fine: a
                 dose is taken when it is taken. -->
            <div class="lbl">
              Target
              <TargetEditor
                tracker={editing}
                targets={editing.targets ?? []}
                onchange={(next: Target[]) => editing && (editing.targets = next)}
              />
            </div>

            <!-- What a day of it is worth. A habit being built earns on a day
                 it is kept; one being broken -- a drink, a cigarette -- costs
                 on a day it happens, or with a daily limit, a day over it. -->
            <label class="lbl">
              Karma
              <select
                class="text"
                value={editing.karma == null ? '' : String(editing.karma)}
                onchange={(e) => {
                  const v = e.currentTarget.value
                  if (editing) editing.karma = v === '' ? null : Number(v)
                }}
              >
                <option value="">Default ({karmaChoice(defaultKarma(editing))})</option>
                {#each karmaChoices(editing.karma) as k (k)}
                  <option value={String(k)}>{karmaChoice(k)}</option>
                {/each}
              </select>
            </label>

            <label class="check">
              <input type="checkbox" bind:checked={editing.onCalendar} />
              <span>
                Show on the calendar
                <em
                  >Only worth it when the time of day is real — a migraine at 14:20, not a box
                  ticked at bedtime for the whole day.</em
                >
              </span>
            </label>

            <div class="editor-foot">
              {#if !adding}
                <button class="link" onclick={archiveFromEditor}>
                  {editing.archived ? 'Unarchive' : 'Archive'}
                </button>
                <button
                  class="link danger"
                  onclick={() => {
                    pendingDelete = editing
                    editing = null
                  }}>Delete…</button
                >
              {/if}
              <span class="spacer"></span>
              <button
                class="btn"
                onclick={() => {
                  editing = null
                  adding = false
                  pickingIcon = false
                }}>Cancel</button
              >
              <button class="btn btn-primary" onclick={commitEdit}>Done</button>
            </div>
          </div>
        {/if}

        <div class="add">
          <input
            class="text"
            bind:value={newName}
            placeholder="Track something new…"
            onkeydown={(e) => {
              if (e.key === 'Enter') void addNamed()
            }}
          />
          <button class="btn" disabled={!newName.trim()} onclick={addNamed}>
            <Icon name="plus" size={14} /> Add
          </button>
        </div>

        <p class="glabel">Or start from one of these</p>
        <div class="presets">
          {#each TRACKER_PRESETS as preset (preset.name)}
            {@const already = tracking.trackers.some(
              (t) => t.name.toLowerCase() === preset.name.toLowerCase(),
            )}
            <button
              class="preset"
              disabled={already}
              style="--c: {preset.color}"
              title={KIND_COPY[preset.kind].hint}
              onclick={() => addPreset(preset)}
            >
              <TrackerIcon name={preset.icon} color={preset.color} size={22} />
              {preset.name}
            </button>
          {/each}
        </div>

        {#if archived.length}
          <button class="link" onclick={() => (showArchived = !showArchived)}>
            {showArchived ? 'Hide' : 'Show'}
            {archived.length} archived
          </button>
          {#if showArchived}
            <ul class="trackers muted">
              {#each archived as tracker (tracker.id)}
                <li class="tracker">
                  <TrackerIcon name={tracker.icon} color={tracker.color} size={30} />
                  <div class="what">
                    <span class="tname">{tracker.name}</span>
                    <span class="sub">Archived — its readings are kept</span>
                  </div>
                  <button class="link" onclick={() => toggleArchived(tracker)}>Restore</button>
                </li>
              {/each}
            </ul>
          {/if}
        {/if}
      </section>
    {/if}

    <section>
      <h3>Delete</h3>
      <p class="hint">
        Removes the journal, its entries and everything recorded in it. It goes to Recently deleted
        first, where it can be put back.
      </p>
      <button class="btn btn-danger" onclick={() => (pendingJournalDelete = true)}>
        Delete this journal
      </button>
    </section>
  </div>
</div>

{#if pendingDelete}
  <ConfirmDialog
    title={'Delete “' + pendingDelete.name + '” and its readings?'}
    detail={deleteDetail(pendingDelete)}
    confirmLabel="Delete tracker"
    onconfirm={reallyDelete}
    oncancel={() => (pendingDelete = null)}
  />
{/if}

{#if pendingJournalDelete}
  <ConfirmDialog
    title={'Delete “' + draft.name + '”?'}
    detail="Its entries and everything tracked in it will be removed. It goes to Recently deleted first, where it can be put back."
    confirmLabel="Delete journal"
    onconfirm={async () => {
      pendingJournalDelete = false
      onclose()
      await app.deleteJournal(draft.id)
    }}
    oncancel={() => (pendingJournalDelete = false)}
  />
{/if}

<style>
  .wide {
    width: min(560px, calc(100vw - var(--sp-8)));
    max-height: min(760px, calc(100vh - var(--sp-10)));
    display: flex;
    flex-direction: column;
    padding: 0;
  }

  .head {
    display: flex;
    align-items: center;
    gap: var(--sp-2);
    padding: var(--sp-4) var(--sp-5);
    border-bottom: 1px solid var(--border);
  }

  .glyph {
    display: grid;
    place-items: center;
    width: 26px;
    height: 26px;
    border-radius: var(--radius-sm);
    background: color-mix(in oklab, var(--c) 16%, transparent);
    font-size: 14px;
  }

  h2 {
    flex: 1;
    font-size: var(--text-md);
    font-weight: 620;
    letter-spacing: -0.008em;
  }

  .x {
    display: grid;
    place-items: center;
    width: 28px;
    height: 28px;
    border-radius: var(--radius-sm);
    color: var(--fg-subtle);
  }
  .x:hover {
    color: var(--fg);
    background: var(--bg-hover);
  }

  .body {
    padding: var(--sp-4) var(--sp-5) var(--sp-5);
    overflow-y: auto;
  }

  section + section {
    margin-top: var(--sp-6);
    padding-top: var(--sp-5);
    border-top: 1px solid var(--border);
  }

  h3 {
    font-size: var(--text-base);
    font-weight: 620;
    margin-bottom: var(--sp-1);
  }

  .hint {
    font-size: var(--text-sm);
    color: var(--fg-subtle);
    line-height: var(--leading-snug);
    margin-bottom: var(--sp-3);
  }

  .lbl {
    display: block;
    font-size: var(--text-xs);
    font-weight: 560;
    color: var(--fg-subtle);
    margin-bottom: var(--sp-3);
  }

  .row {
    display: flex;
    align-items: flex-end;
    gap: var(--sp-2);
  }
  .row.two .lbl,
  .row.three .lbl {
    flex: 1;
    margin-bottom: var(--sp-3);
  }
  .narrow {
    flex: 0 0 96px !important;
  }

  .text {
    display: block;
    width: 100%;
    height: 32px;
    margin-top: 4px;
    padding: 0 var(--sp-2);
    border-radius: var(--radius-sm);
    border: 1px solid var(--border-strong);
    background: var(--bg);
    font: inherit;
    font-size: var(--text-base);
    color: var(--fg);
    user-select: text;
  }
  .text:focus {
    outline: none;
    border-color: var(--accent);
  }
  .text.mid {
    font-variant-numeric: tabular-nums;
  }

  .rules {
    display: grid;
    gap: var(--sp-3);
    margin: 0 0 var(--sp-3);
    padding: 0;
    list-style: none;
  }

  .rule {
    display: grid;
    gap: var(--sp-2);
    padding: var(--sp-3);
    border: 1px solid var(--border);
    border-radius: var(--radius);
  }

  .rule .text {
    margin-top: 0;
  }

  .when,
  .params,
  .use {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--sp-2);
    font-size: var(--text-sm);
    color: var(--fg-muted);
  }

  .when > select.text,
  .use > select.text {
    width: auto;
    flex: 1 1 12rem;
    min-width: 0;
  }

  .when > .params {
    flex: 1 1 16rem;
  }

  .params > select.text {
    width: auto;
    flex: 1 1 6rem;
    min-width: 0;
  }

  .text.num {
    width: 4.5rem;
  }

  .text.date {
    width: auto;
  }

  .days {
    display: flex;
    gap: 4px;
  }

  .day {
    width: 28px;
    height: 28px;
    border: 1px solid var(--border-strong);
    border-radius: var(--radius-pill);
    color: var(--fg-muted);
    font-size: var(--text-xs);
    font-weight: 600;
  }

  .day.on {
    border-color: var(--accent);
    background: var(--accent);
    color: var(--bg);
  }

  .dim {
    color: var(--fg-subtle);
  }

  .mini {
    display: inline-grid;
    place-items: center;
    width: 26px;
    height: 26px;
    border-radius: var(--radius-sm);
    color: var(--fg-subtle);
  }

  .mini:hover:not(:disabled) {
    color: var(--fg);
    background: var(--bg-hover);
  }

  .mini:disabled {
    opacity: 0.35;
  }

  .inline {
    color: var(--accent);
    font: inherit;
  }

  .inline:hover {
    text-decoration: underline;
  }

  .swatches {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
    margin-top: 6px;
  }

  .swatch {
    width: 20px;
    height: 20px;
    border-radius: var(--radius-pill);
    background: var(--c);
    box-shadow: 0 0 0 1px rgb(0 0 0 / 0.08) inset;
  }
  .swatch.on {
    box-shadow:
      0 0 0 2px var(--bg-raised) inset,
      0 0 0 4px var(--c);
  }

  /* ── The tracker list ──────────────────────────────────────────────── */

  /* `padding: 0` because a `<ul>` keeps the browser's 40px indent otherwise,
     which set the whole list in from the section text above it. */
  .trackers {
    list-style: none;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 2px;
    margin-bottom: var(--sp-3);
  }
  .trackers.muted {
    opacity: 0.75;
  }

  /* A tracker this journal does not draw is still listed -- it is a vault
     record and this is where they are edited -- but it should not read as
     part of this page's strip. */
  .tracker.off .what {
    opacity: 0.55;
  }

  .tick.on {
    color: var(--accent);
  }

  .tracker {
    display: flex;
    align-items: center;
    gap: var(--sp-3);
    padding: var(--sp-2);
    border-radius: var(--radius);
  }
  .tracker:hover {
    background: var(--bg-hover);
  }

  .what {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 1px;
  }

  .tname {
    font-size: var(--text-base);
    font-weight: 560;
    color: var(--fg);
  }

  .sub {
    font-size: var(--text-xs);
    color: var(--fg-subtle);
  }

  .ghost {
    display: grid;
    place-items: center;
    width: 28px;
    height: 28px;
    flex: none;
    border-radius: var(--radius-sm);
    color: var(--fg-faint);
  }
  .ghost:hover:not(:disabled) {
    color: var(--fg);
    background: var(--bg-active);
  }
  .ghost.on {
    color: var(--accent);
  }
  .ghost:disabled {
    opacity: 0.3;
  }
  .ghost.tiny {
    width: 20px;
    height: 16px;
  }

  .order {
    display: flex;
    flex-direction: column;
  }
  .up {
    display: block;
    transform: rotate(-90deg);
  }
  .down {
    display: block;
    transform: rotate(90deg);
  }

  /* ── The editor ────────────────────────────────────────────────────── */

  .editor {
    margin: var(--sp-3) 0;
    padding: var(--sp-3);
    border-radius: var(--radius-lg);
    border: 1px solid var(--c);
    background: var(--bg-panel);
  }

  .iconbtn {
    border-radius: var(--radius);
    padding: 2px;
  }
  .iconbtn:hover {
    background: var(--bg-active);
  }

  .picker {
    max-height: 210px;
    overflow-y: auto;
    margin: var(--sp-2) 0;
    padding: var(--sp-2);
    border-radius: var(--radius);
    background: var(--bg-sunken);
  }

  .glabel {
    font-size: var(--text-xs);
    font-weight: 600;
    letter-spacing: 0.02em;
    text-transform: uppercase;
    color: var(--fg-faint);
    margin: var(--sp-3) 0 var(--sp-2);
  }
  .picker .glabel:first-child {
    margin-top: 0;
  }

  .icons {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(38px, 1fr));
    gap: 4px;
  }

  .pick {
    display: grid;
    place-items: center;
    height: 38px;
    border-radius: var(--radius);
  }
  .pick:hover {
    background: var(--bg-active);
  }
  .pick.on {
    box-shadow: 0 0 0 2px var(--c) inset;
  }

  .kinds {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 4px;
    margin: var(--sp-3) 0;
  }

  .kind {
    display: flex;
    flex-direction: column;
    gap: 1px;
    align-items: flex-start;
    padding: var(--sp-2);
    border-radius: var(--radius);
    border: 1px solid var(--border);
    background: var(--bg-raised);
    text-align: left;
  }
  .kind:hover {
    border-color: var(--border-strong);
  }
  .kind.on {
    border-color: var(--c);
    background: color-mix(in oklab, var(--c) 8%, transparent);
  }

  .klabel {
    font-size: var(--text-sm);
    font-weight: 600;
    color: var(--fg);
  }
  .khint {
    font-size: var(--text-xs);
    color: var(--fg-subtle);
    line-height: 1.3;
  }

  .check {
    display: flex;
    gap: var(--sp-2);
    align-items: flex-start;
    margin-top: var(--sp-3);
    font-size: var(--text-sm);
    color: var(--fg);
  }
  .check em {
    display: block;
    font-style: normal;
    font-size: var(--text-xs);
    color: var(--fg-subtle);
    line-height: 1.35;
  }

  .editor-foot {
    display: flex;
    align-items: center;
    gap: var(--sp-2);
    margin-top: var(--sp-4);
  }
  .spacer {
    flex: 1;
  }

  .link {
    font-size: var(--text-sm);
    color: var(--fg-muted);
    text-decoration: underline;
    text-underline-offset: 2px;
  }
  .link:hover {
    color: var(--fg);
  }
  .link.danger:hover {
    color: var(--danger);
  }

  /* ── Adding ────────────────────────────────────────────────────────── */

  .add {
    display: flex;
    gap: var(--sp-2);
    align-items: center;
  }
  .add .text {
    margin-top: 0;
  }
  .add .btn {
    flex: none;
    gap: 4px;
  }

  .presets {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }

  .preset {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    height: 32px;
    padding: 0 var(--sp-3) 0 5px;
    border-radius: var(--radius-pill);
    border: 1px solid var(--border);
    background: var(--bg-raised);
    font-size: var(--text-sm);
    color: var(--fg-muted);
  }
  .preset:hover:not(:disabled) {
    border-color: var(--c);
    color: var(--fg);
  }
  .preset:disabled {
    opacity: 0.4;
  }

  /* ── A phone ──────────────────────────────────────────────────────────
     The sheet itself is placed by `phone-fit` (ConfirmDialog.svelte). What
     is inside is fingers' work: the way out, the fields (sixteen pixels or
     more, which a field's own size here would undercut), the days of the
     week, the buttons that order and remove a rule, the colours, and a tick
     to hit. */
  :global([data-phone]) .head {
    padding: var(--sp-2) var(--sp-2) var(--sp-2) var(--sp-4);
  }
  :global([data-phone]) .x {
    width: 44px;
    height: 44px;
  }
  :global([data-phone]) .body {
    padding: var(--sp-3) var(--sp-4) var(--sp-4);
  }
  :global([data-phone]) .text {
    height: 44px;
    font-size: max(16px, 1em);
  }
  :global([data-phone]) .row {
    flex-wrap: wrap;
  }
  :global([data-phone]) .days {
    flex-wrap: wrap;
    gap: 6px;
  }
  :global([data-phone]) .day {
    width: 40px;
    height: 40px;
  }
  :global([data-phone]) .mini,
  :global([data-phone]) .ghost {
    width: 44px;
    height: 44px;
  }
  :global([data-phone]) .ghost.tiny {
    width: 44px;
    height: 22px;
  }
  :global([data-phone]) .swatches {
    gap: 10px;
  }
  :global([data-phone]) .swatch {
    width: 32px;
    height: 32px;
  }
  :global([data-phone]) input[type='checkbox'] {
    width: 24px;
    height: 24px;
  }
</style>
