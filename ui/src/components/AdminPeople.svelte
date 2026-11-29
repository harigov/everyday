<script lang="ts">
  // Server → People: who is on the server, and the ways in and out.
  //
  // A row is a name, a state, when they were last heard from, how many devices,
  // how much room they take, whether their vault is open and when their last
  // backup was. Nothing from inside anybody's vault: no entry, no file name, no
  // count of either. Every action here that changes who can reach the server
  // is asked about twice -- here, and again by the desktop shell in a window of
  // its own, because a page cannot vouch for a click.
  //
  // Disabling signs a person out everywhere and closes their vault, and keeps
  // their data. Removing takes them out of the directory and leaves their files
  // on the server for the administrator to delete by hand; it never says it
  // deleted anything. Neither is offered on the administrator's own row.

  import { admin } from '../lib/admin.svelte'
  import {
    backupLabel,
    lastSeenLabel,
    stateLabel,
    storageLabel,
    vaultLabel,
    type AdminUser,
  } from '../lib/admin'
  import { avatarColor } from '../lib/avatar'
  import { app } from '../lib/state.svelte'
  import AdminDevices from './AdminDevices.svelte'
  import AdminInvite from './AdminInvite.svelte'
  import AdminTokens from './AdminTokens.svelte'
  import ConfirmDialog from './ConfirmDialog.svelte'
  import Icon from './Icon.svelte'
  import Loading from './Loading.svelte'

  let inviting = $state(false)
  let open = $state<string | null>(null)
  let asking = $state<{ kind: 'disable' | 'enable'; user: AdminUser } | null>(null)
  let removing = $state<AdminUser | null>(null)
  let typed = $state('')

  const lines = $derived(new Map((admin.backups?.people ?? []).map((l) => [l.handle, l])))
  const me = $derived(app.remote?.user ?? '')

  async function confirm() {
    const a = asking
    asking = null
    if (!a) return
    if (a.kind === 'disable') await admin.disable(a.user.handle)
    else await admin.enable(a.user.handle)
  }

  async function remove(e: SubmitEvent) {
    e.preventDefault()
    const user = removing
    if (!user || typed !== user.handle) return
    removing = null
    typed = ''
    await admin.remove(user.handle)
  }

  /** An invitation that can be re-issued: still invited, whatever its code's age. */
  const canReinvite = (u: AdminUser) => u.state === 'invited'
</script>

