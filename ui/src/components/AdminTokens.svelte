<script lang="ts">
  // The administrators' tokens, at the foot of the People tab.
  //
  // Whose they are, when they were made and last used, with the one this
  // computer is using marked. Revoking another is a plain confirm; revoking
  // the one in use says that this computer then loses the page. The token's
  // own text is never shown: the server keeps only a fingerprint of it.

  import { admin } from '../lib/admin.svelte'
  import { lastSeenLabel, shortDate, type AdminToken } from '../lib/admin'
  import ConfirmDialog from './ConfirmDialog.svelte'

  let revoking = $state<AdminToken | null>(null)

  async function revoke() {
    const token = revoking
    revoking = null
    if (token) await admin.revokeToken(token.id)
  }
</script>

{#if admin.tokens.length > 0}
  <section aria-labelledby="admin-tokens-head">
    <span class="eyebrow" id="admin-tokens-head">Administrators’ tokens</span>
    <ul>
      {#each admin.tokens as t (t.id)}
        <li>
          <span class="name">
            <b>{t.name}</b>
            {#if t.current}<span class="pill">This computer</span>{/if}
            <small>Made {shortDate(t.created)} · last used {lastSeenLabel(t.lastSeen)}</small>
          </span>
          <button
            class="btn btn-sm btn-ghost-danger"
            disabled={admin.busy}
            onclick={() => (revoking = t)}
          >
            Revoke
          </button>
        </li>
      {/each}
    </ul>
  </section>
{/if}

{#if revoking}
  <ConfirmDialog
    title={`Revoke ${revoking.name}?`}
    detail={revoking.current
      ? 'This is the token this computer is using. This computer will lose access to this page until you paste another.'
      : 'Anything using this token can no longer administer the server.'}
    confirmLabel="Revoke token"
    onconfirm={() => void revoke()}
    oncancel={() => (revoking = null)}
  />
{/if}

<style>
  section {
    display: flex;
    flex-direction: column;
    gap: var(--sp-3);
  }
  ul {
    display: flex;
    flex-direction: column;
    gap: var(--sp-2);
    margin: 0;
    padding: 0;
    list-style: none;
  }
  li {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--sp-3);
  }
  .name {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    gap: var(--sp-2);
    min-width: 0;
  }
  .name small {
    flex-basis: 100%;
    font-size: var(--text-sm);
    color: var(--fg-subtle);
  }
  .pill {
    padding: 1px var(--sp-2);
    border-radius: 999px;
    background: var(--bg-sunken);
    font-size: var(--text-xs);
    color: var(--fg-muted);
  }
</style>
