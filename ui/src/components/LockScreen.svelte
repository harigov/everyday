<script lang="ts">
  import { app } from '../lib/state.svelte'
  import { isMock, webAsksName } from '../lib/api'
  import { VaultError } from '../lib/types'
  import Logo from './Logo.svelte'

  let password = $state('')
  // A browser on a server of several people says whose vault to open -- but
  // not to its own screen lock, which proves the person already signed in.
  const asksName = $derived(webAsksName() && !app.screenOnly)
  let name = $state('')
  // What to say about the last try. A wrong password and a backend that
  // could not be reached are different news and must not read alike.
  let failure = $state<string | null>(null)
  let busy = $state(false)
  let shake = $state(false)

  // Whose vault it is, on a server holding several people's: the name they
  // signed in with. A personal computer's vault has no name but its own.
  const whose = $derived(app.remote?.user ?? null)

  // "Forgot your password?": the recovery code and a new password. Only on
  // somebody's vault on a shared server, where a person who forgot their
  // password has nobody who could look it up for them.
  let forgot = $state(false)
  let code = $state('')
  let fresh = $state('')
  let again = $state('')
  const resetProblem = $derived(
    fresh && fresh.length < 8
      ? 'Use at least 8 characters.'
      : again && fresh !== again
        ? 'The two passwords are not the same.'
        : null,
  )
  const resetReady = $derived(code.trim().length > 0 && fresh.length >= 8 && fresh === again)

  async function reset(e: Event) {
    e.preventDefault()
    if (!resetReady || busy) return
    busy = true
    failure = null
    try {
      // On success the app moves on to the new recovery code page, and this
      // screen goes with it.
      await app.resetWithRecovery(code.trim(), fresh)
      code = fresh = again = ''
    } catch (err) {
      failure =
        err instanceof VaultError && (err.code === 'bad_password' || err.code === 'bad_code')
          ? 'That recovery code didn’t work.'
          : `Could not reset the password: ${err instanceof Error ? err.message : String(err)}`
      shake = true
      setTimeout(() => (shake = false), 420)
    } finally {
      fresh = again = ''
      busy = false
    }
  }

  async function submit(e: Event) {
    e.preventDefault()
    if (!password || busy || (asksName && !name.trim())) return
    busy = true
    failure = null
    try {
      await app.unlock(password, asksName ? name.trim() : undefined)
      password = ''
    } catch (err) {
      // The raw message is in `app.error`; the screen words it for a person.
      failure =
        err instanceof VaultError && err.code === 'bad_password'
          ? 'That password didn’t work.'
          : `Could not unlock: ${err instanceof Error ? err.message : String(err)}`
      // Nudge the form so the failure is felt as well as read.
      shake = true
      setTimeout(() => (shake = false), 420)
      password = ''
    } finally {
      busy = false
    }
  }
</script>

