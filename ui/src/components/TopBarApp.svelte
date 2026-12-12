<script lang="ts">
  // The open app's part of a phone's top bar: where this is, and what can be
  // done here. It draws what the app said (`inTopBar` in
  // `topbar.svelte.ts`) and decides nothing but what fits (`fit`).

  import { tick } from 'svelte'
  import { menu } from '../lib/menu.svelte'
  import { tidyMenu, type MenuItem } from '../lib/menu'
  import { focusSearch } from '../lib/shortcuts.svelte'
  import {
    BUTTON,
    actionWidth,
    fit,
    moreMenu,
    type TopBarAction,
    type TopBarSpec,
  } from '../lib/topbar'
  import Icon from './Icon.svelte'

  let {
    spec,
    compact = false,
  }: {
    spec: TopBarSpec
    /** The search field is out and has the bar: only the ⋯, with everything
     *  in it. */
    compact?: boolean
  } = $props()

  /** The room there is, whatever is playing and whether or not there is a
   *  search button: this box takes what they leave. Guessed until measured. */
  let width = $state(Math.max(0, (typeof window === 'undefined' ? 360 : window.innerWidth) - 88))

  /** Not while the search field has the bar: then it is the one button wide,
   *  and the buttons would come back a moment after the field had gone. */
  function measured(wide: number | null | undefined) {
    if (!compact && wide) width = wide
  }

  const fitted = $derived(fit(spec, compact ? 0 : width))

  /** On a page with no name of its own the way back says where it goes, if
   *  that can be read whole. */
  const backLabel = $derived.by(() => {
    if (!spec.back || spec.title) return null
    const used = fitted.shown.reduce((sum, a) => sum + actionWidth(a), 0)
    const free = width - used - (fitted.more ? 2 : 1) * BUTTON
    return free >= spec.back.label.length * 9 + 8 ? spec.back.label : null
  })

  // ── Menus ─────────────────────────────────────────────────────────────
  //
  // Each is hung from the button that raised it, and put away by a second
  // press on that button (`data-menu-trigger` leaves the press to it).

  const owners = new Map<string, symbol>()
  function owner(id: string): symbol {
    let mine = owners.get(id)
    if (!mine) owners.set(id, (mine = Symbol(id)))
    return mine
  }

  async function under(e: MouseEvent, id: string, items: () => MenuItem[]) {
    const mine = owner(id)
    if (menu.owner === mine) return menu.close()
    const button = e.currentTarget as HTMLElement
    // Another button's menu is up: gone before this one is drawn, which is
    // measured and placed as it appears.
    if (menu.at) {
      menu.close(false)
      await tick()
    }
    const box = button.getBoundingClientRect()
    // From its right edge for a button in the right half, so the menu hangs
    // from the button rather than from the side of the screen.
    const right = box.left + box.width / 2 > window.innerWidth / 2
    menu.showAt(right ? box.right : box.left, box.bottom + 4, tidyMenu(items()), mine)
  }

  function press(e: MouseEvent, action: TopBarAction) {
    if (action.menu) void under(e, action.id, action.menu)
    else void action.run?.(e)
  }

  /** What the search button does, for a screen that has its room. */
  const command: MenuItem = {
    label: 'Find a command…',
    icon: 'search',
    // In the press itself, or a phone does not raise its keyboard.
    run: focusSearch,
  }
</script>

