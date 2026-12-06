<script lang="ts">
  // Inviting somebody to the server: the form, and then the one-time card.
  //
  // The administrator picks a sign-in name (the same rule as `jatayu users
  // invite`), a name to show, how long the code lasts and the address the
  // person will reach the server at -- by default the one this computer used,
  // which may be a name only this network knows, so it can be edited. The
  // server makes a code and keeps only a fingerprint of it; the card that
  // follows is the only time it is seen, and putting the card away drops it
  // from the page's state altogether.

  import { admin } from '../lib/admin.svelte'
  import {
    DEFAULT_INVITE_DAYS,
    MAX_INVITE_DAYS,
    handleProblem,
    inviteSentence,
    validDays,
    validHandle,
  } from '../lib/admin'
  import { focusOnMount } from '../lib/focus'
  import { app } from '../lib/state.svelte'

  let { onclose }: { onclose: () => void } = $props()

  const defaultHost = app.remote?.host ?? ''
  let handle = $state('')
  let name = $state('')
  let days = $state(DEFAULT_INVITE_DAYS)
  let host = $state(defaultHost)
  let copied = $state<'code' | 'link' | null>(null)

  const problem = $derived(handleProblem(handle))
  const ready = $derived(validHandle(handle) && validDays(days))

  async function submit(e: SubmitEvent) {
    e.preventDefault()
    if (!ready) return
    await admin.invite(handle, {
      displayName: name,
      days,
      host: host.trim() !== defaultHost ? host : undefined,
    })
  }

  async function copy(what: 'code' | 'link', text: string) {
    await navigator.clipboard.writeText(text)
    copied = what
    setTimeout(() => (copied = null), 2000)
  }

  function done() {
    admin.dismissInvite()
    onclose()
  }
</script>

{#if admin.invited}
  {@const made = admin.invited}
  <div class="card" role="region" aria-label="Invitation">
    <p class="who">Invitation for <b>@{made.handle}</b></p>
    <div class="code-row">
      <code class="code">{made.code}</code>
      <button class="btn btn-sm btn-outline" onclick={() => void copy('code', made.code)}>
        {copied === 'code' ? 'Copied' : 'Copy code'}
      </button>
    </div>
    {#if made.link}
      <div class="link-row">
        {#if made.qrSvg}
          <!-- eslint-disable-next-line svelte/no-at-html-tags -->
          <div class="qr">{@html made.qrSvg}</div>
        {/if}
        <div class="link-what">
          <code class="link">{made.link}</code>
          <div>
            <button
              class="btn btn-sm btn-outline"
              onclick={() => void copy('link', made.link ?? '')}
            >
              {copied === 'link' ? 'Copied' : 'Copy link'}
            </button>
          </div>
        </div>
      </div>
    {/if}
    <p class="hint">{inviteSentence(made)}</p>
    <div>
      <button class="btn btn-primary" onclick={done}>Done</button>
    </div>
  </div>
{:else}
  <form class="card" onsubmit={submit}>
    <label class="field-label" for="invite-handle">Sign-in name</label>
    <input
      id="invite-handle"
      class="field"
      bind:value={handle}
      placeholder="alma"
      autocomplete="off"
      autocapitalize="none"
      spellcheck="false"
      maxlength="40"
      use:focusOnMount
    />
    <p class="hint" class:bad={problem}>
      {problem ?? 'Lower-case letters, digits, dots, dashes and underscores. They sign in with it.'}
    </p>

    <label class="field-label" for="invite-name">Name to show</label>
    <input
      id="invite-name"
      class="field"
      bind:value={name}
      placeholder={handle || 'Alma'}
      autocomplete="off"
    />

    <label class="field-label" for="invite-days">The code works for (days)</label>
    <input
      id="invite-days"
      class="field days"
      type="number"
      min="1"
      max={MAX_INVITE_DAYS}
      bind:value={days}
    />

    <label class="field-label" for="invite-host">They reach this server at</label>
    <input id="invite-host" class="field" bind:value={host} autocomplete="off" spellcheck="false" />
    <p class="hint">
      The address goes in the link. If this computer reaches the server by a name only your network
      knows, give the one they will use.
    </p>

    {#if admin.error}<p class="error" role="alert">{admin.error}</p>{/if}
    <div class="buttons">
      <button class="btn" type="button" onclick={onclose}>Cancel</button>
      <button class="btn btn-primary" type="submit" disabled={!ready || admin.busy}>
        Make an invitation
      </button>
    </div>
  </form>
{/if}

<style>
  .card {
    display: flex;
    flex-direction: column;
    gap: var(--sp-2);
    padding: var(--sp-4);
    border: 1px solid var(--border);
    border-radius: var(--radius);
    background: var(--bg-raised);
    min-width: 0;
  }
  p {
    margin: 0;
  }
  .hint.bad {
    color: var(--danger);
  }
  .days {
    max-width: 120px;
  }
  .buttons {
    display: flex;
    justify-content: flex-end;
    gap: var(--sp-2);
    margin-top: var(--sp-2);
  }
  .code-row {
    display: flex;
    align-items: center;
    gap: var(--sp-3);
    flex-wrap: wrap;
  }
  .code {
    padding: var(--sp-2) var(--sp-3);
    border-radius: var(--radius-sm);
    background: var(--bg-sunken);
    font-family: var(--font-mono);
    font-size: var(--text-lg, 1.25rem);
    letter-spacing: 0.08em;
    user-select: text;
  }
  .link-row {
    display: flex;
    gap: var(--sp-4);
    align-items: flex-start;
    flex-wrap: wrap;
  }
  .qr {
    width: 168px;
    flex: none;
    background: #fff;
    border-radius: var(--radius-sm);
    overflow: hidden;
  }
  .qr :global(svg) {
    display: block;
    width: 100%;
    height: auto;
  }
  .link-what {
    display: flex;
    flex-direction: column;
    gap: var(--sp-2);
    min-width: 0;
    flex: 1;
  }
  .link {
    font-family: var(--font-mono);
    font-size: var(--text-xs);
    overflow-wrap: anywhere;
    user-select: text;
  }
</style>
