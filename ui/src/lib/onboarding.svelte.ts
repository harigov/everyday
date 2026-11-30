// The setup wizard: which step a new person is on, what they finished or
// skipped, and the choices the wizard keeps (who uses this Jatayu, other
// devices, apps switched off, the interview's answers). See
// docs/plans/onboarding.md.
//
// The record itself lives on `app.setup`, because the shell decides the
// screen from it and `canShow` reads the switched-off apps; this store is
// everything else. Every write goes through `save_setup_progress`, whole, and
// replaces `app.setup` with what the vault kept.
//
// CONTRACT (fixed public names; the wizard's components code against them):
// STEPS, StepId, StepProps, onboarding.{step, steps, busy, error, load,
// complete, skip, back, goTo, finish, skipAll, rerun, pending, dismiss,
// setAppOff, isAppOff, saveAnswers, answers, invited, household, devices}.

import { api } from './api'
import { app } from './state.svelte'
import { errorMessage } from './errors'
import type { InterviewAnswers, SetupProgress } from './types'

/** The wizard's steps after the vault exists, in order. */
export type StepId = 'ai' | 'you' | 'accounts' | 'apps' | 'devices' | 'done'

export const STEPS: { id: StepId; label: string; title: string }[] = [
  { id: 'ai', label: 'AI', title: 'Choose your AI' },
  { id: 'you', label: 'You', title: 'Getting to know you' },
  { id: 'accounts', label: 'Accounts', title: 'Mail and calendar' },
  { id: 'apps', label: 'Apps', title: 'Your apps' },
  { id: 'devices', label: 'Devices', title: 'Devices and people' },
  { id: 'done', label: 'Done', title: 'You are set up' },
]

/**
 * What the wizard hands every step. A step does its own saving and calls
 * `done` once what it set is kept, or `skip` to pass over it; the shell draws
 * Back, "Skip this step" and "Skip setup" around it.
 */
export interface StepProps {
  done: () => void | Promise<void>
  skip: () => void | Promise<void>
}

/** An empty set of answers: every question unanswered. */
export function emptyAnswers(): InterviewAnswers {
  return {
    callMe: '',
    city: '',
    tone: [],
    push: '',
    dislikes: '',
    language: '',
    interests: [],
    interestsMore: '',
    wake: '',
    sleep: '',
    workDays: [],
    workStart: '',
    workEnd: '',
    scheduleMore: '',
    family: [],
    familyMore: '',
    priorities: '',
    hobbies: [],
    hobbiesMore: '',
    soulMore: '',
  }
}

/**
 * The record, filled in. A vault with none was made before the wizard and set
 * up by hand long ago, so it reads as finished and its card as put away: the
 * first thing written for it -- an app switched off in Settings -- must not
 * bring the wizard up at the next start. "Run setup again" says otherwise in
 * so many words.
 */
function withDefaults(p: SetupProgress | null): SetupProgress {
  return {
    done: [],
    skipped: [],
    finished: p == null,
    dismissed: p == null,
    audience: 'justMe',
    devices: false,
    appsOff: [],
    ...(p ?? {}),
  }
}

class Onboarding {
  /** The step showing. */
  step = $state<StepId>('ai')
  /** A write in flight. */
  busy = $state(false)
  /** The step `rerun` asked for, which `load` opens instead of working one out. */
  #asked: StepId | null = null
  error = $state<string | null>(null)

  /** The record, never null inside the wizard. */
  get progress(): SetupProgress {
    return withDefaults(app.setup)
  }

  /** Joined somebody else's server: AI defaults to the server's models. */
  get invited(): boolean {
    return app.onSharedServer
  }

  /** Chose "me and others" on the first screen. */
  get household(): boolean {
    return this.progress.audience === 'household'
  }

  /** Chose to use this Jatayu from other devices. */
  get devices(): boolean {
    return this.progress.devices
  }

