<script lang="ts">
  // How much one source matters, as a segmented control -- under How you're
  // reached in Settings → Notices -- with what the chosen one does under it.
  // The words are `notices.ts`'s, so the row's summary and this agree.

  import { URGENCIES, urgencyHint, urgencyLabel } from '../lib/notices'
  import type { NoticeUrgency } from '../lib/types'

  let {
    value = $bindable(),
    label,
    onchange,
  }: {
    value: NoticeUrgency
    /** What the group is called aloud: "How much Mail matters". */
    label: string
    onchange?: (value: NoticeUrgency) => void
  } = $props()

  function pick(id: NoticeUrgency) {
    value = id
    onchange?.(id)
  }
</script>

<div class="seg-group" role="radiogroup" aria-label={label}>
  {#each URGENCIES as u (u)}
    <button
      type="button"
      class="seg-opt"
      class:on={value === u}
      role="radio"
      aria-checked={value === u}
      onclick={() => pick(u)}
    >
      {urgencyLabel(u)}
    </button>
  {/each}
</div>
<p class="hint">{urgencyHint(value)}</p>
