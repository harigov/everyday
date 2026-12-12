<script module lang="ts">
  import { friendlyDate } from '../lib/format'
  import { isoDate } from '../lib/time'
  import type { DeviceInfo } from '../lib/types'

  /**
   * What a paired device's row says under its name.
   *
   * `lastSeen` is an instant and `friendlyDate` wants a day: given the instant
   * it drew an invalid date and threw, which took the whole panel -- the
   * switch and "Add a phone or computer" with it -- off the page of anybody who had
   * paired anything.
   */
  export function lastUsed(device: Pick<DeviceInfo, 'expired' | 'lastSeen'>): string {
    return device.expired
      ? 'Not used for a month — it must pair again'
      : `Last used ${friendlyDate(isoDate(new Date(device.lastSeen)))}`
  }
</script>

<script lang="ts">
  // Serving this vault to other computers.
  //
  // The switch, the link somebody carries to the other machine, and the list of
  // what has been let in. It is in the Vault tab rather than General because it
  // is a property of the vault and not of this desktop: another machine opening
  // the same Postgres vault has its own answer to all of it.
  //
  // The trade is stated on screen, not in a document. A hosted Postgres vault
  // sees ciphertext; a server sees plaintext, because it is the thing holding
  // the key. Somebody turning this on should be told that by the switch.
  import { api } from '../lib/api'
  import { app } from '../lib/state.svelte'
  import { notify } from '../lib/notify.svelte'
  import type { ShareStatus } from '../lib/types'
  import Icon from './Icon.svelte'
  import RemoteNote from './RemoteNote.svelte'

  let share = $state<ShareStatus | null>(null)
  let busy = $state(false)
  let address = $state('')
  let copied = $state(false)

  async function load() {
    try {
      share = await api.shareStatus()
      // Every network unless somebody picks one. Defaulting to the first
      // address bound sharing to the home network's alone, out of reach of
      // the tailnet, without anybody having chosen that.
      address = ''
    } catch {
      // Sharing is unavailable on this build or this window is remote. The
      // panel simply does not draw; there is nothing useful to say about it.
      share = null
    }
  }
  void load()

  async function run(work: () => Promise<ShareStatus>) {
    busy = true
    try {
      share = await work()
    } catch (e) {
      notify.error(e instanceof Error ? e.message : String(e))
    } finally {
      busy = false
    }
  }

  const toggle = () =>
    run(() =>
      share?.sharing
        ? api.shareStop()
        : api.shareStart({ address: address || null, port: share?.port ?? null }),
    )

  async function copyLink() {
    const url = share?.invitation?.url
    if (!url) return
    await navigator.clipboard.writeText(url)
    copied = true
    setTimeout(() => (copied = false), 2000)
  }
</script>

