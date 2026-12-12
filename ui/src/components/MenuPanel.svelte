<script lang="ts">
  // One panel of a context menu, and -- by importing itself -- any submenu
  // hanging off it.
  //
  // The panel measures itself and then places itself, rather than being told
  // where to go: what it does near the edge of the window depends on how big
  // it is, and only it knows that. `placeMenu` decides the rest.

  import { dismissable } from '../lib/dismiss'
  import { placeMenu, placeSubmenu, type MenuAction, type MenuItem } from '../lib/menu'
  import { phone } from '../lib/phone.svelte'
  import Icon from './Icon.svelte'
  import Self from './MenuPanel.svelte'

  let {
    items,
    at = null,
    anchor = null,
    autofocus = false,
    onclose,
    onexit,
    ondismiss,
  }: {
    items: MenuItem[]
    /** Root panel: where the menu was raised, in client coordinates. */
    at?: { x: number; y: number } | null
    /** Submenu: the panel it opens out of, and the top of its own row. */
    anchor?: { left: number; right: number; top: number } | null
    /** Take focus on open. Set when the keyboard opened this panel. */
    autofocus?: boolean
    /** Close this panel only. On the root, that is the whole menu. */
    onclose: () => void
    /** Close every panel: an item was chosen, or the menu was dismissed. */
    onexit: () => void
    /**
     * A press landed outside the menu. Root panel only.
     *
     * Distinct from `onexit` because focus is handled differently: nothing
     * was chosen and the pointer has gone somewhere else, so pulling the
     * caret back to the row the menu was raised on would take it off
     * whatever was just pressed. See `lib/dismiss.ts` for why this is not a
     * scrim.
     */
    ondismiss?: () => void
  } = $props()

  let panel = $state<HTMLElement | null>(null)
  let rows = $state<(HTMLButtonElement | null)[]>([])
  let pos = $state<{ x: number; y: number } | null>(null)

  /** The item whose submenu is open, and whether a key opened it. */
  let openIndex = $state<number | null>(null)
  let openByKey = $state(false)
  let subAnchor = $state<{ left: number; right: number; top: number } | null>(null)

  /**
   * On a phone, the part of the window clear of the status bar, the gesture
   * bar and a notch: a menu raised at the edge is placed inside it, not under
   * what the system draws over the page. `--safe-*` is `max(env(), --edge-*)`,
   * which only resolves to pixels when a box is padded by it.
   */
  function clearOfEdges() {
    const probe = document.createElement('div')
    probe.style.cssText =
      'position:fixed;visibility:hidden;padding:var(--safe-top) var(--safe-right) var(--safe-bottom) var(--safe-left)'
    document.body.append(probe)
    const css = getComputedStyle(probe)
    const edges = {
      top: parseFloat(css.paddingTop) || 0,
      right: parseFloat(css.paddingRight) || 0,
      bottom: parseFloat(css.paddingBottom) || 0,
      left: parseFloat(css.paddingLeft) || 0,
    }
    probe.remove()
    return edges
  }

  // Measured, then placed, then given the keyboard -- in that order and in
  // one pass. Until it is placed it is drawn at the origin and left
  // transparent, so nothing is seen jumping into position.
  //
  // The origin, and not where it was asked for, because the measurement has
  // to be of the width the panel will *have*. `.menu` is `position: fixed`
  // with `left` set and `width: auto`, so its used width is shrink-to-fit
  // against the space to its right -- measure it at a pointer 200px from the
  // right edge and it reports 200, `placeMenu` flips it left on that figure,
  // and it then re-lays out at its full width and lands under the pointer.
  // Which is the exact failure `fit()` exists to prevent. At `left: 0` the
  // whole viewport is available, so what is measured is the natural width.
  $effect(() => {
    if (!panel) return
    const box = panel.getBoundingClientRect()
    const size = { width: box.width, height: box.height }
    const edges = phone.on ? clearOfEdges() : { top: 0, right: 0, bottom: 0, left: 0 }
    const viewport = {
      width: window.innerWidth - edges.left - edges.right,
      height: window.innerHeight - edges.top - edges.bottom,
    }
    const placed = anchor
      ? placeSubmenu(
          {
            ...anchor,
            left: anchor.left - edges.left,
            right: anchor.right - edges.left,
            top: anchor.top - edges.top,
          },
          size,
          viewport,
        )
      : at
        ? placeMenu({ x: at.x - edges.left, y: at.y - edges.top }, size, viewport)
        : null
    pos = placed && { x: placed.x + edges.left, y: placed.y + edges.top }
    // A panel opened by the keyboard puts the caret on its first item. The
    // root panel opened by the mouse takes focus itself, so Escape and the
    // arrow keys work without a row being highlighted under a pointer that
    // is about to choose a different one anyway. A submenu the pointer
    // merely hovered open takes nothing: the caret belongs to the row it
    // opened out of until a key says otherwise.
    if (autofocus) focusAt(0, 1)
    else if (!anchor) panel.focus({ preventScroll: true })
  })

  function isAction(item: MenuItem): item is MenuAction {
    return item.kind !== 'separator' && item.kind !== 'heading'
  }

  function focusable(i: number): boolean {
    const item = items[i]
    return !!item && isAction(item) && !item.disabled
  }

  /** Focus the first focusable row from `from`, stepping by `step`. */
  function focusAt(from: number, step: 1 | -1) {
    for (let i = from; i >= 0 && i < items.length; i += step) {
      if (focusable(i)) return void rows[i]?.focus()
    }
  }

  function focusedIndex(): number {
    return rows.findIndex((row) => !!row && row === document.activeElement)
  }

  /** Move the caret, wrapping at both ends the way a menu is expected to. */
  function move(step: 1 | -1) {
    const at = focusedIndex()
    const from = at < 0 ? (step === 1 ? 0 : items.length - 1) : at + step
    if (from < 0 || from >= items.length) return focusAt(step === 1 ? 0 : items.length - 1, step)
    const before = document.activeElement
    focusAt(from, step)
    // Nothing left in that direction: wrap rather than stopping dead.
    if (document.activeElement === before) focusAt(step === 1 ? 0 : items.length - 1, step)
  }

  function openSub(i: number, byKey: boolean) {
    const row = rows[i]
    if (!panel || !row) return
    const box = panel.getBoundingClientRect()
    subAnchor = { left: box.left, right: box.right, top: row.getBoundingClientRect().top }
    openByKey = byKey
    openIndex = i
  }

  function closeSub() {
    const i = openIndex
    openIndex = null
    if (i !== null) rows[i]?.focus()
  }

  /**
   * Activate a row. `byKey` is whether a key did it rather than the pointer.
   *
   * It decides where the caret goes when the row opens a submenu: a key has
   * to hand the keyboard on, because otherwise the next ArrowDown walks the
   * *parent* menu while the submenu sits open beside it and the two disagree
   * about what is selected. A click leaves the caret where it is, because
   * the pointer is about to say where it is going anyway.
   */
  function choose(item: MenuItem, i: number, byKey = false) {
    if (!isAction(item) || item.disabled) return
    if (item.items) return openSub(i, byKey)
    // Closed before it runs: an action that opens a dialog must not open it
    // underneath the menu that asked for it.
    onexit()
    void item.run?.()
  }

  /** A pointer coming over a row. Not a finger, which "enters" a row as it
   *  comes down on it: the submenu would open over the row -- a phone has no
   *  room beside it -- and the tap would land on whatever of it was there. */
  function hover(item: MenuItem, i: number) {
    if (!isAction(item)) return
    // Moving the pointer off a row whose submenu is open destroys that
    // panel, and the focus inside it with it -- which drops the keyboard on
    // the floor and leaves a menu only the mouse can finish. The row under
    // the pointer takes the keyboard instead.
    const leaving = openIndex !== null && openIndex !== i
    if (item.items) openSub(i, false)
    else if (openIndex !== null) openIndex = null
    if (leaving) (focusable(i) ? rows[i] : panel)?.focus()
  }

  function onKeydown(e: KeyboardEvent) {
    const i = focusedIndex()
    const item = i >= 0 ? items[i] : null
    switch (e.key) {
      case 'ArrowDown':
        move(1)
        break
      case 'ArrowUp':
        move(-1)
        break
      case 'Home':
        focusAt(0, 1)
        break
      case 'End':
        focusAt(items.length - 1, -1)
        break
      case 'ArrowRight':
        if (item && isAction(item) && item.items) openSub(i, true)
        break
      case 'ArrowLeft':
        // Only a submenu goes back. On the root the key does nothing --
        // which is not the same as letting it through to page the week
        // behind the menu.
        if (anchor) onclose()
        break
      case 'Escape':
        onclose()
        break
      case 'Enter':
      case ' ':
        // Explicitly, because everything here is prevented below -- and a
        // prevented keydown is exactly what stops a focused button being
        // activated by the platform.
        if (item) choose(item, i, true)
        break
      case 'Tab':
        onexit()
        break
      default:
        // Everything else is swallowed rather than ignored. An open menu has
        // the keyboard, and the window is listening: `d`, `w` and `m` change
        // the calendar's view underneath it, and Delete removes the very
        // block the menu was raised on -- which the menu had just selected.
        break
    }
    e.preventDefault()
    // Submenus are nested in the panel that owns them, so an unstopped key
    // would be handled again by every panel above this one -- and by the
    // window behind them all.
    e.stopPropagation()
  }
