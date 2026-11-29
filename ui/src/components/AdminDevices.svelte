<script lang="ts">
  // One person's devices, under their row on the Server page.
  //
  // A device's name, when it was made and last heard from, whether its
  // sign-in has run out, and whether it can reopen the vault after a restart.
  // Revoking one signs it out and takes away what let it reopen the vault; the
  // person signs in again with their password. Nothing of theirs is shown.

  import { onMount } from 'svelte'
  import { admin } from '../lib/admin.svelte'
  import { lastSeenLabel, shortDate, type AdminDevice } from '../lib/admin'
  import ConfirmDialog from './ConfirmDialog.svelte'
  import Loading from './Loading.svelte'

  let { handle }: { handle: string } = $props()

  const list = $derived(admin.devices[handle])
  let revoking = $state<AdminDevice | null>(null)

  onMount(() => {
    void admin.loadDevices(handle)
  })

  async function revoke() {
    const device = revoking
    revoking = null
    if (device) await admin.revokeDevice(handle, device.id)
  }
</script>

<div class="devices">
  {#if !list}
    <Loading label="Looking at their devices…" />
  {:else if list.length === 0}
    <p class="hint">No devices are signed in.</p>
  {:else}
    <ul>
      {#each list as d (d.id)}
        <li>
          <span class="name">
            <b>{d.name}</b>
            <small>
              {d.desktop ? 'Desktop' : 'Phone or browser'} · added {shortDate(d.created)} · last seen
              {lastSeenLabel(d.lastSeen)}
              {#if d.expired}· sign-in expired{/if}
              {#if d.unlock}· can reopen the vault{/if}
            </small>
          </span>
          <button
            class="btn btn-sm btn-ghost-danger"
            disabled={admin.busy}
            onclick={() => (revoking = d)}
          >
            Revoke
          </button>
        </li>
      {/each}
    </ul>
  {/if}
</div>

{#if revoking}
  <ConfirmDialog
    title={`Revoke ${revoking.name}?`}
    detail={`It is signed out of @${handle}’s account${revoking.unlock ? ' and loses the half of the key that reopens their vault after a restart' : ''}. They sign in again with their password.`}
    confirmLabel="Revoke device"
    onconfirm={() => void revoke()}
    oncancel={() => (revoking = null)}
  />
{/if}

<style>
  .devices {
    padding: var(--sp-2) 0 var(--sp-2) var(--sp-6);
  }
  p {
    margin: 0;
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
    flex-direction: column;
    gap: 2px;
    min-width: 0;
  }
  .name small {
    font-size: var(--text-sm);
    color: var(--fg-subtle);
  }
</style>
