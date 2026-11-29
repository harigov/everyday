<script lang="ts">
  // Server → Shared models: what the server answers with for anybody who has
  // not chosen a model of their own.
  //
  // The keys live in the server's own vault and are never shown: a card says
  // only that one is stored, and a key typed here is sent once and forgotten.
  // The three language tiers are edited; the decision, speech, voice and image
  // slots are listed read-only and edited with `jatayu admin models` on the
  // server. Editing never disturbs what was not touched: the draft is a copy of
  // what the server holds with only the three tiers replaced, so an unedited
  // slot goes back exactly as it came.
  //
  // Pointing a tier at another address changes where every person's prompts
  // go, so the shell asks about that natively before the server hears of it,
  // and this page says what it will do: people who allowed mail to reach the
  // old models are asked again for the new ones.

  import { admin } from '../lib/admin.svelte'
  import { EDITABLE_TIERS, endpointsChanged, slotSummary, withTiers } from '../lib/admin'
  import { KNOWN_LLM_ENDPOINTS, endpointOf, providerLabel } from '../lib/accounts'
  import type { LLMConfig, ModelSlot, ModelTier } from '../lib/types'
  import Loading from './Loading.svelte'

  type Draft = { large: LLMConfig | null; medium: LLMConfig; small: LLMConfig | null }
  type Keys = Record<ModelTier, string>

  const view = $derived(admin.models)
  const locked = $derived(admin.systemLocked)

  let draft = $state<Draft | null>(null)
  let keys = $state<Keys>({ large: '', medium: '', small: '' })
  /** Tiers whose address is typed rather than picked. */
  let custom = $state<Record<ModelTier, boolean>>({ large: false, medium: false, small: false })
  let saved = $state<string | null>(null)

  // A fresh copy whenever the server's answer is a new one: the first read, and
  // each save. Polling does not read the models, so typing is never replaced.
  $effect(() => {
    const v = view
    if (!v) return
    draft = {
      large: v.settings.large ? { ...v.settings.large } : null,
      medium: { ...v.settings.medium },
      small: v.settings.small ? { ...v.settings.small } : null,
    }
    keys = { large: '', medium: '', small: '' }
    for (const tier of EDITABLE_TIERS) {
      const url = v.settings[tier]?.baseUrl ?? ''
      custom[tier] = !KNOWN_LLM_ENDPOINTS.some((p) => p.url === url)
    }
  })

  const CARDS: { tier: ModelTier; title: string; uses: string }[] = [
    {
      tier: 'large',
      title: 'Large',
      uses: 'Deep research, and the nightly dream’s long thinking.',
    },
    {
      tier: 'medium',
      title: 'Medium',
      uses: 'The assistant: conversations, routines, meeting notes.',
    },
    {
      tier: 'small',
      title: 'Small',
      uses: 'Quick asks, mail sorting and reply suggestions.',
    },
  ]

  // `$state.snapshot` first: a copy of a reactive proxy cannot be made as it is.
  const held = $derived(view ? $state.snapshot(view.settings) : null)
  const proposed = $derived(held && draft ? withTiers(held, $state.snapshot(draft)) : null)
  const dirty = $derived(
    !!held &&
      !!proposed &&
      (JSON.stringify(proposed) !== JSON.stringify(held) ||
        EDITABLE_TIERS.some((t) => keys[t].trim() !== '')),
  )
  const changesEndpoint = $derived(!!held && !!proposed && endpointsChanged(held, proposed))
  const valid = $derived(!!draft && draft.medium.model.trim() !== '')

  function configOf(tier: ModelTier): LLMConfig | null {
    return draft ? draft[tier] : null
  }

  function toggle(tier: 'large' | 'small', on: boolean) {
    if (!draft) return
    draft[tier] = on ? { ...draft.medium } : null
    if (on) custom[tier] = custom.medium
  }

  function pick(tier: ModelTier, value: string) {
    const config = configOf(tier)
    if (!config) return
    if (value === '__custom') {
      custom[tier] = true
      return
    }
    custom[tier] = false
    config.baseUrl = value === '' ? null : value
  }

  function keyed(tier: ModelTier): boolean {
    const config = view?.settings[tier]
    return !!config && !!view?.keyed.includes(endpointOf(config.baseUrl))
  }

  async function save() {
    if (!held || !proposed || !draft) return
    saved = null
    const typed = EDITABLE_TIERS.filter((t) => keys[t].trim() !== '' && proposed[t])
    const words = typed.map((t) => [t, keys[t].trim()] as const)
    if (JSON.stringify(proposed) !== JSON.stringify(held)) {
      if (!(await admin.saveModels(proposed))) return
    }
    // The keys go after the addresses: a key is filed under the address its
    // card points at as saved.
    for (const [tier, key] of words) {
      if (!(await admin.setModelKey(tier, key))) return
    }
    keys = { large: '', medium: '', small: '' }
    saved = 'Saved.'
  }

  async function removeKey(tier: ModelTier) {
    saved = null
    await admin.clearModelKey(tier)
  }

  const READ_ONLY: { slot: ModelSlot; title: string }[] = [
    { slot: 'decision', title: 'Decision model' },
    { slot: 'speech', title: 'Speech' },
    { slot: 'voice', title: 'Voice' },
    { slot: 'image', title: 'Pictures' },
  ]