{#snippet words()}
  {#if typeof spec.mark === 'string'}
    <span class="mark" aria-hidden="true">{spec.mark}</span>
  {:else if spec.mark}
    <span class="mark">{@render spec.mark()}</span>
  {/if}
  <span class="names">
    <span class="line">
      <span class="title">{spec.title}</span>
      {#if spec.views}<span class="down" aria-hidden="true"><Icon name="chevron" size={13} /></span
        >{/if}
    </span>
    {#if spec.detail}<span class="detail">{spec.detail}</span>{/if}
  </span>
{/snippet}

<!-- The stretches with nothing to press in them drag the window, where there
     is one to drag: a desktop's, made as narrow as a phone. -->
<div class="app" class:compact data-tauri-drag-region bind:clientWidth={null, measured}>
  {#if spec.back}
    <button
      class="back"
      disabled={spec.back.disabled}
      aria-label={spec.back.label ? `Back to ${spec.back.label}` : 'Back'}
      onclick={() => void spec.back?.run()}
    >
      <span class="chevron"><Icon name="chevron" size={20} weight={2} /></span>
      {#if backLabel}<span class="backlabel">{backLabel}</span>{/if}
    </button>
  {/if}

  {#if spec.title && !compact}
    <h1 class="where" data-tauri-drag-region>
      {#if spec.views}
        <button
          class="names-button"
          data-menu-trigger
          aria-haspopup="menu"
          aria-expanded={menu.owner === owner('views')}
          onclick={(e) => void under(e, 'views', () => spec.views?.() ?? [])}
        >
          {@render words()}
        </button>
      {:else}
        {@render words()}
      {/if}
    </h1>
  {:else if !compact}
    <span class="where" data-tauri-drag-region></span>
  {/if}

  {#if spec.step && !compact}
    <div class="step" role="group">
      <button
        aria-label={spec.step.prev.label}
        disabled={spec.step.prev.disabled}
        onclick={() => void spec.step?.prev.run()}
      >
        <span class="chevron"><Icon name="chevron" size={18} weight={1.8} /></span>
      </button>
      <button
        aria-label={spec.step.next.label}
        disabled={spec.step.next.disabled}
        onclick={() => void spec.step?.next.run()}
      >
        <Icon name="chevron" size={18} weight={1.8} />
      </button>
    </div>
  {/if}

  {#each fitted.shown as action (action.id)}
    <button
      class="act"
      class:on={action.on}
      class:word={!action.icon}
      class:primary={action.primary}
      data-action={action.id}
      data-menu-trigger={action.menu ? '' : undefined}
      aria-label={action.icon ? action.label : undefined}
      aria-pressed={action.menu ? undefined : action.on}
      aria-haspopup={action.menu ? 'menu' : undefined}
      aria-expanded={action.menu ? menu.owner === owner(action.id) : undefined}
      disabled={action.disabled}
      onclick={(e) => press(e, action)}
    >
      {#if action.icon}
        <span class="glyph" class:busy={action.busy}><Icon name={action.icon} size={19} /></span>
      {:else}
        {action.label}
      {/if}
      {#if action.count}<span class="count">{action.count > 99 ? '99+' : action.count}</span>{/if}
    </button>
  {/each}
  {#if fitted.more}
    <button
      class="act more"
      data-action="more"
      data-menu-trigger
      aria-label="More actions"
      aria-haspopup="menu"
      aria-expanded={menu.owner === owner('more')}
      onclick={(e) => void under(e, 'more', () => moreMenu(spec, fitted.rest, command))}
    >
      <Icon name="more" size={19} />
    </button>
  {/if}
</div>

<style>
  .app {
    display: flex;
    flex: 1;
    align-items: center;
    min-width: 0;
    height: 100%;
  }
  /* Beside the search field: the way back before it, the ⋯ after it. */
  .app.compact {
    display: contents;
  }
  .app.compact .more {
    order: 1;
  }

  .where {
    display: flex;
    flex: 1;
    align-items: center;
    gap: var(--sp-2);
    min-width: 0;
    margin: 0;
    padding: 0 var(--sp-1);
    font-size: inherit;
    font-weight: inherit;
  }
  .names-button {
    display: flex;
    align-items: center;
    gap: var(--sp-2);
    min-width: 0;
    height: 44px;
    margin-left: calc(-1 * var(--sp-1));
    padding: 0 var(--sp-1);
    border-radius: var(--radius);
    text-align: left;
  }
  .mark {
    display: grid;
    flex: none;
    place-items: center;
    font-size: var(--text-md);
    line-height: 1;
  }
  .names {
    display: flex;
    flex-direction: column;
    gap: 1px;
    min-width: 0;
  }
  .line {
    display: flex;
    align-items: center;
    gap: 4px;
    min-width: 0;
  }
  .title,
  .detail {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .title {
    color: var(--fg);
    font-size: 17px;
    font-weight: 680;
    letter-spacing: -0.015em;
    line-height: 1.2;
  }
  .detail {
    color: var(--fg-subtle);
    font-size: var(--text-xs);
    font-variant-numeric: tabular-nums;
    line-height: 1.25;
  }
  .down {
    display: grid;
    flex: none;
    color: var(--fg-subtle);
    rotate: 90deg;
  }

  .back {
    display: inline-flex;
    flex: none;
    align-items: center;
    gap: 2px;
    min-width: 40px;
    height: 44px;
    padding: 0 var(--sp-1);
    border-radius: var(--radius);
    color: var(--accent);
    font-weight: 600;
  }
  .backlabel {
    white-space: nowrap;
  }
  .chevron {
    display: grid;
    rotate: 180deg;
  }

  .step {
    display: flex;
    flex: none;
  }
  .step button,
  .act {
    position: relative;
    display: grid;
    flex: none;
    place-items: center;
    width: 40px;
    height: 40px;
    border-radius: 50%;
    color: var(--fg-muted);
  }
  .step button {
    width: 34px;
  }
  .back:disabled,
  .act:disabled,
  .step button:disabled {
    opacity: 0.4;
  }
  .act.on {
    color: var(--accent);
  }
  .act.on:not(.primary)::before {
    position: absolute;
    inset: 3px;
    border-radius: 50%;
    background: color-mix(in oklab, var(--accent) 14%, transparent);
    content: '';
  }
  .glyph {
    position: relative;
  }
  /* What somebody comes here to do: the one filled button in the bar. */
  .act.primary:not(.word) {
    color: var(--fg-on-accent);
  }
  .act.primary:not(.word)::before {
    position: absolute;
    inset: 3px;
    border-radius: 50%;
    background: var(--accent);
    content: '';
  }
  .act.word {
    width: auto;
    height: 34px;
    margin: 0 var(--sp-1);
    padding: 0 var(--sp-3);
    border-radius: var(--radius-pill);
    color: var(--accent);
    font-size: var(--text-base);
    font-weight: 600;
  }
  .act.word.primary {
    background: var(--accent);
    color: var(--fg-on-accent);
  }
  .back:active,
  .names-button:active,
  .step button:active,
  .act:not(.primary):active {
    background: var(--bg-hover);
  }
  .act.primary:active {
    opacity: 0.75;
  }
  .glyph {
    display: grid;
  }
  .glyph.busy {
    animation: ky-spin 0.9s linear infinite;
  }
  .count {
    position: absolute;
    top: 3px;
    right: 1px;
    min-width: 15px;
    padding: 0 4px;
    border-radius: var(--radius-pill);
    background: var(--accent);
    color: var(--fg-on-accent);
    font-size: 10px;
    font-weight: 650;
    font-variant-numeric: tabular-nums;
    line-height: 15px;
    text-align: center;
  }
</style>
