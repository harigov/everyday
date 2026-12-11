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

// Apps comes before Accounts: what someone picks there decides whether there
// is a mailbox or a calendar to add at all (see `Onboarding.steps`).
export const STEPS: { id: StepId; label: string; title: string }[] = [
  { id: 'ai', label: 'AI', title: 'Choose your AI' },
  { id: 'you', label: 'You', title: 'Getting to know you' },
  { id: 'apps', label: 'Apps', title: 'Pick your apps' },
  { id: 'accounts', label: 'Accounts', title: 'Mail and calendar' },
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

  /** The steps this person is shown, in order: Accounts only while Mail or
   *  the Calendar is one of their apps, since it adds nothing else. */
  get steps(): StepId[] {
    return this.shown.map((s) => s.id)
  }

  /** `STEPS` as this person is shown them -- what the wizard's progress, its
   *  Back and the summary count. */
  get shown(): typeof STEPS {
    const mail = this.wantsMail
    const calendar = this.wantsCalendar
    return STEPS.filter((s) => s.id !== 'accounts' || mail || calendar).map((s) =>
      s.id !== 'accounts' || (mail && calendar)
        ? s
        : { ...s, title: mail ? 'Your mail' : 'Your calendars' },
    )
  }

  /** Mail is one of their apps, on a vault that has mail. */
  get wantsMail(): boolean {
    return app.supportsMail && !this.isAppOff('mail')
  }

  /** The Calendar is one of their apps, on a vault that has calendars. */
  get wantsCalendar(): boolean {
    return app.supportsCalendar && !this.isAppOff('calendar')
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

  /** The last write asked for, which the next one waits behind. */
  #saving: Promise<unknown> = Promise.resolve()

  /**
   * Write `patch` into the record, whole. Writes go one at a time, and a patch
   * given as a function is worked out from the record the write before left:
   * two apps ticked off in quick succession each read the record before either
   * was saved, and the second save put the first app back on.
   */
  save(
    patch: Partial<SetupProgress> | ((p: SetupProgress) => Partial<SetupProgress>),
  ): Promise<void> {
    const write = async () => {
      this.busy = true
      this.error = null
      try {
        const p = this.progress
        app.setup = await api.saveSetupProgress({
          ...p,
          ...(typeof patch === 'function' ? patch(p) : patch),
        })
      } catch (e) {
        this.error = errorMessage(e)
        throw e
      } finally {
        this.busy = false
      }
    }
    const written = this.#saving.then(write, write)
    this.#saving = written.catch(() => {})
    return written
  }

  private next(from: StepId) {
    const at = this.steps.indexOf(from)
    this.step = this.steps[Math.min(at + 1, this.steps.length - 1)] ?? 'done'
  }

  /** `step` is done: keep that, and move on. */
  async complete(step: StepId) {
    await this.save((p) => ({
      done: p.done.includes(step) ? p.done : [...p.done, step],
      skipped: p.skipped.filter((s) => s !== step),
    }))
    this.next(step)
  }

  /** `step` is passed over: keep that for the card, and move on. */
  async skip(step: StepId) {
    await this.save((p) => ({
      skipped: p.skipped.includes(step) ? p.skipped : [...p.skipped, step],
    }))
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
    await this.save((p) => {
      const rest = this.steps.filter((s) => s !== 'done' && !p.done.includes(s))
      return { finished: true, skipped: [...new Set([...p.skipped, ...rest])] }
    })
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
    await this.save((p) => {
      const rest = p.appsOff.filter((s) => s !== section)
      return { appsOff: off ? [...rest, section] : rest }
    })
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