</script>

<div class="models">
  <p class="hint">
    What the server answers with for anyone who has not chosen a model of their own. The keys stay
    in the server’s own vault and are never shown.
  </p>

  {#if locked}
    <div class="banner" role="alert">
      The server’s own vault is locked, so the shared models cannot be read or changed. Run
      <code>jatayu admin unlock</code> on the server.
    </div>
  {/if}

  {#if !view || !draft}
    {#if !locked}<Loading label="Reading the shared models…" />{/if}
  {:else}
    {#each CARDS as card (card.tier)}
      {@const config = configOf(card.tier)}
      <section class="card" aria-labelledby="shared-{card.tier}">
        <div class="head">
          <span class="eyebrow" id="shared-{card.tier}">{card.title}</span>
          {#if card.tier === 'large'}
            <label class="check-row compact">
              <input
                type="checkbox"
                checked={config === null}
                disabled={locked}
                onchange={(e) => toggle('large', !e.currentTarget.checked)}
              />
              <span>Same as Medium</span>
            </label>
          {:else if card.tier === 'small'}
            <label class="check-row compact">
              <input
                type="checkbox"
                checked={config !== null}
                disabled={locked}
                onchange={(e) => toggle('small', e.currentTarget.checked)}
              />
              <span>On</span>
            </label>
          {/if}
        </div>
        <p class="hint">{card.uses}</p>

        {#if config}
          {@const url = config.baseUrl ?? ''}
          <label class="field-label" for="shared-{card.tier}-where">Provider</label>
          <select
            id="shared-{card.tier}-where"
            class="field"
            disabled={locked}
            value={custom[card.tier] ? '__custom' : url}
            onchange={(e) => pick(card.tier, e.currentTarget.value)}
          >
            {#each KNOWN_LLM_ENDPOINTS as p (p.label)}
              <option value={p.url}>{p.label}</option>
            {/each}
            <option value="__custom">Another address…</option>
          </select>
          {#if custom[card.tier]}
            <input
              class="field"
              placeholder="https://example.com/v1"
              aria-label="{card.title} model address"
              disabled={locked}
              autocomplete="off"
              spellcheck="false"
              value={config.baseUrl ?? ''}
              oninput={(e) => {
                const v = e.currentTarget.value.trim()
                config.baseUrl = v === '' ? null : v
              }}
            />
          {/if}

          <label class="field-label" for="shared-{card.tier}-model">Model</label>
          <input
            id="shared-{card.tier}-model"
            class="field"
            bind:value={config.model}
            disabled={locked}
            autocomplete="off"
            spellcheck="false"
          />

          <label class="field-label" for="shared-{card.tier}-key">
            {keyed(card.tier) ? 'Replace the key' : 'Key'}
          </label>
          <div class="key">
            <input
              id="shared-{card.tier}-key"
              class="field"
              type="password"
              autocomplete="off"
              placeholder={keyed(card.tier) ? 'A key is stored for this address' : 'Paste a key'}
              bind:value={keys[card.tier]}
              disabled={locked}
            />
            {#if keyed(card.tier)}
              <span class="pill">Key stored</span>
              <button
                class="btn btn-sm btn-ghost-danger"
                disabled={locked || admin.busy}
                onclick={() => void removeKey(card.tier)}
              >
                Remove
              </button>
            {/if}
          </div>
          <p class="hint">
            At {providerLabel(config.baseUrl)}. A key belongs to an address: two cards at one
            address share it.
          </p>
        {:else if card.tier === 'large'}
          <p class="hint">Research runs on the Medium model.</p>
        {:else}
          <p class="hint">
            Off: none of this is done. It never falls back to a bigger model, since these run as
            people type.
          </p>
        {/if}
      </section>
    {/each}

    <section class="card" aria-labelledby="shared-others">
      <span class="eyebrow" id="shared-others">Other models</span>
      <ul class="others">
        {#each READ_ONLY as r (r.slot)}
          <li>
            <b>{r.title}</b>
            <span>{slotSummary(view.settings, r.slot)}</span>
          </li>
        {/each}
      </ul>
      <p class="hint">Change these with <code>jatayu admin models</code> on the server.</p>
    </section>

    {#if changesEndpoint}
      <p class="warn" role="status">
        This points a model at another address, and so sends everyone’s prompts there. People who
        allowed mail to reach the old models will be asked again.
      </p>
    {/if}
    {#if admin.error}<p class="error" role="alert">{admin.error}</p>{/if}

    <div class="save-row">
      <span class="notice" role="status">{saved ?? ''}</span>
      <button
        class="btn btn-primary"
        disabled={locked || !dirty || !valid || admin.busy}
        onclick={() => void save()}
      >
        Save
      </button>
    </div>
  {/if}
</div>

<style>
  .models {
    display: flex;
    flex-direction: column;
    gap: var(--sp-4);
    min-width: 0;
  }
  p {
    margin: 0;
  }
  .banner,
  .warn {
    padding: var(--sp-3);
    border-radius: var(--radius);
    background: var(--bg-sunken);
    font-size: var(--text-sm);
  }
  .warn {
    color: var(--fg-muted);
  }
  .card {
    display: flex;
    flex-direction: column;
    gap: var(--sp-2);
    padding: var(--sp-4);
    border: 1px solid var(--border);
    border-radius: var(--radius);
    min-width: 0;
  }
  .head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--sp-3);
  }
  .key {
    display: flex;
    align-items: center;
    gap: var(--sp-2);
    flex-wrap: wrap;
  }
  .key .field {
    flex: 1;
    min-width: 200px;
  }
  .pill {
    padding: 1px var(--sp-2);
    border-radius: 999px;
    background: var(--bg-sunken);
    font-size: var(--text-xs);
    color: var(--fg-muted);
  }
  .others {
    display: flex;
    flex-direction: column;
    gap: var(--sp-1);
    margin: 0;
    padding: 0;
    list-style: none;
    font-size: var(--text-sm);
  }
  .others li {
    display: flex;
    justify-content: space-between;
    gap: var(--sp-3);
  }
  .others span {
    color: var(--fg-subtle);
  }
  code {
    padding: 1px 4px;
    border-radius: 4px;
    background: var(--bg-sunken);
    font-family: var(--font-mono);
    font-size: var(--text-xs);
    user-select: text;
  }
</style>
