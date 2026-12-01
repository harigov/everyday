<script lang="ts">
  // A few counts at the right end of the top bar, beside the window's own
  // buttons: the next event, what is due, what is unread. The strip has the
  // room -- the field is capped at 600 px and the window is often wider --
  // and these are the things somebody opens three apps to find out.
  //
  // Which show is the person's: up to four, picked from a menu on a
  // right-click here or on the empty stretch of the column around it (the
  // top bar raises it for both; see `glance.chooserItems`).
  // Clicking one opens the app it counts, on the list it counts.
  //
  // It never makes the bar wider. The slot is a size container, which gives
  // it no width of its own for the grid to reserve; it takes what the column
  // has left, drops the small captions when that is not enough for them, and
  // then the last-chosen counts, one by one, until the rest fit.

  import { app } from '../lib/state.svelte'
  import { calendar } from '../lib/calendar.svelte'
  import { formatGlance, glanceKind, type GlanceReading } from '../lib/glance'
  import { glance } from '../lib/glance.svelte'
  import { mail } from '../lib/mail.svelte'
  import { unifiedMailboxId } from '../lib/mail'
  import { phone } from '../lib/phone.svelte'
  import { todo } from '../lib/todo.svelte'
  import type { GlanceStat } from '../lib/types'
  import Icon from './Icon.svelte'

  glance.start()

  /**
   * Roughly how wide a pill is, from its text: padding, the icon and a gap,
   * then the figure, then the caption (cut at 14 characters, as the style
   * cuts it). An estimate rather than a measurement, so that deciding what
   * fits never needs the pills drawn first; generous by a few pixels.
   */
  const PILL_PX = 16 + 14 + 6 + 4
  const FIGURE_CHAR_PX = 7.5
  const CAPTION_CHAR_PX = 6.6
  function width(reading: GlanceReading, caption: boolean): number {
    const figure = PILL_PX + reading.value.length * FIGURE_CHAR_PX
    if (!caption || !reading.caption) return figure
    return figure + 5 + Math.min(reading.caption.length, 14) * CAPTION_CHAR_PX
  }

  let room = $state(0)

  const readings = $derived.by(() => {
    const data = glance.data
    if (!data) return []
    const list: { stat: GlanceStat; reading: GlanceReading }[] = []
    for (const stat of glance.chosen) {
      const reading = formatGlance(stat, data, glance.now)
      if (reading) list.push({ stat, reading })
    }
    return list
  })

  /**
   * Captions on every pill when they all fit; otherwise figures alone, and
   * as many of those as fit, in the order the person chose them -- the first
   * they picked is the one they would keep.
   */
  const fit = $derived.by(() => {
    const full = readings.reduce((n, r) => n + width(r.reading, true), 0)
    if (room >= full) return { captions: true, shown: readings }
    let used = 0
    let count = 0
    for (const r of readings) {
      used += width(r.reading, false)
      if (used > room) break
      count += 1
    }
    return { captions: false, shown: readings.slice(0, count) }
  })

  const HINT = 'Right-click to choose what shows here'

  /** Open the app a count is about, on the list it counts. */
  async function go(stat: GlanceStat) {
    if (!(await app.goTo(glanceKind(stat).app))) return
    switch (stat) {
      case 'tasksToday':
      case 'overdue':
        await todo.setScope({ kind: 'today' })
        return
      case 'inboxTasks':
        await todo.setScope({ kind: 'inbox' })
        return
      case 'goalProgress':
        await todo.setScope({ kind: 'goals' })
        return
      case 'timeSensitive': {
        // The soonest one, open beside the list of everything it sits in.
        await todo.setScope({ kind: 'all' })
        const next = glance.data?.timeSensitive?.next
        if (next) await todo.open(next.id)
        return
      }
      case 'nextEvent': {
        const ev = glance.data?.nextEvent
        if (!ev) return
        calendar.goto(ev.day)
        calendar.selection = { kind: 'event', id: ev.id }
        return
      }
      case 'unreadMail':
      case 'needsYou': {
        await mail.start()
        const inbox =
          mail.unifiedMailboxes.find((m) => m.id === unifiedMailboxId('inbox')) ??
          mail.mailboxes.find((m) => m.role === 'inbox')
        if (inbox) await mail.selectMailbox(inbox.id)
        return
      }
      case 'karmaToday':
      case 'karmaWeek':
        return
    }
  }
</script>

{#if !phone.on}
  <div
    class="slot"
    data-glance
    data-tauri-drag-region
    bind:clientWidth={room}
    role="group"
    aria-label="At a glance"
  >
    {#if fit.shown.length > 0}
      <div class="pills" data-tauri-drag-region>
        {#each fit.shown as { stat, reading } (stat)}
          {@const kind = glanceKind(stat)}
          <button
            class="pill"
            class:warn={reading.tone === 'warn'}
            class:danger={reading.tone === 'danger'}
            class:good={reading.tone === 'good'}
            class:zero={reading.value === '0' && reading.tone === null}
            onclick={() => void go(stat)}
            title="{reading.title}. {HINT}"
            aria-label="{reading.title}. {HINT}"
          >
            <Icon name={kind.icon} size={14} weight={1.7} />
            <span class="value">{reading.value}</span>
            {#if fit.captions}<span class="caption">{reading.caption}</span>{/if}
          </button>
        {/each}
      </div>
    {/if}
  </div>
{/if}

<style>
  /* A size container reserves no width in the grid's reckoning, so however
     many counts are chosen the column's minimum stays what it was; the slot
     then takes whatever the column has beyond it. */
  .slot {
    flex: 1;
    min-width: 0;
    height: 100%;
    container-type: inline-size;
    display: flex;
    align-items: center;
    justify-content: flex-end;
    overflow: hidden;
  }
  .pills {
    display: flex;
    align-items: center;
    gap: var(--sp-1);
    min-width: 0;
  }

  .pill {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    height: 26px;
    padding: 0 var(--sp-2);
    border-radius: var(--radius-sm);
    color: var(--fg-muted);
    font-size: var(--text-xs);
    white-space: nowrap;
    min-width: 0;
    transition:
      background var(--fast) var(--ease),
      color var(--fast) var(--ease);
  }
  .pill:hover {
    background: var(--bg-hover);
    color: var(--fg);
  }
  .value {
    font-variant-numeric: tabular-nums;
    font-weight: 600;
    color: var(--fg);
  }
  .caption {
    overflow: hidden;
    text-overflow: ellipsis;
    max-width: 14ch;
    color: var(--fg-subtle);
  }

  .zero .value {
    color: var(--fg-subtle);
    font-weight: 500;
  }
  .warn {
    color: var(--warning);
  }
  .warn .value {
    color: var(--warning);
  }
  .danger {
    color: var(--danger);
  }
  .danger .value {
    color: var(--danger);
  }
  .good {
    color: var(--success);
  }
  .good .value {
    color: var(--success);
  }

  :global([data-phone]) .slot {
    display: none;
  }
</style>
