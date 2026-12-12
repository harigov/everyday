<script lang="ts">
  // Looking at a vault on another computer.
  //
  // The link is what somebody copied from that machine's settings, or scanned
  // off its screen. It carries three things: where to dial, a one-time code,
  // and the fingerprint of the certificate to pin — so the check that this is
  // the right computer happens before anything secret is sent.
  //
  // The honest limit is stated here rather than discovered on a train: there is
  // no offline mode. A client keeps no copy of the vault, which is the whole
  // point of the arrangement, so it can do nothing at all without a route to
  // the machine that holds it.
  import { app } from '../lib/state.svelte'
  import { api, hasShell, isMock, mobileShell } from '../lib/api'
  import type { FoundServer } from '../lib/types'
  import { foundServerLink } from './onboarding/setup-helpers'
  import { friendlyDate } from '../lib/format'
  import { isoDate } from '../lib/time'
  import { isPairingLink, parseEnrollLink } from '../lib/pairing'
  import Icon from './Icon.svelte'

  /** Drawn in Settings → Vault → Sharing rather than on the setup screen: a
   *  computer that already has a vault of its own, which the setup screen
   *  is never shown to. Headed like the sections beside it there. */
  let { inSettings = false }: { inSettings?: boolean } = $props()

  let link = $state('')
  let busy = $state(false)

  /**
   * Which way in. A personal computer is paired with a code carried in the
   * link; a server holding several people's vaults signs a person in by
   * name, or lets an invited person join. The app cannot tell which it is
   * dialling until it has dialled, and a link to either looks the same, so the
   * two other ways are offered as plain links under the field rather than
   * guessed at.
   */
  let way = $state<'pair' | 'login' | 'join'>('pair')
  let user = $state('')
  let password = $state('')
  let repeat = $state('')
  let invite = $state('')
  /** The vault's password, which pairing asks for as well as the code: a
   *  link on its own does not add a vault. Its own field rather than the
   *  sign-in's, so switching between the two ways keeps neither. Not
   *  required here: a vault made without a password asks for none, and the
   *  other computer says so when one is missing. */
  let vaultPassword = $state('')
  /** This computer is a desk of theirs: the assistant may use its screen and
   *  keys while they sit at it. On for the desktop app, which is one; off for
   *  a phone. */
  let desk = $state(hasShell && !mobileShell)

  // Servers found nearby. Asking is a few seconds of looking, so it starts
  // when the screen opens and the list fills in; it never connects by itself.
  const canFind = (hasShell && !mobileShell) || isMock
  let looking = $state(canFind)
  let found = $state<FoundServer[]>([])
  /** The found server picked, and the code shown on that computer for it. */
  let picked = $state<FoundServer | null>(null)
  let code = $state('')
  /** A server found on the local network that was tapped: only a claim (see
   *  `pick`), so it gets a note and the pairing link field, nothing else. */
  let unverified = $state<FoundServer | null>(null)
  let linkInput = $state<HTMLInputElement>()

  if (canFind) {
    void api
      .findServers()
      .then((list) => (found = list))
      .catch(() => {})
      .finally(() => (looking = false))
  }

  function pick(server: FoundServer) {
    code = ''
    unverified = null
    if (server.via !== 'tailnet') {
      // Only your own tailnet machines (same Tailscale user, untagged, not
      // shared in) are vouched for; another person's, a tagged server or a
      // shared-in device is treated like the local network.
      // Anybody on the same Wi-Fi can announce a "My Vault" with a certificate
      // of their own, and pinning the fingerprint the probe saw would send the
      // one-time code (or a person's password) to them. Only a link copied
      // from the real computer carries a fingerprint that can be trusted, so
      // nothing is built from the probe: say so and ask for the link.
      picked = null
      link = ''
      way = 'pair'
      unverified = server
      linkInput?.focus()
      return
    }
    if (server.multiUser) {
      // A household server is joined or signed in to, with the fields below.
      picked = null
      link = foundServerLink(server)
      way = 'login'
      password = ''
      repeat = ''
    } else {
      picked = server
      link = ''
      way = 'pair'
    }
  }

  /** What Connect sends: the picked server's link with the typed code, or
   *  whatever was pasted. */
  const pairLink = $derived(picked ? foundServerLink(picked, code) : link.trim())
  const ready = $derived(isPairingLink(link))
  const pairReady = $derived(picked ? code.trim().length > 0 : ready)
  const loginReady = $derived(ready && user.trim().length > 0 && password.length > 0)
  const joinProblem = $derived.by(() => {
    if (password.length > 0 && password.length < 8) return 'Use at least 8 characters.'
    if (repeat && password !== repeat) return 'The two passwords are not the same.'
    return null
  })
  const joinReady = $derived(
    ready && invite.trim().length > 0 && password.length >= 8 && password === repeat,
  )

  /** An invitation link pasted in: it is for joining, and it carries the
   *  code and the name, so the join form is ready without retyping. */
  function linkChanged() {
    picked = null
    unverified = null
    const enroll = parseEnrollLink(link)
    if (!enroll) return
    way = 'join'
    if (enroll.code) invite = enroll.code
    if (enroll.user) user = enroll.user
  }

  function choose(next: 'pair' | 'login' | 'join') {
    way = next
    password = ''
    repeat = ''
  }

  async function signIn() {
    if (!loginReady || busy) return
    busy = true
    try {
      await app.connectRemoteLogin(link.trim(), user.trim(), password, desk)
    } finally {
      password = ''
      busy = false
    }
  }

  async function join() {
    if (!joinReady || busy) return
    busy = true
    try {
      await app.enrollRemote(link.trim(), invite.trim(), password, desk)
    } finally {
      password = ''
      repeat = ''
      busy = false
    }
  }

  const known = $derived(app.remotes)

  async function connect() {
    if (!pairReady || busy) return
    busy = true
    try {
      await app.connectRemote(pairLink, vaultPassword)
    } finally {
      vaultPassword = ''
      busy = false
    }
  }

  async function reconnect(id: string) {
    busy = true
    try {
      await app.reconnectRemote(id)
    } finally {
      busy = false
    }
  }
