<script lang="ts">
  // How to share this Jatayu with other people. The desktop app cannot host a
  // server of several people itself: that is the `jatayu` program, run beside
  // the app, so this is a guide with the exact commands for this vault, and
  // nothing here changes anything until they are run.
  import { notify } from '../../lib/notify.svelte'
  import { householdCommands } from './setup-helpers'

  /** The vault's folder or file, as the app knows it; empty when it does not. */
  let { vaultPath }: { vaultPath: string } = $props()

  let handle = $state('')
  let root = $state('')
  let copied = $state<number | null>(null)

  const commands = $derived(householdCommands(vaultPath, handle, root))
  const steps = [
    'Make this vault the first person on a new server. This keeps the vault where it is.',
    'Start the server. Leave it running; it is its own program, not part of this window.',
    'Add each person. It prints a link for them to connect with.',
  ]

  async function copy(i: number) {
    try {
      await navigator.clipboard.writeText(commands[i] ?? '')
      copied = i
      setTimeout(() => (copied = null), 2000)
    } catch {
      notify.error('Could not copy. Select the command and copy it by hand.')
    }
  }
</script>

<div class="guide">
  <p class="hint">
    A household server is a separate program that runs on a computer you leave on, holding
    everyone's vault, each locked under its owner's own password. Run these in a terminal on the
    computer that will host it. <b>Nothing changes until you do.</b>
  </p>

  <div class="inputs">
    <label class="field-label">
      Your sign-in name
      <input class="field" bind:value={handle} placeholder="for example, hari" spellcheck="false" />
    </label>
    <label class="field-label">
      Server folder
      <input
        class="field"
        bind:value={root}
        placeholder="for example, ~/jatayu-server"
        spellcheck="false"
      />
    </label>
  </div>

  <ol class="steps">
    {#each commands as command, i (i)}
      <li>
        <span class="say">{steps[i]}</span>
        <div class="cmd">
          <code>{command}</code>
          <button class="btn" onclick={() => copy(i)}>{copied === i ? 'Copied' : 'Copy'}</button>
        </div>
      </li>
    {/each}
  </ol>

  <p class="hint">
    Then, on each person's computer, choose <b>Connect to an existing one</b> and paste the link. This
    computer connects the same way, to see the server's vault as its own.
  </p>
</div>

<style>
  .guide {
    display: flex;
    flex-direction: column;
    gap: var(--sp-3);
  }

  .hint {
    margin: 0;
  }

  .inputs {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(14rem, 1fr));
    gap: var(--sp-3);
  }

  .steps {
    margin: 0;
    padding-left: 1.2rem;
    display: flex;
    flex-direction: column;
    gap: var(--sp-3);
  }

  .say {
    display: block;
    margin-bottom: 0.3rem;
    font-size: var(--text-sm);
  }

  .cmd {
    display: flex;
    align-items: flex-start;
    gap: 0.5rem;
  }

  code {
    flex: 1;
    min-width: 0;
    max-width: 100%;
    overflow-x: auto;
    overflow-wrap: anywhere;
    padding: 0.4rem 0.5rem;
    border-radius: 4px;
    background: var(--bg-sunken);
    font-size: var(--text-xs);
  }

  .guide,
  .steps li {
    min-width: 0;
  }

  :global([data-phone]) .steps {
    padding-left: 1.4rem;
  }
  :global([data-phone]) .cmd {
    flex-direction: column;
    align-items: stretch;
  }
  :global([data-phone]) .cmd .btn {
    min-height: 44px;
  }
  :global([data-phone]) .field {
    font-size: 16px;
    min-height: 44px;
  }
</style>
