<script lang="ts">
  // Settings → Vault → Security, on a shared server: "When the server
  // restarts".
  //
  // After a restart a person's vault is shut until one of their devices opens
  // it again, and a phone with the app closed is told nothing. If the
  // administrator has set up ntfy or email on the server, this is where a
  // person says how to reach them. What is sent is fixed -- that the server
  // restarted -- and never anything from their vault, which is why the server
  // can send it while the vault is shut.
  //
  // Hidden whenever there is nothing to set: nothing on the server is
  // switched on, the build has no such command (a phone's), or the server is
  // older. A failure to read is not worth a banner for a setting nobody asked
  // to see.

  import { onMount } from 'svelte'
  import { api } from '../lib/api'
  import { errorMessage } from '../lib/errors'
  import {
    plausibleEmail,
    testSentence,
    wakeOffered,
    type WakeChange,
    type WakeContact,
    type WakeTest,
  } from '../lib/wake'

  let contact = $state<WakeContact | null>(null)
  let busy = $state(false)
  let problem = $state<string | null>(null)
  let tested = $state<WakeTest | null>(null)
  let copied = $state(false)
  let email = $state('')

  onMount(() => {
    void api
      .wakeContact()
      .then((c) => {
        contact = c
        email = c.email ?? ''
      })
      .catch(() => {})
  })

  async function apply(run: () => Promise<WakeContact>) {
    busy = true
    problem = null
    tested = null
    try {
      contact = await run()
      email = contact.email ?? ''
    } catch (e) {
      problem = errorMessage(e)
    } finally {
      busy = false
    }
  }

  const change = (c: WakeChange) => apply(() => api.setWakeContact(c))

  async function test() {
    busy = true
    problem = null
    try {
      tested = await api.testWakeContact()
    } catch (e) {
      problem = errorMessage(e)
    } finally {
      busy = false
    }
  }

  async function copyTopic() {
    if (!contact?.ntfyTopic) return
    await navigator.clipboard.writeText(contact.ntfyTopic)
    copied = true
    setTimeout(() => (copied = false), 2000)
  }

  const emailChanged = $derived(email.trim() !== (contact?.email ?? ''))
  const emailOk = $derived(email.trim() === '' || plausibleEmail(email))
  const anyOn = $derived(!!contact?.ntfyTopic || !!contact?.email)
</script>

{#if contact && wakeOffered(contact)}
  <section aria-labelledby="wake-head">
    <h3 class="eyebrow" id="wake-head">When the server restarts</h3>
    <p class="hint">
      If {contact.serverName} restarts and your vault is still locked, Jatayu can tell you.
    </p>

    {#if contact.ntfyAvailable}
      <label class="check-row">
        <input
          type="checkbox"
          checked={!!contact.ntfyTopic}
          disabled={busy}
          onchange={(e) => void change({ ntfy: e.currentTarget.checked })}
        />
        <span>
          <b>Notify me with ntfy</b>
          <small>A message on your phone, through the ntfy app, even when Jatayu is closed.</small>
        </span>
      </label>
      {#if contact.ntfyTopic}
        <div class="topic">
          <code>{contact.ntfyTopic}</code>
          <button class="btn btn-sm btn-outline" onclick={copyTopic}>
            {copied ? 'Copied' : 'Copy'}
          </button>
          <button
            class="btn btn-sm btn-outline"
            disabled={busy}
            onclick={() => void apply(() => api.rotateWakeTopic())}
          >
            New topic
          </button>
        </div>
        <p class="hint">
          Open the ntfy app, {contact.ntfyServer
            ? `add the server ${contact.ntfyServer}`
            : 'add the server your administrator named'}, and subscribe to this topic. Keep it to
          yourself: anyone who knows it can read these messages. A new topic ends the old one.
        </p>
      {/if}
    {/if}

    {#if contact.emailAvailable}
      <form
        class="email"
        onsubmit={(e) => {
          e.preventDefault()
          if (emailOk && emailChanged) void change({ email: email.trim() })
        }}
      >
        <label class="field-label" for="wake-email">Email me at</label>
        <div class="row">
          <input
            id="wake-email"
            class="field"
            type="email"
            autocomplete="email"
            placeholder="you@example.com"
            bind:value={email}
            disabled={busy}
          />
          <button
            class="btn btn-sm btn-outline"
            type="submit"
            disabled={busy || !emailChanged || !emailOk}
          >
            {email.trim() === '' && contact.email ? 'Clear' : 'Save'}
          </button>
        </div>
        {#if !emailOk}<p class="hint">That does not look like an email address.</p>{/if}
      </form>
    {/if}

    <div class="row">
      <button class="btn btn-sm btn-outline" disabled={busy || !anyOn} onclick={test}>
        Send a test
      </button>
      {#if tested}<span class="hint" role="status">{testSentence(tested.outcomes)}</span>{/if}
    </div>
    {#if problem}<p class="error">{problem}</p>{/if}

    <p class="hint">
      These messages say only that the server restarted. They never contain anything from your
      vault.
    </p>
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
  .topic,
  .row {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--sp-2);
  }
  .email {
    display: flex;
    flex-direction: column;
    gap: var(--sp-1);
  }
  .email .field {
    flex: 1;
    min-width: 200px;
  }
  code {
    padding: var(--sp-1) var(--sp-2);
    border-radius: 4px;
    background: var(--bg-sunken);
    color: var(--fg-muted);
    font-family: var(--font-mono);
    font-size: var(--text-xs);
    overflow-wrap: anywhere;
    user-select: text;
  }
</style>
