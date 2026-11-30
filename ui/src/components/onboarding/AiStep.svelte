<script lang="ts">
  // The AI step: pick a provider, paste its one key, and every model slot it
  // can serve is filled from the provider's own list -- then a row per slot to
  // check, and a way to fill what the provider cannot do (Anthropic cannot
  // listen, speak or draw).
  //
  // The step only builds a `ModelSettings` and saves it through the same store
  // and commands Settings → Models uses; what is chosen here can be changed
  // there. The order of the save matters as it does in the panel: the settings
  // first, then the keys, because a key is filed under the address its slot
  // points at *as saved*.
  //
  // The key typed is the person's for one provider, kept here in memory only
  // until the save, and sent only to that provider (to read its list), never
  // anywhere else.
  import { onMount } from 'svelte'
  import { api, mobileShell } from '../../lib/api'
  import { app } from '../../lib/state.svelte'
  import { isLoopback } from '../../lib/agent'
  import { errorMessage } from '../../lib/errors'
  import { models } from '../../lib/models.svelte'
  import { onboarding, type StepProps } from '../../lib/onboarding.svelte'
  import {
    OLLAMA_URL,
    PROVIDERS,
    SLOTS,
    canRunLocal,
    applyPreset,
    decisionIsLlm,
    fillSlot,
    keyRefused,
    kindOfSlot,
    kindsServed,
    listEndpointOf,
    localDownloads,
    providerOfEndpoint,
    slotEndpoint,
    slotModel,
    withDecisionLlm,
    withLocal,
    withSlotModel,
    type ProviderId,
    type SlotId,
  } from '../../lib/providers'
  import type {
    DecisionConfig,
    MachineInfo,
    ModelChoice,
    ModelKind,
    ModelSettings,
  } from '../../lib/types'
  import Loading from '../Loading.svelte'
  import ModelsPanel from '../ModelsPanel.svelte'

  let { done }: StepProps = $props()

  type Phase = 'choose' | 'key' | 'gaps' | 'review' | 'custom'
  type Lists = Partial<Record<ModelKind, ModelChoice[]>>
  type GapWay = 'keep' | 'computer' | 'key' | 'off'

  // Somebody invited onto a server finds its models already answering.
  let own = $state(false)
  let phase = $state<Phase>('choose')
  let provider = $state<ProviderId | null>(null)
  let keyText = $state('')
  let checking = $state(false)
  let saving = $state(false)
  let error = $state<string | null>(null)
  /** Ollama is not running: says where to get it, rather than only failing. */
  let noOllama = $state(false)

  let settings = $state<ModelSettings | null>(null)
  /** The lists each slot is chosen from, for its model suggestions. */
  let slotLists = $state<Partial<Record<SlotId, ModelChoice[]>>>({})
  /** Whose key each slot's is: the provider the person typed one for. */
  let via = $state<Partial<Record<SlotId, ProviderId>>>({})
  /** The one key typed for each provider, until the save. */
  let secrets = $state<Partial<Record<ProviderId, string>>>({})
  let machine = $state<MachineInfo | null>(null)
  /** What the Decision row goes back to when "a language model" is unticked. */
  let decisionFallback = $state<DecisionConfig | null>(null)

  // The gaps and how each is filled.
  /** What the vault held before this run, so a gap can keep it. */
  let existing = $state<ModelSettings | null>(null)
  let gapWay = $state<Partial<Record<SlotId, GapWay>>>({})
  let gapProvider = $state<Partial<Record<SlotId, ProviderId>>>({})
  let gapKey = $state<Partial<Record<SlotId, string>>>({})
  let gapBusy = $state<SlotId | null>(null)
  let gapError = $state<Partial<Record<SlotId, string>>>({})
  let gapFilled = $state<Partial<Record<SlotId, boolean>>>({})

  /** The presets that ask for one key (a gap can be filled from these). */
  const KEYED = PROVIDERS.filter((p) => p.needsKey)
  const preset = $derived(PROVIDERS.find((p) => p.id === provider) ?? null)

  /** On a phone or a remote window the models run on the computer that holds
   *  the vault, not on the device in the hand. */
  const remoteish = $derived(mobileShell || !!app.remote)
  const thisComputer = $derived(remoteish ? 'the computer that holds your vault' : 'this computer')
  function blurbOf(p: { id: string; blurb: string }): string {
    return p.id === 'local' && remoteish
      ? 'Everything on the computer that holds your vault, nothing sent anywhere. Chat through Ollama.'
      : p.blurb
  }

  onMount(() => {
    void models.load()
    void api
      .machineInfo()
      .then((m) => (machine = m))
      .catch(() => {})
  })

  const caps = $derived({
    decisions: models.localDecisions,
    speech: models.localSpeech,
    voice: models.localVoice,
  })

  /** The slots still off that a gap can fill: Large is shared with Medium and
   *  Small's work is simply not done, so neither is a gap; Decision falls back
   *  to Small. These three are what the assistant cannot do without. */
  function gapsOf(s: ModelSettings, before: ModelSettings | null): SlotId[] {
    return (['speech', 'voice', 'image'] as SlotId[]).filter(
      (slot) => !s[slot as 'speech'] || kept(s, before, slot),
    )
  }
  /** A slot the preset left exactly as the vault had it, and that was set up. */
  function kept(s: ModelSettings, before: ModelSettings | null, slot: SlotId): boolean {
    const was = before?.[slot as 'speech']
    return !!was && s[slot as 'speech'] === was
  }
  /** Fixed on arrival: a gap just filled must not vanish from under the hand
   *  that filled it. */
  let gaps = $state<SlotId[]>([])

  function choose(id: ProviderId) {
    provider = id
    error = null
    noOllama = false
    keyText = ''
    if (id === 'custom') {
      phase = 'custom'
    } else if (id === 'local') {
      phase = 'key'
      void useLocal()
    } else {
      phase = 'key'
    }
  }

  function back() {
    error = null
    noOllama = false
    if (phase === 'review') phase = gaps.length > 0 ? 'gaps' : 'choose'
    else phase = 'choose'
  }

  /** The base every preset starts from: what the vault holds now. A preset
   *  only overwrites the slots its provider serves, so a working voice or
   *  decision model is not switched off by choosing one that cannot do it. */
  function startFrom(): ModelSettings | null {
    const current = models.settings
    return current ? structuredClone($state.snapshot(current)) : null
  }

  /** Read every list a provider keeps for the slots it serves, in parallel.
   *  The first (chat) is the key check and must work; the rest are a head
   *  start, and a list that does not come is filled with the known names. */
  async function readLists(id: ProviderId, key: string | null): Promise<Lists> {
    const kinds = kindsServed(id)
    const read = await Promise.allSettled(
      kinds.map((kind) => {
        const endpoint = listEndpointOf(id, kind)
        return endpoint ? api.listModels(kind, endpoint, key) : Promise.resolve([])
      }),
    )
    const lists: Lists = {}
    kinds.forEach((kind, i) => {
      const r = read[i]
      if (r?.status === 'fulfilled') lists[kind] = r.value
    })
    return lists
  }

  /** Why a list could not be read, as a sentence for this provider. */
  function whyNot(id: ProviderId, e: unknown): string {
    const label = PROVIDERS.find((p) => p.id === id)?.label ?? 'The provider'
    const message = errorMessage(e)
    return keyRefused(message)
      ? `${label} refused that key. Check it was copied whole, and that it is for ${label}.`
      : `${label} could not be reached: ${message}`
  }

  /**
   * Remember each served slot's list and whose key it is -- only the slots
   * the provider serves. A slot kept from before (a voice from elsewhere, on a
   * re-run with a provider that has none) is not this provider's: filing this
   * key under its address would replace the key it works with.
   */
  function remember(id: ProviderId, built: ModelSettings, lists: Lists) {
    const lookup: Partial<Record<SlotId, ModelChoice[]>> = {}
    const owner: Partial<Record<SlotId, ProviderId>> = {}
    const serves = PROVIDERS.find((p) => p.id === id)?.serves ?? []
    for (const slot of SLOTS.map((s) => s.id)) {
      if (!built[slot as 'medium'] || !serves.includes(slot)) continue
      owner[slot] = id
      // Anthropic's decision model is one of its language models.
      const kind: ModelKind =
        built.decision?.api === 'llm' && slot === 'decision' ? 'chat' : kindOfSlot(slot)
      lookup[slot] = lists[kind] ?? []
    }
    slotLists = lookup
    via = owner
  }

  async function checkKey() {
    const id = provider
    const key = keyText.trim()
    if (!id || !key || checking) return
    checking = true
    error = null
    try {
      const chat = listEndpointOf(id, 'chat')
      if (!chat) return
      // The check itself: the first list, with the key typed.
      const first = await api.listModels('chat', chat, key)
      const rest = await readLists(id, key)
      const lists: Lists = { ...rest, chat: first }
      const base = startFrom()
      if (!base) {
        error = models.error ?? 'Your model settings could not be read.'
        return
      }
      const built = applyPreset(base, id, lists)
      secrets = { ...secrets, [id]: key }
      settings = built
      remember(id, built, lists)
      gapWay = {}
      gapFilled = {}
      next(base)
    } catch (e) {
      error = whyNot(id, e)
    } finally {
      checking = false
    }
  }

  /** Local: Ollama's own models for language, what the machine can run for the rest. */
  async function useLocal() {
    checking = true
    error = null
    noOllama = false
    try {
      let list: ModelChoice[] = []
      try {
        list = await api.listModels('chat', OLLAMA_URL)
      } catch {
        noOllama = true
        error = 'Ollama does not seem to be running on ' + thisComputer + '.'
        phase = 'key'
        return
      }
      if (list.length === 0) {
        noOllama = true
        error =
          'Ollama is running but has no models yet. Pull one, for example “ollama pull qwen3”.'
        phase = 'key'
        return
      }
      const base = startFrom()
      if (!base) {
        error = models.error ?? 'Your model settings could not be read.'
        phase = 'key'
        return
      }
      let built = applyPreset(base, 'local', { chat: list })
      for (const slot of ['decision', 'speech', 'voice', 'image'] as SlotId[]) {
        built = withLocal(built, slot, caps, machine)
      }
      settings = built
      remember('local', built, { chat: list })
      gapWay = {}
      gapFilled = {}
      next(base)
    } finally {
      checking = false
    }
  }

  /** On to the gaps if there are any to fill, else straight to the review. */
  function next(before: ModelSettings) {
    existing = before
    gaps = settings ? gapsOf(settings, before) : []
    const start: Partial<Record<SlotId, GapWay>> = {}
    for (const slot of gaps) if (settings && kept(settings, before, slot)) start[slot] = 'keep'
    gapWay = start
    // A kept slot keeps its own key: nobody's typed key is filed for it.
    const owners = { ...via }
    for (const slot of Object.keys(start) as SlotId[]) owners[slot] = undefined
    via = owners
    if (gaps.length > 0) phase = 'gaps'
    else enterReview()
  }

  function enterReview() {
    decisionFallback = settings && !decisionIsLlm(settings) ? settings.decision : null
    phase = 'review'
  }

  // ── Gaps ──────────────────────────────────────────────────────────

  const GAP_NOUN: Partial<Record<SlotId, string>> = {
    speech: 'listening (speech to text)',
    voice: 'a voice to talk back with',
    image: 'making pictures',
  }

  function wayOf(slot: SlotId): GapWay {
    return gapWay[slot] ?? 'off'
  }

  function pickWay(slot: SlotId, way: GapWay) {
    if (!settings) return
    gapWay = { ...gapWay, [slot]: way }
    gapError = { ...gapError, [slot]: '' }
    if (way === 'keep') {
      settings = { ...settings, [slot]: existing?.[slot as 'speech'] ?? null }
      via = { ...via, [slot]: undefined }
      gapFilled = { ...gapFilled, [slot]: false }
    } else if (way === 'computer') {
      settings = withLocal(settings, slot, caps, machine)
      via = { ...via, [slot]: 'local' }
      gapFilled = { ...gapFilled, [slot]: true }
    } else {
      // Off, or about to be filled from a key that has not been checked yet.
      settings = { ...settings, [slot]: null }
      gapFilled = { ...gapFilled, [slot]: false }
    }
  }

  /** The providers that can fill `slot` for somebody who has a key. */
  function sources(slot: SlotId) {
    return KEYED.filter((p) => p.serves.includes(slot))
  }

  async function fillFromKey(slot: SlotId) {
    const id = gapProvider[slot]
    const key = (gapKey[slot] ?? '').trim()
    if (!settings || !id || !key) return
    gapBusy = slot
    gapError = { ...gapError, [slot]: '' }
    try {
      const kind = kindOfSlot(slot)
      const endpoint = listEndpointOf(id, kind)
      if (!endpoint) return
      const list = await api.listModels(kind, endpoint, key)
      const offered: Lists = {}
      offered[kind] = list
      const filled = fillSlot(settings, slot, id, offered)
      if (!filled[slot as 'speech']) {
        gapError = { ...gapError, [slot]: 'That provider has nothing to offer for this.' }
        return
      }
      settings = filled
      secrets = { ...secrets, [id]: key }
      via = { ...via, [slot]: id }
      slotLists = { ...slotLists, [slot]: list }
      gapFilled = { ...gapFilled, [slot]: true }
    } catch (e) {
      gapError = { ...gapError, [slot]: whyNot(id, e) }
    } finally {
      gapBusy = null
    }
  }

  // ── Review ────────────────────────────────────────────────────────

  function rowLabel(slot: SlotId): string {
    return SLOTS.find((s) => s.id === slot)?.label ?? slot
  }

  /** What a slot says when it is off. */
  function offNote(slot: SlotId): string {
    switch (slot) {
      case 'large':
        return 'Uses the Medium model.'
      case 'small':
        return 'Off: the quick asks are not done.'
      case 'decision':
        return 'Off: mail is sorted on the Small model.'
      default:
        return 'Off.'
    }
  }

  function setModel(slot: SlotId, model: string) {
    if (settings) settings = withSlotModel(settings, slot, model.trim())
  }

  function toggleLlmDecision(on: boolean) {
    if (!settings) return
    settings = withDecisionLlm(settings, on, decisionFallback)
    if (on) {
      const owner = via.small ?? via.medium
      if (owner) via = { ...via, decision: owner }
      slotLists = { ...slotLists, decision: slotLists.small ?? slotLists.medium ?? [] }
    } else {
      via = { ...via, decision: provider ?? undefined }
    }
  }

  /** Whether a language model can be offered for decisions: only where there
   *  is a key's address to ask, not a model on this computer. */
  const canUseLlm = $derived(
    !!settings && settings.decision?.api !== 'local' && !isLoopback(settings.medium.baseUrl),
  )

  function suggestions(slot: SlotId): ModelChoice[] {
    return slotLists[slot] ?? []
  }

  async function startDownloads(chosen: ModelSettings): Promise<string[]> {
    const failed: string[] = []
    for (const d of localDownloads(chosen)) {
      try {
        if (d.kind === 'decision') await models.downloadLocal(d.id)
        else if (d.kind === 'speech') await models.downloadSpeech(d.id)
        else if (d.kind === 'voice') await models.downloadVoice(d.id)
        else await models.downloadImage(d.id)
      } catch (e) {
        failed.push(errorMessage(e))
      }
    }
    return failed
  }

  async function save() {
    if (!settings || saving) return
    saving = true
    error = null
    try {
      const chosen = $state.snapshot(settings)
      // The addresses first, then the keys: a key is filed under the address
      // its slot points at as saved, so the other order files it under the old.
      await models.save(chosen)
      for (const slot of SLOTS.map((s) => s.id)) {
        const endpoint = slotEndpoint(chosen, slot)
        if (!endpoint || isLoopback(endpoint)) continue
        const owner = via[slot]
        const key = owner ? secrets[owner] : undefined
        if (key) await models.setKey(slot, key)
      }
      // Downloads run in the background; the wizard does not wait for them.
      const failed = await startDownloads(chosen)
      if (failed.length > 0) {
        error = `Saved, but a download did not start: ${failed[0]}. You can start it in Settings → Models.`
      }
      await done()
    } catch (e) {
      error = errorMessage(e)
    } finally {
      saving = false
    }
  }

  const localCount = $derived(settings ? localDownloads(settings).length : 0)
