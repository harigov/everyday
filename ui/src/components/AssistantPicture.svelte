<script lang="ts">
  // The picture the assistant keeps of the person's life now: a note it
  // rewrites as it learns, shown read-only under What it remembers, with a way
  // into the note to correct it.

  import { assistantDay } from '../lib/assistant-day.svelte'
  import { relativeTime } from '../lib/format'
  import { renderMarkdown } from '../lib/markdown'
  import { notes } from '../lib/notes.svelte'
  import { app } from '../lib/state.svelte'

  const picture = $derived(assistantDay.view?.picture ?? null)

  /** The note is another app's; opening it switches to Notes. */
  async function openNote(id: string) {
    if (await app.goTo('notes')) await notes.openNote(id)
  }
</script>

{#if picture}
  <section>
    <p class="heading">Its picture of your life</p>
    <div class="picture">
      <!-- Safe by construction, and checked: `renderMarkdown` escapes the
           text before it converts any of it, so every angle bracket that
           comes back was written by that module -- the same argument the
           rail and the briefs make, with the tests in
           `scripts/markdown.test.mjs`. -->
      <!-- eslint-disable-next-line svelte/no-at-html-tags -->
      <div class="said">{@html renderMarkdown(picture.markdown)}</div>
    </div>
    <p class="hint">
      What it believes about your life right now; it rewrites this as it goes. Updated {relativeTime(
        picture.updatedAt,
      )}.
      <button class="link" onclick={() => void openNote(picture.noteId)}>Open note</button>
      to correct it.
    </p>
  </section>
{/if}

<style>
  .heading {
    margin: 0;
    color: var(--fg);
    font-size: var(--text-sm);
    font-weight: 600;
  }
  .said {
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
  section {
    display: flex;
    flex-direction: column;
    gap: var(--sp-3);
    min-width: 0;
    margin-bottom: var(--sp-4);
  }
  .hint {
    margin: 0;
    overflow-wrap: anywhere;
  }
  .picture {
    max-height: 22rem;
    overflow: auto;
    padding: var(--sp-3) var(--sp-4);
    border: 1px solid var(--border);
    border-radius: var(--radius);
    background: var(--bg-raised);
    font-size: var(--text-sm);
    overflow-wrap: anywhere;
  }
</style>
