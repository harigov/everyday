<script lang="ts">
  // One piece of feedback where it matters: a quiet line, "For you · <the one
  // thing to try>", with what the assistant noticed on hover and focus. The
  // x hides it for this visit only -- nothing is written, so it comes back
  // next time; answering is what the two buttons are for, and they show only
  // while the note is still waiting for an answer.

  import { growth } from '../lib/growth.svelte'
  import { aboutLabel } from '../lib/growth-format'
  import type { GrowthNote } from '../lib/types'
  import Icon from './Icon.svelte'

  // `labelled` off when the line sits under a "For you" heading of its own,
  // as on a meeting's note, so the words are not said twice.
  let { note, labelled = true }: { note: GrowthNote; labelled?: boolean } = $props()

  let hidden = $state(false)
  let error = $state<string | null>(null)

  const detail = $derived(
    note.about ? `${note.observation} (${aboutLabel(note.about)})` : note.observation,
  )

  async function addCheck() {
    error = null
    try {
      await growth.addSendCheck(note)
    } catch (e) {
      error = e instanceof Error ? e.message : String(e)
    }
  }
  const checked = $derived(growth.checks[note.id])

  async function answer(response: 'try' | 'notForMe') {
    error = null
    try {
      await growth.respond(note.id, response)
    } catch (e) {
      error = e instanceof Error ? e.message : String(e)
    }
  }
</script>

{#if !hidden}
  <div class="hint-row">
    <span
      class="line"
      title={detail}
      tabindex="0"
      role="note"
      aria-label={`For you: ${note.suggestion}. ${detail}`}
    >
      {#if labelled}<span class="eyebrow">For you</span>{/if}
      <span class="text">{note.suggestion}</span>
    </span>
    {#if note.status === 'offered'}
      <button class="btn btn-sm" disabled={growth.answering !== null} onclick={() => answer('try')}>
        I'll try it
      </button>
      <button
        class="btn btn-sm"
        disabled={growth.answering !== null}
        onclick={() => answer('notForMe')}
      >
        Not for me
      </button>
      {#if note.sendCheck}
        {#if checked}
          <span class="added" role="status">
            {checked === 'added' ? 'Added to your checks before sending' : 'Already in your checks'}
          </span>
        {:else}
          <button
            class="btn btn-sm"
            disabled={growth.adding !== null}
            onclick={() => void addCheck()}
          >
            Check this before I send
          </button>
        {/if}
      {/if}
    {/if}
    <button
      class="close"
      title="Hide for now"
      aria-label="Hide for now"
      onclick={() => (hidden = true)}
    >
      <Icon name="close" size={12} />
    </button>
  </div>
  {#if error}<p class="error">{error}</p>{/if}
{/if}

<style>
  .hint-row {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: var(--sp-2);
    min-width: 0;
  }
  .line {
    display: inline-flex;
    align-items: baseline;
    gap: var(--sp-2);
    min-width: 0;
    flex: 1 1 auto;
    font-size: var(--text-sm);
    color: var(--fg-muted);
    line-height: var(--leading-normal);
    border-radius: var(--radius-sm);
  }
  .line:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 2px;
  }
  .text {
    min-width: 0;
  }
  .added {
    color: var(--fg-muted);
    font-size: var(--text-xs);
  }
  .close {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 22px;
    height: 22px;
    border-radius: var(--radius-sm);
    color: var(--fg-faint);
  }
  .close:hover {
    color: var(--fg);
    background: var(--bg-hover);
  }
</style>