</script>

<div
  bind:this={panel}
  class="menu frost"
  class:placed={!!pos}
  role="menu"
  tabindex="-1"
  style="left: {pos?.x ?? 0}px; top: {pos?.y ?? 0}px"
  onkeydown={onKeydown}
  use:dismissable={{
    onaway: () => ondismiss?.(),
    enabled: !!ondismiss,
    // The panel, and whatever opened it. A menu raised by a *click* -- rather
    // than by a right-click, which is every other one here -- is a toggle, and
    // a toggle whose button dismisses the menu on the way down reopens it on
    // the way up: the press closes it, the click that follows opens it again,
    // and it looks like a button that does not close its own menu. Marked
    // buttons are excluded here so the button can answer the click itself.
    within: '[role="menu"], [data-menu-trigger]',
  }}
>
  <!-- The rows scroll here rather than the panel itself: the panel is
       frosted (`.frost`), and its blurring layer would scroll away with the
       first screenful. -->
  <div class="items">
    {#each items as item, i (i)}
      {#if item.kind === 'separator'}
        <div class="rule" role="separator"></div>
      {:else if item.kind === 'heading'}
        <div class="head"><span class="eyebrow">{item.label}</span></div>
      {:else}
        <button
          bind:this={rows[i]}
          class="item"
          class:danger={item.danger}
          class:open={openIndex === i}
          role={item.checked === undefined ? 'menuitem' : 'menuitemcheckbox'}
          aria-checked={item.checked}
          tabindex="-1"
          disabled={item.disabled}
          aria-haspopup={item.items ? 'menu' : undefined}
          aria-expanded={item.items ? openIndex === i : undefined}
          onpointerenter={(e) => e.pointerType !== 'touch' && hover(item, i)}
          onclick={() => choose(item, i)}
        >
          <span class="mark" aria-hidden="true">
            {#if item.dot}
              <span class="dot" style="--c: {item.dot}"></span>
            {:else if item.checked}
              <Icon name="tick" size={13} weight={2.2} />
            {:else if item.icon}
              <Icon name={item.icon} size={14} />
            {/if}
          </span>
          <span class="label">{item.label}</span>
          {#if item.hint}<span class="hint">{item.hint}</span>{/if}
          <!-- A swatch keeps the gutter, so the colour in force is ticked on
             the other side rather than having its colour hidden by the tick
             that says it is the one. -->
          {#if item.checked && item.dot}
            <span class="on" aria-hidden="true"><Icon name="tick" size={13} weight={2.2} /></span>
          {/if}
          {#if item.items}<span class="chev"><Icon name="chevron" size={13} /></span>{/if}
        </button>

        {#if item.items && openIndex === i}
          <Self
            items={item.items}
            anchor={subAnchor}
            autofocus={openByKey}
            onclose={closeSub}
            {onexit}
          />
        {/if}
      {/if}
    {/each}
  </div>
</div>

<style>
  .menu {
    position: fixed;
    z-index: 71;
    min-width: 180px;
    max-width: 320px;
    max-height: calc(100vh - 12px);
    display: flex;
    flex-direction: column;
    overflow: hidden;
    border: 1px solid var(--border);
    border-radius: var(--radius-lg);
    box-shadow: var(--shadow-lg);
    /* Measured before it is placed; see the effect above. Transparent rather
       than hidden for that one frame: `visibility: hidden` cannot hold focus,
       and the menu takes focus the moment it opens. */
    opacity: 0;
    pointer-events: none;
  }
  .menu.placed {
    opacity: 1;
    pointer-events: auto;
  }
  .menu:focus {
    outline: none;
  }

  .items {
    min-height: 0;
    overflow-y: auto;
    padding: var(--sp-1);
  }

  .item {
    display: flex;
    align-items: center;
    gap: var(--sp-2);
    width: 100%;
    height: 30px;
    padding: 0 var(--sp-2);
    border-radius: var(--radius-sm);
    font-size: var(--text-base);
    color: var(--fg-muted);
    text-align: left;
  }
  .item:hover,
  .item:focus-visible,
  .item.open {
    background: var(--bg-hover);
    color: var(--fg);
    outline: none;
  }
  .item:disabled {
    color: var(--fg-faint);
    cursor: default;
  }
  .item:disabled:hover {
    background: none;
    color: var(--fg-faint);
  }
  .item.danger {
    color: var(--danger);
  }
  .item.danger:hover,
  .item.danger:focus-visible {
    background: color-mix(in oklab, var(--danger) 12%, transparent);
    color: var(--danger);
  }

  /* One gutter for the tick, the swatch and the icon, so labels line up
     whether or not the row has any of them. */
  .mark {
    display: flex;
    align-items: center;
    justify-content: center;
    width: 15px;
    flex: none;
    color: var(--fg-faint);
  }
  .item:hover .mark,
  .item:focus-visible .mark {
    color: inherit;
  }
  .dot {
    width: 10px;
    height: 10px;
    border-radius: 50%;
    background: var(--c);
  }

  .label {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .hint {
    flex: none;
    font-size: var(--text-xs);
    color: var(--fg-faint);
    font-variant-numeric: tabular-nums;
  }

  .chev,
  .on {
    display: flex;
    flex: none;
    color: var(--fg-faint);
  }

  .rule {
    height: 1px;
    margin: var(--sp-1) var(--sp-2);
    background: var(--border);
  }

  .head {
    padding: var(--sp-2) var(--sp-2) var(--sp-1);
  }

  /* A phone: a finger's height a row, never wider or taller than the part of
     the screen clear of the bars. */
  :global([data-phone]) .menu {
    max-width: min(320px, calc(100vw - var(--safe-left) - var(--safe-right) - 12px));
    max-height: calc(100dvh - var(--safe-top) - var(--safe-bottom) - 12px);
  }
  :global([data-phone]) .item {
    height: 44px;
    padding: 0 var(--sp-3);
    gap: var(--sp-3);
  }
  :global([data-phone]) .mark {
    width: 18px;
  }
</style>
