<script lang="ts">
  // Settings → Notices → How you're reached: being away, then each source's
  // choices -- how much it matters, where it reaches you, whether it is
  // muted -- and how many interruptions an hour are too many.
  //
  // Away is saved the moment it is switched, through its own commands: it is
  // a state somebody is in, not a preference, and it is above the draft so
  // nothing that saves itself comes after the Save the page ends on. The
  // sources and the limit are one draft, saved together, the way Assistant's
  // settings are -- a page of a dozen sources saved click by click would
  // have saves crossing in the air.
  //
  // A source left at its own priority and Auto is not written at all, so a
  // better default later reaches everybody who never chose.

  import { untrack } from 'svelte'
  import { awayText, channelLabel, sourceName, urgencyLabel } from '../lib/notices'
  import { notices } from '../lib/notices.svelte'
  import type {
    NoticeChannel,
    NoticeSettings,
    NoticeSource,
    NoticeUrgency,
    SourcePref,
  } from '../lib/types'
  import Loading from './Loading.svelte'
  import NoticesChannels from './NoticesChannels.svelte'
  import NoticesPhones from './NoticesPhones.svelte'
  import NoticesTime from './NoticesTime.svelte'
  import NoticesUrgency from './NoticesUrgency.svelte'

  /** The most the service keeps (`save_notice_prefs` clamps to it). */
  const MAX_LIMIT = 120

  interface Choice {
    urgency: NoticeUrgency | null
    channel: NoticeChannel | null
    muted: boolean
  }
  interface Draft {
    prefs: Record<string, Choice>
    limit: number
  }

  const NO_CHOICE: Choice = { urgency: null, channel: null, muted: false }

  function draftOf(s: NoticeSettings): Draft {
    const prefs: Record<string, Choice> = {}
    for (const p of s.prefs) {
      const c = { urgency: p.urgency ?? null, channel: p.channel ?? null, muted: p.muted ?? false }
      if (c.urgency || c.channel || c.muted) prefs[p.source] = c
    }
    return { prefs, limit: s.limitPerHour }
  }

  let draft = $state<Draft | null>(null)
  /** The draft as last loaded or saved, to tell whether anything changed. */
  let base = $state('')
  let saving = $state(false)
  let notice = $state<string | null>(null)

  // Filled once, when the settings first arrive: the store polls, and a
  // poll landing while somebody is choosing must not undo their choice.
  $effect(() => {
    const settings = notices.settings
    if (!settings) return
    untrack(() => {
      if (draft) return
      draft = draftOf(settings)
      base = JSON.stringify(draft)
    })
  })

  const dirty = $derived(!!draft && JSON.stringify(draft) !== base)

  function choiceOf(key: string): Choice {
    return draft?.prefs[key] ?? NO_CHOICE
  }

  function choose(s: NoticeSource, patch: Partial<Choice>) {
    if (!draft) return
    const next = { ...choiceOf(s.key), ...patch }
    // Its own priority picked again is no choice at all: say nothing, so
    // the source's default holds.
    if (next.urgency === s.urgency) next.urgency = null
    if (next.urgency || next.channel || next.muted) draft.prefs[s.key] = next
    else delete draft.prefs[s.key]
    notice = null
  }

  /** "Needs you · Your chat", "Muted": what a closed row says it is set to. */
  function summary(s: NoticeSource): string {
    const c = choiceOf(s.key)
    if (c.muted) return 'Muted'
    return `${urgencyLabel(c.urgency ?? s.urgency)} · ${c.channel ? channelLabel(c.channel) : 'Auto'}`
  }

  async function save() {
    if (!draft || saving) return
    const prefs: SourcePref[] = Object.entries(draft.prefs).map(([source, c]) => ({
      source,
      ...(c.urgency ? { urgency: c.urgency } : {}),
      ...(c.channel ? { channel: c.channel } : {}),
      ...(c.muted ? { muted: true } : {}),
    }))
    // An emptied field is no answer, not "no limit": the limit stays.
    const limit = Number.isFinite(draft.limit)
      ? Math.min(MAX_LIMIT, Math.max(0, Math.round(draft.limit)))
      : (notices.settings?.limitPerHour ?? 0)
    saving = true
    notice = null
    try {
      // A failure is said over the window by the store, as every failed
      // write is; the draft stays, so pressing Save again is a retry.
      if (!(await notices.savePrefs(prefs, limit))) return
      draft = notices.settings ? draftOf(notices.settings) : { ...draft, limit }
      base = JSON.stringify(draft)
      notice = 'Saved.'
    } finally {
      saving = false
    }
  }

  // ── Away ───────────────────────────────────────────────────────────────

  const away = $derived(notices.settings?.away ?? null)
  /** When they will be back, for the next time Away is switched on. */
  let backAt = $state<string | null>(null)
  let switching = $state(false)

  async function setAway(on: boolean) {
    if (switching) return
    switching = true
    try {
      if (on) await notices.setAway(backAt ?? undefined)
      else await notices.endAway()
    } finally {
      switching = false
    }
  }

  /**
   * A time picked under Away. While away it moves the return at once --
   * the service keeps when they left, so "while you were out" still counts
   * from then -- and a cleared field means until they say they are back.
   * Not away, it is kept for when the switch goes on.
   */
  async function backAtChanged(at: string | null) {
    if (!notices.away) {
      backAt = at
      return
    }
    if (switching) return
    switching = true
    try {
      await notices.setAway(at ?? undefined, away?.said ?? '')
    } finally {
      switching = false
    }
  }
