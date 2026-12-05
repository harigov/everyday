// Behaviour checks for the interview's deterministic draft: the soul from
// chips and words, the about-you sentences, goals and habits, and the small
// helpers the review's writes lean on. The model's draft is not tested here;
// this is the fallback a person gets with no model, and it must say exactly
// what they said and nothing more.

import { load, makeCheck } from './harness.mjs'

const {
  modules: [i],
  close,
} = await load(['/src/lib/interview.ts'])
const { check, finish } = makeCheck()

const blank = {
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

check('nothing said, nothing written', i.composeDraft(blank), {
  soul: '',
  about: '',
  month: '',
  goals: [],
  habits: [],
})

const soul = i.composeSoul({
  ...blank,
  callMe: 'Alma',
  tone: ['brief'],
  push: 'firm',
  dislikes: 'emoji',
  language: 'English',
})
check(
  'soul from chips and words',
  soul,
  'Call me Alma. Keep replies short. Push me when I put things off. Never do what annoys me: emoji. Reply in English.',
)
check('steady adds nothing', i.composeSoul({ ...blank, push: 'steady' }), '')

check(
  'a run of days collapses',
  i.describeDays(['mon', 'tue', 'wed', 'thu', 'fri']),
  'Monday to Friday',
)
check('two apart stay apart', i.describeDays(['fri', 'mon', 'wed']), 'Monday, Wednesday and Friday')

const about = i.composeAbout({
  ...blank,
  city: 'Lisbon',
  workDays: ['mon', 'tue', 'wed'],
  workStart: '09:00',
  workEnd: '17:00',
  family: [{ name: 'Rafa', relationship: 'son', birthday: '' }],
  hobbies: ['running', 'gym'],
})
check(
  'about, in sentences',
  about,
  'I live in Lisbon. I work Monday to Wednesday, 09:00 to 17:00. My family: Rafa (son). I enjoy running and the gym.',
)

const d = i.composeDraft({
  ...blank,
  priorities:
    '- Finish the budget proposal for work\n2. Run a half marathon\n\nSpend time with the kids\nRead more',
  hobbies: ['cooking', 'running', 'walking', 'yoga', 'reading'],
})
check('month is the first line', d.month, 'Finish the budget proposal for work')
check(
  'goals sort into obvious areas',
  d.goals.map((g) => g.area),
  ['Work', 'Health', 'Family', 'Myself'],
)
check('habits come from chips done on some days, at most three', d.habits, [
  { name: 'Run', perWeek: 3 },
  { name: 'Walk', perWeek: 3 },
  { name: 'Yoga', perWeek: 3 },
])

check(
  'at most five goals',
  i.composeDraft({ ...blank, priorities: 'a\nb\nc\nd\ne\nf\ng' }).goals.length,
  5,
)
check('minutes wrap past midnight', i.addMinutes('23:45', 30), '00:15')
check('and are empty for no time', i.addMinutes('', 30), '')
check(
  'appending is not repeating',
  i.appendUnique('I live in Lisbon.', 'I live in Lisbon.'),
  'I live in Lisbon.',
)
check('appending after a blank line', i.appendUnique('One.', 'Two.'), 'One.\n\nTwo.')
check(
  'only whole dates reach the shelf',
  [i.shelfBirthday('1985-03-14'), i.shelfBirthday('03-14')],
  ['1985-03-14', ''],
)
check('bytes, not characters', i.fitBytes('ééééé', 6), 'ééé')
check('a list drops blanks and repeats', i.splitList('Arsenal, arsenal;\n Severance,'), [
  'Arsenal',
  'Severance',
])

await close()
finish('interview')
