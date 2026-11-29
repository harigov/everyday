<script lang="ts">
  // Settings → Server: administering the server this window is on.
  //
  // Drawn only on a computer's own window onto a server that holds several
  // people, with an administrator's token in hand (`admin.visible`); the rail
  // never lists it anywhere else. It is the one page about the server rather
  // than about anybody's vault, and it is built around one rule: the
  // administrator sees names, sizes, dates, devices and counts -- never
  // anybody's entries, mail, files or prompts -- and nothing on it calls the
  // vault's own door. The page says so, and says the other half too: anyone
  // with administrator access to the server's computer can read a signed-in
  // person's data while their vault is open, because the server does their
  // work with it.
  //
  // The header is the server in a line, read every fifteen seconds while the
  // page is open. Below it, People, Shared models, Backups and, once the server
  // counts it, Usage.

  import { onMount } from 'svelte'
  import { admin } from '../lib/admin.svelte'
  import { peopleLine, upFor } from '../lib/admin'
  import { humanBytes } from '../lib/format'
  import { shownTab } from '../lib/subtabs'
  import AdminBackups from './AdminBackups.svelte'
  import AdminModels from './AdminModels.svelte'
  import AdminPeople from './AdminPeople.svelte'
  import AdminTokenSetup from './AdminTokenSetup.svelte'
  import AdminUsage from './AdminUsage.svelte'
  import SubTabs from './SubTabs.svelte'

  type Sub = 'people' | 'models' | 'backups' | 'usage'

  let picked = $state<Sub>('people')

  const subs = $derived(
    [
      { id: 'people' as Sub, label: 'People', show: true },
      { id: 'models' as Sub, label: 'Shared models', show: true },
      { id: 'backups' as Sub, label: 'Backups', show: true },
      { id: 'usage' as Sub, label: 'Usage', show: admin.usage?.available === true },
    ].filter((t) => t.show),
  )
  const sub = $derived(shownTab(subs, picked))
  const health = $derived(admin.health)

  onMount(() => {
    void admin.refresh()
  })

  // Read, and keep reading, while the page is on screen and there is a token to
  // read with; the timer stops with the page.
  $effect(() => {
    if (!admin.visible) return
    return admin.watch()
  })
</script>

<div class="server">
  {#if !admin.visible}
    <p class="hint">
      This computer holds no administrator’s token for this server, so there is nothing to show.
    </p>
    <AdminTokenSetup />
  {:else}
    {#if admin.needsToken}
      <div class="banner" role="alert">
        <AdminTokenSetup refused />
      </div>
    {/if}

    {#if admin.notOffered}
      <p class="hint">This server does not offer administration.</p>
    {:else}
      {#if health}
        <div class="strip" aria-label="The server">
          <span><b>{health.server.name}</b> {health.server.version}</span>
          <span>{upFor(health.server.startedAt)}</span>
          <span>Server’s vault: {health.systemVault.unlocked ? 'unlocked' : 'locked'}</span>
          <span>People: {peopleLine(health.people)}</span>
          <span>Disk: {humanBytes(health.disk.free)} free</span>
        </div>
      {/if}

      <p class="hint standing">
        You can see names, sizes, dates and devices. You cannot see anyone’s entries, mail, files or
        prompts. Anyone with administrator access to this computer can read a signed-in person’s
        data while their vault is open; that is the cost of the server doing their work.
      </p>

      {#if admin.error}<p class="error" role="alert">{admin.error}</p>{/if}

      <SubTabs tabs={subs} bind:value={picked} label="Server" />

      {#if sub === 'people'}
        <AdminPeople />
      {:else if sub === 'models'}
        <AdminModels />
      {:else if sub === 'backups'}
        <AdminBackups />
      {:else}
        <AdminUsage />
      {/if}
    {/if}
  {/if}
</div>

<style>
  .server {
    display: flex;
    flex-direction: column;
    gap: var(--sp-4);
    min-width: 0;
  }
  p {
    margin: 0;
  }
  .banner {
    padding: var(--sp-3);
    border-radius: var(--radius);
    background: var(--bg-sunken);
  }
  .strip {
    display: flex;
    flex-wrap: wrap;
    gap: var(--sp-1) var(--sp-4);
    padding: var(--sp-3);
    border-radius: var(--radius);
    background: var(--bg-sunken);
    font-size: var(--text-sm);
    color: var(--fg-muted);
  }
  .standing {
    max-width: 64ch;
  }
</style>
