<script lang="ts">
  // Settings → Connections: the other services the assistant can use, each
  // through that service's MCP server.
  //
  // A platform setting rather than any app's: a connection serves the
  // assistant in every app, and what it may do is decided here once, tool by
  // tool, rather than wherever it happens to be asked. See
  // `docs/plans/connections.md`.
  //
  // Three screens in one tab, swapped in place the way a page of Settings
  // drills down: the list, the add form, and one connection's detail. The
  // list and the shared look of all three live here; the add form, the
  // detail, the fields they share and the tool list are their own files.
  //
  // The styles only the children use -- captions, the status pill -- are
  // written once below under `.conn`, as `:global` rules, so five files do
  // not each carry a copy that drifts. Switches, the segmented choice and the
  // spinner are the shared ones in app.css.
  //
  // A connection to a service that runs helpers -- Paseo's coding agents --
  // offers to follow them under its row: a background job that watches them
  // and says, through the notices router, when one finishes, fails or needs
  // the person. See `docs/plans/notices.md`, "Following helpers".

  import { onMount } from 'svelte'
  import { api } from '../lib/api'
  import { connections } from '../lib/connections.svelte'
  import { quietly } from '../lib/errors'
  import { isLive, jobs } from '../lib/jobs.svelte'
  import { notices } from '../lib/notices.svelte'
  import { panels } from '../lib/panels.svelte'
  import { closesOnBack } from '../lib/phone.svelte'
  import { inTopBar } from '../lib/topbar.svelte'
  import { statusLabel, transportSummary } from '../lib/connections'
  import { plural } from '../lib/format'
  import type { ConnectionId, ConnectionView, Job } from '../lib/types'
  import ConnectionAdd from './ConnectionAdd.svelte'
  import ConnectionDetail from './ConnectionDetail.svelte'
  import EmptyState from './EmptyState.svelte'
  import Icon from './Icon.svelte'
  import Loading from './Loading.svelte'

  // Loading, and reloading while this is open, last as long as the pane.
  // The jobs are read too, for which connections' helpers are followed.
  onMount(() => {
    void jobs.start()
    void readFollows()
    return connections.watch()
  })

  /**
   * The follow jobs still going, read on their own. The jobs list holds
   * only the newest hundred, and a follow job never ends by itself, so an
   * old one falls off that list while it still follows -- and the row would
   * offer to follow again what is being followed.
   */
  let liveFollows = $state<Job[]>([])

  async function readFollows() {
    if (!jobs.enabled) return
    try {
      const live = await api.jobs({ statuses: ['queued', 'running', 'waiting'] })
      liveFollows = live.filter((j) => j.kind.type === 'follow')
    } catch (e) {
      // Only the "Following" line rests on it; the jobs list still answers.
      await quietly(e)
    }
  }

  type Screen =
    { kind: 'list' } | { kind: 'add' } | { kind: 'detail'; id: ConnectionId; fresh: boolean }
  let screen = $state<Screen>({ kind: 'list' })

  // On a phone, back goes from the form or one connection to the list.
  closesOnBack(
    () => screen.kind !== 'list',
    () => (screen = { kind: 'list' }),
  )

  // The form and a connection are pages over the list, with the way back in a
  // phone's top bar. A connection says its own name in large type.
  inTopBar(() =>
    screen.kind === 'list'
      ? null
      : {
          back: { label: 'Connections', run: () => (screen = { kind: 'list' }) },
          title: screen.kind === 'add' ? 'Add connection' : undefined,
        },
  )

  function added(v: ConnectionView) {
    screen = { kind: 'detail', id: v.connection.id, fresh: true }
  }

  /**
   * Whether a connection's server is a service with helpers to follow.
   *
   * The same test as `helper_spec` in `jatayu_core::connection`: the name
   * the server gave itself when it was reached -- never the preset, which a
   * person may change -- and the two tools following needs, listing helpers
   * and passing words on. Paseo's agent daemon is the one service so far.
   */
  function hasHelpers(v: ConnectionView): boolean {
    const tools = new Set(v.state.tools.map((t) => t.name))
    return (
      v.state.server?.name === 'agent-mcp' &&
      tools.has('list_agents') &&
      tools.has('send_agent_prompt')
    )
  }

  /**
   * Whether a follow job that has not stopped follows this connection. A
   * follow job names its connection as Settings shows it, which the service
   * matches without minding case or spaces at the ends -- so this does too.
   *
   * The jobs list's copy of a job is the newer one when it has it -- a stop
   * pressed under What it did lands there -- and the follow jobs read on
   * their own fill in the ones too old for the list.
   */
  function following(v: ConnectionView): boolean {
    const name = v.connection.name.trim().toLowerCase()
    const listed = new Set(jobs.jobs.map((j) => j.id))
    return [...jobs.jobs, ...liveFollows.filter((j) => !listed.has(j.id))].some(
      (j) =>
        j.kind.type === 'follow' &&
        isLive(j) &&
        (j.kind.connection.trim().toLowerCase() === name || j.kind.connection === v.connection.id),
    )
  }

  /** Connections whose Follow is under way, so a double press does nothing. */
  let starting = $state(new Set<ConnectionId>())

  async function follow(v: ConnectionView) {
    const id = v.connection.id
    if (starting.has(id)) return
    starting = new Set(starting).add(id)
    try {
      // Puts the job in the jobs store too, so "Following" shows at once
      // rather than when its change comes round.
      await notices.follow(id)
    } finally {
      starting.delete(id)
      starting = new Set(starting)
    }
  }

  /** What the list says under a name: the service it is, and where it goes. */
  function subtitle(v: ConnectionView): string {
    const preset = connections.presets.find((p) => p.key === v.connection.preset)
    const where = transportSummary(v.connection.transport)
    const tools = v.state.tools.length
    const line = preset ? `${preset.name} · ${where}` : where
    return tools > 0 ? `${line} · ${plural(tools, 'tool')}` : line
  }