  /** The interview's last answers, or empty ones. */
  get answers(): InterviewAnswers {
    return { ...emptyAnswers(), ...(this.progress.answers ?? {}) }
  }

  /** The steps this person is shown, in order. */
  get steps(): StepId[] {
    return STEPS.map((s) => s.id)
  }

  /** Skipped and never since done: what the "Finish setting up" card offers. */
  get pending(): StepId[] {
    const p = this.progress
    return this.steps.filter((s) => s !== 'done' && p.skipped.includes(s) && !p.done.includes(s))
  }

  /** Open the wizard where it was left: the first step neither done nor skipped. */
  load() {
    if (this.#asked) {
      this.step = this.#asked
      this.#asked = null
      return
    }
    const p = this.progress
    this.step =
      this.steps.find((s) => s !== 'done' && !p.done.includes(s) && !p.skipped.includes(s)) ??
      'done'
  }

  /** Write `patch` into the record, whole. */
  async save(patch: Partial<SetupProgress>): Promise<void> {
    this.busy = true
    this.error = null
    try {
      app.setup = await api.saveSetupProgress({ ...this.progress, ...patch })
    } catch (e) {
      this.error = errorMessage(e)
      throw e
    } finally {
      this.busy = false
    }
  }

  private next(from: StepId) {
    const at = this.steps.indexOf(from)
    this.step = this.steps[Math.min(at + 1, this.steps.length - 1)] ?? 'done'
  }

  /** `step` is done: keep that, and move on. */
  async complete(step: StepId) {
    const p = this.progress
    await this.save({
      done: p.done.includes(step) ? p.done : [...p.done, step],
      skipped: p.skipped.filter((s) => s !== step),
    })
    this.next(step)
  }

  /** `step` is passed over: keep that for the card, and move on. */
  async skip(step: StepId) {
    const p = this.progress
    await this.save({ skipped: p.skipped.includes(step) ? p.skipped : [...p.skipped, step] })
    this.next(step)
  }

  back() {
    const at = this.steps.indexOf(this.step)
    if (at > 0) this.step = this.steps[at - 1] ?? this.step
  }

  goTo(step: StepId) {
    this.step = step
  }

  /** The wizard is over: land on the Overview's Home. */
  async finish() {
    await this.save({ finished: true })
    await this.land()
  }

  /** Out of the wizard, onto Home -- or the journal, which is never off. */
  private async land() {
    app.screen = 'main'
    if (!(await app.goTo('overview'))) await app.goTo('journal')
  }

  /** "Skip setup": everything not done yet is skipped, and the wizard closes. */
  async skipAll() {
    const p = this.progress
    const rest = this.steps.filter((s) => s !== 'done' && !p.done.includes(s))
    await this.save({ finished: true, skipped: [...new Set([...p.skipped, ...rest])] })
    await this.land()
  }

  /** Settings → General → "Run setup again", or a card's "Finish": open it at `step`. */
  async rerun(step: StepId = 'ai') {
    await this.save({ finished: false, dismissed: false })
    this.step = step
    this.#asked = step
    app.screen = 'onboarding'
  }

  /** Put the "Finish setting up" card away. */
  async dismiss() {
    await this.save({ dismissed: true })
  }

  isAppOff(section: string): boolean {
    return section !== 'journal' && this.progress.appsOff.includes(section)
  }

  async setAppOff(section: string, off: boolean) {
    if (section === 'journal') return
    const rest = this.progress.appsOff.filter((s) => s !== section)
    await this.save({ appsOff: off ? [...rest, section] : rest })
    // The app showing was just switched off: leave it for one that is on.
    if (off && app.section === section) {
      if (!(await app.goTo('overview'))) await app.goTo('journal')
    }
  }

  /** Keep the interview's answers, so a re-run starts from them. */
  async saveAnswers(answers: InterviewAnswers) {
    await this.save({ answers })
  }
}

export const onboarding = new Onboarding()
