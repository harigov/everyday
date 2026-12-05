<script lang="ts" module>
  import { CHOOSABLE_CHANNELS, channelLabel } from '../lib/notices'
  import type { NoticeChannel } from '../lib/types'

  /**
   * A channel's word on a segmented control: its own name, or Auto for the
   * router's choice -- "Wherever you are", which is what the sentence says,
   * is too long for a button among six others.
   */
  function choiceLabel(channel: NoticeChannel | null): string {
    return channel ? channelLabel(channel) : 'Auto'
  }

  /** What each choice does, for its tooltip. */
  const ABOUT: Record<NoticeChannel | 'auto', string> = {
    auto: 'Jatayu chooses: aloud if a voice session is open, else at your desk, else your phone.',
    voice: 'Said aloud in a voice session that is open.',
    push: 'A notification from the Jatayu web app on your phone, or your chat if it has none.',
    chat: 'A message in your chat, on your phone.',
    call: 'A call to your phone, never at night.',
    desktop: 'A notification on this computer.',
    panel: 'A card in the corner of the screen, answers and all.',
    brief: 'Kept for your brief, or for when you are back.',
    email: 'A mail to your own address.',
    thread: 'A line in the conversation it belongs to.',
  }
</script>

<script lang="ts">
  // Where a notice should reach the person, as a segmented control: one
  // source's choice under How you're reached, and a standing request's.
  // Auto first, then the channels a person may pick (`CHOOSABLE_CHANNELS`).

  let {
    value = $bindable(),
    label,
    onchange,
  }: {
    /** `null` is Auto. */
    value: NoticeChannel | null
    /** What the group is called aloud: "Where Mail reaches you". */
    label: string
    onchange?: (value: NoticeChannel | null) => void
  } = $props()

  const choices: (NoticeChannel | null)[] = [null, ...CHOOSABLE_CHANNELS]

  function pick(id: NoticeChannel | null) {
    value = id
    onchange?.(id)
  }
</script>

<div class="seg-group" role="radiogroup" aria-label={label}>
  {#each choices as c (c ?? 'auto')}
    <button
      type="button"
      class="seg-opt"
      class:on={(value ?? null) === c}
      role="radio"
      aria-checked={(value ?? null) === c}
      title={ABOUT[c ?? 'auto']}
      onclick={() => pick(c)}
    >
      {choiceLabel(c)}
    </button>
  {/each}
</div>
