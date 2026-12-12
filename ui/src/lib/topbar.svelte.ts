// A phone's top bar, as the open app fills it.
//
// On a desktop every app has a header of its own over its list: the name of
// the place, how much is in it, and what can be done there. On a phone that
// header stood under the window's top bar, which held a button at each end
// and nothing between -- so every app opened on two bars, three with its
// filters, and the list began half way down the screen. On a phone the top
// bar *is* the app's header: the app says what belongs in it, and draws none
// of its own.
//
// A component says so while it sets up, the way it says what back closes:
//
//   inTopBar(() => ({
//     title: heading,
//     detail: summary,
//     actions: [
//       { id: 'add', label: 'Add a task', icon: 'plus', primary: true, run: add },
//       { id: 'filter', label: 'Filter', icon: 'filter', on: narrowed, menu: filters },
//     ],
//   }))
//
// The function is read as state, so the bar follows whatever it reads, and
// `null` says this component has nothing on screen just now. The newest
// component that has something wins: a page opened over a list is mounted
// after it, or says `null` until it opens, so the page's back button and
// actions take the bar and give it back as it closes.
//
// A pane of a page -- one of the several an app swaps under one heading --
// has buttons but no bar of its own. It gives them to its page's:
//
//   alsoInTopBar(() => [
//     { id: 'new-rule', label: 'New rule', icon: 'plus', primary: true, run: startNew },
//   ])
//
// Nothing is drawn from here on a desktop, and no app there need care that
// it was said.

import { untrack } from 'svelte'
import type { TopBarAction, TopBarSpec } from './topbar'

type Actions = NonNullable<TopBarSpec['actions']>

interface Said {
  order: number
  /** A screen's whole bar -- or, from a pane, only the actions it adds. */
  say: () => TopBarSpec | Actions | null
}

/**
 * What one screen says, or `null` if it cannot. The bar is drawn before the
 * app under it, so when a page's record goes -- the draft an editor was open
 * on -- the bar asks that page once more just before the page itself is taken
 * down, and what it reads is already gone. The window's title bar does not
 * go with it.
 */
function heard(said: Said): TopBarSpec | Actions | null {
  try {
    return said.say()
  } catch (e) {
    console.warn('A screen could not say what goes in the top bar', e)
    return null
  }
}

class TopBar {
  #said = $state.raw<Said[]>([])
  #next = 0

  /** What the open screen put here, or `null` where none has anything. */
  readonly spec = $derived.by((): TopBarSpec | null => {
    // A pane's come first: what is done here before what is done in the app.
    let added: (TopBarAction | false | null | undefined)[] = []
    for (let at = this.#said.length - 1; at >= 0; at--) {
      const said = heard(this.#said[at]!)
      if (Array.isArray(said)) added = [...said, ...added]
      else if (said) {
        return added.length > 0 ? { ...said, actions: [...added, ...(said.actions ?? [])] } : said
      }
    }
    return null
  })

  /** A place in the order, taken as a component sets up: a parent's before
   *  its children's, though their effects run the other way round. */
  place(): number {
    return ++this.#next
  }

  /** Put what `say` answers at its place; answers what takes it out again. */
  add(order: number, say: Said['say']): () => void {
    const said: Said = { order, say }
    untrack(() => {
      this.#said = [...this.#said, said].sort((a, b) => a.order - b.order)
    })
    return () => {
      this.#said = untrack(() => this.#said).filter((s) => s !== said)
    }
  }
}

export const topbar = new TopBar()

/**
 * Call while a component sets up: what this screen puts in a phone's top
 * bar, or `null` while it has nothing on screen. See the top of this file.
 */
export function inTopBar(spec: () => TopBarSpec | null) {
  const order = topbar.place()
  $effect(() => topbar.add(order, spec))
}

/**
 * Call while a pane sets up: the actions it adds to its page's bar, ahead of
 * the page's own. The page, which called `inTopBar`, says everything else.
 */
export function alsoInTopBar(actions: () => Actions) {
  const order = topbar.place()
  $effect(() => topbar.add(order, actions))
}