</script>

{#if !notices.settings || !draft}
  <Loading />
{:else}
  <NoticesPhones />
  <section>
    <h3 class="eyebrow">Away</h3>
    <label class="check-row" class:disabled={switching}>
      <input
        type="checkbox"
        checked={notices.away}
        disabled={switching}
        onchange={(e) => void setAway(e.currentTarget.checked)}
      />
      <span>
        <b>I’m away</b>
        <small>
          {#if notices.away && away}{awayText(away)}.{/if}
          What needs you reaches your phone, or a voice session if one is open; the rest is kept and told
          when you are back.
        </small>
      </span>
    </label>
    <div class="back">
      <span>Back at</span>
      <NoticesTime
        value={notices.away ? (away?.until ?? null) : backAt}
        label="Back at, optional"
        disabled={switching}
        onchange={(at: string | null) => void backAtChanged(at)}
      />
      <span class="hint">
        {notices.away
          ? 'Change it to move when you are back.'
          : 'Optional. Left empty, until you say you are back.'}
      </span>
    </div>
  </section>

  <section>
    <h3 class="eyebrow">Each source</h3>
    <p class="hint">
      How much each kind of thing matters and where it reaches you. Auto lets Jatayu choose by where
      you are: aloud if a voice session is open, at your desk, or your chat.
    </p>
    <ul class="sources">
      {#each notices.sources as s (s.key)}
        {@const name = sourceName(s.key, notices.sources)}
        {@const c = choiceOf(s.key)}
        <li>
          <details class="source">
            <summary>
              <span class="what">
                <b>{name}</b>
                <small>{s.about}</small>
              </span>
              <span class="set">{s.ownAction ? 'Where you are' : summary(s)}</span>
            </summary>
            <div class="choices">
              {#if s.ownAction}
                <p class="hint">
                  Feedback on something you did yourself is shown where you did it, and never sent
                  anywhere else.
                </p>
              {:else}
                <NoticesUrgency
                  value={c.urgency ?? s.urgency}
                  label="How much {name} matters"
                  onchange={(u: NoticeUrgency) => choose(s, { urgency: u })}
                />
                <NoticesChannels
                  value={c.channel}
                  label="Where {name} reaches you"
                  onchange={(ch: NoticeChannel | null) => choose(s, { channel: ch })}
                />
                <label class="check-row">
                  <input
                    type="checkbox"
                    checked={c.muted}
                    onchange={(e) => choose(s, { muted: e.currentTarget.checked })}
                  />
                  <span>
                    <b>Mute</b>
                    <small>
                      Jatayu sends nothing more of its own for it. What it already shows, like a
                      notification on this computer, still comes.
                    </small>
                  </span>
                </label>
              {/if}
            </div>
          </details>
        </li>
      {/each}
    </ul>
  </section>

  <section>
    <h3 class="eyebrow">Interruptions</h3>
    <label class="setting narrow">
      <span>Interruptions an hour</span>
      <input
        type="number"
        min="0"
        max={MAX_LIMIT}
        value={draft.limit}
        oninput={(e) => {
          if (draft) draft.limit = e.currentTarget.valueAsNumber
          notice = null
        }}
      />
    </label>
    <p class="hint">
      After this many in an hour, anything below Needs you waits and comes together. Only what
      Jatayu sends on its own counts. At 0 there is no limit.
    </p>
  </section>

  <div class="save save-row">
    {#if notice}<span class="notice" role="status">{notice}</span>{/if}
    <button class="btn btn-primary" onclick={() => void save()} disabled={saving || !dirty}>
      {saving ? 'Saving…' : 'Save'}
    </button>
  </div>
{/if}

<style>
  section {
    display: flex;
    flex-direction: column;
    gap: var(--sp-3);
    min-width: 0;
  }
  section + section,
  :global(section) + section {
    margin-top: var(--sp-6);
  }

  /* Under the switch, set in to where its words start. */
  .back {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--sp-2) var(--sp-3);
    padding-left: calc(var(--sp-3) + 16px);
    font-size: var(--text-sm);
    color: var(--fg-muted);
  }

  .sources {
    display: grid;
    gap: var(--sp-2);
    margin: 0;
    padding: 0;
    list-style: none;
  }
  /* A row per source, closed to what it is set to; open, its choices. */
  .source {
    border: 1px solid var(--border);
    border-radius: var(--radius);
    background: var(--bg);
  }
  .source > summary {
    display: flex;
    align-items: center;
    gap: var(--sp-3);
    padding: var(--sp-3) var(--sp-4);
    cursor: pointer;
    list-style: none;
  }
  .source > summary::-webkit-details-marker {
    display: none;
  }
  .what {
    display: grid;
    flex: 1;
    gap: 2px;
    min-width: 0;
  }
  .what b {
    font-weight: 600;
  }
  .what small {
    font-size: var(--text-sm);
    color: var(--fg-subtle);
    line-height: var(--leading-normal);
  }
  .set {
    flex: none;
    font-size: var(--text-sm);
    color: var(--fg-muted);
  }
  .choices {
    display: flex;
    flex-direction: column;
    gap: var(--sp-3);
    padding: 0 var(--sp-4) var(--sp-4);
  }

  /* A caption over a number, the way Assistant's settings draw theirs. */
  .setting {
    display: flex;
    flex-direction: column;
    gap: var(--sp-2);
    min-width: 0;
  }
  .setting > span {
    font-size: var(--text-sm);
    font-weight: 550;
    color: var(--fg-muted);
  }
  .setting input {
    padding: var(--sp-2) var(--sp-3);
    border: 1px solid var(--border);
    border-radius: var(--radius);
    background: var(--bg);
    color: var(--fg);
    font: inherit;
    font-size: var(--text-base);
    user-select: text;
  }
  .setting input:focus {
    outline: none;
    border-color: var(--accent);
    box-shadow: 0 0 0 3px color-mix(in oklab, var(--accent) 16%, transparent);
  }
  /* A count is two digits, and a box the width of the page invites a
     number nobody meant to type. */
  .setting.narrow input {
    width: 110px;
  }

  :global([data-phone]) .source > summary {
    flex-wrap: wrap;
  }
</style>
