<script lang="ts">
  // Markdown the assistant wrote, drawn as text. `renderMarkdown` escapes
  // first and then formats, so `{@html}` here cannot run anything the model
  // wrote. The same renderer the conversation in the main window uses; the
  // panel does not load that window's styles, so the ones below are its own.
  import { renderMarkdown } from '../lib/markdown'

  let {
    text,
    pending = false,
    compact = false,
  }: { text: string; pending?: boolean; compact?: boolean } = $props()

  const html = $derived(renderMarkdown(text))
</script>

<div class="md" class:compact>
  <!-- eslint-disable-next-line svelte/no-at-html-tags -- renderMarkdown escapes before it formats -->
  {@html html}
  {#if pending}<span class="pc-caret" aria-hidden="true"></span>{/if}
</div>

<style>
  .md {
    min-width: 0;
    overflow-wrap: anywhere;
  }

  .md :global(> * + *) {
    margin-top: 0.55em;
  }

  .md :global(p) {
    margin: 0;
  }

  .compact :global(> * + *) {
    margin-top: 0.3em;
  }

  .md :global(h1),
  .md :global(h2),
  .md :global(h3),
  .md :global(h4),
  .md :global(h5),
  .md :global(h6) {
    font-size: inherit;
    font-weight: 650;
    line-height: var(--leading-snug);
    margin: 0.8em 0 0;
  }

  .md :global(strong) {
    font-weight: 650;
  }

  .md :global(em) {
    font-style: italic;
  }

  .md :global(del) {
    color: var(--fg-subtle);
  }

  .md :global(a) {
    color: var(--accent);
  }

  .md :global(.file-chip) {
    max-width: 100%;
    padding: 0 var(--sp-2);
    border: 1px solid var(--border);
    border-radius: var(--radius-pill);
    background: var(--bg-hover);
    color: var(--accent);
    font: inherit;
    font-size: 0.92em;
    line-height: 1.5;
    overflow-wrap: anywhere;
    text-align: left;
    cursor: pointer;
  }

  .md :global(ul),
  .md :global(ol) {
    margin: 0;
    padding-left: 1.25em;
  }

  .md :global(li + li) {
    margin-top: 0.2em;
  }

  .md :global(li > p) {
    margin: 0;
  }

  .md :global(blockquote) {
    margin: 0;
    padding-left: 0.75em;
    border-left: 2px solid var(--border-strong);
    color: var(--fg-muted);
  }

  .md :global(hr) {
    border: none;
    border-top: 1px solid var(--border);
    margin: 0.8em 0;
  }

  .md :global(code) {
    font-family: var(--font-mono);
    font-size: 0.88em;
    padding: 0.05em 0.3em;
    border: 1px solid var(--border);
    border-radius: 4px;
    background: var(--bg-sunken);
  }

  .md :global(pre) {
    margin: 0;
    padding: var(--sp-2);
    border: 1px solid var(--border);
    border-radius: var(--radius);
    background: var(--bg-sunken);
    overflow-x: auto;
    font-size: var(--text-sm);
    line-height: var(--leading-normal);
  }

  .md :global(pre code) {
    padding: 0;
    border: none;
    background: none;
    font-size: inherit;
    white-space: pre;
  }

  .md :global(table) {
    border-collapse: collapse;
    width: 100%;
    font-size: var(--text-sm);
  }

  .md :global(th),
  .md :global(td) {
    padding: 3px var(--sp-2);
    border: 1px solid var(--border);
    text-align: left;
  }

  .md :global(th) {
    background: var(--bg-sunken);
    font-weight: 650;
  }
</style>
