<script lang="ts">
  import { appLock, methodName } from '../lib/applock.svelte'
  import { back } from '../lib/phone.svelte'
  import Logo from './Logo.svelte'

  // The phone's app lock over everything. `main.ts` mounts this into an
  // element of its own on <body>, before the app, so it is above toasts,
  // dialogs and anything else that is appended to the body.
  //
  // Covered is the logo alone: that is what the app switcher and a quick look
  // away show, and nothing about it asks anything. Locked adds the way in.

  let root = $state<HTMLElement>()
  let button = $state<HTMLButtonElement>()

  const locked = $derived(appLock.locked)
  /** What the button says: the system's own name for what it asks with where
   *  it has one, and plain "Unlock" where it would only say "your passcode". */
  const label = $derived.by(() => {
    const method = appLock.view?.method
    return method && method !== 'biometrics' && method !== 'passcode'
      ? `Unlock with ${methodName(method)}`
      : 'Unlock'
  })
  /** The shell cannot be reached, or a lock could not be taken: the cover
   *  stays up and the person is offered another try. */
  const stuck = $derived(appLock.stuck)
  /** Something on the cover waits for the person, and nothing under it may be
   *  reached. Not so for a quick cover, which must leave focus and the
   *  editor's selection where they were: people switch apps to copy
   *  something, and come back to where they were typing. */
  const shut = $derived(locked || stuck)

  // The button is where the person's attention goes as it appears.
  $effect(() => {
    if (shut && !appLock.asking) button?.focus()
  })

  // Nothing under it can be reached by a screen reader or the keyboard.
  // Every other child of <body> is made inert, and only those that were not
  // already, so that is exactly what is put back. What is added to <body>
  // meanwhile (a toast) is made inert as it arrives.
  $effect(() => {
    if (!shut || !root) return
    const host = root.parentElement
    const body = document.body
    if (!host) return
    const ours = new Set<Element>()
    const seal = (el: Element) => {
      if (el === host || el.hasAttribute('inert')) return
      el.setAttribute('inert', '')
      ours.add(el)
    }
    for (const el of body.children) seal(el)
    const watch = new MutationObserver((records) => {
      for (const r of records) for (const n of r.addedNodes) if (n instanceof Element) seal(n)
    })
    watch.observe(body, { childList: true })
    return () => {
      watch.disconnect()
      for (const el of ours) el.removeAttribute('inert')
    }
  })

  // Nor may going back close it.
  $effect(() => {
    if (!shut) return
    back.hold(true)
    return () => back.hold(false)
  })
</script>

<div
  class="cover"
  bind:this={root}
  role={shut ? 'dialog' : undefined}
  aria-modal={shut ? 'true' : undefined}
  aria-label={shut ? 'Jatayu is locked' : undefined}
  hidden={!appLock.covered}
>
  <div class="mark"><Logo size={56} tile /></div>
  {#if locked}
    <h1>Jatayu is locked</h1>
    {#if !appLock.asking}
      <button class="btn btn-primary" bind:this={button} onclick={() => void appLock.unlock()}>
        {label}
      </button>
    {/if}
  {:else if stuck}
    <button class="btn btn-primary" bind:this={button} onclick={() => void appLock.tryAgain()}>
      Try again
    </button>
  {/if}
  {#if appLock.error && appLock.covered}
    <p class="problem" role="alert">{appLock.error}</p>
  {/if}
</div>

<style>
  .cover {
    position: fixed;
    inset: 0;
    /* Above every layer the app has: its highest, a full-screen notice, is
       1000. */
    z-index: 2000;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: var(--sp-4);
    padding: calc(var(--safe-top) + var(--sp-6)) calc(var(--safe-right) + var(--sp-6))
      calc(var(--safe-bottom) + var(--sp-6)) calc(var(--safe-left) + var(--sp-6));
    background: var(--bg);
    color: var(--fg);
    text-align: center;
  }
  .cover[hidden] {
    display: none;
  }
  h1 {
    margin: 0;
    font-size: var(--text-lg);
    font-weight: 650;
  }
  .problem {
    margin: 0;
    max-width: 28em;
    font-size: var(--text-sm);
    color: var(--danger, var(--fg-muted));
  }
</style>
