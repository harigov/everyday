<script lang="ts" module>
  /**
   * The next time the clock reads `hhmm` ("15:30"), as an instant: today if
   * that is still to come, else tomorrow. `null` for anything that is not a
   * time of day.
   *
   * "Until 3" said at four in the afternoon means three tomorrow morning,
   * never a time that has already gone -- which would end what it was given
   * to the moment it was made.
   */
  function nextAt(hhmm: string, now = new Date()): string | null {
    const m = /^(\d{1,2}):(\d{2})$/.exec(hhmm.trim())
    if (!m) return null
    const hours = Number(m[1])
    const minutes = Number(m[2])
    if (hours > 23 || minutes > 59) return null
    const at = new Date(now)
    at.setHours(hours, minutes, 0, 0)
    if (at.getTime() <= now.getTime()) at.setDate(at.getDate() + 1)
    return at.toISOString()
  }
</script>

<script lang="ts">
  // A time of day that means the next time the clock reads it: when a
  // standing request ends, when somebody away is back. Bound as an instant,
  // so what is saved is a moment and not a wall-clock reading.

  import { toLocalTimeValue } from '../lib/format'

  let {
    value = $bindable(),
    label,
    disabled = false,
    onchange,
  }: {
    /** The instant, or `null` for no time. */
    value: string | null
    /** What the field is called aloud. */
    label: string
    disabled?: boolean
    /** A time picked, or cleared (`null`). */
    onchange?: (value: string | null) => void
  } = $props()

  const shown = $derived(value ? toLocalTimeValue(new Date(value)) : '')

  function picked(raw: string) {
    value = nextAt(raw)
    onchange?.(value)
  }
</script>

<input
  class="field time"
  type="time"
  aria-label={label}
  {disabled}
  value={shown}
  onchange={(e) => picked(e.currentTarget.value)}
/>

<style>
  .time {
    width: 140px;
  }
</style>
