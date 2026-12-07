<!--
  Where an episode is, drawn as its topics and ads, and the way to move
  through it: the player panel's scrubber, on the desktop and on a phone.

  The track is the episode's stretches side by side (`topics.segments`), each
  a short bar with a small gap before the next, the way a chaptered episode
  is drawn elsewhere, so where one topic ends can be seen before it is heard.
  What has been played is filled in the accent. An ad is hatched, whether
  played or not, so it is seen for what it is on any theme: in the light ones
  the warning colour is nearly the accent, and the hatching is what tells
  them apart. With no stretches it is one plain bar.

  A native range input carries the value, for the keyboard and for a screen
  reader, laid over the track and invisible. It takes no pointer: an iPhone
  moves a range only from its thumb, never from a tap on the track, and this
  thumb is too small to aim at with a finger. So a press anywhere on the bar
  (and a drag from it) is handled here, with the pointer captured, and the
  input only follows. A drag up or down is left to the page, so a sheet that
  scrolls can still be scrolled from here.

  While a hand is on it, the position shown is the hand's (`onscrub` says
  where, and `null` when it lets go), not the player's, which keeps moving
  under it as the sound plays and would fight it. Letting go is the seek
  (`onseek`). With no length known it is drawn, empty and disabled.
-->
<script lang="ts">
  import type { Snippet } from 'svelte'
  import { formatDuration } from '../lib/podcast'
  import type { Segment } from '../lib/topics.svelte'

  interface Props {
    /** Where the player is. */
    positionMs: number
    /** How long it is; 0 when not known. */
    durationMs: number
    /** The stretches to draw, in order (`topics.segments`). None: one plain bar. */
    segments: Segment[]
    disabled?: boolean
    /** Where to go: on letting go, or on a key. */
    onseek: (ms: number) => void
    /** Where the hand is while it scrubs, and `null` when it lets go. */
    onscrub?: (ms: number | null) => void
    /** Drawn between the time played and the time left: Skip ad, say. */
    children?: Snippet
  }
  let {
    positionMs,
    durationMs,
    segments,
    disabled = false,
    onseek,
    onscrub,
    children,
  }: Props = $props()

  /** The stretch of a bar the gap after it takes, in pixels. */
  const GAP = 2

  let track = $state<HTMLElement | null>(null)
  let input = $state<HTMLInputElement | null>(null)
  /** Where the hand is, while one is on it. */
  let drag = $state<number | null>(null)
  /** The pointer that is dragging, so a second finger is ignored. */
  let pointer: number | null = null
  /** A finger's press is not a scrub until it moves: it may be the start of a scroll. */
  let moved = $state(false)

  const off = $derived(disabled || durationMs <= 0)
  const shown = $derived(clamp(drag ?? positionMs))

  function clamp(ms: number): number {
    if (!Number.isFinite(ms) || durationMs <= 0) return 0
    return Math.min(Math.max(0, ms), durationMs)
  }

  interface Bar {
    key: string
    startMs: number
    endMs: number
    ad: boolean
    left: number
    width: number
    last: boolean
  }

  /**
   * The bars, by share of the length. A hole between two stretches (or before
   * the first) is drawn as a plain bar of its own rather than left as a gap
   * that would read as a break between topics.
   */
  const bars = $derived.by<Bar[]>(() => {
    const total = durationMs
    if (total <= 0) return [plain(0, 1, 1)]
    const spans: { startMs: number; endMs: number; ad: boolean; key: string }[] = []
    let at = 0
    for (const s of [...segments].sort((a, b) => a.startMs - b.startMs)) {
      const start = Math.max(at, Math.min(s.startMs, total))
      const end = Math.min(Math.max(s.endMs, start), total)
      if (end <= start) continue
      if (start > at) spans.push({ startMs: at, endMs: start, ad: false, key: `gap${at}` })
      spans.push({ startMs: start, endMs: end, ad: s.kind === 'ad', key: `${s.kind}${s.index}` })
      at = end
    }
    if (at < total) spans.push({ startMs: at, endMs: total, ad: false, key: `gap${at}` })
    return spans.map((s, i) => ({
      ...s,
      key: `${s.key}:${s.startMs}`,
      left: (s.startMs / total) * 100,
      width: ((s.endMs - s.startMs) / total) * 100,
      last: i === spans.length - 1,
    }))
  })

  function plain(startMs: number, endMs: number, total: number): Bar {
    return {
      key: 'all',
      startMs,
      endMs,
      ad: false,
      left: 0,
      width: ((endMs - startMs) / total) * 100,
      last: true,
    }
  }

  /** How much of `bar` is played, as a percentage of it. */
  function played(bar: Bar): number {
    if (off || bar.endMs <= bar.startMs) return 0
    return Math.min(100, Math.max(0, ((shown - bar.startMs) / (bar.endMs - bar.startMs)) * 100))
  }

  const share = $derived(off ? 0 : (shown / durationMs) * 100)

  /** The time left, rounded up: "-0:00" only once it is over. */
  const left = $derived(
    durationMs > 0 ? `-${formatDuration(Math.ceil((durationMs - shown) / 1000) * 1000)}` : '',
  )

  function setDrag(ms: number | null) {
    drag = ms
    onscrub?.(ms)
  }

  /** The time under `clientX`, along the track. */
  function at(clientX: number): number {
    if (!track) return shown
    const box = track.getBoundingClientRect()
    if (box.width <= 0) return shown
    const x = Math.min(Math.max(0, clientX - box.left), box.width)
    return Math.round((x / box.width) * durationMs)
  }

  function down(e: PointerEvent) {
    if (off || pointer !== null) return
    if (e.pointerType === 'mouse' && e.button !== 0) return
    pointer = e.pointerId
    moved = e.pointerType === 'mouse'
    ;(e.currentTarget as HTMLElement).setPointerCapture(e.pointerId)
    if (e.pointerType === 'mouse') {
      // No text selection starting under a drag, and the keys go on from here.
      e.preventDefault()
      input?.focus({ preventScroll: true })
      setDrag(at(e.clientX))
    }
  }

  function move(e: PointerEvent) {
    if (e.pointerId !== pointer) return
    moved = true
    setDrag(at(e.clientX))
  }

  function up(e: PointerEvent) {
    if (e.pointerId !== pointer) return
    pointer = null
    const ms = at(e.clientX)
    setDrag(null)
    onseek(ms)
  }

  /** The page took the gesture -- a scroll -- or it was lost: nothing moves. */
  function cancel(e: PointerEvent) {
    if (e.pointerId !== pointer) return
    pointer = null
    moved = false
    setDrag(null)
  }
