<script module lang="ts">
  // One view for both cards: each save sends the whole choice, so a card
  // holding an older copy would undo what the other just did.
  import { api, mobileShell } from '../lib/api'
  import type { DeviceSpeech, DeviceSpeechView } from '../lib/types'

  let shared = $state<{ view: DeviceSpeechView | null; loading: boolean }>({
    view: null,
    loading: false,
  })

  async function load() {
    if (shared.view || shared.loading) return
    shared.loading = true
    try {
      shared.view = await api.deviceSpeech()
    } catch {
      // No shell to ask: the card stays out.
    } finally {
      shared.loading = false
    }
  }

  async function save(choice: DeviceSpeech) {
    // A plain copy: what was not picked again is still the view's own.
    shared.view = await api.setDeviceSpeech($state.snapshot(choice))
  }
</script>

<script lang="ts">
  // What this device hears or speaks with, if not what the vault chose above.
  // It is the device's own setting, so it saves at once when something is
  // picked and is no part of the Models page's Save.

  import type { Snippet } from 'svelte'
  import {
    SAME,
    pickBuiltinVoice,
    pickSpeech,
    pickSpeed,
    pickVoice,
    reasonHint,
    speechOptions,
    speechValue,
    voiceOptions,
    voiceValue,
    voicesByLanguage,
    worthShowing,
  } from '../lib/deviceSpeech'
  import { errorMessage, handle, isLocked } from '../lib/errors'
  import { models } from '../lib/models.svelte'

  let {
    kind,
    kit,
  }: {
    kind: 'speech' | 'voice'
    /** The speech kit and its download, when the card above is off and does
     *  not show it: listening needs it whatever turns speech into text. */
    kit?: Snippet
  } = $props()

  const view = $derived(shared.view)
  const device = $derived(view?.device ?? 'device')
  const show = $derived(worthShowing(view, kind))
  const options = $derived(
    !view
      ? []
      : kind === 'speech'
        ? speechOptions(view, models.speech)
        : voiceOptions(view, models.voiceModels),
  )
  const value = $derived(
    !view
      ? SAME
      : kind === 'speech'
        ? speechValue(view.choice.speech)
        : voiceValue(view.choice.voice),
  )
  const unavailable = $derived(
    !view ? null : reasonHint(kind === 'speech' ? view.hearing : view.speaking),
  )
  const voice = $derived(view?.choice.voice ?? null)
  const synth = $derived(voice?.synthesiser ?? null)
  const builtinVoice = $derived(synth?.type === 'builtin' ? synth.voice : null)
  const groups = $derived(voicesByLanguage(view?.voices ?? []))

  let error = $state<string | null>(null)
  let saving = $state(false)
  let speed = $derived(voice?.speed ?? 1)
  let trying = $state(false)
  let tried = $state<string | null>(null)

  $effect(() => {
    void load()
    if (kind === 'speech') void models.refreshSpeech().catch(() => {})
    else void models.refreshVoice().catch(() => {})
  })

  /** Save `choice`. A refusal is shown here and the select goes back to what
   *  is saved. */
  async function put(choice: DeviceSpeech, back?: HTMLSelectElement) {
    saving = true
    error = null
    try {
      await save(choice)
    } catch (e) {
      if (isLocked(e)) await handle(e)
      else error = errorMessage(e)
      if (back) back.value = value
    } finally {
      saving = false
    }
  }

  function pick(e: Event & { currentTarget: HTMLSelectElement }) {
    if (!view) return
    const next = e.currentTarget.value
    void put(
      kind === 'speech' ? pickSpeech(view.choice, next) : pickVoice(view.choice, next),
      e.currentTarget,
    )
  }

  function pickBuiltin(e: Event & { currentTarget: HTMLSelectElement }) {
    if (!view) return
    const id = e.currentTarget.value || null
    void put(pickBuiltinVoice(view.choice, id), e.currentTarget)
  }

  function setSpeed() {
    if (!view) return
    void put(pickSpeed(view.choice, speed))
  }

  /** Say a sentence in the voice this device would use, and wait until it
   *  has been said. */
  async function tryIt() {
    trying = true
    tried = null
    try {
      const url = await models.sampleDeviceVoice(builtinVoice, speed)
      try {
        const audio = new Audio(url)
        await new Promise<void>((resolve, reject) => {
          audio.onended = () => resolve()
          audio.onerror = () => reject(new Error('The sample could not be played.'))
          audio.play().catch(reject)
        })
      } finally {
        URL.revokeObjectURL(url)
      }
    } catch (e) {
      tried = e instanceof Error ? e.message : String(e)
    } finally {
      trying = false
    }
  }
