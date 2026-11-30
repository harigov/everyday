<script lang="ts">
  // Sources for what you like: the interview's interests, looked up in the
  // same two public directories the Feed's own directory uses, shown as small
  // cards with a Follow tick. The best hit for each interest starts ticked,
  // because a starting list somebody can untick is kinder than an empty one.
  //
  // Nothing is followed until `save` is called -- by the Apps step's Continue
  // -- and what is already followed is left alone, so coming back through the
  // wizard never adds a source twice.
  import { api } from '../../lib/api'
  import { accounts } from '../../lib/accounts.svelte'
  import { app } from '../../lib/state.svelte'
  import { errorMessage } from '../../lib/errors'
  import { feed } from '../../lib/feed.svelte'
  import { onboarding } from '../../lib/onboarding.svelte'
  import type { NewSource } from '../../lib/types'
  import { interestTerms } from './setup-helpers'

  /** One card: something that can be followed, found for one interest. */
  interface Pick {
    /** The feed's address, which is also what makes it the same source twice. */
    key: string
    title: string
    note: string
    icon: string
    source: NewSource
  }

  interface Group {
    term: string
    picks: Pick[]
  }

  const terms = $derived(
    interestTerms(onboarding.answers.interests, onboarding.answers.interestsMore),
  )

  let groups = $state<Group[]>([])
  let looking = $state(false)
  let failed = $state(false)
  let ticked = $state<Record<string, boolean>>({})
  let newsletters = $state(false)
  let newslettersFollowed = $state(false)
  let problem = $state<string | null>(null)

  const hasMail = $derived(app.supportsMail && accounts.list.length > 0)

  void accounts.load()
  // The Newsletters source may already be there (the Feed follows it once, by
  // itself, when mail first arrives): then there is nothing to offer.
  void api
    .newsSources()
    .then((list) => {
      newslettersFollowed = list.some((s) => s.source.kind.type === 'newsletters')
      newsletters = hasMail && !newslettersFollowed
    })
    .catch(() => {})

  async function look(list: string[]) {
    looking = true
    failed = false
    const found: Group[] = []
    // One term at a time: each is a request to a public directory, and a
    // handful in a row is politer than a handful at once.
    for (const term of list) {
      const [feeds, shows] = await Promise.all([
        api.searchFeeds(term, 3).catch(() => null),
        api.searchPodcasts(term, 2).catch(() => null),
      ])
      if (feeds === null && shows === null) {
        failed = true
        continue
      }
      const picks: Pick[] = [
        ...(feeds ?? [])
          .filter((h) => !h.followed)
          .map((h): Pick => ({
            key: h.feedUrl,
            title: h.title,
            note: h.description || h.siteUrl,
            icon: h.icon,
            source: { type: 'web', url: h.feedUrl, title: h.title },
          })),
        ...(shows ?? [])
          .filter((h) => !h.followed)
          .map((h): Pick => ({
            key: h.feedUrl,
            title: h.title,
            note: `Podcast${h.author ? ` · ${h.author}` : ''}`,
            icon: h.artwork,
            source: {
              type: 'podcast',
              url: h.feedUrl,
              title: h.title,
              directoryId: h.directoryId,
              author: h.author,
            },
          })),
      ]
      if (picks.length === 0) continue
      found.push({ term, picks })
      // The top hit per interest, once: never a feed another interest ticked.
      const first = picks.find((p) => !(p.key in ticked))
      if (first) ticked[first.key] = true
    }
    groups = found
    looking = false
  }

  // Look once, when there is something to look for. The terms are read at
  // that moment; editing the interview afterwards is another visit.
  let started = false
  $effect(() => {
    if (started || terms.length === 0) return
    started = true
    void look($state.snapshot(terms))
  })

  /** Follow what is ticked. Each on its own, so one refused (already
   *  followed, a dead address) does not stop the rest. */
  export async function save(): Promise<void> {
    problem = null
    const wanted: NewSource[] = []
    const seen = new Set<string>()
    for (const g of groups) {
      for (const p of g.picks) {
        if (ticked[p.key] && !seen.has(p.key)) {
          seen.add(p.key)
          wanted.push(p.source)
        }
      }
    }
    if (newsletters && hasMail && !newslettersFollowed) wanted.push({ type: 'newsletters' })
    let refused = 0
    for (const source of wanted) {
      try {
        await api.addNewsSource(source)
      } catch (e) {
        refused += 1
        problem = errorMessage(e)
      }
    }
    if (wanted.length > 0) void feed.refreshSources()
    if (refused > 0 && refused === wanted.length)
      throw new Error(problem ?? 'Could not follow those.')
  }
</script>

<div class="picks">
  <span class="eyebrow">Sources for what you like</span>

  {#if terms.length === 0}
    <p class="hint">
      Tell Jatayu what you like in "Getting to know you" and it will suggest feeds and shows here.
      Until then, the Feed app has a directory you can search any time.
    </p>
  {:else if looking}
    <p class="hint">Looking for feeds and shows about {terms.join(', ')}…</p>
  {:else if groups.length === 0}
    <p class="hint">
      {failed
        ? 'The directories could not be reached just now. You can search them later from the Feed app.'
        : 'Nothing new turned up for those interests. The Feed app has a directory you can search.'}
    </p>
  {/if}

  {#each groups as group (group.term)}
    <div class="group">
      <span class="term">{group.term}</span>
      {#each group.picks as pick (pick.key)}
        <label class="check-row">
          <input type="checkbox" bind:checked={ticked[pick.key]} />
          <span class="card">
            {#if pick.icon}<img src={pick.icon} alt="" loading="lazy" />{:else}<i class="blank"
              ></i>{/if}
            <span class="what">
              <b>{pick.title}</b>
              <small>{pick.note}</small>
            </span>
          </span>
        </label>
      {/each}
    </div>
  {/each}

  {#if hasMail && !newslettersFollowed}
    <label class="check-row">
      <input type="checkbox" bind:checked={newsletters} />
      <span>
        <b>Newsletters from your mail</b>
        <small>Read the newsletters that reach your inbox in the Feed instead.</small>
      </span>
    </label>
  {/if}

  {#if problem}<p class="error">{problem}</p>{/if}
</div>

<style>
  .picks,
  .group {
    display: flex;
    flex-direction: column;
    gap: var(--sp-2);
  }

  .hint {
    margin: 0;
  }

  .term {
    color: var(--fg-muted);
    font-size: var(--text-xs);
    text-transform: capitalize;
  }

  .card {
    display: flex;
    /* Across, though it sits where `.check-row > span` stacks its lines. */
    flex-direction: row;
    align-items: center;
    gap: 0.6rem;
    min-width: 0;
  }

  .card img,
  .blank {
    flex: none;
    width: 32px;
    height: 32px;
    border-radius: 6px;
    object-fit: cover;
    background: var(--bg-sunken);
  }

  .what {
    display: flex;
    flex-direction: column;
    min-width: 0;
  }

  .what small {
    overflow: hidden;
    display: -webkit-box;
    -webkit-line-clamp: 1;
    line-clamp: 1;
    -webkit-box-orient: vertical;
  }

  :global([data-phone]) .check-row {
    min-height: 44px;
    align-items: center;
  }
  :global([data-phone]) .check-row > input {
    width: 20px;
    height: 20px;
    margin-top: 0;
  }
  :global([data-phone]) .group {
    gap: var(--sp-3);
  }
</style>
