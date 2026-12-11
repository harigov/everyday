<script lang="ts">
  // The setup wizard's shell: where you are, the step itself, and the three
  // ways out of it -- Back, "Skip this step", "Skip setup". Each step draws
  // its own primary button, because only it knows when what it set is kept.
  import { onboarding, type StepId } from '../../lib/onboarding.svelte'
  import { phone, back } from '../../lib/phone.svelte'
  import Logo from '../Logo.svelte'
  import Icon from '../Icon.svelte'
  import AiStep from './AiStep.svelte'
  import YouStep from './YouStep.svelte'
  import AccountsStep from './AccountsStep.svelte'
  import AppsStep from './AppsStep.svelte'
  import DevicesStep from './DevicesStep.svelte'
  import DoneStep from './DoneStep.svelte'

  onboarding.load()

  const STEP_VIEWS = {
    ai: AiStep,
    you: YouStep,
    accounts: AccountsStep,
    apps: AppsStep,
    devices: DevicesStep,
    done: DoneStep,
  } as const

  const step: StepId = $derived(onboarding.step)
  const View = $derived(STEP_VIEWS[step])
  // The steps this person is shown: Accounts drops out when neither Mail nor
  // the Calendar was picked.
  const shown = $derived(onboarding.shown)
  const at = $derived(shown.findIndex((s) => s.id === step))
  const title = $derived(shown[at]?.title ?? '')
  const label = $derived(shown[at]?.label ?? '')
  /** Where the shell's Back goes, named, so it is not mistaken for the
   *  interview's own Back between questions. */
  const previous = $derived(at > 0 ? shown[at - 1] : undefined)

  // A phone shows "Step N of 6" and keeps the list of steps behind a tap.
  let listOpen = $state(false)
  $effect(() => {
    void step
    listOpen = false
  })

  // Android's back button walks the wizard back a step rather than leaving
  // the app, from the second step on; the layer is renewed as the step changes.
  $effect(() => {
    if (!phone.on || at <= 0) return
    return back.open(() => onboarding.back())
  })

  function stepState(id: StepId): 'now' | 'done' | 'skipped' | 'ahead' {
    if (id === step) return 'now'
    if (onboarding.progress.done.includes(id)) return 'done'
    if (onboarding.progress.skipped.includes(id)) return 'skipped'
    return 'ahead'
  }

  /** Only a step already visited can be jumped to; the rest come in order. */
  function open(id: StepId) {
    if (stepState(id) === 'done' || stepState(id) === 'skipped') onboarding.goTo(id)
  }

  // Each new step starts at its title, so a screen reader and the keyboard
  // begin where a person reading would, not on the button just pressed.
  let heading = $state<HTMLElement>()
  $effect(() => {
    void step
    heading?.focus()
  })
</script>

