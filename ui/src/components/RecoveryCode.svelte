<script lang="ts">
  // "Your recovery code": the one page that is shown exactly once.
  //
  // The code is a second key to the vault, made when somebody joins a server
  // or asks for one in Settings. The server keeps nothing that could stand in
  // for it -- not its owner, not anybody -- so a person who forgets their
  // password and has lost this code has lost their journal. That is said
  // plainly here, and the way on is a box to tick, so the page cannot be
  // clicked past by accident.
  //
  // Full-screen, over everything (a `fixed` layer), so the same page serves
  // the sign-up flow (`app.screen === 'recovery'`) and Settings.
  import Logo from './Logo.svelte'

  let {
    code,
    onDone,
    heading = 'Your recovery code',
  }: {
    code: string
    /** Called when they have written it down and chosen to go on. */
    onDone: () => void | Promise<void>
    heading?: string
  } = $props()

  let wrote = $state(false)
  let copied = $state(false)
  let busy = $state(false)

  /**
   * The code in groups of four, which is how somebody copies it onto paper
   * without losing their place. Only the display is grouped: copying puts the
   * code exactly as it was made on the clipboard.
   */
  const groups = $derived(groupsOf(code))

  function groupsOf(text: string): string[] {
    const plain = text.replace(/[\s-]+/g, '')
    const out: string[] = []
    for (let i = 0; i < plain.length; i += 4) out.push(plain.slice(i, i + 4))
    return out
  }

  async function copy() {
    try {
      await navigator.clipboard.writeText(code)
      copied = true
      setTimeout(() => (copied = false), 2000)
    } catch {
      // No clipboard in this webview: the code is on screen to copy by hand.
      copied = false
    }
  }

  function print() {
    try {
      window.print()
    } catch {
      // A webview without a print dialog: write it down by hand.
    }
  }

  async function go() {
    if (!wrote || busy) return
    busy = true
    try {
      await onDone()
    } finally {
      busy = false
    }
  }
</script>

<div class="recovery" role="dialog" aria-modal="true" aria-label={heading}>
  <div class="card frost">
    <div class="mark no-print"><Logo size={46} tile /></div>
    <h1>{heading}</h1>
    <p class="lead">
      If you forget your password, this code is the only other way back into your vault. Write it
      down and keep it somewhere safe. It is shown <strong>once</strong>, and this is the only time.
    </p>

    <p class="code" aria-label="Recovery code" data-testid="recovery-code">
      {#each groups as group, i (i)}<span class="group">{group}</span>{/each}
    </p>

    <div class="actions no-print">
      <button class="btn" type="button" onclick={copy}>{copied ? 'Copied' : 'Copy'}</button>
      <button class="btn" type="button" onclick={print}>Print</button>
    </div>

    <p class="plain">
      Nobody, not even the person who runs this server, can get you back in without it. They cannot
      read your journal, and they cannot reset your password for you.
    </p>

    <label class="check-row no-print">
      <input type="checkbox" bind:checked={wrote} />
      <span>I wrote it down</span>
    </label>

    <button
      class="btn btn-primary wide no-print"
      type="button"
      onclick={go}
      disabled={!wrote || busy}
    >
      {busy ? 'One moment…' : 'Continue'}
    </button>
  </div>
</div>

<style>
  .recovery {
    position: fixed;
    inset: 0;
    z-index: 1000;
    display: grid;
    place-items: center;
    overflow-y: auto;
    background: var(--bg);
  }

  .card {
    width: min(460px, 100%);
    padding: var(--sp-8) var(--sp-6) var(--sp-6);
    text-align: center;
    border: 1px solid var(--border);
    border-radius: var(--radius-xl);
    box-shadow: var(--shadow-lg);
    position: relative;
    z-index: 0;
  }

  .mark {
    display: flex;
    justify-content: center;
    margin-bottom: var(--sp-4);
  }

  h1 {
    font-family: var(--font-read);
    font-size: var(--text-xl);
    font-weight: 650;
    letter-spacing: -0.015em;
  }

  .lead,
  .plain {
    margin: var(--sp-3) 0 0;
    font-size: var(--text-sm);
    line-height: 1.55;
    color: var(--fg-muted);
  }

  .code {
    display: flex;
    flex-wrap: wrap;
    justify-content: center;
    gap: var(--sp-2) var(--sp-3);
    margin: var(--sp-5) 0 var(--sp-3);
    padding: var(--sp-4);
    background: var(--bg-sunken);
    border: 1px solid var(--border);
    border-radius: var(--radius);
    font-family: var(--font-mono);
    font-size: var(--text-lg);
    letter-spacing: 0.08em;
    user-select: all;
  }

  .actions {
    display: flex;
    justify-content: center;
    gap: var(--sp-2);
    margin-bottom: var(--sp-4);
  }

  .check-row {
    display: inline-flex;
    align-items: center;
    gap: var(--sp-2);
    margin-top: var(--sp-5);
    font-size: var(--text-sm);
    cursor: pointer;
  }

  .wide {
    width: 100%;
    height: 36px;
    margin-top: var(--sp-4);
  }

  :global([data-phone]) .recovery {
    padding: calc(var(--safe-top) + var(--sp-4)) calc(var(--safe-right) + var(--sp-4))
      calc(var(--safe-bottom) + var(--sp-4)) calc(var(--safe-left) + var(--sp-4));
  }
  :global([data-phone]) .wide {
    height: 48px;
  }

  /* On paper: the code and the sentence about it, nothing else. */
  @media print {
    .no-print {
      display: none !important;
    }
    .recovery {
      position: static;
      background: #fff;
    }
    .card {
      border: none;
      box-shadow: none;
      color: #000;
    }
    .code {
      background: #fff;
      color: #000;
      border-color: #000;
    }
    .lead,
    .plain {
      color: #000;
    }
  }
</style>
