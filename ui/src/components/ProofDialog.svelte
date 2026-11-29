<script lang="ts">
  // The password, when a server asks for it again -- see `lib/proof.svelte.ts`.
  // Drawn once, in App.svelte, over whatever asked.
  import { focusOnMount } from '../lib/focus'
  import { proof } from '../lib/proof.svelte'
  import Sheet from './Sheet.svelte'

  let password = $state('')

  // Not kept for the next time it is asked.
  $effect(() => {
    if (!proof.open) password = ''
  })

  function submit(e: Event) {
    e.preventDefault()
    if (password) void proof.submit(password)
  }
</script>

{#if proof.open}
  <Sheet label="Confirm with your password" role="dialog" fit onclose={() => proof.cancel()}>
    <form onsubmit={submit}>
      <h2>Confirm with your password</h2>
      <p class="hint">
        This change is kept for you at the keyboard. Type your password to go ahead.
      </p>
      <input
        class="field"
        type="password"
        autocomplete="current-password"
        aria-label="Password"
        bind:value={password}
        use:focusOnMount
      />
      {#if proof.error}<p class="error" role="alert">{proof.error}</p>{/if}
      <div class="sheet-row">
        <span class="spacer"></span>
        <button type="button" class="btn" onclick={() => proof.cancel()}>Cancel</button>
        <button type="submit" class="btn btn-primary" disabled={proof.busy || !password}>
          Confirm
        </button>
      </div>
    </form>
  </Sheet>
{/if}

<style>
  form {
    display: flex;
    flex-direction: column;
    gap: var(--sp-3);
  }
  h2 {
    font-size: var(--text-md);
    font-weight: 620;
  }
</style>