</script>

<div class="scrubber" class:off class:dragging={drag !== null && moved}>
  <!-- The pointer is handled on the bar, not the input under it: see the top. -->
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div
    class="hit"
    onpointerdown={down}
    onpointermove={move}
    onpointerup={up}
    onpointercancel={cancel}
    onlostpointercapture={cancel}
  >
    <input
      bind:this={input}
      class="value"
      type="range"
      min="0"
      max={Math.max(durationMs, 0)}
      step="1000"
      value={shown}
      disabled={off}
      aria-label="Position"
      aria-valuetext={formatDuration(shown)}
      oninput={(e) => setDrag(Number(e.currentTarget.value))}
      onchange={(e) => {
        const ms = Number(e.currentTarget.value)
        setDrag(null)
        onseek(ms)
      }}
    />
    <div class="track" bind:this={track} aria-hidden="true">
      {#each bars as bar (bar.key)}
        <span
          class="bar"
          class:ad={bar.ad}
          style:left="{bar.left}%"
          style:width={bar.last
            ? `${bar.width}%`
            : `max(${bar.ad ? 3 : 1}px, calc(${bar.width}% - ${GAP}px))`}
        >
          <span class="fill" style:width="{played(bar)}%"></span>
        </span>
      {/each}
      {#if !off}<span class="thumb" style:left="{share}%"></span>{/if}
    </div>
  </div>
  <div class="times" class:slot={!!children}>
    <span class="elapsed">{formatDuration(shown)}</span>
    <span class="middle">{@render children?.()}</span>
    <span class="remaining">{left}</span>
  </div>
</div>

<style>
  .scrubber {
    --track: 4px;
    --thumb: 12px;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }

  /* The part a pointer can take: taller than the bar, which sits in its
     middle. A scroll up or down is the page's. */
  .hit {
    position: relative;
    display: flex;
    align-items: center;
    height: 24px;
    touch-action: pan-y;
    user-select: none;
    -webkit-user-select: none;
    cursor: pointer;
  }
  .off .hit {
    cursor: default;
  }

  /* Over the whole bar, invisible, and deaf to the pointer: the keyboard's
     and a screen reader's way in. */
  .value {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    margin: 0;
    opacity: 0;
    pointer-events: none;
    appearance: none;
    -webkit-appearance: none;
  }

  .track {
    position: relative;
    flex: 1;
    height: var(--track);
    transition: height var(--fast) var(--ease);
  }
  /* Thicker under a pointer, and thicker still in a hand. On the root, in
     this order, so a drag (which is also a hover) wins. */
  .scrubber:hover:not(.off) {
    --track: 6px;
  }
  .scrubber.dragging:not(.off) {
    --track: 8px;
  }
  .off .track {
    opacity: 0.5;
  }

  .bar {
    position: absolute;
    top: 0;
    bottom: 0;
    overflow: hidden;
    border-radius: var(--radius-pill);
    background: color-mix(in oklab, var(--fg) 14%, transparent);
  }
  .fill {
    display: block;
    height: 100%;
    background: var(--accent);
  }
  /* An ad: hatched, in the warning colour ahead and the accent behind. */
  .bar.ad {
    background: repeating-linear-gradient(
      -45deg,
      color-mix(in oklab, var(--warning) 80%, transparent) 0 2px,
      color-mix(in oklab, var(--warning) 28%, transparent) 2px 4px
    );
  }
  .bar.ad .fill {
    background: repeating-linear-gradient(
      -45deg,
      var(--accent) 0 2px,
      color-mix(in oklab, var(--accent) 45%, transparent) 2px 4px
    );
  }

  .thumb {
    position: absolute;
    top: 50%;
    width: var(--thumb);
    height: var(--thumb);
    border-radius: 50%;
    background: var(--accent);
    box-shadow:
      0 0 0 2px var(--float),
      var(--shadow-sm);
    translate: -50% -50%;
    pointer-events: none;
    transition: scale var(--fast) var(--ease);
  }
  .dragging .thumb {
    scale: 1.3;
  }
  /* The input has the keyboard, and is invisible: the ring goes on the thumb. */
  .value:focus-visible ~ .track .thumb {
    box-shadow:
      0 0 0 2px var(--float),
      0 0 0 4px var(--accent);
  }

  .times {
    display: grid;
    grid-template-columns: minmax(0, 1fr) auto minmax(0, 1fr);
    align-items: center;
    gap: var(--sp-2);
    font-size: var(--text-xs);
    color: var(--fg-subtle);
    font-variant-numeric: tabular-nums;
  }
  /* Room kept for what goes between, so it comes and goes without moving
     the controls below. */
  .times.slot {
    min-height: 30px;
  }
  .elapsed {
    justify-self: start;
  }
  .middle {
    display: flex;
    justify-content: center;
    min-width: 0;
  }
  .remaining {
    justify-self: end;
  }

  /* ── On a phone ──────────────────────────────────────────────────────── */

  /* A finger's height to land on, a thicker bar and a larger thumb. A tap
     leaves a phone "hovering" where it was: that is no reason to thicken. */
  :global([data-phone]) .scrubber,
  :global([data-phone]) .scrubber:hover:not(.off) {
    --track: 5px;
    --thumb: 16px;
    gap: var(--sp-1);
  }
  :global([data-phone]) .scrubber.dragging:not(.off) {
    --track: 10px;
  }
  :global([data-phone]) .hit {
    height: 36px;
  }
  :global([data-phone]) .times {
    font-size: var(--text-sm);
  }
  :global([data-phone]) .times.slot {
    min-height: 36px;
  }
</style>
