<script lang="ts">
  import { appLock, methodName } from '../lib/applock.svelte'

  // Settings → Vault → Security, on a phone: ask for Face ID, a fingerprint
  // or the passcode before the app shows anything. The shell asks the person
  // as it is turned on or off, so what the box shows is always what the shell
  // last said, never what was just pressed.

  const AFTER = [
    { label: 'Every time', value: 0 },
    { label: 'After 1 minute', value: 60 },
    { label: 'After 5 minutes', value: 300 },
    { label: 'After 15 minutes', value: 900 },
  ]

  const view = $derived(appLock.view)
  const on = $derived(view?.on ?? false)
  const after = $derived(view?.afterSeconds ?? 60)
  /** The phone has nothing to ask with, and it is off: there is no turning it
   *  on, and the phone's own sentence says what to do about it. */
  const cannot = $derived(!!view && view.method === null && !on)

  function toggle(e: Event & { currentTarget: HTMLInputElement }) {
    // The view says what is true; the box follows it, not the press.
    e.currentTarget.checked = on
    void appLock.set(!on, after)
  }
</script>

<section>
  <h3 class="eyebrow">Lock this app</h3>
  <label class="check-row" class:disabled={cannot}>
    <input
      type="checkbox"
      checked={on}
      disabled={!view || appLock.busy || cannot}
      onchange={toggle}
    />
    <span>
      <b>Ask for {methodName(view?.method)} to open Jatayu</b>
      <small>
        Jatayu stays covered until it knows it is you, and once you leave it the app switcher has no
        picture of it. Your vault's password is not used for this and does not change.
      </small>
    </span>
  </label>
  {#if cannot && view?.reason}<p class="hint">{view.reason}</p>{/if}
  {#if on}
    <div class="seg-group" role="radiogroup" aria-label="Ask again">
      {#each AFTER as c (c.value)}
        <button
          class="seg-opt"
          class:on={after === c.value}
          role="radio"
          aria-checked={after === c.value}
          disabled={appLock.busy}
          onclick={() => void appLock.set(true, c.value)}
        >
          {c.label}
        </button>
      {/each}
    </div>
    <p class="hint">How long you can be in another app before it asks again.</p>
  {/if}
  {#if appLock.error && !appLock.covered}<p class="error" role="alert">{appLock.error}</p>{/if}
  <p class="hint">
    Notifications still show on the phone's lock screen. Change that in the phone's settings.
  </p>
</section>

<style>
  section {
    display: flex;
    flex-direction: column;
    gap: var(--sp-3);
    min-width: 0;
    /* The sections after it are SettingsView's own, and its spacing between
       sections does not reach into this one. */
    margin-bottom: var(--sp-6);
  }
</style>
