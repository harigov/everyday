<script lang="ts">
  // Server → Backups: where each person's copies go and how the last one went.
  //
  // Read-only. A copy of a person's vault is sealed under their own key and
  // then again under one the server holds, so the administrator can restore it
  // but never read it; what this page shows is dates, a reason a copy failed
  // and whether the person's vault is open -- a vault that has not been opened
  // since the server restarted makes no new copies, and its last one is said
  // to be that old.

  import { admin } from '../lib/admin.svelte'
  import { backupLabel, everyLabel, shortDate } from '../lib/admin'
  import { relativeTime } from '../lib/format'
  import Loading from './Loading.svelte'

  const overview = $derived(admin.backups)
</script>

<div class="backups">
  {#if !overview}
    {#if admin.systemLocked}
      <div class="banner" role="alert">
        The server’s own vault is locked, so its backup settings cannot be read. Run
        <code>jatayu admin unlock</code> on the server.
      </div>
    {:else}
      <Loading label="Reading the backups…" />
    {/if}
  {:else if !overview.configured}
    <p class="hint">
      No backups are set up on this server. Copies of people’s vaults are made only when a
      destination is chosen with <code>jatayu admin backup</code> on the server.
    </p>
  {:else}
    <div class="facts">
      <div><span>Goes to</span><b>{overview.destination ?? 'Not named'}</b></div>
      <div>
        <span>Made</span><b>{overview.enabled ? everyLabel(overview.everyHours) : 'Off'}</b>
      </div>
      {#if overview.keep}<div><span>Kept</span><b>{overview.keep} copies each</b></div>{/if}
    </div>

    <table>
      <thead>
        <tr>
          <th>Person</th>
          <th>Last copy</th>
          <th>Last tried</th>
          <th>Vault</th>
        </tr>
      </thead>
      <tbody>
        {#each overview.people as p (p.handle)}
          <tr>
            <td>@{p.handle}</td>
            <td>
              {backupLabel(p)}
              {#if p.failingSince && p.lastError}<small class="bad">{p.lastError}</small>{/if}
            </td>
            <td>{p.lastAttempt ? relativeTime(p.lastAttempt) : 'Never'}</td>
            <td>
              {p.open ? 'Open' : 'Not open since restart'}
              {#if !p.open && p.lastSuccess}<small>Last copy {shortDate(p.lastSuccess)}</small>{/if}
            </td>
          </tr>
        {:else}
          <tr><td colspan="4" class="none">Nobody has joined yet.</td></tr>
        {/each}
      </tbody>
    </table>
  {/if}

  <p class="hint">
    Change where copies go with <code>jatayu admin backup</code> on the server. Copies are sealed under
    each person’s own key: you can restore them but not read them.
  </p>
</div>

<style>
  .backups {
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
    font-size: var(--text-sm);
  }
  .facts {
    display: flex;
    flex-direction: column;
    gap: var(--sp-1);
    font-size: var(--text-sm);
  }
  .facts div {
    display: flex;
    gap: var(--sp-3);
  }
  .facts span {
    min-width: 80px;
    color: var(--fg-subtle);
  }
  table {
    width: 100%;
    border-collapse: collapse;
    font-size: var(--text-sm);
  }
  th {
    text-align: left;
    padding: var(--sp-2);
    color: var(--fg-faint);
    font-size: var(--text-xs);
    font-weight: 650;
    text-transform: uppercase;
    letter-spacing: 0.06em;
  }
  td {
    padding: var(--sp-2);
    border-top: 1px solid var(--border);
    vertical-align: top;
  }
  small {
    display: block;
    color: var(--fg-subtle);
  }
  small.bad {
    color: var(--danger);
  }
  .none {
    color: var(--fg-subtle);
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
