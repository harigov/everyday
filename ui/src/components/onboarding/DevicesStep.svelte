<script lang="ts">
  // Devices and people.
  //
  // Own devices: the same sharing panel Settings → Vault draws, mounted here,
  // so switching sharing on (which asks the system to confirm, as it does
  // there) and the five-minute pairing QR are one piece of code. People: the
  // administrator's invite sheet when this window holds the server's token,
  // and otherwise a guide, because the desktop cannot host a household
  // server itself.
  //
  // Both are about the computer that holds the vault, so a phone, a browser
  // or a window onto somebody else's server is told so instead.
  import { admin } from '../../lib/admin.svelte'
  import { isWeb, mobileShell } from '../../lib/api'
  import { app } from '../../lib/state.svelte'
  import { onboarding, type StepProps } from '../../lib/onboarding.svelte'
  import AdminInvite from '../AdminInvite.svelte'
  import SharePanel from '../SharePanel.svelte'
  import HouseholdGuide from './HouseholdGuide.svelte'

  let { done }: StepProps = $props()

  /** Chosen on the first screen, or ticked here now. */
  let wantDevices = $state(onboarding.devices)
  let inviting = $state(false)
  let busy = $state(false)

  /** This window is not on the computer that holds the vault. */
  const elsewhere = $derived(isWeb || mobileShell || app.remote !== null)
  const vaultPath = $derived(app.status?.path ?? '')

  async function next() {
    busy = true
    try {
      if (wantDevices !== onboarding.devices) await onboarding.save({ devices: wantDevices })
      await done()
    } finally {
      busy = false
    }
  }
</script>

<section class="step">
  <div class="part">
    <span class="eyebrow">Your other devices</span>
    {#if elsewhere}
      <p class="hint">
        Pairing your phone and other computers is done on the computer that holds your vault: open
        Settings → Vault → Share on the network there.
      </p>
    {:else}
      <label class="check-row">
        <input type="checkbox" bind:checked={wantDevices} />
        <span>
          <b>Use Jatayu from my phone and other computers</b>
          <small
            >Each one pairs once with a one-time code. They reach this computer; nothing is copied
            to them.</small
          >
        </span>
      </label>
      {#if wantDevices}
        <p class="hint">
          Turn sharing on below, then paste the link (or scan the code) in Jatayu on the other
          device. It works once and lasts five minutes; make another any time.
        </p>
        <div class="share"><SharePanel /></div>
      {/if}
    {/if}
  </div>

  {#if onboarding.household}
    <div class="part">
      <span class="eyebrow">Other people</span>
      {#if elsewhere && !admin.visible}
        <p class="hint">
          Sharing with other people is set up on the server itself. Whoever runs it can invite you
          and others from its Server page in Settings.
        </p>
      {:else if admin.visible}
        <p class="hint">
          This window is the administrator of its server. Invite someone and give them the code and
          link you are shown; the code is shown once.
        </p>
        <div>
          <button class="btn" onclick={() => (inviting = true)}>Invite someone</button>
        </div>
      {:else}
        <HouseholdGuide {vaultPath} />
      {/if}
    </div>
  {/if}

  <div class="save-row">
    <button class="btn btn-primary" disabled={busy} onclick={next}>Continue</button>
  </div>
</section>

{#if inviting}
  <AdminInvite onclose={() => (inviting = false)} />
{/if}

<style>
  .step {
    display: flex;
    flex-direction: column;
    gap: var(--sp-5);
  }

  .part {
    display: flex;
    flex-direction: column;
    gap: var(--sp-3);
  }

  .hint {
    margin: 0;
  }

  /* SharePanel draws its own heading and spacing for Settings; here the
     step's own heading is above it, so pull it up under it. */
  .share :global(section) {
    margin-top: 0;
  }

  .share {
    min-width: 0;
    overflow-x: auto;
  }

  :global([data-phone]) .check-row {
    min-height: 44px;
  }
  :global([data-phone]) .check-row > input {
    width: 20px;
    height: 20px;
  }
  :global([data-phone]) .step .btn {
    min-height: 44px;
  }
</style>
