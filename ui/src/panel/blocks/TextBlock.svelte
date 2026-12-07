<script lang="ts">
  // A paragraph, perhaps headed: a description, an agenda, a summary, the
  // message the assistant asked. Written as markdown, as a reply is.
  import Markdown from '../Markdown.svelte'
  import type { PanelBlock } from '../panel'

  let { block }: { block: Extract<PanelBlock, { type: 'text' }> } = $props()
</script>

<section class="text">
  {#if block.heading}<h3 class="pc-label">{block.heading}</h3>{/if}
  <Markdown text={block.text} />
</section>

<style>
  .text :global(.md) {
    font-size: var(--text-sm);
    line-height: var(--leading-snug);
    color: var(--fg);
  }
</style>