<div class="lock">
  <form class="card frost" class:shake onsubmit={forgot ? reset : submit}>
    <div class="mark"><Logo size={46} tile /></div>
    <h1>Jatayu</h1>
    <p class="sub">
      {#if forgot}
        Choose a new password with your recovery code.
      {:else if app.screenOnly}
        This screen is locked. {app.status?.name ?? 'Your vault'} is still open.
      {:else}
        {app.status?.name ?? 'Your vault'} is locked.
      {/if}
    </p>
    {#if whose}<p class="whose">Signed in as <b>{whose}</b></p>{/if}

    {#if forgot}
      <!-- svelte-ignore a11y_autofocus -->
      <input
        class="field pw"
        type="text"
        placeholder="Recovery code"
        aria-label="Recovery code"
        bind:value={code}
        autofocus
        autocomplete="off"
        spellcheck="false"
        disabled={busy}
      />
      <input
        class="field pw gap"
        type="password"
        placeholder="New password"
        aria-label="New password"
        bind:value={fresh}
        autocomplete="new-password"
        disabled={busy}
      />
      <input
        class="field pw gap"
        type="password"
        placeholder="Repeat new password"
        aria-label="Repeat new password"
        bind:value={again}
        autocomplete="new-password"
        disabled={busy}
      />
      {#if resetProblem}<p class="hint">{resetProblem}</p>{/if}
      {#if failure}<p class="error" role="alert">{failure}</p>{/if}
      <button class="btn btn-primary wide" type="submit" disabled={busy || !resetReady}>
        {busy ? 'Resetting…' : 'Set the new password'}
      </button>
      <button
        class="btn wide plain"
        type="button"
        onclick={() => {
          forgot = false
          failure = null
        }}>Back</button
      >
    {:else}
      {#if asksName}
        <!-- svelte-ignore a11y_autofocus -->
        <input
          class="field pw"
          type="text"
          placeholder="Your name"
          aria-label="Your name"
          bind:value={name}
          autofocus
          autocomplete="username"
          autocapitalize="none"
          spellcheck="false"
          disabled={busy}
        />
      {/if}
      <!-- svelte-ignore a11y_autofocus -->
      <input
        class="field pw"
        class:gap={asksName}
        type="password"
        placeholder="Password"
        aria-label="Password"
        bind:value={password}
        autofocus={!asksName}
        autocomplete="current-password"
        disabled={busy}
      />

      {#if failure ?? app.error}<p class="error" role="alert">{failure ?? app.error}</p>{/if}

      <button
        class="btn btn-primary wide"
        type="submit"
        disabled={busy || !password || (asksName && !name.trim())}
      >
        {#if busy}
          {app.screenOnly ? 'Checking…' : 'Unlocking…'}
        {:else}
          {app.screenOnly ? 'Unlock the screen' : 'Unlock'}
        {/if}
      </button>

      {#if whose}
        <button
          class="forgot"
          type="button"
          onclick={() => {
            forgot = true
            failure = null
            password = ''
          }}>Forgot your password?</button
        >
      {/if}
    {/if}

    {#if isMock}
      <p class="hint demo">Demo build — the password is <code>jatayu</code></p>
    {/if}
  </form>
</div>

<style>
  /* A glow of the accent over the window's own backdrop -- no page colour
     between them, so a glass theme's colours are the first thing seen. */
  .lock {
    display: grid;
    place-items: center;
    height: 100%;
    background: radial-gradient(
      1000px 520px at 50% -10%,
      color-mix(in oklab, var(--accent) 11%, transparent),
      transparent 70%
    );
  }

  .card {
    width: 320px;
    padding: var(--sp-8) var(--sp-6) var(--sp-6);
    text-align: center;
    border: 1px solid var(--border);
    border-radius: var(--radius-xl);
    box-shadow: var(--shadow-lg);
    /* Frosted over the window's backdrop (`.frost`), which needs it placed
       and stacked. */
    position: relative;
    z-index: 0;
  }

  /* The mark is an SVG block now, so it centres by layout, not by text. */
  .mark {
    display: flex;
    justify-content: center;
    margin-bottom: var(--sp-4);
  }

  h1 {
    font-family: var(--font-read);
    font-size: var(--text-xl);
    font-weight: 650;
    letter-spacing: -0.015em;
  }
  .sub {
    margin-top: var(--sp-1);
    margin-bottom: var(--sp-6);
    font-size: var(--text-sm);
    color: var(--fg-subtle);
  }

  .whose {
    margin: calc(-1 * var(--sp-4)) 0 var(--sp-4);
    font-size: var(--text-sm);
    color: var(--fg-muted);
  }

  .gap {
    margin-top: var(--sp-2);
  }

  .plain {
    margin-top: var(--sp-2);
  }

  .forgot {
    margin-top: var(--sp-3);
    padding: 0;
    border: none;
    background: none;
    color: var(--fg-muted);
    font-size: var(--text-xs);
    text-decoration: underline;
    cursor: pointer;
  }

  .pw {
    text-align: center;
    letter-spacing: 0.14em;
  }
  .pw::placeholder {
    letter-spacing: normal;
  }

  .error {
    margin-top: var(--sp-3);
  }
  .wide {
    width: 100%;
    height: 36px;
    margin-top: var(--sp-4);
  }

  .demo {
    margin-top: var(--sp-4);
  }
  .demo code {
    font-family: var(--font-mono);
    font-size: var(--text-xs);
    background: var(--bg-sunken);
    padding: 1px 5px;
    border-radius: 4px;
  }

  /* A phone: the card in the middle of what is left above the keyboard --
     the page shrinks to that on Android -- and the page scrolls to it when
     there is no room to be in the middle of, rather than the card's top
     going off the screen. `margin: auto` centres when it fits and is
     top-aligned when it does not, which `place-items: center` is not. */
  :global([data-phone]) .lock {
    display: flex;
    overflow-y: auto;
    padding: calc(var(--safe-top) + var(--sp-4)) calc(var(--safe-right) + var(--sp-4))
      calc(var(--safe-bottom) + var(--sp-4)) calc(var(--safe-left) + var(--sp-4));
  }
  :global([data-phone]) .card {
    width: min(320px, 100%);
    margin: auto;
    padding: var(--sp-6) var(--sp-5) var(--sp-5);
  }
  :global([data-phone]) .wide {
    height: 48px;
  }
  :global([data-phone]) .pw {
    height: 48px;
  }

  /* The nudge is a motion; the message under it says the same thing, so
     somebody who asked for less of it loses nothing. */
  @media (prefers-reduced-motion: no-preference) {
    .shake {
      animation: shake 0.4s var(--ease);
    }
  }
  @keyframes shake {
    10%,
    90% {
      transform: translateX(-2px);
    }
    20%,
    80% {
      transform: translateX(4px);
    }
    30%,
    50%,
    70% {
      transform: translateX(-7px);
    }
    40%,
    60% {
      transform: translateX(7px);
    }
  }
</style>
