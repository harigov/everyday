<script lang="ts">
  // "Help me write this", over the Assistant's settings: the interview and its
  // review in a sheet, with only the soul ticked, so a person who came for the
  // soul changes nothing else. What the sheet saved is told to `onapplied`, so
  // the panel behind can take it in rather than send a stale record over it.

  import Sheet from '../Sheet.svelte'
  import type { Applied } from './apply'
  import InterviewFlow from './InterviewFlow.svelte'

  let {
    onclose,
    onapplied,
  }: {
    onclose: () => void
    onapplied: (results: Applied[]) => void
  } = $props()
</script>

<Sheet label="Help me write my assistant's soul" {onclose} fit sheetClass="wide">
  <div class="sheet-body">
    <InterviewFlow mode="settings" {onapplied} ondone={onclose} oncancel={onclose} />
  </div>
</Sheet>

<style>
  .sheet-body {
    padding-right: var(--sp-1);
    max-height: 64vh;
    overflow-y: auto;
  }
  /* On a phone the sheet itself is sized by `phone-fit` + `wide` (hung from
     the top, full height); the body scrolls in
     what it leaves, and the action row stays in reach at its foot. */
  :global([data-phone]) .sheet-body {
    max-height: calc(
      100dvh - var(--safe-top) - var(--bottombar-h) - var(--safe-bottom) - var(--sp-3) * 2 -
        var(--sp-8)
    );
    overscroll-behavior: contain;
    -webkit-overflow-scrolling: touch;
  }
  :global(:root[data-phone][data-keyboard]) .sheet-body {
    max-height: calc(100dvh - var(--safe-top) - var(--sp-3) * 2 - var(--sp-8));
  }
  :global([data-phone]) .sheet-body :global(.save-row) {
    position: sticky;
    bottom: 0;
    padding-block: var(--sp-2);
    background: var(--float);
  }
</style>