<div class="onboarding scroll">
  <div class="card frost">
    <div class="mark"><Logo size={40} tile /></div>

    <div class="phone-progress">
      <button
        type="button"
        class="where"
        aria-expanded={listOpen}
        aria-controls="setup-steps"
        onclick={() => (listOpen = !listOpen)}
      >
        <span>Step {at + 1} of {shown.length} · {label}</span>
        <span class="chev" class:open={listOpen}><Icon name="chevron" size={14} /></span>
      </button>
      <div
        class="bar"
        role="progressbar"
        aria-label="Setup progress"
        aria-valuemin="1"
        aria-valuemax={shown.length}
        aria-valuenow={at + 1}
      >
        <span style:width="{((at + 1) / shown.length) * 100}%"></span>
      </div>
    </div>

    <ol class="progress" class:open={listOpen} id="setup-steps" aria-label="Setup steps">
      {#each shown as s (s.id)}
        {@const st = stepState(s.id)}
        <li>
          <button
            type="button"
            class="pill {st}"
            aria-current={st === 'now' ? 'step' : undefined}
            disabled={st === 'ahead' || st === 'now'}
            onclick={() => open(s.id)}
          >
            {#if st === 'done'}<Icon name="check" size={12} />{/if}
            {s.label}
          </button>
        </li>
      {/each}
    </ol>

    <h1 tabindex="-1" bind:this={heading}>{title}</h1>

    {#if onboarding.error}<p class="error">{onboarding.error}</p>{/if}

    {#key step}
      <View
        done={() => (step === 'done' ? onboarding.finish() : onboarding.complete(step))}
        skip={() => onboarding.skip(step)}
      />
    {/key}

    <footer>
      <div class="row">
        {#if at > 0}
          <button
            type="button"
            class="btn"
            disabled={onboarding.busy}
            onclick={() => onboarding.back()}>Back{previous ? ` to ${previous.label}` : ''}</button
          >
        {/if}
        <span class="spacer"></span>
        {#if step !== 'done'}
          <button
            type="button"
            class="btn"
            disabled={onboarding.busy}
            onclick={() => onboarding.skip(step)}>Skip this step</button
          >
        {/if}
      </div>
      <p class="hint leave">
        <button
          type="button"
          class="link"
          disabled={onboarding.busy}
          onclick={() => onboarding.skipAll()}>Skip setup</button
        >
        Everything here stays in Settings, and Home will remind you of what is left.
      </p>
    </footer>
  </div>
</div>

<style>
  .onboarding {
    height: 100%;
    padding: var(--sp-10) var(--sp-4);
    background: radial-gradient(
      1000px 520px at 50% -10%,
      color-mix(in oklab, var(--accent) 11%, transparent),
      transparent 70%
    );
  }

  .card {
    width: min(720px, 100%);
    margin: 0 auto;
    padding: var(--sp-8) var(--sp-6) var(--sp-5);
    border: 1px solid var(--border);
    border-radius: var(--radius-xl);
    box-shadow: var(--shadow-lg);
    /* Frosted over the window's backdrop (`.frost`), which needs it placed
       and stacked. */
    position: relative;
    z-index: 0;
  }

  .mark {
    display: flex;
    justify-content: center;
  }

  .progress {
    display: flex;
    flex-wrap: wrap;
    justify-content: center;
    gap: var(--sp-1);
    margin: var(--sp-4) 0 0;
    padding: 0;
    list-style: none;
  }

  .pill {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    padding: 2px var(--sp-3);
    border: 1px solid var(--border);
    border-radius: var(--radius-pill);
    background: none;
    color: var(--fg-faint);
    font: inherit;
    font-size: var(--text-xs);
  }
  .pill.now {
    border-color: var(--accent);
    background: var(--accent);
    color: var(--fg-on-accent);
    font-weight: 650;
  }
  .pill.done {
    color: var(--accent);
    cursor: pointer;
  }
  .pill.skipped {
    border-style: dashed;
    color: var(--fg-muted);
    cursor: pointer;
  }
  .pill.done:hover,
  .pill.skipped:hover {
    background: var(--bg-hover);
  }

  h1 {
    margin: var(--sp-5) 0 var(--sp-5);
    font-family: var(--font-read);
    font-size: var(--text-2xl);
    font-weight: 650;
    letter-spacing: -0.02em;
    text-align: center;
    outline: none;
  }

  footer {
    margin-top: var(--sp-6);
    padding-top: var(--sp-4);
    border-top: 1px solid var(--border);
  }
  .row {
    display: flex;
    align-items: center;
    gap: var(--sp-2);
  }
  .spacer {
    flex: 1;
  }
  .leave {
    margin: var(--sp-3) 0 0;
    text-align: center;
  }
  .link {
    padding: 0;
    border: none;
    background: none;
    color: var(--accent);
    font: inherit;
    cursor: pointer;
  }
  .link:hover {
    text-decoration: underline;
  }

  .phone-progress {
    display: none;
  }

  /* A phone: the wizard is the whole screen, not a card on it. Side padding
     and the safe-area insets sit on the card so the page scrolls edge to edge. */
  :global([data-phone]) .onboarding {
    padding: 0;
    background: var(--bg);
  }
  :global([data-phone]) .card {
    width: 100%;
    min-height: 100%;
    padding: calc(var(--safe-top) + var(--sp-4)) calc(var(--safe-right) + var(--sp-4)) 0
      calc(var(--safe-left) + var(--sp-4));
    border: none;
    border-radius: 0;
    box-shadow: none;
    background: var(--bg);
  }
  :global([data-phone]) .mark :global(svg),
  :global([data-phone]) .mark :global(img) {
    max-width: 32px;
    max-height: 32px;
  }
  :global([data-phone]) .phone-progress {
    display: block;
    margin-top: var(--sp-2);
  }
  .where {
    display: flex;
    align-items: center;
    justify-content: center;
    gap: var(--sp-1);
    width: 100%;
    min-height: 44px;
    border: none;
    background: none;
    color: var(--fg-muted);
    font: inherit;
    font-size: var(--text-sm);
  }
  .chev {
    display: inline-flex;
    transform: rotate(90deg);
    transition: transform 0.15s ease;
  }
  .chev.open {
    transform: rotate(-90deg);
  }
  .bar {
    height: 3px;
    overflow: hidden;
    border-radius: var(--radius-pill);
    background: var(--border);
  }
  .bar span {
    display: block;
    height: 100%;
    background: var(--accent);
    transition: width 0.25s ease;
  }
  :global([data-phone]) .progress {
    display: none;
    margin-top: var(--sp-2);
  }
  :global([data-phone]) .progress.open {
    display: flex;
  }
  :global([data-phone]) .pill {
    min-height: 36px;
    padding: 0 var(--sp-3);
    font-size: var(--text-sm);
  }
  :global([data-phone]) h1 {
    margin: var(--sp-3) 0 var(--sp-4);
    font-size: var(--text-xl);
  }
  :global([data-phone]) .onboarding .btn {
    min-height: 44px;
  }

  /* Each step's last action row sticks to the bottom of the screen so
     Continue is always in reach. The interview's own row has the same class. */
  :global([data-phone]) .onboarding :global(.save-row) {
    position: sticky;
    bottom: 0;
    z-index: 2;
    margin-left: calc(-1 * var(--sp-4));
    margin-right: calc(-1 * var(--sp-4));
    padding: var(--sp-3) var(--sp-4) calc(var(--safe-bottom) + var(--sp-3));
    border-top: 1px solid var(--border);
    background: var(--bg);
  }
  /* The keyboard would sit on top of it: let it scroll with the page instead. */
  :global(:root[data-keyboard][data-phone]) .onboarding :global(.save-row) {
    position: static;
    padding-bottom: var(--sp-3);
  }
  :global([data-phone]) .onboarding :global(.save-row .btn) {
    min-height: 44px;
  }

  :global([data-phone]) footer {
    margin-top: var(--sp-4);
    padding-bottom: calc(var(--safe-bottom) + var(--sp-5));
  }
  :global([data-phone]) footer .row {
    flex-wrap: wrap;
  }
</style>