</script>

<div class="conn">
  {#if screen.kind === 'add'}
    <ConnectionAdd onadded={added} oncancel={() => (screen = { kind: 'list' })} />
  {:else if screen.kind === 'detail'}
    {#key screen.id}
      <ConnectionDetail
        id={screen.id}
        fresh={screen.fresh}
        onclose={() => (screen = { kind: 'list' })}
      />
    {/key}
  {:else}
    <section class="list">
      <!-- No title of its own: the page already has one. -->
      <div class="head">
        <p class="hint lead">
          Let the assistant use other services you have an account with: search a chat, file an
          issue, look through a drive. What it may do is set per tool, inside each connection.
        </p>
        {#if connections.view && connections.connections.length > 0}
          <button class="btn btn-primary" onclick={() => (screen = { kind: 'add' })}>
            <Icon name="plus" size={13} /> Add connection
          </button>
        {/if}
      </div>
      <details class="hint how">
        <summary>How this works</summary>
        <p>
          Each connection is one account on a service that offers its tools to assistants (an “MCP
          server”), so the same service can be connected twice.
        </p>
      </details>

      {#if connections.error}<p class="error" role="alert">{connections.error}</p>{/if}

      {#if !connections.view}
        <Loading centred />
      {:else if connections.connections.length === 0}
        <EmptyState lead="Nothing is connected yet" centred={false}>
          {#snippet note()}
            Add one to let the assistant reach a service you use.
          {/snippet}
          {#snippet action()}
            <button class="btn btn-primary" onclick={() => (screen = { kind: 'add' })}>
              <Icon name="plus" size={13} /> Add connection
            </button>
          {/snippet}
        </EmptyState>
      {:else}
        <ul class="rows">
          {#each connections.connections as v (v.connection.id)}
            {@const busy = connections.busy[v.connection.id]}
            <li>
              <button
                class="list-row row"
                onclick={() => (screen = { kind: 'detail', id: v.connection.id, fresh: false })}
              >
                <span class="main">
                  <span class="name">{v.connection.name}</span>
                  <span class="sub">{subtitle(v)}</span>
                </span>
                {#if busy}<span class="spinner" role="status" aria-label="Working"></span>{/if}
                <span class="status tone-{v.status}">
                  <span class="dot"></span>{statusLabel(v.status)}
                </span>
              </button>
              <!-- Beside the row rather than in it: the row is a button that
                   opens the connection, and a button cannot hold another. -->
              {#if hasHelpers(v) && jobs.enabled && (v.connection.enabled || following(v))}
                <div class="follow">
                  {#if following(v)}
                    <span class="following">Following</span>
                    <span class="why">
                      You are told when one of its agents finishes, fails or needs you. Stop it
                      under
                      <button class="link" onclick={() => panels.openSettings('runs')}>
                        What it did</button
                      >.
                    </span>
                  {:else}
                    <span class="why">
                      Jatayu can watch its agents and tell you when one finishes, fails or needs
                      you, wherever you are.
                    </span>
                    <button
                      class="btn btn-outline btn-sm"
                      disabled={starting.has(v.connection.id)}
                      aria-label="Follow the agents on {v.connection.name}"
                      onclick={() => void follow(v)}
                    >
                      Follow its agents
                    </button>
                  {/if}
                </div>
              {/if}
            </li>
          {/each}
        </ul>
      {/if}
    </section>
  {/if}
</div>

<style>
  .conn {
    display: flex;
    flex-direction: column;
    min-width: 0;
  }
  .list {
    display: flex;
    flex-direction: column;
    gap: var(--sp-3);
    min-width: 0;
  }
  .head {
    display: flex;
    align-items: flex-start;
    justify-content: space-between;
    gap: var(--sp-3);
  }
  .head .hint {
    margin: 0;
  }
  .head .btn {
    flex: none;
  }
  .how summary {
    cursor: pointer;
    font-weight: 600;
  }
  .how p {
    margin: var(--sp-2) 0 0;
  }
  .list > .hint {
    margin: 0;
  }
  .lead {
    color: var(--fg-muted);
  }

  .rows {
    display: flex;
    flex-direction: column;
    gap: 2px;
    margin: 0;
    padding: 0;
    list-style: none;
  }
  /* `.list-row` is the card; this is what sits inside one here. It is drawn
     the full width of the column rather than inset, since nothing around it
     is a list's own gutter. */
  .row {
    display: flex;
    align-items: center;
    gap: var(--sp-3);
    width: 100%;
    margin-inline: 0;
    min-height: var(--row-h);
    padding: var(--sp-2) var(--sp-3);
  }
  .main {
    display: flex;
    flex: 1;
    flex-direction: column;
    min-width: 0;
  }
  .name {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: var(--text-base);
    font-weight: 550;
    color: var(--fg);
  }
  .sub {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: var(--text-xs);
    color: var(--fg-faint);
  }

  /* Following a connection's helpers: one line under its row, set in to
     where the row's own text starts. */
  .follow {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--sp-1) var(--sp-3);
    padding: 0 var(--sp-3) var(--sp-2);
  }
  .follow .why {
    flex: 1;
    min-width: 12rem;
    font-size: var(--text-xs);
    color: var(--fg-subtle);
    line-height: var(--leading-normal);
  }
  .follow .btn {
    flex: none;
  }
  .following {
    flex: none;
    font-size: var(--text-sm);
    font-weight: 600;
    color: color-mix(in oklab, var(--success) 80%, var(--fg));
  }

  /* ── Shared by this tab's other files ──────────────────────────────── */

  /* A caption over a field -- not app.css's `.field-label`, which sits in a
     block layout and carries a bottom margin the stacked fields here space
     with `gap` instead. */
  .conn :global(.setting) {
    display: flex;
    flex-direction: column;
    gap: var(--sp-2);
    min-width: 0;
  }
  .conn :global(.caption) {
    display: flex;
    align-items: center;
    font-size: var(--text-sm);
    font-weight: 550;
    color: var(--fg-muted);
  }
  .conn :global(.pair) {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(200px, 1fr));
    gap: var(--sp-3);
    min-width: 0;
  }
  .conn :global(.mono) {
    font-family: var(--font-mono);
    font-size: var(--text-sm);
  }
  .conn :global(.problem) {
    margin: 0;
    font-size: var(--text-sm);
    line-height: var(--leading-normal);
    color: var(--danger);
    overflow-wrap: anywhere;
  }
  .conn :global(.hint) {
    overflow-wrap: anywhere;
  }

  /* A text-only action inside a line of settings: Remove, Reset, Show more. */
  .conn :global(.link) {
    flex: none;
    color: var(--accent);
    font-size: var(--text-sm);
    font-weight: 550;
  }
  .conn :global(.link:hover) {
    text-decoration: underline;
  }
  .conn :global(.link:disabled) {
    opacity: 0.5;
    text-decoration: none;
  }

  .conn :global(.more > summary) {
    cursor: pointer;
    font-size: var(--text-sm);
    color: var(--fg-muted);
  }
  .conn :global(.more-body) {
    display: flex;
    flex-direction: column;
    gap: var(--sp-3);
    margin-top: var(--sp-3);
  }

  /* How a connection is doing, in the theme's own colours. */
  .conn :global(.status) {
    display: inline-flex;
    flex: none;
    align-items: center;
    gap: 6px;
    font-size: var(--text-sm);
    color: var(--fg-subtle);
  }
  .conn :global(.status .dot) {
    flex: none;
    width: 7px;
    height: 7px;
    border-radius: 50%;
    background: var(--fg-faint);
  }
  .conn :global(.status.tone-ready .dot) {
    background: var(--success);
  }
  .conn :global(.status.tone-ready) {
    color: color-mix(in oklab, var(--success) 80%, var(--fg));
  }
  .conn :global(.status.tone-needsSignIn .dot),
  .conn :global(.status.tone-needsSetup .dot) {
    background: var(--warning);
  }
  .conn :global(.status.tone-needsSignIn),
  .conn :global(.status.tone-needsSetup) {
    color: color-mix(in oklab, var(--warning) 80%, var(--fg));
  }
  .conn :global(.status.tone-error .dot) {
    background: var(--danger);
  }
  .conn :global(.status.tone-error) {
    color: var(--danger);
  }
</style>
