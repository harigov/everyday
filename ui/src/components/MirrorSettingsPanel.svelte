<script lang="ts">
  // Settings → Files → "On this computer": a copy of the person's files on
  // this computer, kept in step with the server.
  //
  // Shown only for a connection to a server, and off until the switch is
  // turned on -- it is this computer's choice, per connection, and nothing
  // about it is set on the server. The engine is the desktop shell's; this
  // draws its status and saves what is changed as it is changed.
  //
  // The honest sentence is always on the page: on a server a person's files
  // are sealed, but the copy here is ordinary files, readable by anyone who
  // can open this account on this computer. Files removed on the server wait
  // in a trash folder inside the copy for thirty days, and a pass that would
  // remove a great many at once holds them back and asks.

  import { onMount } from 'svelte'
  import { humanBytes, plural } from '../lib/format'
  import {
    FEED_FOLDER,
    conflictSentence,
    folderKept,
    heldBackSentence,
    mirrorState,
    sizeCapChoices,
    statusLine,
    toggleFolder,
  } from '../lib/mirror'
  import { mirror } from '../lib/mirror.svelte'
  import Icon from './Icon.svelte'
  import Loading from './Loading.svelte'

  onMount(() => mirror.watch())

  const status = $derived(mirror.status)
  const settings = $derived(status?.settings ?? null)
  const pass = $derived(mirrorState(status?.state))
  const folders = $derived(status?.topFolders ?? [])
  /** Every top folder but the Feed's, which has a switch of its own. */
  const kept = $derived(folders.filter((f) => f.name !== FEED_FOLDER))
  const report = $derived(status?.report ?? null)
  /** "Leave" on the held-back banner: put away until the next pass reports it again. */
  let leftHeld = $state(false)

  async function choose() {
    const root = await mirror.pickRoot()
    if (root) await mirror.change({ root })
  }

  function tick(name: string, on: boolean) {
    if (!settings) return
    const all = folders.map((f) => f.name)
    void mirror.change(toggleFolder(settings, all, name, on))
  }
</script>

