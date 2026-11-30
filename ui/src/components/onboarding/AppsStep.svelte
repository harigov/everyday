<script lang="ts">
  // Which apps are on, then a quick setup for the ones left on.
  //
  // Switching an app off hides it from the app bar and search, nothing more:
  // its records stay in the vault and it comes back with the same tick. Each
  // tick is kept at once (`onboarding.setAppOff`), so leaving the step any way
  // at all keeps the choice; the per-app choices below are written by
  // Continue, so unticking something first costs nothing.
  import { APP_ORDER, APPS, type Section } from '../../lib/apps'
  import { accounts } from '../../lib/accounts.svelte'
  import { app } from '../../lib/state.svelte'
  import { errorMessage } from '../../lib/errors'
  import { onboarding, type StepProps } from '../../lib/onboarding.svelte'
  import { panels } from '../../lib/panels.svelte'
  import Icon from '../Icon.svelte'
  import FeedPicks from './FeedPicks.svelte'
  import MailCategories from './MailCategories.svelte'

  let { done }: StepProps = $props()

  /** What each app is for, in a line. */
  const BLURB: Record<Section, string> = {
    overview: '',
    notes: 'Notes and ideas, with tags.',
    todo: 'Tasks, projects and goals.',
    calendar: 'Your days and events.',
    library: 'Books, films, recipes, people: anything you keep a shelf of.',
    mail: 'All your inboxes, sorted for you.',
    feed: 'Feeds, newsletters and podcasts.',
    money: 'Accounts and spending.',
    screentime: 'Where your time on screens goes.',
    files: 'Plain files, kept sealed.',
    health: 'Trackers, records and documents.',
    assistant: 'Talk to Jatayu and see what it did.',
    journal: 'A page for each day. Always on.',
  }

  const apps = $derived(
    APP_ORDER.filter((s) => s !== 'overview' && APPS[s].supported(app)).map((s) => APPS[s]),
  )

  let busy = $state(false)
  let error = $state<string | null>(null)
  // Typed by what is called on them: `ReturnType<typeof Component>` reads as
  // `any` to the linter.
  let feedPicks = $state<{ save: () => Promise<unknown> }>()
  let mailCats = $state<{ save: () => Promise<unknown> }>()

  void accounts.load()

  const feedOn = $derived(!onboarding.isAppOff('feed') && app.supportsNews)
  const mailOn = $derived(
    !onboarding.isAppOff('mail') && app.supportsMail && accounts.list.length > 0,
  )

  async function toggle(section: Section, on: boolean) {
    error = null
    try {
      await onboarding.setAppOff(section, !on)
    } catch (e) {
      error = errorMessage(e)
    }
  }

  async function save(): Promise<boolean> {
    busy = true
    error = null
    try {
      await feedPicks?.save()
      await mailCats?.save()
      return true
    } catch (e) {
      error = errorMessage(e)
      return false
    } finally {
      busy = false
    }
  }

  async function next() {
    if (await save()) await done()
  }

  // Settings takes the window, so what was chosen here is kept first.
  async function moreInSettings() {
    if (await save()) panels.openSettings('sorting')
  }
</script>

<section class="step">
  <p class="hint">
    Turn off the apps you will not use and they step out of the way. Nothing is deleted, and you can
    turn them back on in Settings → General.
  </p>

  <div class="grid">
    {#each apps as a (a.section)}
      {@const locked = a.section === 'journal'}
      <label class="app" class:off={onboarding.isAppOff(a.section)} class:disabled={locked}>
        <input
          type="checkbox"
          checked={!onboarding.isAppOff(a.section)}
          disabled={locked || onboarding.busy}
          onchange={(e) => toggle(a.section, e.currentTarget.checked)}
        />
        <Icon name={a.icon} size={18} />
        <span class="what">
          <b>{a.label}</b>
          <small>{BLURB[a.section]}</small>
        </span>
      </label>
    {/each}
  </div>

  {#if feedOn}
    <FeedPicks bind:this={feedPicks} />
  {/if}

  {#if mailOn}
    <MailCategories bind:this={mailCats} />
    <div>
      <button class="btn" disabled={busy} onclick={moreInSettings}>More in Settings</button>
    </div>
  {/if}

  {#if error ?? onboarding.error}<p class="error">{error ?? onboarding.error}</p>{/if}

  <div class="save-row">
    <button class="btn btn-primary" disabled={busy} onclick={next}>
      {busy ? 'Saving…' : 'Continue'}
    </button>
  </div>
</section>

<style>
  .app input {
    flex: none;
    accent-color: var(--accent);
  }

  .step {
    display: flex;
    flex-direction: column;
    gap: var(--sp-4);
  }

  .hint {
    margin: 0;
  }

  .grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(15rem, 1fr));
    gap: var(--sp-2);
  }

  .app {
    display: flex;
    align-items: center;
    gap: 0.6rem;
    padding: 0.55rem 0.7rem;
    border: 1px solid var(--border);
    border-radius: var(--radius);
    cursor: pointer;
  }

  .app.off {
    opacity: 0.6;
  }

  .app.disabled {
    cursor: default;
  }

  .what {
    display: flex;
    flex-direction: column;
    min-width: 0;
  }

  .what small {
    color: var(--fg-muted);
    font-size: var(--text-xs);
  }

  /* Phones: a compact two-column grid of toggles, icon and name only. */
  :global([data-phone]) .grid {
    grid-template-columns: 1fr 1fr;
  }
  :global([data-phone]) .app {
    min-height: 44px;
    padding: 0.4rem 0.6rem;
    gap: 0.5rem;
  }
  :global([data-phone]) .app input {
    width: 20px;
    height: 20px;
  }
  :global([data-phone]) .what small {
    display: none;
  }
  :global([data-phone]) .what b {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  :global([data-phone]) .step .btn {
    min-height: 44px;
  }
</style>
