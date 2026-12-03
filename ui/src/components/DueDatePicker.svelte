<script lang="ts">
  // "Custom date…" from a task's Due menu: one date field in a small sheet,
  // the task's own date already in it. Opened through `todo.wantsDue`, drawn
  // once by `TodoView`, so a row, a board card and the detail pane all reach
  // it the same way (see `taskMenu`).
  //
  // A button sets it rather than the field's own `change`: typing a year into
  // a date field fires `change` on every digit that makes a valid date, and a
  // task due in the year 0002 is not what anyone meant. Enter in the field is
  // the same as the button.

  import { focusOnMount } from '../lib/focus'
  import { todo } from '../lib/todo.svelte'
  import type { TaskId } from '../lib/types'
  import Sheet from './Sheet.svelte'

  let { taskId, onclose }: { taskId: TaskId; onclose: () => void } = $props()

  const task = $derived(todo.tasks.find((t) => t.id === taskId))

  // Read once, as the field's starting value; what is typed after is its own.
  // svelte-ignore state_referenced_locally
  let date = $state(task?.dueDate ?? '')

  function choose() {
    if (!task || !date) return
    // A time of day stays with the date it was on, as the menu's other
    // choices leave it.
    todo.patch(task.id, { dueDate: date })
    onclose()
  }
</script>

<Sheet label="Choose a due date" sheetClass="small" {onclose}>
  <h2>Due on…</h2>
  {#if task}<p class="of">{task.title}</p>{/if}
  <div class="custom">
    <input
      type="date"
      bind:value={date}
      aria-label="Due date"
      use:focusOnMount
      onkeydown={(e) => {
        if (e.key === 'Enter') {
          e.preventDefault()
          choose()
        }
      }}
    />
  </div>
  <div class="sheet-row">
    <span class="spacer"></span>
    <button class="btn btn-outline" onclick={onclose}>Cancel</button>
    <button class="btn" disabled={!date || !task} onclick={choose}>Set date</button>
  </div>
</Sheet>

<style>
  h2 {
    font-size: var(--text-md);
    font-weight: 620;
    letter-spacing: -0.008em;
  }
  .of {
    margin: var(--sp-1) 0 0;
    font-size: var(--text-sm);
    color: var(--fg-muted);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .custom {
    display: flex;
    margin-top: var(--sp-3);
  }
  .custom input {
    flex: 1;
    border: 1px solid var(--border);
    border-radius: var(--radius-sm);
    padding: 6px var(--sp-2);
    background: var(--bg-raised);
    color: var(--fg);
  }
</style>
