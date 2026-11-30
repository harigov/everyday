// What the interview's review turns into: the writes, one per thing the person
// left ticked.
//
// Each write is its own step and a failed one is a line in the result, never a
// throw: somebody whose contacts shelf was unavailable should still have the
// soul they just approved. Every step re-reads the record it changes and
// writes the whole of it back at once, so nothing is sent over what another
// part of the application saved a moment ago -- and the settings record is
// re-read last into the `agent` store, so a panel open beside this sees it.

import { api } from '../../lib/api'
import { agent } from '../../lib/agent.svelte'
import { errorMessage } from '../../lib/errors'
import { onboarding } from '../../lib/onboarding.svelte'
import { TRACKER_PRESETS } from '../../lib/tracker-presets'
import { CONTACT_SLUG } from '../../lib/keepintouch'
import { addMinutes, appendUnique, interestPhrases, shelfBirthday } from '../../lib/interview'
import type { Area, Criterion, InterviewAnswers, InterviewDraft, Routine } from '../../lib/types'

/**
 * What the review left ticked. The lists run in step with the draft's own
 * (`goals`, `habits`) and with the answers' `family`, so a row is one boolean.
 */
export interface Choices {
  soul: boolean
  about: boolean
  month: boolean
  goals: boolean[]
  habits: boolean[]
  family: boolean[]
  interests: boolean
  brief: boolean
}

/** One thing done, or tried: shown to the person after the button. */
export interface Applied {
  what: string
  ok: boolean
  /** What happened, in a few plain words; for a failure, why. */
  note: string
}

/** The morning brief arrives this long after waking, so it is not the alarm. */
const BRIEF_AFTER_WAKE_MINUTES = 30

function ok(what: string, note: string): Applied {
  return { what, ok: true, note }
}

function failed(what: string, e: unknown): Applied {
  return { what, ok: false, note: errorMessage(e) }
}

/** Run `step`, turning a throw into a failed line. */
async function attempt(what: string, step: () => Promise<Applied>): Promise<Applied> {
  try {
    return await step()
  } catch (e) {
    return failed(what, e)
  }
}

/** Everything ticked: what the wizard starts from. */
export function allChoices(
  draft: InterviewDraft,
  answers: InterviewAnswers,
  brief = true,
): Choices {
  return {
    soul: true,
    about: true,
    month: !!draft.month.trim(),
    goals: draft.goals.map(() => true),
    habits: draft.habits.map(() => true),
    family: answers.family.map((f) => !!f.name.trim()),
    interests: interestPhrases(answers).length > 0,
    brief: brief && !!answers.wake,
  }
}

/** Only the soul: what Settings starts from, where nothing else is being asked for. */
export function soulOnly(draft: InterviewDraft, answers: InterviewAnswers): Choices {
  return {
    soul: true,
    about: false,
    month: false,
    goals: draft.goals.map(() => false),
    habits: draft.habits.map(() => false),
    family: answers.family.map(() => false),
    interests: false,
    brief: false,
  }
}

async function writeSoul(draft: InterviewDraft, answers: InterviewAnswers): Promise<Applied> {
  const what = 'Its soul'
  const settings = await api.agentSettings()
  settings.instructions = draft.soul.trim()
  if (answers.push === 'gentle' || answers.push === 'steady' || answers.push === 'firm') {
    settings.push = answers.push
  }
  if (!settings.timezone) {
    const zone = Intl.DateTimeFormat().resolvedOptions().timeZone
    if (zone) settings.timezone = zone
  }
  if (answers.wake && answers.sleep) {
    settings.quietHours = { enabled: true, start: answers.sleep, end: answers.wake }
  }
  agent.settings = await api.saveAgentSettings(settings)
  return ok(what, 'written')
}

async function writeAbout(draft: InterviewDraft, answers: InterviewAnswers): Promise<Applied> {
  const what = 'About you'
  const profile = await api.profile()
  if (!profile.firstName.trim() && answers.callMe.trim()) profile.firstName = answers.callMe.trim()
  if (answers.city.trim()) profile.location = answers.city.trim()
  profile.about = appendUnique(profile.about, draft.about)
  await api.saveProfile(profile)
  return ok(what, 'saved')
}

async function writeMonth(draft: InterviewDraft): Promise<Applied> {
  await api.setPriority('month', draft.month.trim())
  return ok('This month', 'set as your priority')
}

/** The areas that exist, seeding the suggested five into a vault that has none. */
async function areasToUse(): Promise<Area[]> {
  let areas = await api.areas()
  if (areas.length === 0) {
    await api.seedAreas()
    areas = await api.areas()
  }
  return areas
}

async function writeGoals(draft: InterviewDraft, picked: boolean[]): Promise<Applied[]> {
  const out: Applied[] = []
  const wanted = draft.goals.filter((g, i) => picked[i] && g.title.trim())
  if (wanted.length === 0) return out
  let areas: Area[]
  let have: Set<string>
  try {
    areas = await areasToUse()
    have = new Set((await api.goals()).map((g) => g.title.trim().toLowerCase()))
  } catch (e) {
    return [failed('Goals', e)]
  }
  for (const g of wanted) {
    const what = `Goal: ${g.title.trim()}`
    out.push(
      await attempt(what, async () => {
        if (have.has(g.title.trim().toLowerCase())) return ok(what, 'already there')
        const name = g.area.trim() || 'Myself'
        let area = areas.find((a) => a.name.trim().toLowerCase() === name.toLowerCase())
        if (!area) {
          area = await api.newArea(name)
          await api.saveArea(area)
          areas.push(area)
        }
        const goal = await api.newGoal(area.id, g.title.trim())
        await api.saveGoal(goal)
        have.add(g.title.trim().toLowerCase())
        return ok(what, `under ${area.name}`)
      }),
    )
  }
  return out
}

