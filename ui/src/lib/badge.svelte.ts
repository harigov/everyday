// The number on the application's icon -- the Dock's badge on macOS, the
// launcher's count on Linux, an overlay on the taskbar button on Windows.
//
// This side only remembers what to count and tells the shell; the shell does
// the counting, and keeps it current. That split is the tray's meeting line's
// over again (see `tray.svelte.ts`), for the same reason: the window can be
// hidden with the process still running, and a count kept by a webview that
// is not looking would go stale exactly when somebody glances at the Dock to
// see whether anything arrived. See `crates/jatayu-app/src/badge.rs`.

import { api, hasShell, mobileShell } from './api'
import { userAgentAndroid } from './platform'
import { pref } from './prefs'
import { app } from './state.svelte'
import type { BadgeSources } from './types'

const NOTHING: BadgeSources = { tasks: 'off', mail: false, assistant: false }

const TASKS: readonly BadgeSources['tasks'][] = ['off', 'due', 'open']

/**
 * Remembered on this machine, like the tray's switches: it is about this
 * desktop's Dock, not about the vault, and the shell has to be told before
 * anything is unlocked so that it clears rather than keeps a stale number.
 * Off by default. Whatever is stored is read field by field, so a value
 * written by a version that offered different choices falls back to "off"
 * for what it no longer recognises rather than failing to parse at all.
 */
const sourcesPref = pref<BadgeSources>(
  'jatayu.badge',
  (raw) => {
    const stored = raw ? (JSON.parse(raw) as Partial<BadgeSources>) : {}
    return {
      tasks: TASKS.includes(stored.tasks as BadgeSources['tasks'])
        ? (stored.tasks as BadgeSources['tasks'])
        : 'off',
      mail: stored.mail === true,
      assistant: stored.assistant === true,
    }
  },
  NOTHING,
  (v) => JSON.stringify(v),
)

class Badge {
  /** What the number on the icon adds up. Everything off means no badge. */
  sources = $state<BadgeSources>(sourcesPref.get())

  #started = false

  /** Is there a shell to put a badge on an icon? False in the browser mock,
   *  and on an Android phone, whose launcher counts notifications itself
   *  (an iPhone's Home Screen takes a number: `phone::badge`). */
  get supported(): boolean {
    return hasShell && !(mobileShell && userAgentAndroid)
  }

  /** Tell the shell what to count, now and whenever the choice changes. Once. */
  start() {
    if (this.#started || !this.supported) return
    this.#started = true
    $effect.root(() => {
      $effect(() => {
        // A badge is a convenience: failing to set one must not put an
        // error over the window somebody is working in.
        // What a switched-off app would add is left out of the sum.
        const sources = $state.snapshot(this.sources)
        if (!app.canShow('todo')) sources.tasks = 'off'
        if (!app.canShow('mail')) sources.mail = false
        void api.setBadge(sources).catch(() => {})
      })
    })
  }

  /** Change part of the choice, and remember the whole of it. */
  set(change: Partial<BadgeSources>) {
    this.sources = { ...this.sources, ...change }
    sourcesPref.set(this.sources)
  }
}

export const badge = new Badge()
