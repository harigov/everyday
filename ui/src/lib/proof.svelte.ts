// The password, asked for when a server wants it again.
//
// A desktop paired as a desk of its owner is trusted for everyday work but not
// for the few things that would let it keep its power after it is gone:
// changing a Matrix trusted device, an account's server, a health token. The
// server answers those with `proof_needed` unless the password was proved in
// the last few minutes. `api.ts` catches that, calls `proof.ask()` here, and
// runs the command again if it answers true.
//
// One question at a time: a second command that needs proof while the dialog
// is up waits on the same answer rather than putting a second dialog over it.

import { api, onProofNeeded } from './api'
import { errorMessage } from './state.svelte'

class Proof {
  /** The dialog is up. */
  open = $state(false)
  /** What was wrong with the last try, in words. */
  error = $state<string | null>(null)
  /** The password is being checked. */
  busy = $state(false)

  #waiting: Promise<boolean> | null = null
  #settle: ((proved: boolean) => void) | null = null

  /** Ask for the password; true once it was proved, false if put off. */
  ask(): Promise<boolean> {
    if (this.#waiting) return this.#waiting
    this.error = null
    this.open = true
    this.#waiting = new Promise<boolean>((resolve) => {
      this.#settle = resolve
    })
    return this.#waiting
  }

  /** Check what was typed. Wrong, and the dialog stays for another go. */
  async submit(password: string): Promise<void> {
    if (!this.open || this.busy) return
    this.busy = true
    this.error = null
    try {
      await api.verifyPassword(password)
      this.#finish(true)
    } catch (e) {
      this.error = errorMessage(e)
    } finally {
      this.busy = false
    }
  }

  cancel(): void {
    this.#finish(false)
  }

  #finish(proved: boolean): void {
    const settle = this.#settle
    this.#settle = null
    this.#waiting = null
    this.open = false
    this.error = null
    settle?.(proved)
  }
}

export const proof = new Proof()

onProofNeeded(() => proof.ask())