{#if mirror.tooOld}
  <section aria-labelledby="mirror-head">
    <span class="eyebrow" id="mirror-head">On this computer</span>
    <p class="hint">
      This server is too old to keep a copy of your files here. Ask its administrator to update it.
    </p>
  </section>
{:else if status && !status.available}
  <!-- Nothing to offer: not a connection that can be mirrored. -->
{:else}
  <section aria-labelledby="mirror-head">
    <span class="eyebrow" id="mirror-head">On this computer</span>

    {#if !status || !settings}
      {#if mirror.error}
        <p class="hint">{mirror.error}</p>
      {:else}
        <Loading label="Looking at the copy…" />
      {/if}
    {:else}
      <label class="check-row">
        <input
          type="checkbox"
          checked={settings.enabled}
          disabled={mirror.busy}
          onchange={(e) => void mirror.change({ enabled: e.currentTarget.checked })}
        />
        <span>
          <b>Keep a copy of my files on this computer</b>
          <small>
            Files you add here go up to the server, and files from the server come down into a
            folder you can see. Changes made in both places are kept as two files, never one over
            the other.
          </small>
        </span>
      </label>

      <p class="note">
        {#if status.includesSealed}
          Your files are sealed on the server. Here they are ordinary files on this computer,
          readable by anyone who can open this account on it.
        {:else}
          Files in the copy are ordinary files on this computer, readable by anyone who can open
          this account on it.
        {/if}
        Files removed on the server wait in <code>.jatayu/trash</code> for 30 days.
      </p>

      {#if mirror.adopting}
        <div class="adopt" role="alert">
          <p>{mirror.adopting.message}</p>
          <div class="buttons">
            <button class="btn btn-sm btn-primary" onclick={() => void mirror.confirmAdopt()}>
              Upload them and use this folder
            </button>
            <button class="btn btn-sm" onclick={() => mirror.cancelAdopt()}>Cancel</button>
          </div>
        </div>
      {/if}

      {#if settings.enabled}
        <div class="fact">
          <span class="fact-label">Where it is</span>
          <code class="path">{status.root}</code>
          <div class="buttons">
            <button class="btn btn-sm btn-outline" disabled={mirror.busy} onclick={choose}>
              Choose…
            </button>
            <button class="btn btn-sm btn-outline" onclick={() => void mirror.reveal()}>
              <Icon name="folder" size={12} /> Open
            </button>
          </div>
        </div>

        <div class="status">
          <p class="line" class:bad={pass.kind === 'error' || pass.kind === 'unavailable'}>
            {#if pass.kind === 'syncing'}<span class="spinner" aria-hidden="true"></span>{/if}
            {statusLine(status)}
          </p>
          <button
            class="btn btn-sm btn-outline"
            disabled={mirror.busy || pass.kind === 'syncing' || pass.kind === 'unavailable'}
            onclick={() => void mirror.syncNow()}
          >
            Sync now
          </button>
        </div>
        {#if pass.kind === 'unavailable'}
          <p class="hint">
            Nothing is changed while the folder is away, so a drive that is not plugged in is never
            read as files that were deleted.
          </p>
        {/if}

        {#if report?.heldBack && !leftHeld}
          <div class="held" role="alert">
            <p>{heldBackSentence(report.heldBack)}</p>
            <div class="buttons">
              <button
                class="btn btn-sm btn-primary"
                disabled={mirror.busy}
                onclick={() => void mirror.confirmHeldBack()}
              >
                Apply
              </button>
              <button class="btn btn-sm" onclick={() => (leftHeld = true)}>Leave</button>
            </div>
          </div>
        {/if}

        {#if report?.conflicts && report.conflicts.length > 0}
          <div class="fact">
            <span class="fact-label">Kept both</span>
            <ul class="conflicts">
              {#each report.conflicts as c (c.conflictPath)}
                <li>{conflictSentence(c)}</li>
              {/each}
            </ul>
          </div>
        {/if}
        {#if report?.errors && report.errors.length > 0}
          <details class="problems">
            <summary>{plural(report.errors.length, 'file')} could not be synced</summary>
            <ul>
              {#each report.errors.slice(0, 20) as problem, i (i)}<li>{problem}</li>{/each}
            </ul>
          </details>
        {/if}

        {#if kept.length > 0}
          <div class="fact">
            <span class="fact-label">Folders to keep</span>
            <p class="hint">Untick a folder to leave it on the server only. Nothing is deleted.</p>
            {#each kept as f (f.name)}
              <label class="check-row">
                <input
                  type="checkbox"
                  checked={folderKept(f.name, settings)}
                  disabled={mirror.busy}
                  onchange={(e) => tick(f.name, e.currentTarget.checked)}
                />
                <span>
                  <b>{f.name}</b>
                  <small>{plural(f.count, 'file')}, {humanBytes(f.bytes)}</small>
                </span>
              </label>
            {/each}
          </div>
        {/if}

        <label class="check-row">
          <input
            type="checkbox"
            checked={folderKept(FEED_FOLDER, settings)}
            disabled={mirror.busy}
            onchange={(e) => tick(FEED_FOLDER, e.currentTarget.checked)}
          />
          <span>
            <b>Podcasts and downloads ({FEED_FOLDER})</b>
            <small>Left out unless you ask: they can be very large.</small>
          </span>
        </label>

        <label class="row-setting">
          <span>
            <b>Skip files over</b>
            <small>Larger files stay on the server, and are not uploaded from here either.</small>
          </span>
          <select
            value={settings.maxMb ?? ''}
            disabled={mirror.busy}
            onchange={(e) => {
              const v = e.currentTarget.value
              void mirror.change({ maxMb: v === '' ? null : Number(v) })
            }}
          >
            {#each sizeCapChoices(settings.maxMb) as c (c.mb)}
              <option value={c.mb ?? ''}>{c.label}</option>
            {/each}
          </select>
        </label>
      {/if}

      {#if mirror.error}<p class="error">{mirror.error}</p>{/if}
    {/if}
  </section>
{/if}

<style>
  section {
    display: flex;
    flex-direction: column;
    gap: var(--sp-4);
    min-width: 0;
  }
  p {
    margin: 0;
  }
  .note {
    font-size: var(--text-sm);
    line-height: var(--leading-normal);
    color: var(--fg-muted);
  }
  .fact {
    display: flex;
    flex-direction: column;
    gap: var(--sp-2);
    min-width: 0;
  }
  .fact-label {
    font-size: var(--text-sm);
    font-weight: 600;
    color: var(--fg-muted);
  }
  .buttons {
    display: flex;
    flex-wrap: wrap;
    gap: var(--sp-2);
  }
  code {
    padding: 1px 4px;
    border-radius: 4px;
    background: var(--bg-sunken);
    color: var(--fg-muted);
    font-family: var(--font-mono);
    font-size: var(--text-xs);
    overflow-wrap: anywhere;
    user-select: text;
  }
  .path {
    align-self: flex-start;
    padding: var(--sp-1) var(--sp-2);
  }
  .status {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--sp-3);
  }
  .line {
    display: flex;
    align-items: center;
    gap: var(--sp-2);
    font-size: var(--text-sm);
    color: var(--fg-muted);
  }
  .line.bad {
    color: var(--danger);
  }
  .adopt,
  .held {
    display: flex;
    flex-direction: column;
    gap: var(--sp-2);
    padding: var(--sp-3);
    border-radius: var(--radius);
    background: var(--bg-sunken);
    font-size: var(--text-sm);
  }
  .conflicts {
    margin: 0;
    padding-left: var(--sp-4);
    font-size: var(--text-sm);
    color: var(--fg-muted);
    overflow-wrap: anywhere;
  }
  .problems {
    font-size: var(--text-sm);
    color: var(--fg-subtle);
  }
  .row-setting {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--sp-4);
  }
  .row-setting > span {
    display: flex;
    flex-direction: column;
    gap: 3px;
    min-width: 0;
  }
  .row-setting b {
    font-size: var(--text-base);
    font-weight: 600;
  }
  .row-setting small {
    font-size: var(--text-sm);
    line-height: var(--leading-normal);
    color: var(--fg-subtle);
  }
</style>
