<script lang="ts">
  // Holding an administrator's token for the server this window is on.
  //
  // Drawn at the foot of Settings → Vault → Sharing -- where somebody already
  // looks for things about serving -- and again on the Server page when the
  // server stops accepting the token it was given. The token is made on the
  // server (`jatayu admin token`), pasted here once, and checked with the
  // server before it is kept; it is kept by the desktop shell, in the
  // keychain, and never comes back up into this page. The box is cleared the
  // moment it is submitted, win or lose.
  //
  // Not drawn at all unless the shell says this connection can be
  // administered -- a personal server, a browser and a phone never see it.

  import { admin } from '../lib/admin.svelte'
  import { tokenProblem } from '../lib/admin'
  import { isWeb, mobileShell } from '../lib/api'
  import { app } from '../lib/state.svelte'

  let {
    /** Say the token was refused, for the Server page's "paste a new one". */
    refused = false,
  }: { refused?: boolean } = $props()

  let token = $state('')
  const problem = $derived(tokenProblem(token))
  const shown = $derived(app.onSharedServer && !isWeb && !mobileShell && admin.supported)

  async function submit(e: SubmitEvent) {
    e.preventDefault()
    const sent = token
    token = ''
    if (tokenProblem(sent) || sent.trim() === '') return
    await admin.setToken(sent)
  }
</script>

{#if shown}
  <section aria-labelledby="admin-token-head">
    <h3 class="eyebrow" id="admin-token-head">Administer this server</h3>
    {#if admin.held && !refused}
      <p class="hint">
        This computer administers this server. Its token is kept in the keychain; forgetting it here
        does not revoke it on the server.
      </p>
      <div>
        <button class="btn btn-sm btn-outline" onclick={() => void admin.forget()}>
          Forget the token
        </button>
      </div>
    {:else}
      <p class="hint">
        {#if refused}
          The server no longer accepts the token this computer holds. Paste a new one.
        {:else}
          Paste an administrator’s token to manage who is on this server. Make one on the server
          with <code>jatayu admin token</code>.
        {/if}
      </p>
      <form onsubmit={submit}>
        <input
          class="field"
          type="password"
          autocomplete="off"
          spellcheck="false"
          placeholder="Administrator’s token"
          aria-label="Administrator’s token"
          bind:value={token}
          disabled={admin.busy}
        />
        <button
          class="btn btn-sm btn-primary"
          type="submit"
          disabled={admin.busy || token.trim() === '' || problem !== null}
        >
          Use this token
        </button>
      </form>
      {#if problem}<p class="error">{problem}</p>{/if}
      {#if admin.tokenError}<p class="error" role="alert">{admin.tokenError}</p>{/if}
    {/if}
  </section>
{/if}

<style>
  section {
    display: flex;
    flex-direction: column;
    gap: var(--sp-3);
    min-width: 0;
  }
  p {
    margin: 0;
  }
  form {
    display: flex;
    flex-wrap: wrap;
    gap: var(--sp-2);
  }
  form .field {
    flex: 1;
    min-width: 220px;
  }
  code {
    padding: 1px 4px;
    border-radius: 4px;
    background: var(--bg-sunken);
    font-family: var(--font-mono);
    font-size: var(--text-xs);
    user-select: text;
  }
</style>
