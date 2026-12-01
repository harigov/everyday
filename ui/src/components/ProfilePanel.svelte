<script lang="ts">
  // Who the vault belongs to: the About You tab.
  //
  // Two halves, here together because they answer one question. First, six
  // fields the assistant reads. Then the areas -- the parts of a life this
  // vault files things under, which used to be defined in the Overview's
  // sidebar and are a standing fact about the person rather than one app's
  // data. See `AreasPanel` for why they moved.
  //
  // The halves save differently, and that is deliberate rather than untidy.
  // The fields are a form with an explicit Save, because a half-typed
  // birthday must never be written; an area is a record, and renaming one is a
  // write in the same way renaming a project is. So they are two tabs rather
  // than one column: the areas used to sit under the Save, where the button
  // read as being for a list that had already saved itself, and the page grew
  // tall enough that the Save ended up in the middle of the scroll. Now the
  // Save is pinned to the foot of the fields' tab and the areas tab has none.
  //
  // Six fields, and the reason they exist is one sentence at the top: the
  // assistant was being asked to be a secretary while knowing nothing about
  // the person it worked for. Not their name, not their age, not what they do
  // all day, not which city's weather matters. Every one of those changes the
  // answer to an ordinary question, and none of them is something a model
  // should be inferring from the contents of somebody's journal.
  //
  // Edited on a draft with an explicit Save, like the assistant's own tab, so
  // that a half-typed birthday is never written.

  import { api } from '../lib/api'
  import { app } from '../lib/state.svelte'
  import AreasPanel from './AreasPanel.svelte'
  import WhatMatters from './WhatMatters.svelte'
  import GrowthSettings from './GrowthSettings.svelte'
  import SubTabs from './SubTabs.svelte'
  import type { Profile } from '../lib/types'

  let draft = $state<Profile | null>(null)
  let notice = $state<string | null>(null)
  let saving = $state(false)
  let noticeTimer: ReturnType<typeof setTimeout> | null = null
  type Sub = 'about' | 'areas' | 'matters'
  let sub = $state<Sub>('about')
  // What was last read or written, to tell whether the fields have a change
  // waiting. The Save is on the About you tab only, so a name typed there and
  // then left for Areas would otherwise wait unsaved with nothing to say so.
  let saved = $state('')
  const unsaved = $derived(!!draft && JSON.stringify(draft) !== saved)

  // Which tabs there are: Areas where the Overview is, and what matters now
  // where the assistant is. With one left there is nothing to pick between.
  const tabs = $derived<{ id: Sub; label: string }[]>([
    { id: 'about', label: unsaved ? 'About you (unsaved)' : 'About you' },
    ...(app.supportsAssistant ? [{ id: 'matters' as Sub, label: 'What matters now' }] : []),
    ...(app.supportsOverview ? [{ id: 'areas' as Sub, label: 'Areas' }] : []),
  ])
  // A tab that has gone away (a vault switched under the page) falls back.
  const shown = $derived(tabs.some((t) => t.id === sub) ? sub : 'about')

  // Loaded here rather than in a store: nothing else in the interface draws
  // it yet, and a store would be a singleton kept in memory for one dialog.
  void (async () => {
    try {
      draft = await api.profile()
      saved = JSON.stringify(draft)
    } catch {
      // A profile that cannot be read leaves the fields empty and the Save
      // button honest about what it will do.
      draft = {
        firstName: '',
        lastName: '',
        born: null,
        gender: '',
        location: '',
        about: '',
      }
      saved = JSON.stringify(draft)
    }
  })()

  function touched() {
    if (noticeTimer) clearTimeout(noticeTimer)
    noticeTimer = null
    notice = null
  }

  async function save() {
    if (!draft) return
    touched()
    saving = true
    try {
      draft = await api.saveProfile($state.snapshot(draft))
      saved = JSON.stringify(draft)
      notice = 'Saved.'
      noticeTimer = setTimeout(() => (notice = null), 2400)
    } catch (e) {
      notice = e instanceof Error ? e.message : String(e)
    } finally {
      saving = false
    }
  }
</script>

{#if draft}
  <!-- Areas only where the Overview is, and what matters now only where the
       assistant is, as before: with no tabs to pick between, the fields are
       the whole page. -->
  {#if tabs.length > 1}
    <SubTabs {tabs} bind:value={sub} label="About you" />
  {/if}

  {#if shown === 'about'}
    <section>
      <p class="lead">
        The assistant reads all of this, every time you talk to it and every time one of its
        routines runs. It is for the handful of things that do not change — anything that does, tell
        it and it will remember.
      </p>
    </section>

    <section>
      <h3 class="eyebrow">Name</h3>
      <div class="pair">
        <input
          class="field"
          placeholder="First name"
          bind:value={draft.firstName}
          oninput={touched}
          autocomplete="given-name"
        />
        <input
          class="field"
          placeholder="Last name"
          bind:value={draft.lastName}
          oninput={touched}
          autocomplete="family-name"
        />
      </div>
    </section>

    <section>
      <h3 class="eyebrow">Born</h3>
      <input
        class="field"
        type="date"
        value={draft.born ?? ''}
        oninput={(e) => {
          draft!.born = e.currentTarget.value || null
          touched()
        }}
      />
      <p class="hint">Your age is worked out from this rather than left to the model to guess.</p>
    </section>

    <section>
      <h3 class="eyebrow">Gender</h3>
      <input
        class="field"
        placeholder="However you would put it"
        bind:value={draft.gender}
        oninput={touched}
      />
      <p class="hint">A free field, not a list. Nothing in the application branches on it.</p>
    </section>

    <section>
      <h3 class="eyebrow">Where you live</h3>
      <input class="field" placeholder="City" bind:value={draft.location} oninput={touched} />
    </section>

    <section>
      <h3 class="eyebrow">In your own words</h3>
      <textarea
        class="field area"
        rows="12"
        placeholder="Your work, your family, what you are trying to do this year, what you care about. Written as you would say it."
        bind:value={draft.about}
        oninput={touched}
      ></textarea>
    </section>

    <div class="save save-row">
      {#if notice}<span class="notice" role="status">{notice}</span>{/if}
      <button class="btn btn-primary" onclick={save} disabled={saving || !app.status?.writable}>
        {saving ? 'Saving…' : 'Save'}
      </button>
    </div>
  {:else if shown === 'matters'}
    <!-- Priorities and pauses write as they are said, each with its own
         control, so this tab has no Save either; see WhatMatters. -->
    <WhatMatters />
    <!-- Feedback sits under it: what you are working on is the same kind of
         thing, and it writes as it is changed too. -->
    <GrowthSettings />
  {:else}
    <!-- A tab of its own, with no Save: an area writes as it is edited, and
         a Save button beside a list that has already saved itself would be
         a button that appears to be for the list. The fields' draft is this
         component's, so an unsaved name waits on the other tab meanwhile. -->
    <AreasPanel />
  {/if}
{/if}

<style>
  section {
    display: grid;
    gap: var(--sp-2);
    padding: var(--sp-4) 0;
    border-bottom: 1px solid var(--border);
  }

  .lead {
    color: var(--fg-muted);
    font-size: var(--text-sm);
    line-height: 1.55;
  }

  .pair {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: var(--sp-2);
  }

  .area {
    resize: vertical;
    font-family: inherit;
    line-height: 1.5;
  }

  .hint {
    color: var(--fg-faint);
    font-size: var(--text-xs);
  }
</style>
