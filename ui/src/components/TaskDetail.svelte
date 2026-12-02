<script lang="ts">
  // Everything about one task, and the time booked against it.
  //
  // The panel edits the object that is already in the list rather than a
  // copy of it, so the row behind updates as you type and there is never a
  // moment where the two disagree about what the task says.

  import { todo } from '../lib/todo.svelte'
  import { details } from '../lib/phone.svelte'
  import PhoneBack from './PhoneBack.svelte'
  import PurposeField from './PurposeField.svelte'
  import { formatInstantTime, formatMinutes, friendlyDate, toLocalInputValue } from '../lib/format'
  import Icon from './Icon.svelte'
  import ConfirmDialog from './ConfirmDialog.svelte'
  import { PRIORITIES, TASK_STATUSES } from '../lib/types'
  import type {
    Assignee,
    FiledInto,
    Priority,
    Purpose,
    QuickTaskDraft,
    Task,
    TaskStatus,
  } from '../lib/types'
  import { nextReminder, reminderSent } from '../lib/tasklist'
  import { personSaid } from '../lib/taskperson'
  import { mergeTags } from '../lib/tags'
  import { STATUS_LABELS, PRIORITY_LABELS, TIME_SENSITIVE } from '../lib/labels'
  import { api } from '../lib/api'
  import { mail } from '../lib/mail.svelte'
  import { purpose } from '../lib/purpose.svelte'
  import { ask, quick, slot } from '../lib/quick.svelte'
  import Suggestions from './Suggestions.svelte'

  const task = $derived(todo.detail)
  const project = $derived(todo.projectOf(task?.projectId))
  const time = $derived(todo.detailMinutes)
  const assistants = $derived(task?.assignee === 'assistant')
  /** Set, and already gone out: the field says so rather than looking pending. */
  const sent = $derived(!!task && reminderSent(task))
  /** The assistant has started on it before, and nothing is waiting to start it again. */
  const ran = $derived(!!task?.remindedAt && !nextReminder(task))

  let confirming = $state(false)
  /** Asked whether to unlock a time-sensitive task's date. */
  let unlocking = $state(false)
  /** The person said yes: its date can be edited until another task is opened. */
  let unlocked = $state(false)
  let answering = $state(false)
  let booking = $state(false)
  let bookStart = $state('')
  let bookMinutes = $state(30)
  let tagDraft = $state('')
  let raiseDraft = $state('')

  // The fields most tasks never use -- when it starts, who does it, a
  // reminder, what it is for, who to bring it up with -- wait behind "More"
  // and open themselves on a task that has any of them set, so nothing set is
  // ever hidden.
  let moreOpen = $state(false)
  const moreSet = $derived(
    !!task &&
      (!!task.startDate ||
        task.assignee === 'assistant' ||
        !!task.remindAt ||
        !!task.purpose ||
        (task.raiseWith?.length ?? 0) > 0),
  )
  const showMore = $derived(moreOpen || moreSet)
  $effect(() => {
    void task?.id
    moreOpen = false
  })

  // ── a deadline nobody can move ───────────────────────────────────────
  //
  // The date of a time-sensitive task is read-only until the person has been
  // asked and said yes, and then it stays editable for as long as this task
  // is open. A prompt on every edit would fire on the first digit typed into
  // a date field. Clearing the date takes the mark with it, because the
  // service refuses one without the other.

  const locked = $derived(!!task?.timeSensitive && !unlocked)
  $effect(() => {
    void task?.id
    unlocked = false
    unlocking = false
  })

  function editDue(el: HTMLInputElement, which: 'date' | 'time') {
    const target = task
    if (!target || locked) return
    const dueDate = which === 'date' ? el.value || null : (target.dueDate ?? null)
    const dueTime =
      which === 'date'
        ? el.value
          ? (target.dueTime ?? null)
          : null
        : el.value
          ? `${el.value}:00`
          : null
    const changes: Partial<Task> = { dueDate, dueTime }
    if (!target.timeSensitive) {
      todo.patch(target.id, changes)
      return
    }
    todo.patch(target.id, dueDate === null ? { ...changes, timeSensitive: false } : changes, {
      confirmed: true,
    })
  }

  // ── where it came from, and what filing did ──────────────────────────

  const source = $derived(task?.source?.type === 'mail' ? task.source : null)

  async function openEmail() {
    if (source) await mail.openFromElsewhere(source.threadId)
  }

  // The areas and goals are named from the purpose store, which may not have
  // been read yet if the goals pane was never opened.
  $effect(() => {
    if (task?.filed) void purpose.load()
  })

  function nameOf(into: FiledInto): string | null {
    switch (into.kind) {
      case 'project':
      case 'newProject':
        return todo.projectOf(into.id)?.name ?? null
      case 'goal':
        return purpose.goal(into.id)?.title ?? null
      case 'area':
        return purpose.area(into.id)?.name ?? null
    }
  }

  /** Is the task still where filing put it? Moved by hand, the line would be a lie. */
  function stillThere(t: Task, into: FiledInto): boolean {
    switch (into.kind) {
      case 'project':
      case 'newProject':
        return t.projectId === into.id
      case 'goal':
        return t.purpose?.type === 'goal' && t.purpose.id === into.id
      case 'area':
        return t.purpose?.type === 'area' && t.purpose.id === into.id
    }
  }

  const filedInto = $derived.by(() => {
    const outcome = task?.filed?.outcome
    if (!task || outcome?.type !== 'filed' || !stillThere(task, outcome.into)) return null
    return { name: nameOf(outcome.into) }
  })

  const filingAsk = $derived.by(() => {
    const outcome = task?.filed?.outcome
    if (outcome?.type !== 'ask') return null
    const made = outcome.new
    switch (made.kind) {
      case 'goal': {
        const area = purpose.area(made.areaId)?.name
        return {
          text: `This could go under a new goal, “${made.title}”${area ? `, in ${area}` : ''}.`,
          button: 'Create goal',
        }
      }
      case 'goalInNewArea':
        return {
          text: `This could go under a new goal, “${made.title}”, in a new area, “${made.areaName}”.`,
          button: 'Create goal',
        }
      case 'area':
        return {
          text: `This could go under a new area, “${made.name}”.`,
          button: 'Create area',
        }
    }
  })

  async function answer(accept: boolean) {
    const target = task
    if (!target || answering) return
    answering = true
    try {
      await todo.answerFiling(target.id, accept)
    } finally {
      answering = false
    }
  }

  // ── breaking it down, and sizing it ──────────────────────────────────
  //
  // Both on demand, from the panel, and both proposals. The estimate is the
  // interesting one: the model is handed what *this person's* similar tasks
  // were actually estimated at, so the answer is grounded in how they size
  // work rather than in the model's own sense of how long things take.

  let stepChips = $state<{ key: string; label: string }[]>([])
  let steps = $state<QuickTaskDraft[]>([])
  let breaking = $state(false)
  let estimate = $state<number | null>(null)
  const stepSlot = slot<QuickTaskDraft[]>()

  async function breakDown() {
    const target = task
    if (!target) return
    breaking = true
    await todo.flush()
    await stepSlot.run(
      'todo.subtasks',
      () => api.quickSubtasks(target.id),
      (found) => {
        breaking = false
        steps = found ?? []
        stepChips = steps.map((t, i) => ({ key: String(i), label: t.title }))
      },
    )
    breaking = false
  }

  async function acceptStep(key: string) {
    const draft = steps[Number(key)]
    const target = task
    if (!draft || !target) return
    // A subtask is a task with a parent, so this is the ordinary add with the
    // parent named -- not a second way of making one.
    await todo.add(draft.title, { parentId: target.id })
  }

  async function suggestEstimate() {
    const target = task
    if (!target) return
    await todo.flush()
    estimate = await ask('todo.estimate', () => api.quickEstimate(target.id))
  }

  function openBooking() {
    const now = new Date()
    // Round back to the last half hour: nobody starts work at 14:37, and a
    // field pre-filled with 14:37 has to be corrected before it is useful.
    now.setMinutes(now.getMinutes() - (now.getMinutes() % 30), 0, 0)
    bookStart = toLocalInputValue(now)
    bookMinutes = task?.estimateMinutes ?? 30
    booking = true
  }

  async function book() {
    if (!bookStart || bookMinutes <= 0) return
    await todo.addBlock(bookStart, bookMinutes)
    booking = false
  }

  function addTag() {
    const tag = tagDraft.trim().replace(/^#/, '')
    tagDraft = ''
    if (!task || !tag) return
    const next = mergeTags(task.tags, [tag])
    if (next.length === task.tags.length) return
    todo.patch(task.id, { tags: next })
  }

  // Who this is to be raised with. A name is all a person needs here, but an
  // address helps: the brief before a meeting matches who is coming by
  // address, by their card on the Contacts shelf, or by name. So what is typed
  // is read the way the core reads it -- `Josh Smith <josh@acme.com>` is a
  // name and an address, a bare address is its own name -- and the service
  // finds the card.
  function addRaiseWith() {
    const person = personSaid(raiseDraft)
    raiseDraft = ''
    if (!task || !person.name) return
    const current = task.raiseWith ?? []
    const same = (p: { name: string; email?: string }) =>
      p.name.toLowerCase() === person.name.toLowerCase() ||
      (!!person.email && p.email?.toLowerCase() === person.email)
    if (current.some(same)) return
    todo.patch(task.id, { raiseWith: [...current, person] })
  }

  function removeRaiseWith(index: number) {
    if (!task) return
    todo.patch(task.id, { raiseWith: (task.raiseWith ?? []).filter((_, i) => i !== index) })
  }

  /** `<input type="number">` gives '' for a cleared field, which means "none". */
  function minutesFrom(value: string): number | null {
    const n = Number(value)
    return value.trim() === '' || !Number.isFinite(n) || n <= 0 ? null : Math.round(n)
  }
</script>

{#if task}
  <aside class="detail">
    <header class="top">
      <!-- A phone shows the task over its list: the way back to it. -->
      <PhoneBack onclick={() => details.close('todo')} />
      <span class="eyebrow where">{project ? project.name : 'Inbox'}</span>
      <button
        class="close desktop-only"
        title="Close"
        aria-label="Close"
        onclick={() => todo.open(null)}
      >
        <Icon name="close" size={15} />
      </button>
    </header>

    <div class="scroll body">
      <textarea
        class="title"
        rows="1"
        placeholder="Task title"
        value={task.title}
        oninput={(e) => todo.patch(task.id, { title: e.currentTarget.value })}
      ></textarea>

      {#if source}
        <div class="note-line source">
          <span class="said">
            From an email: “{source.subject}” — {source.from}
          </span>
          <button class="mini" onclick={() => void openEmail()}>
            <Icon name="mail" size={12} weight={1.7} /> Open the email
          </button>
        </div>
      {/if}

      {#if filedInto}
        <div class="note-line">
          <span class="said">
            {filedInto.name ? `Filed for you under ${filedInto.name}` : 'Filed automatically'}
          </span>
          <button
            class="mini"
            title={task.filed?.outcome.type === 'filed' &&
            task.filed.outcome.into.kind === 'newProject'
              ? 'Moves it back to the inbox and archives the project made for it'
              : 'Moves it back to the inbox'}
            onclick={() => todo.unfile(task.id)}>Undo</button
          >
        </div>
      {/if}

      {#if filingAsk}
        <div class="banner">
          <p>{filingAsk.text}</p>
          <div class="bannerrow">
            <button class="btn" disabled={answering} onclick={() => void answer(false)}>
              No thanks
            </button>
            <button class="btn btn-primary" disabled={answering} onclick={() => void answer(true)}>
              {filingAsk.button}
            </button>
          </div>
        </div>
      {/if}

      <div class="grid">
        <label class="lab" for="d-status">Status</label>
        <select
          id="d-status"
          class="pick"
          value={task.status}
          onchange={(e) => todo.setStatus(task.id, e.currentTarget.value as TaskStatus)}
        >
          {#each TASK_STATUSES as s (s)}<option value={s}>{STATUS_LABELS[s]}</option>{/each}
        </select>

        <label class="lab" for="d-priority">Priority</label>
        <select
          id="d-priority"
          class="pick"
          value={task.priority}
          onchange={(e) => todo.patch(task.id, { priority: e.currentTarget.value as Priority })}
        >
          {#each PRIORITIES as p (p)}
            <option value={p}>{PRIORITY_LABELS[p]}</option>
          {/each}
        </select>

        <label class="lab" for="d-project">Project</label>
        <select
          id="d-project"
          class="pick"
          value={task.projectId ?? ''}
          onchange={(e) => todo.setProject(task.id, e.currentTarget.value || null)}
        >
          <option value="">Inbox</option>
          {#each todo.liveProjects as p (p.id)}<option value={p.id}>{p.name}</option>{/each}
        </select>

        <label class="lab" for="d-due">Due</label>
        <div class="pair">
          <input
            id="d-due"
            class="pick"
            type="date"
            disabled={locked}
            value={task.dueDate ?? ''}
            // A time with no date would be an hour attached to nothing, so
            // clearing one clears the other.
            onchange={(e) => editDue(e.currentTarget, 'date')}
          />
          <input
            class="pick time"
            type="time"
            aria-label="Due time"
            disabled={!task.dueDate || locked}
            value={task.dueTime?.slice(0, 5) ?? ''}
            onchange={(e) => editDue(e.currentTarget, 'time')}
          />
          {#if locked}
            <button
              class="lock"
              title="Change deadline…"
              aria-label="Change deadline…"
              onclick={() => (unlocking = true)}
            >
              <Icon name="lock" size={13} weight={1.7} />
            </button>
          {/if}
        </div>

        {#if (task.deferrals ?? 0) > 0}
          <!-- Said plainly and once: how often it has been moved on, not a
               verdict on why. Past one, the assistant may ask about it. -->
          <span></span>
          <p class="hint">
            Put off {task.deferrals === 1 ? 'once' : `${task.deferrals} times`}
          </p>
        {/if}

        <span></span>
        <label class="check-row ts" class:disabled={!task.dueDate && !task.timeSensitive}>
          <input
            type="checkbox"
            checked={!!task.timeSensitive}
            disabled={!task.dueDate && !task.timeSensitive}
            onchange={(e) => todo.setTimeSensitive(task.id, e.currentTarget.checked)}
          />
          <span>
            <b>{TIME_SENSITIVE.label}</b>
            <small
              >{task.dueDate || task.timeSensitive
                ? TIME_SENSITIVE.hint
                : TIME_SENSITIVE.needsDate}</small
            >
          </span>
        </label>

        <label class="lab" for="d-estimate">Estimate</label>
        <div class="pair">
          <input
            id="d-estimate"
            class="pick"
            type="number"
            min="0"
            step="15"
            placeholder="minutes"
            value={task.estimateMinutes ?? ''}
            onchange={(e) =>
              todo.patch(task.id, {
                estimateMinutes: minutesFrom(e.currentTarget.value),
              })}
          />
          <span class="unit">
            {task.estimateMinutes ? formatMinutes(task.estimateMinutes) : 'minutes'}
          </span>
          {#if quick.enabled('todo.estimate') && task.estimateMinutes == null}
            <button
              class="mini"
              onclick={() => void suggestEstimate()}
              title="Guess from similar tasks"
            >
              <Icon name="sparkle" size={11} />
            </button>
          {/if}
        </div>
        {#if estimate != null && task.estimateMinutes == null}
          <span></span>
          <Suggestions
            scope={task.id}
            items={[{ key: 'e', label: formatMinutes(estimate) }]}
            onaccept={() => {
              todo.patch(task.id, { estimateMinutes: estimate })
              estimate = null
            }}
            ondismiss={() => (estimate = null)}
          />
        {/if}

        {#if !showMore}
          <span></span>
          <button class="mini more" aria-expanded="false" onclick={() => (moreOpen = true)}>
            <Icon name="plus" size={12} weight={2} /> More
          </button>
        {:else}
          <label class="lab" for="d-assignee">Done by</label>
          <select
            id="d-assignee"
            class="pick"
            value={task.assignee ?? 'owner'}
            onchange={(e) => {
              const assignee = e.currentTarget.value as Assignee
              // Handed over: whatever went out for it as yours is not the
              // assistant having done it, so its start is due afresh.
              todo.patch(
                task.id,
                assignee === 'assistant' ? { assignee, remindedAt: null } : { assignee },
              )
            }}
          >
            <option value="owner">Me</option>
            <option value="assistant">The assistant</option>
          </select>

          <label class="lab" for="d-remind">{assistants ? 'Do at' : 'Remind'}</label>
          <div class="pair">
            <input
              id="d-remind"
              class="pick"
              type="datetime-local"
              value={task.remindAt ? toLocalInputValue(new Date(task.remindAt)) : ''}
              onchange={(e) =>
                todo.patch(task.id, {
                  // Read as local time, which is what the field shows.
                  remindAt: e.currentTarget.value
                    ? new Date(e.currentTarget.value).toISOString()
                    : null,
                })}
            />
            {#if sent}<span class="unit">Sent</span>{/if}
          </div>
          {#if assistants}
            <span></span>
            <p class="hint">
              {#if task.status === 'doing'}
                The assistant is on it. What it did is sent to you when it finishes.
              {:else if ran}
                Done once. Set a later time to have it go again.
              {:else if task.remindAt}
                The assistant does it then, with its own tools, and sends you what it did.
              {:else}
                The assistant starts within a minute, with its own tools, and sends you what it did.
                Set a time to have it wait.
              {/if}
            </p>
          {/if}

          <label class="lab" for="d-start">Start</label>
          <input
            id="d-start"
            class="pick"
            type="date"
            value={task.startDate ?? ''}
            onchange={(e) => todo.patch(task.id, { startDate: e.currentTarget.value || null })}
          />

          <label class="lab" for="d-purpose" title="Which goal or area of your life this is for"
            >Goal or area</label
          >
          <div id="d-purpose">
            <!-- Left blank on nearly every task, and that is the expected
               shape: a task under a filed project is already attributed. -->
            <PurposeField
              value={task.purpose}
              onchange={(purpose: Purpose | null) => todo.patch(task.id, { purpose })}
              placeholder={project?.purpose ? 'Same as the project' : 'No goal or area'}
            />
          </div>
        {/if}
      </div>

      <div class="head"><span class="eyebrow">Tags</span></div>
      <div class="tags">
        {#each task.tags as tag (tag)}
          <span class="tag">
            {tag}
            <button
              class="x"
              title="Remove {tag}"
              aria-label="Remove {tag}"
              onclick={() => todo.patch(task.id, { tags: task.tags.filter((t) => t !== tag) })}
            >
              <Icon name="close" size={10} weight={2} />
            </button>
          </span>
        {/each}
        <input
          class="tagin"
          placeholder="Add tag"
          bind:value={tagDraft}
          onblur={addTag}
          onkeydown={(e) => {
            if (e.key === 'Enter') {
              e.preventDefault()
              addTag()
            }
            if (e.key === 'Escape') tagDraft = ''
          }}
          list="known-tags"
        />
        <datalist id="known-tags">
          {#each todo.tags as t (t.tag)}<option value={t.tag}></option>{/each}
        </datalist>
      </div>

      {#if showMore}
        <div class="head"><span class="eyebrow">Bring up with</span></div>
        <div class="tags">
          {#each task.raiseWith ?? [] as person, i (i)}
            <span class="tag" title={person.email}>
              {person.name}
              <button
                class="x"
                title="Remove {person.name}"
                aria-label="Remove {person.name}"
                onclick={() => removeRaiseWith(i)}
              >
                <Icon name="close" size={10} weight={2} />
              </button>
            </span>
          {/each}
          <input
            class="tagin who"
            placeholder="Add a person"
            title="A name or an address. Shown on the card before your next meeting with them"
            aria-label="Bring up with"
            bind:value={raiseDraft}
            onblur={addRaiseWith}
            onkeydown={(e) => {
              if (e.key === 'Enter') {
                e.preventDefault()
                addRaiseWith()
              }
              if (e.key === 'Escape') raiseDraft = ''
            }}
          />
        </div>
        {#if task.raiseWith?.length}
          <p class="hint raise">Shown on the card before your next meeting with them.</p>
        {/if}
      {/if}

      <div class="head"><span class="eyebrow">Notes</span></div>
      <textarea
        class="notes"
        rows="4"
        placeholder="Anything worth remembering about this"
        value={task.notes}
        oninput={(e) => todo.patch(task.id, { notes: e.currentTarget.value })}
      ></textarea>

      {#if quick.enabled('todo.subtasks') && !task.parentId}
        <div class="head">
          <span class="eyebrow">Steps</span>
          <button class="mini" disabled={breaking} onclick={() => void breakDown()}>
            <Icon name="sparkle" size={12} />
            Break it down
          </button>
        </div>
        <!-- Proposals, one chip each. Tapping one makes an ordinary subtask
             -- a task with a parent -- rather than going through a second
             creation path that could drift from the first. -->
        <Suggestions
          scope={task.id}
          items={stepChips}
          busy={breaking}
          onaccept={(key: string) => void acceptStep(key)}
          ondismiss={() => stepSlot.dismiss(() => (stepChips = []))}
        />
      {/if}

      <div class="head">
        <span class="eyebrow">Time</span>
        <button class="mini" onclick={openBooking}>
          <Icon name="plus" size={12} weight={2} /> Book
        </button>
      </div>

      {#if time.logged > 0 || time.planned > 0}
        <p class="totals">
          {#if time.logged > 0}<strong>{formatMinutes(time.logged)}</strong> logged{/if}
          {#if time.logged > 0 && time.planned > 0}
            ·
          {/if}
          {#if time.planned > 0}{formatMinutes(time.planned)} planned{/if}
          {#if task.estimateMinutes}
            · estimate {formatMinutes(task.estimateMinutes)}
          {/if}
        </p>
      {/if}

      {#if booking}
        <div class="booker">
          <input class="pick" type="datetime-local" aria-label="Start" bind:value={bookStart} />
          <div class="pair">
            <input
              class="pick"
              type="number"
              min="5"
              step="15"
              aria-label="Minutes"
              bind:value={bookMinutes}
            />
          </div>
          <div class="bookrow">
            <button class="btn" onclick={() => (booking = false)}>Cancel</button>
            <button class="btn btn-primary" onclick={book}>Book it</button>
          </div>
        </div>
      {/if}

      {#each todo.detailBlocks as block (block.id)}
        <div class="block">
          <span class="kind" class:actual={block.kind === 'actual'}>
            <Icon name={block.kind === 'actual' ? 'check' : 'clock'} size={12} weight={1.7} />
          </span>
          <span class="when">
            {friendlyDate(block.localDate)}, {formatInstantTime(block.start)}
          </span>
          <span class="len">
            {formatMinutes((Date.parse(block.end) - Date.parse(block.start)) / 60_000)}
          </span>
          <button
            class="x"
            title="Remove this block"
            aria-label="Remove this block"
            onclick={() => todo.removeBlock(block.id)}
          >
            <Icon name="close" size={11} weight={2} />
          </button>
        </div>
      {/each}

      {#if todo.detailBlocks.length === 0 && !booking}
        <p class="quiet">
          Nothing booked yet. Blocks are what the calendar will draw, and what “where did my time
          go” adds up.
        </p>
      {/if}

      <button class="btn btn-ghost-danger wide delete" onclick={() => (confirming = true)}>
        <Icon name="trash" size={14} /> Delete task
      </button>

      <p class="stamp">
        Created {friendlyDate(task.createdAt.slice(0, 10))}
        {#if task.completedAt}
          · done {friendlyDate(task.completedAt.slice(0, 10))}{/if}
      </p>
    </div>
  </aside>

  {#if unlocking}
    <ConfirmDialog
      title="Change this deadline?"
      detail="This deadline is time-sensitive. Change it anyway? Clearing the date also turns time-sensitive off."
      confirmLabel="Change it"
      danger={false}
      onconfirm={() => {
        unlocking = false
        unlocked = true
      }}
      oncancel={() => (unlocking = false)}
    />
  {/if}

  {#if confirming}
    <ConfirmDialog
      title={'Delete “' + (task.title || 'this task') + '”?'}
      detail={todo.progressOf(task.id)[1] > 0
        ? 'Its subtasks and every block of time booked against them go too. It goes to Recently deleted first, where it can be put back.'
        : 'Any time booked against it goes too. It goes to Recently deleted first, where it can be put back.'}
      confirmLabel="Delete task"
      onconfirm={() => {
        confirming = false
        void todo.remove(task.id)
      }}
      oncancel={() => (confirming = false)}
    />
  {/if}
{/if}

<style>
  .detail {
    width: var(--detail-w);
    flex: none;
    display: flex;
    flex-direction: column;
    background: var(--bg-panel);
    border-left: 1px solid var(--border);
  }

  .top {
    display: flex;
    align-items: center;
    justify-content: space-between;
    height: var(--header-h);
    padding: 0 var(--sp-2) 0 var(--sp-4);
    flex: none;
  }
  .close {
    width: 26px;
    height: 26px;
    display: grid;
    place-items: center;
    border-radius: var(--radius-sm);
    color: var(--fg-faint);
  }
  .close:hover {
    background: var(--bg-hover);
    color: var(--fg);
  }

  .body {
    flex: 1;
    padding: 0 var(--sp-4) var(--sp-8);
  }

  /* A textarea rather than an input, so a long title wraps instead of
     scrolling sideways past the end of the panel. */
  .title {
    width: 100%;
    border: none;
    background: none;
    resize: none;
    field-sizing: content;
    font-family: var(--font-read);
    font-size: var(--text-lg);
    font-weight: 550;
    line-height: var(--leading-snug);
    color: var(--fg);
    user-select: text;
  }
  .title:focus:not(:focus-visible) {
    outline: none;
  }

  .grid {
    display: grid;
    grid-template-columns: 88px 1fr;
    align-items: center;
    gap: var(--sp-2) var(--sp-2);
    margin-top: var(--sp-4);
  }
  .lab {
    font-size: var(--text-sm);
    color: var(--fg-subtle);
  }

  .pick {
    width: 100%;
    min-width: 0;
    height: 28px;
    padding: 0 var(--sp-2);
    border: 1px solid var(--border);
    border-radius: var(--radius-sm);
    background: var(--bg-raised);
    color: var(--fg);
    font-size: var(--text-sm);
    user-select: text;
  }
  .pick:focus {
    border-color: var(--accent);
  }
  .pick:focus:not(:focus-visible) {
    outline: none;
  }
  .pick:disabled {
    opacity: 0.45;
  }

  .pair {
    display: flex;
    gap: var(--sp-1);
    min-width: 0;
  }
  .hint {
    margin: 0;
    font-size: var(--text-xs);
    color: var(--fg-faint);
    line-height: 1.4;
  }
  .pair .time {
    flex: 0 0 82px;
  }
  .lock {
    display: flex;
    align-items: center;
    padding: 0 var(--sp-1);
    border-radius: var(--radius-sm);
    color: var(--warning);
  }
  .lock:hover {
    background: var(--bg-hover);
  }
  /* The switch sits under the due date, in the field column. */
  .check-row.ts {
    gap: var(--sp-2);
  }
  .check-row.ts b {
    font-size: var(--text-sm);
  }
  .check-row.ts small {
    font-size: var(--text-xs);
    color: var(--fg-faint);
  }

  /* Where it came from and what filing did: quiet lines above the fields. */
  .note-line {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--sp-2);
    margin-top: var(--sp-2);
    font-size: var(--text-xs);
    color: var(--fg-subtle);
  }
  .note-line .said {
    min-width: 0;
    overflow-wrap: anywhere;
  }
  .note-line .mini {
    flex: none;
  }
  .banner {
    margin-top: var(--sp-3);
    padding: var(--sp-2) var(--sp-3);
    border-radius: var(--radius-sm);
    background: var(--bg-sunken);
    font-size: var(--text-sm);
    color: var(--fg-muted);
  }
  .banner p {
    margin: 0;
    line-height: var(--leading-normal);
  }
  .bannerrow {
    display: flex;
    justify-content: flex-end;
    gap: var(--sp-1);
    margin-top: var(--sp-2);
  }
  .bannerrow .btn {
    height: 26px;
    font-size: var(--text-sm);
  }
  .unit {
    display: flex;
    align-items: center;
    font-size: var(--text-xs);
    color: var(--fg-faint);
    white-space: nowrap;
  }

  .head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: var(--sp-5) 0 var(--sp-2);
  }
  .mini {
    display: flex;
    align-items: center;
    gap: 3px;
    padding: 2px var(--sp-2);
    border-radius: var(--radius-sm);
    font-size: var(--text-xs);
    color: var(--fg-subtle);
  }
  .mini:hover {
    background: var(--bg-hover);
    color: var(--fg);
  }

  .tags {
    display: flex;
    flex-wrap: wrap;
    gap: var(--sp-1);
    align-items: center;
  }
  .tag {
    display: inline-flex;
    align-items: center;
    gap: 3px;
    height: 22px;
    padding: 0 5px 0 var(--sp-2);
    border-radius: var(--radius-pill);
    background: var(--bg-sunken);
    border: 1px solid var(--border);
    font-size: var(--text-xs);
    color: var(--fg-muted);
  }
  .x {
    display: flex;
    color: var(--fg-faint);
    border-radius: var(--radius-pill);
    padding: 2px;
  }
  .x:hover {
    color: var(--danger);
    background: var(--bg-hover);
  }
  .tagin {
    height: 22px;
    width: 84px;
    padding: 0 var(--sp-2);
    border: 1px dashed var(--border-strong);
    border-radius: var(--radius-pill);
    background: none;
    font-size: var(--text-xs);
    user-select: text;
  }
  .tagin:focus:not(:focus-visible) {
    outline: none;
  }
  .tagin:focus {
    border-style: solid;
    border-color: var(--accent);
  }
  .tagin.who {
    width: 104px;
  }
  .hint.raise {
    margin-top: var(--sp-1);
  }

  .notes {
    width: 100%;
    padding: var(--sp-2);
    border: 1px solid var(--border);
    border-radius: var(--radius-sm);
    background: var(--bg-raised);
    font-family: var(--font-read);
    font-size: var(--text-base);
    line-height: var(--leading-normal);
    color: var(--fg);
    resize: vertical;
    user-select: text;
  }
  .notes:focus {
    border-color: var(--accent);
  }
  .notes:focus:not(:focus-visible) {
    outline: none;
  }

  .totals {
    font-size: var(--text-sm);
    color: var(--fg-subtle);
    margin-bottom: var(--sp-2);
  }
  .totals strong {
    color: var(--fg);
    font-weight: 600;
  }

  .booker {
    display: flex;
    flex-direction: column;
    gap: var(--sp-1);
    padding: var(--sp-2);
    margin-bottom: var(--sp-2);
    border-radius: var(--radius-sm);
    background: var(--bg-sunken);
  }
  .bookrow {
    display: flex;
    gap: var(--sp-1);
    justify-content: flex-end;
    margin-top: 2px;
  }
  .bookrow .btn {
    height: 26px;
    font-size: var(--text-sm);
  }

  .block {
    display: flex;
    align-items: center;
    gap: var(--sp-2);
    padding: 4px var(--sp-1);
    font-size: var(--text-sm);
    color: var(--fg-muted);
    border-radius: var(--radius-sm);
  }
  .block:hover {
    background: var(--bg-hover);
  }
  .kind {
    display: flex;
    color: var(--fg-faint);
  }
  /* Time that has passed counts as logged; time ahead is only planned. */
  .kind.actual {
    color: var(--success);
  }
  .when {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .len {
    font-variant-numeric: tabular-nums;
    color: var(--fg-subtle);
  }

  .quiet {
    font-size: var(--text-sm);
    line-height: var(--leading-normal);
    color: var(--fg-faint);
  }

  .wide {
    width: 100%;
  }
  .delete {
    margin-top: var(--sp-5);
  }
  /* The row that opens the rarely used fields, under the ones everybody uses. */
  .more {
    justify-self: start;
  }
  .stamp {
    margin-top: var(--sp-4);
    font-size: var(--text-xs);
    color: var(--fg-faint);
  }

  /* ── On a phone ──────────────────────────────────────────────────────── */

  /* A page over the list, the whole of the stage, with the way back first in
     its header. */
  :global([data-phone]) .detail {
    position: absolute;
    inset: 0;
    z-index: 3;
    width: auto;
    border-left: none;
  }
  :global([data-phone]) .top {
    height: 52px;
    padding: 0 var(--sp-4) 0 var(--sp-1);
  }
  :global([data-phone]) .where {
    flex: 1;
    min-width: 0;
    margin-left: var(--sp-1);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  :global([data-phone]) .body {
    padding: 0 var(--sp-4) var(--fab-clear);
  }
  :global([data-phone]) .title {
    font-size: max(16px, var(--text-lg));
  }

  /* The fields, one to a row of a size a finger can hit; the labels wider,
     since they are no longer squeezed beside a rail. */
  :global([data-phone]) .grid {
    grid-template-columns: 96px 1fr;
    gap: var(--sp-3) var(--sp-2);
  }
  :global([data-phone]) .lab {
    font-size: var(--text-base);
  }
  :global([data-phone]) .pick {
    height: 40px;
    font-size: max(16px, var(--text-base));
  }
  :global([data-phone]) .pair .time {
    flex: 0 0 110px;
  }
  :global([data-phone]) .mini {
    min-height: 36px;
    padding: 0 var(--sp-3);
    font-size: var(--text-sm);
  }
  :global([data-phone]) .tag {
    height: 34px;
    padding: 0 var(--sp-1) 0 var(--sp-3);
    font-size: var(--text-sm);
  }
  :global([data-phone]) .x {
    padding: 8px;
  }
  :global([data-phone]) .tagin {
    height: 34px;
    width: 120px;
    padding: 0 var(--sp-3);
  }
  :global([data-phone]) .tagin.who {
    width: 140px;
  }
  :global([data-phone]) .tags {
    gap: var(--sp-2);
  }
  :global([data-phone]) .bookrow .btn {
    height: 40px;
    font-size: var(--text-base);
  }
  :global([data-phone]) .block {
    min-height: 44px;
    font-size: var(--text-base);
  }
</style>