</script>

<section class="connect" class:in-settings={inSettings}>
  {#if inSettings}
    <span class="eyebrow">Use a vault on another computer</span>
  {:else}
    <h2>{mobileShell ? 'Connect to your computer' : 'Use a vault on another computer'}</h2>
  {/if}
  <p class="lead">
    Open <strong>Settings → Vault → Share on the network</strong> on the computer that holds your vault,
    then paste the link it shows here.
  </p>
  {#if inSettings}
    <p class="lead">
      This window then shows that vault instead of this one, which it closes -- and stops sharing --
      until you choose <strong>Stop using the other computer</strong> in the command palette.
    </p>
  {/if}

  {#if known.length > 0}
    <ul class="known">
      {#each known as connection (connection.id)}
        <li>
          <button class="row" onclick={() => reconnect(connection.id)} disabled={busy}>
            <Icon name="monitor" />
            <span class="what">
              <span class="name">{connection.name}</span>
              <!-- `paired` is an instant; friendlyDate wants a day, and given
                   the instant it drew an invalid date and threw, taking the
                   whole list down with it. -->
              <span class="host"
                >{connection.host} · paired {friendlyDate(
                  isoDate(new Date(connection.paired)),
                )}</span
              >
            </span>
          </button>
          <button
            class="forget"
            onclick={() => app.forgetRemote(connection.id)}
            disabled={busy}
            title="Forget this computer">Forget</button
          >
        </li>
      {/each}
    </ul>
  {/if}

  {#if canFind && (looking || found.length > 0)}
    <div class="nearby">
      <span class="eyebrow">Found nearby</span>
      {#if looking}
        <p class="lead">Looking nearby…</p>
      {/if}
      {#each found as server (server.fingerprint + server.host)}
        <button
          class="row"
          class:picked={(picked ?? unverified)?.host === server.host}
          onclick={() => pick(server)}
          disabled={busy}
        >
          <Icon name="monitor" />
          <span class="what">
            <span class="name">{server.name}</span>
            <span class="host"
              ><span class="addr">{server.host}</span> · {server.via === 'tailnet'
                ? 'on your tailnet'
                : server.via === 'tailnet-other'
                  ? "on someone else's tailnet device"
                  : 'on this network'}</span
            >
            {#if server.multiUser || server.locked}
              <span class="badges">
                {#if server.multiUser}<span class="badge">Household server</span>{/if}
                {#if server.locked}<span class="badge">Locked</span>{/if}
              </span>
            {/if}
          </span>
        </button>
      {/each}
    </div>
  {/if}

  {#if unverified}
    <p class="lead" role="status">
      <strong>{unverified.name}</strong> was found on this network, but anybody on the same Wi-Fi
      could pretend to be it. To connect safely, copy the pairing link from that computer (<strong
        >Settings → Vault → Share on the network</strong
      >) and paste it below.
    </p>
  {/if}

  {#if picked}
    <p class="lead">
      <strong>{picked.name}</strong> is ready to be paired with. On that computer, open
      <strong>Settings → Vault → Share on the network</strong> and choose
      <strong>Add a phone or computer</strong>; type the code it shows.
    </p>
    <label class="linkfield">
      <span>Code shown on that computer</span>
      <input
        type="text"
        bind:value={code}
        placeholder="The one-time code"
        spellcheck="false"
        autocomplete="off"
        autocapitalize="none"
        disabled={busy}
        onkeydown={(e) => e.key === 'Enter' && connect()}
      />
    </label>
  {/if}

  <label class="linkfield">
    <span>Pairing link</span>
    <input
      type="text"
      bind:value={link}
      bind:this={linkInput}
      oninput={linkChanged}
      placeholder="jatayu://pair?host=…"
      spellcheck="false"
      autocomplete="off"
      disabled={busy}
      onkeydown={(e) => e.key === 'Enter' && connect()}
    />
  </label>

  {#if way === 'pair'}
    <label class="linkfield">
      <span>That vault's password</span>
      <input
        type="password"
        bind:value={vaultPassword}
        placeholder="Leave empty if it has none"
        autocomplete="current-password"
        disabled={busy}
        onkeydown={(e) => e.key === 'Enter' && connect()}
      />
    </label>
    <button class="primary" onclick={connect} disabled={!pairReady || busy}>
      {busy ? 'Connecting…' : 'Connect'}
    </button>
    <p class="ways">
      On a server shared by several people?
      <button class="linkish" onclick={() => choose('login')}>Sign in with a name instead</button>
      or
      <button class="linkish" onclick={() => choose('join')}>join with an invitation</button>.
    </p>
  {:else if way === 'login'}
    <form
      class="way"
      onsubmit={(e) => {
        e.preventDefault()
        void signIn()
      }}
    >
      <h3>Sign in</h3>
      <label class="linkfield">
        <span>Your name on the server</span>
        <input
          type="text"
          bind:value={user}
          autocomplete="username"
          spellcheck="false"
          autocapitalize="none"
          disabled={busy}
        />
      </label>
      <label class="linkfield">
        <span>Password</span>
        <input
          type="password"
          bind:value={password}
          autocomplete="current-password"
          disabled={busy}
        />
      </label>
      <label class="check-row">
        <input type="checkbox" bind:checked={desk} />
        <span>
          <b>This computer is a desk of mine</b>
          <small>The assistant may use its screen and keys while I am sitting at it.</small>
        </span>
      </label>
      <button class="primary" type="submit" disabled={!loginReady || busy}>
        {busy ? 'Signing in…' : 'Sign in'}
      </button>
      <p class="ways">
        <button type="button" class="linkish" onclick={() => choose('pair')}
          >Pair with a code</button
        >
        or
        <button type="button" class="linkish" onclick={() => choose('join')}>
          join with an invitation</button
        >.
      </p>
    </form>
  {:else}
    <form
      class="way"
      onsubmit={(e) => {
        e.preventDefault()
        void join()
      }}
    >
      <h3>Join with an invitation</h3>
      <label class="linkfield">
        <span>Invitation code</span>
        <input
          type="text"
          bind:value={invite}
          spellcheck="false"
          autocomplete="off"
          autocapitalize="none"
          disabled={busy}
        />
      </label>
      <label class="linkfield">
        <span>Choose a password</span>
        <input type="password" bind:value={password} autocomplete="new-password" disabled={busy} />
      </label>
      <label class="linkfield">
        <span>Repeat the password</span>
        <input type="password" bind:value={repeat} autocomplete="new-password" disabled={busy} />
      </label>
      <p class="lead">
        {#if joinProblem}{joinProblem}{:else}At least 8 characters.{/if}
        This password locks your vault, and the server does not keep it. Forget it and the recovery code
        you are shown next is the only other way in.
      </p>
      <label class="check-row">
        <input type="checkbox" bind:checked={desk} />
        <span>
          <b>This computer is a desk of mine</b>
          <small>The assistant may use its screen and keys while I am sitting at it.</small>
        </span>
      </label>
      <button class="primary" type="submit" disabled={!joinReady || busy}>
        {busy ? 'Joining…' : 'Join'}
      </button>
      <p class="ways">
        <button type="button" class="linkish" onclick={() => choose('pair')}
          >Pair with a code</button
        >
        or
        <button type="button" class="linkish" onclick={() => choose('login')}
          >sign in with a name</button
        >.
      </p>
    </form>
  {/if}

  <p class="caveat">
    Nothing is copied to this {mobileShell ? 'phone' : 'computer'}. Your entries, your key and your
    search index stay on the machine that holds them, so this {mobileShell ? 'phone' : 'window'} shows
    nothing at all when that machine is unreachable.
  </p>
</section>

<style>
  .connect {
    display: flex;
    flex-direction: column;
    gap: 0.9rem;
    max-width: 30rem;
  }

  /* Spaced from the panel above it as SharePanel spaces itself: Settings'
     own `section + section` rule does not reach a child component's. */
  .connect.in-settings {
    margin-top: var(--sp-6);
    gap: var(--sp-3);
    min-width: 0;
  }

  h2 {
    margin: 0;
    font-size: var(--text-lg);
    font-weight: 600;
  }

  .lead,
  .caveat {
    margin: 0;
    color: var(--fg-muted);
    font-size: var(--text-sm);
    line-height: 1.55;
  }

  .caveat {
    border-top: 1px solid var(--border);
    padding-top: 0.75rem;
  }

  .known {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 0.35rem;
  }

  .known li {
    display: flex;
    align-items: center;
    gap: 0.35rem;
  }

  .row {
    flex: 1;
    display: flex;
    align-items: center;
    gap: 0.6rem;
    padding: 0.55rem 0.7rem;
    border: 1px solid var(--border);
    border-radius: var(--radius);
    background: var(--bg-raised);
    text-align: left;
    cursor: pointer;
  }

  .row:hover:not(:disabled) {
    border-color: var(--accent);
  }

  .what {
    display: flex;
    flex: 1;
    flex-direction: column;
    min-width: 0;
  }

  .name {
    font-weight: 600;
  }

  .host {
    color: var(--fg-muted);
    font-size: var(--text-xs);
  }

  .nearby {
    display: flex;
    flex-direction: column;
    gap: 0.35rem;
  }

  .row.picked {
    border-color: var(--accent);
  }

  .badge {
    flex: none;
    padding: 0 0.45rem;
    border: 1px solid var(--border);
    border-radius: 999px;
    color: var(--fg-muted);
    font-size: var(--text-xs);
  }

  .forget {
    padding: 0.4rem 0.6rem;
    border: none;
    background: none;
    color: var(--fg-muted);
    font-size: var(--text-xs);
    cursor: pointer;
  }

  .forget:hover:not(:disabled) {
    color: var(--danger);
  }

  /* Not `.field`: that is app.css's text box (a height, a border, a fill),
     and on this label it drew a box round the caption with the input
     spilling out of it and over the Connect button. */
  .linkfield {
    display: flex;
    flex-direction: column;
    gap: 0.3rem;
    font-size: var(--text-sm);
  }

  .linkfield input {
    padding: 0.5rem 0.6rem;
    border: 1px solid var(--border);
    border-radius: var(--radius);
    background: var(--bg-raised);
    color: inherit;
    font-family: var(--font-mono, monospace);
    font-size: var(--text-sm);
  }

  .way {
    display: flex;
    flex-direction: column;
    gap: 0.75rem;
  }

  .way h3 {
    margin: 0;
    font-size: var(--text-md, 1rem);
    font-weight: 600;
  }

  .ways {
    margin: 0;
    color: var(--fg-muted);
    font-size: var(--text-xs);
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

  .primary {
    align-self: flex-start;
    padding: 0.5rem 1.1rem;
    border: none;
    border-radius: var(--radius);
    background: var(--accent);
    color: var(--fg-on-accent);
    font-weight: 600;
    cursor: pointer;
  }

  .primary:disabled {
    opacity: 0.5;
    cursor: default;
  }

  /* A phone: fields at the size that keeps iOS from zooming into them (a
     rule here beats the shared one), and every press a finger wide. The
     button spans the card, the way a form's one action does on a phone. */
  :global([data-phone]) .connect {
    max-width: none;
  }
  :global([data-phone]) .linkfield input {
    min-height: 48px;
    font-size: max(16px, 1em);
  }
  :global([data-phone]) .primary {
    align-self: stretch;
    min-height: 48px;
  }
  :global([data-phone]) .row {
    min-height: 56px;
  }
  :global([data-phone]) .forget {
    min-width: 64px;
    min-height: 48px;
    font-size: var(--text-sm);
  }
  :global([data-phone]) .host {
    overflow-wrap: normal;
  }
  :global([data-phone]) .addr {
    white-space: nowrap;
  }
  :global([data-phone]) .badges {
    display: flex;
    flex-wrap: wrap;
    gap: var(--sp-1);
    margin-top: 2px;
  }
</style>