async function writeHabits(draft: InterviewDraft, picked: boolean[]): Promise<Applied[]> {
  const out: Applied[] = []
  const wanted = draft.habits.filter((h, i) => picked[i] && h.name.trim())
  if (wanted.length === 0) return out
  let have: Set<string>
  try {
    have = new Set((await api.trackers()).map((t) => t.name.trim().toLowerCase()))
  } catch (e) {
    return [failed('Habits', e)]
  }
  for (const h of wanted) {
    const name = h.name.trim()
    const what = `Habit: ${name}`
    out.push(
      await attempt(what, async () => {
        if (have.has(name.toLowerCase())) return ok(what, 'already there')
        const tracker = await api.newTracker(name, 'check')
        const preset = TRACKER_PRESETS.find(
          (p) => p.kind === 'check' && p.name.toLowerCase() === name.toLowerCase(),
        )
        if (preset) {
          tracker.icon = preset.icon
          tracker.color = preset.color
        }
        const perWeek = Math.min(7, Math.max(1, Math.round(h.perWeek) || 3))
        tracker.targets = [{ min: perWeek, per: 'week', tally: 'days' }]
        await api.saveTracker(tracker)
        have.add(name.toLowerCase())
        return ok(what, `${perWeek} days a week`)
      }),
    )
  }
  return out
}

async function writeFamily(answers: InterviewAnswers, picked: boolean[]): Promise<Applied[]> {
  const out: Applied[] = []
  const wanted = answers.family.filter((f, i) => picked[i] && f.name.trim())
  if (wanted.length === 0) return out
  let kindId: string
  let have: Set<string>
  try {
    const kind = (await api.kinds()).find((k) => k.slug === CONTACT_SLUG)
    if (!kind) throw new Error('There is no Contacts shelf in this vault.')
    kindId = kind.id
    have = new Set(
      (await api.items({ kindId, limit: 5000 })).map((i) => i.title.trim().toLowerCase()),
    )
  } catch (e) {
    return [failed('Family', e)]
  }
  let added = 0
  for (const f of wanted) {
    const name = f.name.trim()
    const what = `Contact: ${name}`
    out.push(
      await attempt(what, async () => {
        if (have.has(name.toLowerCase())) return ok(what, 'already there')
        const { item } = await api.addItem(kindId, name, false)
        const facts: Record<string, string> = { ...item.facts, circle: 'Inner circle' }
        if (f.relationship.trim()) facts.relationship = f.relationship.trim()
        const birthday = shelfBirthday(f.birthday)
        if (birthday) facts.birthday = birthday
        await api.saveItem({ ...item, facts })
        have.add(name.toLowerCase())
        added++
        return ok(what, 'added to Contacts')
      }),
    )
  }
  if (added > 0) {
    out.push(
      await attempt('Keeping in touch', async () => {
        const status = await api.keepInTouch()
        if (status.settings.enabled) return ok('Keeping in touch', 'already on')
        await api.saveKeepInTouch({ ...status.settings, enabled: true })
        return ok('Keeping in touch', 'switched on')
      }),
    )
  }
  return out
}

async function writeInterests(answers: InterviewAnswers): Promise<Applied> {
  const what = 'What you want in the Feed'
  const phrases = interestPhrases(answers)
  const settings = await api.feedSettings()
  const have = new Set(settings.ranking.criteria.map((c) => c.text.trim().toLowerCase()))
  const added: Criterion[] = phrases
    .filter((p) => !have.has(p.toLowerCase()))
    .map((text) => ({ id: crypto.randomUUID(), text, weight: 2 }))
  if (added.length === 0) return ok(what, 'already there')
  settings.ranking.criteria = [...settings.ranking.criteria, ...added]
  await api.saveFeedSettings(settings)
  return ok(what, `${added.length} added to what it ranks up`)
}

async function writeBrief(answers: InterviewAnswers): Promise<Applied> {
  const what = 'Morning brief'
  const at = addMinutes(answers.wake, BRIEF_AFTER_WAKE_MINUTES)
  if (!at) return ok(what, 'left off: no wake-up time')
  const routine: Routine = await api.setBrief('morning', true)
  if (routine.trigger.type === 'schedule') {
    await api.saveRoutine({ ...routine, trigger: { ...routine.trigger, at } })
  }
  return ok(what, `on, at ${at}`)
}

/**
 * Do what was ticked. Always resolves; a step that failed is `ok: false` in
 * the list. The answers are kept last, so a failed step never costs them.
 */
export async function applyDraft(
  draft: InterviewDraft,
  answers: InterviewAnswers,
  choices: Choices,
): Promise<Applied[]> {
  const out: Applied[] = []
  if (choices.soul) out.push(await attempt('Its soul', () => writeSoul(draft, answers)))
  if (choices.about) out.push(await attempt('About you', () => writeAbout(draft, answers)))
  if (choices.month && draft.month.trim()) {
    out.push(await attempt('This month', () => writeMonth(draft)))
  }
  out.push(...(await writeGoals(draft, choices.goals)))
  out.push(...(await writeHabits(draft, choices.habits)))
  out.push(...(await writeFamily(answers, choices.family)))
  if (choices.interests) {
    out.push(await attempt('What you want in the Feed', () => writeInterests(answers)))
  }
  if (choices.brief) out.push(await attempt('Morning brief', () => writeBrief(answers)))
  try {
    await onboarding.saveAnswers(answers)
  } catch (e) {
    out.push(failed('Your answers', e))
  }
  return out
}