</script>

{#if view && show}
  <section class="card" aria-labelledby="device-{kind}">
    <div class="head">
      <span class="eyebrow" id="device-{kind}">On this {device}</span>
    </div>
    <p class="hint">
      {kind === 'speech'
        ? `What this ${device} uses to turn speech into text, if not what is chosen above.`
        : `What this ${device} uses to speak, if not what is chosen above.`}
    </p>

    <label class="setting">
      <span class="sr-only">{kind === 'speech' ? 'Speech' : 'Voice'} on this {device}</span>
      <select {value} disabled={saving} onchange={pick}>
        {#each options as o (o.value)}
          <option value={o.value} disabled={o.disabled}>{o.label}</option>
        {/each}
      </select>
    </label>
    {#if unavailable && view.ownSpeech}
      <p class="hint">{unavailable}</p>
    {/if}

    {#if value !== SAME}
      {#if kind === 'speech'}
        {#if value === 'builtin'}
          <p class="hint">Nothing leaves this {device}.</p>
        {/if}
        {@render kit?.()}
      {:else}
        {#if synth?.type === 'builtin'}
          <label class="setting">
            <span>Voice</span>
            <select value={builtinVoice ?? ''} disabled={saving} onchange={pickBuiltin}>
              <option value="">This {device}'s usual voice</option>
              {#each groups as g (g.language)}
                <optgroup label={g.language}>
                  {#each g.voices as v (v.id)}
                    <option value={v.id}>{v.name}{v.natural ? ' · natural' : ''}</option>
                  {/each}
                </optgroup>
              {/each}
            </select>
          </label>
          <p class="hint">Nothing leaves this {device}.</p>
        {/if}
        <label class="setting">
          <span>Speed · {Number(speed.toFixed(2))}×</span>
          <input
            type="range"
            min="0.5"
            max="2"
            step="0.05"
            value={speed}
            disabled={saving}
            oninput={(e) => (speed = Number(e.currentTarget.value))}
            onchange={setSpeed}
          />
        </label>
        <div class="row">
          <button class="btn" disabled={trying || saving} onclick={() => void tryIt()}>
            {trying ? 'Playing…' : 'Try it'}
          </button>
          {#if tried}<span class="hint" role="status">{tried}</span>{/if}
        </div>
      {/if}
    {/if}

    <p class="hint">
      {mobileShell
        ? `Used when you talk to Jatayu on this ${device}.`
        : view.remote
          ? `Used when you talk to Jatayu, dictate or listen on this ${device}.`
          : `Meeting notes, dictation, voice mode and Listen on this ${device} use it.`}
    </p>
    {#if error}<p class="error" role="alert">{error}</p>{/if}
  </section>
{/if}

<style>
  section {
    display: flex;
    flex-direction: column;
    gap: var(--sp-3);
    min-width: 0;
  }
  .card {
    padding: var(--sp-4);
    border: 1px solid var(--border);
    border-radius: var(--radius);
    background: var(--bg);
  }
  .head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--sp-3);
  }
  .hint {
    margin: 0;
    font-size: var(--text-sm);
    line-height: var(--leading-normal);
    color: var(--fg-subtle);
    overflow-wrap: anywhere;
  }
  .setting {
    display: flex;
    flex-direction: column;
    gap: var(--sp-2);
    min-width: 0;
  }
  .setting > span:not(.sr-only) {
    font-size: var(--text-sm);
    font-weight: 550;
    color: var(--fg-muted);
  }
  select {
    width: 100%;
    min-width: 0;
    padding: var(--sp-2) var(--sp-3);
    border: 1px solid var(--border);
    border-radius: var(--radius);
    background: var(--bg);
    color: var(--fg);
    font: inherit;
    font-size: var(--text-base);
  }
  select:focus {
    outline: none;
    border-color: var(--accent);
    box-shadow: 0 0 0 3px color-mix(in oklab, var(--accent) 16%, transparent);
  }
  input[type='range'] {
    width: 100%;
    padding: 0;
    accent-color: var(--accent);
  }
  .row {
    display: flex;
    align-items: center;
    gap: var(--sp-3);
    min-width: 0;
  }
</style>