{#if share && !app.remote}
  <section>
    <span class="eyebrow">Share on the network</span>

    <label class="check-row">
      <input type="checkbox" checked={share.sharing} disabled={busy} onchange={toggle} />
      <span>
        <b>Let other computers use this vault</b>
        <small>
          Jatayu on another machine connects to this one instead of opening a vault of its own.
          Nothing is copied there.
        </small>
      </span>
    </label>

    {#if !share.sharing && share.addresses.length > 0}
      <label class="field-row">
        <span>Answer on</span>
        <select bind:value={address} disabled={busy}>
          <option value="">Every network on this computer</option>
          {#each share.addresses as a (a)}
            <option value={a}>{a}</option>
          {/each}
        </select>
      </label>
    {/if}

    {#if share.sharing}
      <p class="hint">
        Answering on <code>{share.address}</code>.
        {#if share.listeners > 0}
          {share.listeners}
          {share.listeners === 1 ? 'computer is' : 'computers are'} connected.
        {/if}
      </p>

      {#if share.invitation}
        <div class="invite">
          <!-- eslint-disable-next-line svelte/no-at-html-tags -->
          <div class="qr">{@html share.invitation.qrSvg}</div>
          <div class="invite-what">
            <p class="hint">
              Paste this into Jatayu on the other computer, or scan it, and enter this vault's
              password there. It works once, for five minutes.
            </p>
            <code class="link">{share.invitation.url}</code>
            <div class="row">
              <button class="btn" onclick={copyLink}>{copied ? 'Copied' : 'Copy link'}</button>
              <button class="btn" disabled={busy} onclick={() => run(api.cancelPairing)}>
                Cancel
              </button>
            </div>
          </div>
        </div>
      {:else}
        <div>
          <button class="btn" disabled={busy} onclick={() => run(api.newPairingCode)}>
            <Icon name="share" /> Add a phone or computer…
          </button>
          <button class="btn" disabled={busy} onclick={() => run(api.shareInviteDesktop)}>
            <Icon name="monitor" /> Pair another desktop…
          </button>
        </div>
        <p class="hint">
          A desktop paired this way becomes a desk of yours: the assistant can use its screen and
          keys while you sit at it.
        </p>
      {/if}

      <label class="check-row">
        <input
          type="checkbox"
          checked={share.allowRemoteUnlock}
          disabled={busy}
          onchange={(e) => run(() => api.setRemoteUnlock(e.currentTarget.checked))}
        />
        <span>
          <b>Let a connected computer unlock this vault</b>
          <small>
            With this off, the password has to be typed on this machine. Turn it off for a laptop
            you leave at home and unlock in the morning.
          </small>
        </span>
      </label>
    {/if}

    {#if share.devices.length > 0}
      <div class="devices">
        <span class="eyebrow">Computers that have paired</span>
        {#each share.devices as device (device.id)}
          <div class="device" class:stale={device.expired}>
            <Icon name="monitor" />
            <span class="what">
              <b>{device.name}</b>
              {#if device.desktop}<span class="desk-tag">desk</span>{/if}
              <small>
                {lastUsed(device)}
              </small>
            </span>
            <button
              class="btn danger"
              disabled={busy}
              onclick={() => run(() => api.revokeDevice(device.id))}
            >
              Revoke
            </button>
          </div>
        {/each}
      </div>
    {/if}

    <p class="caveat">
      A computer serving a vault can read it, because it is the one holding the key. That is a
      different trade from keeping a vault on a Postgres server, which only ever sees ciphertext.
      What crosses the network is encrypted with a certificate the other computer pins when it
      pairs.
    </p>
  </section>
{:else if app.remote}
  <!-- A window onto a server's vault: serving is the server's own. -->
  <section>
    <span class="eyebrow">Share on the network</span>
    <RemoteNote what="Sharing this vault" />
  </section>
{/if}

<style>
  .desk-tag {
    margin-left: 0.4rem;
    padding: 0 0.4rem;
    border-radius: 999px;
    border: 1px solid var(--border);
    font-size: var(--text-xs);
    color: var(--fg-muted);
  }

  /* This is the first section drawn in the Vault tab after the password
     section `SettingsView` itself draws, and that file's own
     `section + section` rule -- which spaces every other pair of sections in
     that tab -- only reaches literal sibling `<section>` tags written in
     that file, not a child component's. Without this, the two touched. */
  section {
    margin-top: var(--sp-6);
    /* And SettingsView's own column, which its scoped `section` rule does
       not reach into a child component to give. Without it the eyebrow ran
       on into the switch beside it. */
    display: flex;
    flex-direction: column;
    gap: var(--sp-3);
    min-width: 0;
  }

  .field-row {
    display: flex;
    align-items: center;
    gap: 0.5rem;
    font-size: var(--text-sm);
  }

  .field-row select {
    flex: 1;
    padding: 0.35rem 0.5rem;
    border: 1px solid var(--border);
    border-radius: var(--radius);
    background: var(--bg-raised);
    color: inherit;
    font: inherit;
  }

  .invite {
    display: flex;
    gap: 0.9rem;
    align-items: flex-start;
    padding: 0.75rem;
    border: 1px solid var(--border);
    border-radius: var(--radius);
  }

  .qr {
    flex: none;
    width: 132px;
    height: 132px;
    border-radius: 6px;
    overflow: hidden;
  }

  .qr :global(svg) {
    width: 100%;
    height: 100%;
    display: block;
  }

  .invite-what {
    display: flex;
    flex-direction: column;
    gap: 0.45rem;
    min-width: 0;
  }

  .link {
    display: block;
    overflow-wrap: anywhere;
    font-size: var(--text-xs);
    color: var(--fg-muted);
    background: var(--bg-sunken);
    padding: 0.35rem 0.45rem;
    border-radius: 4px;
  }

  .devices {
    display: flex;
    flex-direction: column;
    gap: 0.35rem;
  }

  .device {
    display: flex;
    align-items: center;
    gap: 0.6rem;
    padding: 0.45rem 0.55rem;
    border: 1px solid var(--border);
    border-radius: var(--radius);
  }

  .device.stale {
    opacity: 0.65;
  }

  .device .what {
    flex: 1;
    display: flex;
    flex-direction: column;
    min-width: 0;
  }

  .device small {
    color: var(--fg-muted);
    font-size: var(--text-xs);
  }

  .caveat {
    margin: 0;
    padding-top: 0.6rem;
    border-top: 1px solid var(--border);
    color: var(--fg-muted);
    font-size: var(--text-xs);
    line-height: 1.55;
  }

  .btn.danger:hover:not(:disabled) {
    color: var(--danger);
  }

  .row {
    display: flex;
    gap: 0.4rem;
  }

  .hint {
    margin: 0;
    font-size: var(--text-sm);
    line-height: var(--leading-normal);
    color: var(--fg-subtle);
    overflow-wrap: anywhere;
  }

  /* On a phone: the code over what it says, the buttons a finger's size,
     and a switch's row tall enough to press. */
  :global([data-phone]) .invite {
    flex-direction: column;
    align-items: stretch;
  }
  :global([data-phone]) .qr {
    align-self: center;
    width: min(220px, 100%);
    height: auto;
    aspect-ratio: 1;
  }
  :global([data-phone]) .row {
    flex-wrap: wrap;
  }
  :global([data-phone]) .check-row {
    min-height: 44px;
  }
  :global([data-phone]) .check-row input {
    width: 20px;
    height: 20px;
    margin-top: 1px;
  }
  :global([data-phone]) .field-row select {
    min-height: 44px;
  }
  :global([data-phone]) .device {
    flex-wrap: wrap;
  }
</style>
