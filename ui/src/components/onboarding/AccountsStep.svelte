<script lang="ts">
  // Mail and calendar: the accounts already added, and the sheet that adds one.
  //
  // The sign-in itself is `AddAccount`, the same sheet Settings → Accounts
  // opens, so a provider's quirks (a client id made once for Gmail and
  // Outlook, an app password for the rest) are taught in one place. This step
  // only says what to expect before the sheet opens. Sync starts by itself
  // once an account is saved; nothing here waits for it.
  import { accounts } from '../../lib/accounts.svelte'
  import { app } from '../../lib/state.svelte'
  import { panels } from '../../lib/panels.svelte'
  import type { StepProps } from '../../lib/onboarding.svelte'
  import AddAccount from '../AddAccount.svelte'
  import Icon from '../Icon.svelte'

  let { done }: StepProps = $props()

  let adding = $state(false)
  let busy = $state(false)

  void accounts.load()

  const list = $derived(accounts.list)
  const writable = $derived(app.status?.writable !== false)

  async function next() {
    busy = true
    try {
      await done()
    } finally {
      busy = false
    }
  }

  // Leaves the wizard, so only on purpose: the wizard is kept where it is.
  function settings() {
    panels.openSettings('accounts')
  }
</script>

<section class="step">
  <p class="lead">
    Add the mailboxes and calendars you use and Jatayu reads them in the background, so your day
    already has them in it. Nothing is sent or changed unless you ask.
  </p>

  {#if list.length > 0}
    <ul class="accounts" aria-label="Accounts added">
      {#each list as account (account.id)}
        <li>
          <Icon name="mail" />
          <span class="what">
            <b>{account.displayName || account.address}</b>
            {#if account.displayName}<small>{account.address}</small>{/if}
          </span>
          {#if !account.signedIn}<span class="badge">Needs signing in</span>{/if}
        </li>
      {/each}
    </ul>
  {/if}

  <div>
    <button class="btn" disabled={!writable} onclick={() => (adding = true)}>
      <Icon name="plus" size={14} />
      {list.length > 0 ? 'Add another account' : 'Add an account'}
    </button>
  </div>

  <div class="notes">
    <p class="hint">
      <b>Gmail and Outlook</b> ask you to make a sign-in client once, in Google's or Microsoft's own console.
      The sheet walks you through it.
    </p>
    <p class="hint">
      <b>iCloud, Fastmail and Yahoo</b> use an app password: a second password you make in that service's
      settings, so your real one is never typed here.
    </p>
    <p class="hint">
      Calendars are chosen account by account, once it is added, in
      <button class="linkish" onclick={settings}>Settings → Accounts</button>.
    </p>
  </div>

  <div class="save-row">
    <button class="btn btn-primary" disabled={busy} onclick={next}>Continue</button>
  </div>
</section>

{#if adding}
  <AddAccount onclose={() => (adding = false)} />
{/if}

<style>
  .step {
    display: flex;
    flex-direction: column;
    gap: var(--sp-4);
  }

  .lead,
  .hint {
    margin: 0;
    color: var(--fg-muted);
    font-size: var(--text-sm);
    line-height: 1.55;
  }

  .accounts {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: var(--sp-2);
  }

  .accounts li {
    display: flex;
    align-items: center;
    gap: 0.6rem;
    padding: 0.5rem 0.7rem;
    border: 1px solid var(--border);
    border-radius: var(--radius);
  }

  .what {
    flex: 1;
    display: flex;
    flex-direction: column;
    min-width: 0;
  }

  .what small {
    color: var(--fg-muted);
    font-size: var(--text-xs);
  }

  .badge {
    padding: 0 0.45rem;
    border: 1px solid var(--border);
    border-radius: 999px;
    color: var(--fg-muted);
    font-size: var(--text-xs);
  }

  .notes {
    display: flex;
    flex-direction: column;
    gap: var(--sp-2);
  }

  .linkish {
    padding: 0;
    border: none;
    background: none;
    color: var(--accent);
    font: inherit;
    cursor: pointer;
    text-decoration: underline;
  }

  :global([data-phone]) .accounts li {
    flex-wrap: wrap;
    min-height: 44px;
  }
  :global([data-phone]) .what b,
  :global([data-phone]) .what small {
    overflow-wrap: anywhere;
  }
  :global([data-phone]) .linkish {
    min-height: 44px;
    padding-inline: var(--sp-1);
  }
  :global([data-phone]) .step .btn {
    min-height: 44px;
  }
</style>