</script>

<section class="step">
  {#if onboarding.invited && !own}
    <h2 class="title">Your server provides AI</h2>
    <p class="hint">
      The person who runs this server has set up the models, and they answer for you without a key
      of your own. You can still bring your own for anything, later, in Settings → Models.
    </p>
    <div class="save-row">
      <button class="btn" onclick={() => (own = true)}>Use my own</button>
      <button class="btn btn-primary" onclick={() => void done()}>Use the server's models</button>
    </div>
  {:else if phase === 'choose'}
    <p class="hint lead">
      Pick who answers. One key fills everything that provider can do, and you can change any of it
      on the next screen, or later in Settings.
    </p>
    <div class="providers" role="group" aria-label="AI provider">
      {#each PROVIDERS as p (p.id)}
        <button class="provider" class:on={provider === p.id} onclick={() => choose(p.id)}>
          <b>{p.label}</b>
          <span>{blurbOf(p)}</span>
        </button>
      {/each}
    </div>
    {#if onboarding.invited}
      <button class="link" onclick={() => (own = false)}>Use the server's models instead</button>
    {/if}
  {:else if phase === 'custom'}
    <p class="hint lead">
      Set each model yourself: any address that speaks the OpenAI API. Press Save in the panel, then
      continue.
    </p>
    <div class="panel-wrap"><ModelsPanel /></div>
    <div class="save-row">
      <button class="btn" onclick={back}>Choose another</button>
      <button class="btn btn-primary" onclick={() => void done()}>Continue</button>
    </div>
  {:else if phase === 'key' && preset}
    {#if preset.id === 'local'}
      <p class="hint lead">
        Language models run through Ollama on {thisComputer}, and nothing you ask leaves it.
      </p>
      {#if checking}
        <Loading />
      {:else}
        {#if error}<p class="error" role="alert">{error}</p>{/if}
        {#if noOllama}
          <p class="hint">
            Get Ollama from <a href="https://ollama.com" target="_blank" rel="noreferrer noopener"
              >ollama.com</a
            >, start it, pull a model, and try again.
          </p>
        {/if}
        <div class="save-row">
          <button class="btn" onclick={back}>Choose another</button>
          <button class="btn btn-primary" onclick={() => void useLocal()}>Try again</button>
        </div>
      {/if}
    {:else}
      <p class="hint lead">{blurbOf(preset)}</p>
      <label class="field-label" for="ai-key">{preset.label} API key</label>
      <input
        id="ai-key"
        class="field"
        type="password"
        bind:value={keyText}
        placeholder="Paste your key"
        spellcheck="false"
        autocomplete="off"
        onkeydown={(e) => e.key === 'Enter' && void checkKey()}
      />
      {#if preset.keyUrl}
        <p class="hint">
          Don't have one? <a href={preset.keyUrl} target="_blank" rel="noreferrer noopener"
            >Make one at {preset.label}</a
          >. It stays in your vault, sealed with everything else, and is only ever sent to {preset.label}.
        </p>
      {/if}
      {#if error}<p class="error" role="alert">{error}</p>{/if}
      <div class="save-row">
        <button class="btn" onclick={back}>Back</button>
        <button
          class="btn btn-primary"
          disabled={checking || !keyText.trim()}
          onclick={() => void checkKey()}
        >
          {checking ? 'Checking…' : 'Check key'}
        </button>
      </div>
    {/if}
  {:else if phase === 'gaps' && settings && preset}
    <p class="hint lead">
      {preset.label} cannot do everything. How should these be filled?
    </p>
    {#each gaps as slot (slot)}
      {@const way = wayOf(slot)}
      <div class="gap">
        <b>{rowLabel(slot)}</b>
        <span class="hint">Needed for {GAP_NOUN[slot]}.</span>
        <div class="seg-group" role="radiogroup" aria-label="How to fill {rowLabel(slot)}">
          {#if existing?.[slot as 'speech']}
            <button
              class="seg-opt"
              class:on={way === 'keep'}
              role="radio"
              aria-checked={way === 'keep'}
              onclick={() => pickWay(slot, 'keep')}
            >
              Keep what you have
            </button>
          {/if}
          <button
            class="seg-opt"
            class:on={way === 'computer'}
            role="radio"
            aria-checked={way === 'computer'}
            disabled={!canRunLocal(slot, caps, machine)}
            onclick={() => pickWay(slot, 'computer')}
          >
            {remoteish ? 'Vault computer' : 'This computer'}
          </button>
          <button
            class="seg-opt"
            class:on={way === 'key'}
            role="radio"
            aria-checked={way === 'key'}
            onclick={() => pickWay(slot, 'key')}
          >
            Another key
          </button>
          <button
            class="seg-opt"
            class:on={way === 'off'}
            role="radio"
            aria-checked={way === 'off'}
            onclick={() => pickWay(slot, 'off')}
          >
            Leave off
          </button>
        </div>
        {#if way === 'keep'}
          <p class="hint">Your current setup for this stays as it is.</p>
        {:else if way === 'computer' && gapFilled[slot]}
          <p class="hint">
            {slot === 'image'
              ? 'A picture model will download in the background.'
              : `It will download in the background; nothing leaves ${thisComputer}.`}
          </p>
        {:else if way === 'key'}
          <div class="presets" role="group" aria-label="Which provider">
            {#each sources(slot) as p (p.id)}
              <button
                class="chip"
                class:on={gapProvider[slot] === p.id}
                aria-pressed={gapProvider[slot] === p.id}
                onclick={() => (gapProvider = { ...gapProvider, [slot]: p.id })}
              >
                {p.label}
              </button>
            {/each}
          </div>
          {#if gapProvider[slot]}
            {@const chosen = PROVIDERS.find((p) => p.id === gapProvider[slot])}
            <input
              class="field"
              type="password"
              value={gapKey[slot] ?? ''}
              oninput={(e) => (gapKey = { ...gapKey, [slot]: e.currentTarget.value })}
              placeholder="{chosen?.label} API key"
              aria-label="{chosen?.label} API key"
              spellcheck="false"
              autocomplete="off"
            />
            {#if chosen?.keyUrl}
              <p class="hint">
                <a href={chosen.keyUrl} target="_blank" rel="noreferrer noopener"
                  >Where to get a {chosen.label} key</a
                >
              </p>
            {/if}
            <div>
              <button
                class="btn"
                disabled={gapBusy === slot || !(gapKey[slot] ?? '').trim()}
                onclick={() => void fillFromKey(slot)}
              >
                {gapBusy === slot ? 'Checking…' : gapFilled[slot] ? 'Filled' : 'Check key'}
              </button>
            </div>
          {/if}
        {/if}
        {#if gapError[slot]}<p class="error" role="alert">{gapError[slot]}</p>{/if}
      </div>
    {/each}
    <div class="save-row">
      <button class="btn" onclick={back}>Back</button>
      <button class="btn btn-primary" onclick={enterReview}>Continue</button>
    </div>
  {:else if phase === 'review' && settings}
    <p class="hint lead">
      Here is what will be used. Change a model to any name the provider lists, or type your own.
    </p>
    <ul class="rows">
      {#each SLOTS as { id: slot } (slot)}
        {@const model = slotModel(settings, slot)}
        {@const endpoint = slotEndpoint(settings, slot)}
        <li class="row">
          <span class="slot">{rowLabel(slot)}</span>
          {#if model == null}
            <span class="hint off">{offNote(slot)}</span>
          {:else}
            <span class="where"
              >{endpoint == null && remoteish
                ? 'Vault computer'
                : providerOfEndpoint(endpoint)}</span
            >
            {#if endpoint == null}
              <!-- On the vault's computer: nothing to look up, nothing to type. -->
              <span class="model">{slot === 'voice' ? 'Kokoro' : model}</span>
            {:else}
              <input
                class="field model"
                list="models-{slot}"
                value={model}
                aria-label="{rowLabel(slot)} model"
                spellcheck="false"
                onchange={(e) => setModel(slot, e.currentTarget.value)}
              />
              <datalist id="models-{slot}">
                {#each suggestions(slot) as m (m.id)}
                  <option value={m.id}>{m.name}</option>
                {/each}
              </datalist>
            {/if}
          {/if}
          {#if slot === 'decision' && canUseLlm}
            <label class="check-row llm">
              <input
                type="checkbox"
                checked={decisionIsLlm(settings)}
                onchange={(e) => toggleLlmDecision(e.currentTarget.checked)}
              />
              <span>Use a language model for decisions instead</span>
            </label>
          {/if}
        </li>
      {/each}
    </ul>
    {#if localCount > 0}
      <p class="hint">Models on {thisComputer} download in the background once you continue.</p>
    {/if}
    {#if error}<p class="error" role="alert">{error}</p>{/if}
    <div class="save-row">
      <button class="btn" onclick={back} disabled={saving}>Back</button>
      <button class="btn btn-primary" disabled={saving} onclick={() => void save()}>
        {saving ? 'Saving…' : 'Save and continue'}
      </button>
    </div>
  {/if}
</section>

<style>
  .step {
    display: flex;
    flex-direction: column;
    gap: var(--sp-3);
    min-width: 0;
  }
  .title {
    margin: 0;
    font-size: var(--text-lg);
  }
  .hint {
    margin: 0;
    font-size: var(--text-sm);
    line-height: var(--leading-normal);
    color: var(--fg-subtle);
    overflow-wrap: anywhere;
  }
  .hint.lead {
    color: var(--fg-muted);
  }
  .providers {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(190px, 1fr));
    gap: var(--sp-3);
  }
  .provider {
    display: flex;
    flex-direction: column;
    gap: var(--sp-1);
    padding: var(--sp-3) var(--sp-4);
    text-align: left;
    border: 1px solid var(--border);
    border-radius: var(--radius);
    background: var(--bg-raised);
    color: var(--fg);
    cursor: pointer;
  }
  .provider span {
    font-size: var(--text-sm);
    color: var(--fg-muted);
    line-height: var(--leading-normal);
  }
  .provider:hover {
    background: var(--bg-hover);
  }
  .provider.on {
    border-color: var(--accent);
  }
  .link {
    align-self: flex-start;
    padding: 0;
    background: none;
    border: none;
    color: var(--accent);
    cursor: pointer;
    text-decoration: underline;
  }
  .gap {
    display: flex;
    flex-direction: column;
    gap: var(--sp-2);
    padding: var(--sp-3) var(--sp-4);
    border: 1px solid var(--border);
    border-radius: var(--radius);
  }
  .presets {
    display: flex;
    flex-wrap: wrap;
    gap: var(--sp-2);
  }
  .chip {
    padding: 4px 12px;
    border: 1px solid var(--border);
    border-radius: 999px;
    background: transparent;
    color: var(--fg-muted);
    cursor: pointer;
  }
  .chip.on {
    border-color: var(--accent);
    color: var(--fg);
  }
  .rows {
    display: flex;
    flex-direction: column;
    gap: var(--sp-2);
    margin: 0;
    padding: 0;
    list-style: none;
  }
  .row {
    display: grid;
    grid-template-columns: 7.5rem 6.5rem minmax(0, 1fr);
    align-items: center;
    gap: var(--sp-2) var(--sp-3);
    padding: var(--sp-2) 0;
    border-bottom: 1px solid var(--border);
  }
  .slot {
    font-weight: 600;
  }
  .where {
    font-size: var(--text-sm);
    color: var(--fg-muted);
  }
  .off {
    grid-column: 2 / -1;
  }
  .model {
    min-width: 0;
  }
  .llm {
    grid-column: 1 / -1;
    font-size: var(--text-sm);
    color: var(--fg-muted);
  }

  /* Phones: compact cards, stacked review rows, nothing wider than the screen. */
  :global([data-phone]) .providers {
    grid-template-columns: minmax(0, 1fr);
    gap: var(--sp-2);
  }
  :global([data-phone]) .provider {
    min-height: 44px;
    padding: var(--sp-2) var(--sp-3);
    gap: 2px;
  }
  :global([data-phone]) .provider span {
    line-height: 1.35;
  }
  :global([data-phone]) .gap {
    padding: var(--sp-2) var(--sp-3);
    min-width: 0;
  }
  :global([data-phone]) .gap :global(.seg-group) {
    flex-wrap: wrap;
    max-width: 100%;
  }
  :global([data-phone]) .gap :global(.seg-opt) {
    min-height: 44px;
    flex: 1 1 auto;
  }
  :global([data-phone]) .chip {
    min-height: 44px;
    padding: 0 var(--sp-4);
  }
  :global([data-phone]) .step :global(input.field) {
    font-size: 16px;
    min-height: 44px;
    width: 100%;
    max-width: 100%;
    box-sizing: border-box;
  }
  :global([data-phone]) .step :global(.btn) {
    min-height: 44px;
  }
  :global([data-phone]) .link {
    min-height: 44px;
  }
  :global([data-phone]) .row {
    grid-template-columns: minmax(0, 1fr) auto;
  }
  :global([data-phone]) .row .where {
    text-align: right;
  }
  :global([data-phone]) .row .model {
    grid-column: 1 / -1;
  }
  :global([data-phone]) .off {
    grid-column: 1 / -1;
  }
  :global([data-phone]) .llm {
    min-height: 44px;
  }
  /* The inline models panel keeps its own layout; it scrolls here, not the page. */
  .panel-wrap {
    min-width: 0;
    max-width: 100%;
  }
  :global([data-phone]) .panel-wrap {
    overflow-x: auto;
  }
</style>