<div class="people">
  <div class="top">
    <p class="hint">Names, dates, devices and sizes. Never anybody’s entries, mail or files.</p>
    {#if !inviting && !admin.invited}
      <button class="btn btn-primary btn-sm" onclick={() => (inviting = true)}>
        <Icon name="plus" size={12} /> Invite someone
      </button>
    {/if}
  </div>

  {#if inviting || admin.invited}
    <AdminInvite onclose={() => (inviting = false)} />
  {/if}

  {#if admin.notice}
    <p class="notice" role="status">
      {admin.notice}
      <button class="link" onclick={() => admin.clearNotice()}>Dismiss</button>
    </p>
  {/if}

  {#if !admin.usersRead}
    <Loading label="Reading who is on the server…" />
  {:else}
    <ul class="rows">
      {#each admin.users as u (u.handle)}
        {@const mine = u.handle === me}
        <li class="row" class:off={u.state === 'disabled'}>
          <span class="avatar" style:background={avatarColor(u.handle)} aria-hidden="true">
            {(u.displayName || u.handle).slice(0, 1).toUpperCase()}
          </span>
          <div class="main">
            <div class="name">
              <b>{u.displayName || u.handle}</b>
              <span class="handle">@{u.handle}</span>
              {#if u.isAdmin}<span class="pill">Administrator</span>{/if}
              {#if mine}<span class="pill">You</span>{/if}
              <span class="pill state-{u.state}">{stateLabel(u)}</span>
            </div>
            <div class="facts">
              <span>Last seen {lastSeenLabel(u.lastSeen)}</span>
              <button
                class="link"
                aria-expanded={open === u.handle}
                disabled={u.devices === 0 && open !== u.handle}
                onclick={() => (open = open === u.handle ? null : u.handle)}
              >
                {u.devices === 1 ? '1 device' : `${u.devices} devices`}
              </button>
              <span>{storageLabel(u.storage)}</span>
              {#if u.state === 'active'}<span>Vault: {vaultLabel(u)}</span>{/if}
              {#if u.state === 'active'}<span>Backup: {backupLabel(lines.get(u.handle))}</span>{/if}
            </div>
            {#if open === u.handle}<AdminDevices handle={u.handle} />{/if}
            {#if removing?.handle === u.handle}
              <form class="remove" onsubmit={remove}>
                <p class="hint">
                  Takes @{u.handle} out of the directory and signs them out. Their files stay on the server;
                  you delete that folder yourself afterwards. Type their name to confirm.
                </p>
                <input
                  class="field"
                  bind:value={typed}
                  placeholder={u.handle}
                  aria-label="Type {u.handle} to confirm"
                  autocomplete="off"
                  spellcheck="false"
                />
                <div class="buttons">
                  <button class="btn btn-sm" type="button" onclick={() => (removing = null)}>
                    Cancel
                  </button>
                  <button
                    class="btn btn-sm btn-danger"
                    type="submit"
                    disabled={typed !== u.handle || admin.busy}
                  >
                    Remove @{u.handle}
                  </button>
                </div>
              </form>
            {/if}
          </div>
          <div class="actions">
            {#if canReinvite(u)}
              <button
                class="btn btn-sm btn-outline"
                disabled={admin.busy}
                onclick={() => void admin.reinvite(u.handle, undefined)}
              >
                Send a new code
              </button>
            {/if}
            {#if mine}
              <span class="hint">Not on your own account.</span>
            {:else}
              {#if u.state === 'active'}
                <button
                  class="btn btn-sm btn-outline"
                  disabled={admin.busy}
                  onclick={() => (asking = { kind: 'disable', user: u })}
                >
                  Disable
                </button>
              {:else if u.state === 'disabled'}
                <button
                  class="btn btn-sm btn-outline"
                  disabled={admin.busy}
                  onclick={() => (asking = { kind: 'enable', user: u })}
                >
                  Enable
                </button>
              {/if}
              <button
                class="btn btn-sm btn-ghost-danger"
                disabled={admin.busy}
                onclick={() => {
                  removing = u
                  typed = ''
                }}
              >
                Remove…
              </button>
            {/if}
          </div>
        </li>
      {:else}
        <li class="none">Nobody is on this server yet.</li>
      {/each}
    </ul>
  {/if}

  <AdminTokens />
</div>

{#if asking}
  <ConfirmDialog
    title={asking.kind === 'disable'
      ? `Disable @${asking.user.handle}?`
      : `Let @${asking.user.handle} in again?`}
    detail={asking.kind === 'disable'
      ? `Signs @${asking.user.handle} out everywhere and closes their vault. Their data stays. They can be let back in.`
      : `Lets @${asking.user.handle} sign in again. Their old devices stay revoked; they sign in again with their password.`}
    confirmLabel={asking.kind === 'disable' ? 'Disable' : 'Enable'}
    danger={asking.kind === 'disable'}
    onconfirm={() => void confirm()}
    oncancel={() => (asking = null)}
  />
{/if}

<style>
  .people {
    display: flex;
    flex-direction: column;
    gap: var(--sp-4);
    min-width: 0;
  }
  p {
    margin: 0;
  }
  .top {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--sp-3);
    flex-wrap: wrap;
  }
  .notice {
    padding: var(--sp-2) var(--sp-3);
    border-radius: var(--radius-sm);
    background: var(--bg-sunken);
    font-size: var(--text-sm);
  }
  .rows {
    display: flex;
    flex-direction: column;
    margin: 0;
    padding: 0;
    list-style: none;
  }
  .row {
    display: flex;
    align-items: flex-start;
    gap: var(--sp-3);
    padding: var(--sp-3) 0;
    border-top: 1px solid var(--border);
  }
  .row.off {
    opacity: 0.7;
  }
  .none {
    padding: var(--sp-3) 0;
    color: var(--fg-subtle);
    font-size: var(--text-sm);
  }
  .avatar {
    flex: none;
    display: grid;
    place-items: center;
    width: 36px;
    height: 36px;
    border-radius: 50%;
    color: #fff;
    font-weight: 600;
  }
  .main {
    display: flex;
    flex-direction: column;
    gap: var(--sp-1);
    flex: 1;
    min-width: 0;
  }
  .name {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    gap: var(--sp-2);
  }
  .handle {
    color: var(--fg-subtle);
    font-size: var(--text-sm);
  }
  .pill {
    padding: 1px var(--sp-2);
    border-radius: 999px;
    background: var(--bg-sunken);
    font-size: var(--text-xs);
    color: var(--fg-muted);
  }
  .pill.state-active {
    color: var(--success, var(--fg-muted));
  }
  .pill.state-disabled {
    color: var(--danger);
  }
  .facts {
    display: flex;
    flex-wrap: wrap;
    gap: var(--sp-1) var(--sp-4);
    font-size: var(--text-sm);
    color: var(--fg-subtle);
  }
  .actions {
    display: flex;
    flex-wrap: wrap;
    justify-content: flex-end;
    gap: var(--sp-2);
    max-width: 260px;
  }
  .remove {
    display: flex;
    flex-direction: column;
    gap: var(--sp-2);
    padding: var(--sp-3);
    border-radius: var(--radius);
    background: var(--bg-sunken);
  }
  .buttons {
    display: flex;
    justify-content: flex-end;
    gap: var(--sp-2);
  }
  .link {
    padding: 0;
    color: var(--accent);
    font-size: inherit;
    text-decoration: underline;
    background: none;
  }
  .link[disabled] {
    color: inherit;
    text-decoration: none;
    pointer-events: none;
  }
</style>
