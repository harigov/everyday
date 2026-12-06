// The opening group's story data: Saturday's morning brief, Sunday's weekly
// brief, and the week of 7-13 December they talk about. One place, so the
// briefs, the calendar and the tasks cannot drift apart.
//
// Times are Lisbon wall-clock; Lisbon is UTC+0 in December, so an ISO string
// with Z is the same hour on screen.

export const ANA = { name: 'Ana Ferreira', email: 'ana@ferreira.studio' }

/** Saturday 5 December: a clear morning, two things after lunch. */
export const SATURDAY_EVENTS = [
  {
    key: 'sat-lunch',
    calendarId: 'c-fastmail-home',
    title: 'Lunch with Rui',
    location: 'Príncipe Real',
    start: '2026-12-05T13:00:00Z',
    end: '2026-12-05T14:30:00Z',
    attendees: [{ email: 'rui.costa@example.com', name: 'Rui Costa', response: 'accepted' }],
  },
  {
    key: 'sat-sailing',
    calendarId: 'c-fastmail-home',
    title: 'Sailing lesson',
    location: 'Doca de Belém',
    start: '2026-12-05T16:00:00Z',
    end: '2026-12-05T17:00:00Z',
    attendees: [{ email: 'joana@velasul.example', name: 'Joana Reis', response: 'accepted' }],
  },
]

/** The week the weekly brief is about: four meetings, Thursday the full day. */
export const WEEK_EVENTS = [
  {
    key: 'mon-cover',
    calendarId: 'c-google-work',
    title: 'Cover call with Inês',
    location: 'Video call',
    start: '2026-12-07T10:00:00Z',
    end: '2026-12-07T10:45:00Z',
    attendees: [{ email: 'ines@tidestreet.example', name: 'Inês Duarte', response: 'accepted' }],
  },
  {
    key: 'wed-proofs',
    calendarId: 'c-google-work',
    title: 'Print proofs',
    location: 'Oficina Azul',
    start: '2026-12-09T14:00:00Z',
    end: '2026-12-09T15:00:00Z',
    attendees: [{ email: 'tomas@oficinaazul.example', name: 'Tomás Lima', response: 'accepted' }],
  },
  {
    key: 'thu-ana',
    calendarId: 'c-google-work',
    title: 'Studio plans',
    location: 'Ferreira Studio',
    description: 'Spring schedule, and the next book.',
    start: '2026-12-10T11:00:00Z',
    end: '2026-12-10T12:00:00Z',
    attendees: [{ ...ANA, response: 'accepted' }],
  },
  {
    key: 'thu-pitch',
    calendarId: 'c-google-work',
    title: 'Picture-book pitch',
    location: 'Video call',
    start: '2026-12-10T15:00:00Z',
    end: '2026-12-10T16:30:00Z',
    attendees: [{ email: 'marta@tidestreet.example', name: 'Marta Lopes', response: 'accepted' }],
  },
]

/** Tasks, by the day the film looks at them. */
export const SATURDAY_TASKS = [
  {
    key: 'sketches',
    title: 'Finish the chapter four sketches',
    dueDate: '2026-12-05',
    priority: 'high',
    estimateMinutes: 180,
  },
]
export const WEEK_TASKS = [
  {
    key: 'roughs',
    title: 'Send the cover roughs to Inês',
    dueDate: '2026-12-09',
    priority: 'high',
    estimateMinutes: 240,
  },
  {
    key: 'invoice',
    title: 'Invoice Tide Street for chapter four',
    dueDate: '2026-12-11',
    priority: 'medium',
    estimateMinutes: 30,
  },
]

/**
 * Sam's daughter's goal, and the task under it with no time set aside. The
 * goal is the mock's own (g-bike), in the area the mock calls "Parent",
 * which this film's Sam calls Family.
 */
export const FAMILY = { id: 'r-parent', name: 'Family' }
export const VERA_GOAL = { id: 'g-bike', title: 'Vera rides without stabilisers' }
export const VERA_TASK = {
  key: 'vera-bike',
  title: 'Bike practice with Vera',
  dueDate: null,
  priority: 'medium',
  estimateMinutes: 90,
  purpose: { type: 'goal', id: VERA_GOAL.id },
}

/**
 * Wednesday evening, once Sam says yes: the task's time, as the real
 * create_time_block makes it when given task_id (subject the task, no title
 * of its own, so it is called by the task's name).
 */
export const VERA_BLOCK = {
  date: '2026-12-09',
  startTime: '17:30',
  endTime: '19:00',
  start: '2026-12-09T17:30:00Z',
  minutes: 90,
  name: VERA_TASK.title,
}

const timed = (e, color, busy = true) => ({
  title: e.title,
  start: e.start,
  end: e.end,
  guests: e.attendees.length,
  location: e.location,
  color,
  busy,
})

// ── Saturday's morning brief ──────────────────────────────────────────────

export function saturdayBrief() {
  const on = (h, m = 0) => `2026-12-05T${String(h).padStart(2, '0')}:${String(m).padStart(2, '0')}:00.000Z`
  return {
    kind: 'morning',
    day: '2026-12-05',
    headline: 'Your morning’s clear until one — a good time to **finish the chapter four sketches**.',
    parts: [
      {
        section: 'schedule',
        title: 'Your day',
        body: `- **1 pm** Lunch with Rui, in Príncipe Real
- **4 pm** Sailing lesson at Doca de Belém

Nothing before one: **five free hours**, the longest stretch you have this week.`,
      },
      {
        section: 'tasks',
        title: 'Due today',
        body: `- **Finish the chapter four sketches.** About three hours, and no time set aside for it yet. The morning fits it; I can keep nine to twelve for it.`,
      },
      {
        section: 'weather',
        title: 'Weather',
        body: 'Sunny and **16°**, with a light breeze on the river for the lesson. The sun sets at quarter past five.',
      },
    ],
    spoken: `Good morning, Sam. Your morning's clear until one -- a good time to finish the chapter four sketches.

Lunch with Rui is at one, in Príncipe Real, and your sailing lesson is at four. It's sunny and sixteen degrees, with a light breeze on the river.

Have a good Saturday.`,
    digest: {
      kind: 'morning',
      day: '2026-12-05',
      ahead: '2026-12-05',
      until: null,
      week: [],
      zone: 'Europe/Lisbon',
      madeAt: on(7),
      firstName: 'Sam',
      sections: ['schedule', 'people', 'tasks', 'mail', 'weather', 'goals', 'growth', 'occasions'],
      events: SATURDAY_EVENTS.map((e, i) => ({
        id: `brief-sat-${i}`,
        calendarId: e.calendarId,
        title: e.title,
        start: e.start,
        end: e.end,
        allDay: false,
        location: e.location,
        color: '#9333ea',
        calendar: 'Home',
        guests: e.attendees.map((a) => a.name),
        organizer: '',
        busy: true,
        video: false,
        clash: false,
      })),
      blocks: [],
      free: [
        { start: on(8), end: on(13), minutes: 300 },
        { start: on(14, 30), end: on(16), minutes: 90 },
        { start: on(17), end: on(20), minutes: 180 },
      ],
      people: [],
      due: [
        {
          id: 'brief-task-sketches',
          title: 'Finish the chapter four sketches',
          due: '2026-12-05',
          priority: 'high',
          purpose: 'Tide Street picture book',
          estimateMinutes: 180,
        },
      ],
      overdue: [],
      overdueCount: 0,
      done: [],
      met: [],
      karmaToday: null,
      mail: [],
      unreadImportant: 0,
      weather: {
        place: 'Lisbon',
        temperatureUnit: '°C',
        windUnit: 'km/h',
        precipitationUnit: 'mm',
        now: 11,
        nowCondition: 'Clear sky',
        condition: 'Clear sky',
        high: 16,
        low: 9,
        rainChance: 5,
        rain: 0,
        wind: 14,
        gusts: 22,
        sunrise: '07:40',
        sunset: '17:15',
        outlook: [],
      },
      goals: [],
      activeGoals: ['Finish the Tide Street picture book (Work)', 'Learn to sail (Myself)'],
      occasions: [],
      stories: [],
      previous: null,
      gaps: [],
    },
  }
}

// ── Sunday's weekly brief ─────────────────────────────────────────────────

const WEEK_DAYS = ['2026-12-07', '2026-12-08', '2026-12-09', '2026-12-10', '2026-12-11', '2026-12-12', '2026-12-13']

export function sundayBrief() {
  const week = WEEK_DAYS.map((date) => {
    const events = WEEK_EVENTS.filter((e) => e.start.startsWith(date)).map((e) => timed(e, '#c2410c'))
    const minutes = events.reduce((n, e) => n + (Date.parse(e.end) - Date.parse(e.start)) / 60000, 0)
    return {
      date,
      meetings: events.length,
      minutes,
      allDay: [],
      events,
      due: WEEK_TASKS.filter((t) => t.dueDate === date).map((t) => t.title),
    }
  })
  const outlook = [
    ['2026-12-07', 'Partly cloudy', 16, 10, 10],
    ['2026-12-08', 'Clear sky', 17, 9, 0],
    ['2026-12-09', 'Clear sky', 17, 10, 0],
    ['2026-12-10', 'Light rain', 15, 11, 70],
    ['2026-12-11', 'Overcast', 15, 10, 20],
    ['2026-12-12', 'Mainly clear', 16, 8, 0],
    ['2026-12-13', 'Partly cloudy', 15, 9, 10],
  ].map(([date, condition, high, low, rainChance]) => ({ date, condition, high, low, rainChance }))

  return {
    kind: 'weekly',
    day: '2026-12-06',
    headline: 'Four meetings this week, and **Thursday’s the big one**: Studio plans with Ana at 11.',
    parts: [
      {
        section: 'week',
        title: 'The week ahead',
        body: `- **Monday**: the cover call with Inês at 10.
- **Tuesday** is clear, the day with room for the cover roughs.
- **Wednesday**: print proofs at 2, and the roughs are due.
- **Thursday is the full day**: Studio plans with **Ana at 11**, then the picture-book pitch at 3.
- **Friday**: the invoice to Tide Street.

**Wednesday evening is free: a good time for bike practice with Vera.** Nothing is set aside for it yet; I can keep the evening for you.

Your **car insurance is due on Thursday**, going by last year’s payment.`,
      },
      {
        section: 'goals',
        title: 'Goals this week',
        body: `- **Vera rides without stabilisers**: no practice for nine days, and none set aside this week.
- **The Tide Street picture book** is on pace, with the roughs due Wednesday.`,
      },
      {
        section: 'people',
        title: 'Who you’ll see',
        body: `**Ana Ferreira**, Thursday at 11. She has been waiting three days on your reply about the spring schedule; worth answering before you meet.`,
      },
      {
        section: 'weather',
        title: 'The week’s weather',
        body: 'Sunny and mild, 15 to 17°, until **light rain on Thursday**: take a coat to Ana’s.',
      },
    ],
    spoken: `Good morning, Sam. Four meetings this week -- Thursday's the big one, with Ana at eleven.

Wednesday evening is free: a good time for bike practice with Vera.

And your car insurance is due on Thursday.`,
    digest: {
      kind: 'weekly',
      day: '2026-12-06',
      ahead: '2026-12-06',
      until: '2026-12-13',
      week,
      zone: 'Europe/Lisbon',
      madeAt: '2026-12-06T08:00:00.000Z',
      firstName: 'Sam',
      // As Sam set it up in Settings -> Briefs: the week, not today's
      // timeline (a Sunday's is empty).
      sections: ['week', 'goals', 'people', 'tasks', 'weather', 'occasions', 'mail'],
      events: [],
      blocks: [],
      free: [],
      people: [
        {
          name: 'Ana Ferreira',
          email: ANA.email,
          meetings: ['Studio plans'],
          nextAt: '2026-12-10T11:00:00.000Z',
          relationship: 'Collaborator; runs Ferreira Studio',
          company: 'Ferreira Studio',
          circle: 'Work',
          lastContact: '2026-12-03',
          lastNote: null,
          waitingOnYou: true,
        },
      ],
      due: WEEK_TASKS.map((t) => ({
        id: `brief-task-${t.key}`,
        title: t.title,
        due: t.dueDate,
        priority: t.priority,
        purpose: 'Tide Street picture book',
        estimateMinutes: t.estimateMinutes,
      })),
      overdue: [],
      overdueCount: 0,
      done: [],
      met: [],
      karmaToday: null,
      mail: [
        {
          threadId: 'th-film-spring',
          subject: 'Spring schedule',
          with: 'Ana Ferreira',
          waiting: 'onYou',
          since: '2026-12-03T17:20:00.000Z',
        },
      ],
      unreadImportant: 1,
      weather: {
        place: 'Lisbon',
        temperatureUnit: '°C',
        windUnit: 'km/h',
        precipitationUnit: 'mm',
        now: 12,
        nowCondition: 'Clear sky',
        condition: 'Clear sky',
        high: 16,
        low: 9,
        rainChance: 0,
        rain: 0,
        wind: 12,
        gusts: 20,
        sunrise: '07:41',
        sunset: '17:15',
        outlook,
      },
      goals: [],
      // Read by the model, not drawn: what it had to go on for the Vera line.
      activeGoals: [
        `${VERA_GOAL.title} (${FAMILY.name})`,
        'Finish the Tide Street picture book (Work)',
        'Learn to sail (Myself)',
      ],
      goalProgress: [
        `${VERA_GOAL.title} (${FAMILY.name}): last touched 9 days ago; open tasks 1; done last week 0; due this week 0`,
        'Finish the Tide Street picture book (Work): last touched 1 day ago; open tasks 2; done last week 1; due this week 2',
        'Learn to sail (Myself): last touched 1 day ago; open tasks 0; done last week 0; due this week 0',
      ],
      occasions: [],
      stories: [],
      previous: null,
      gaps: [],
    },
  }
}

/** What the Weather card reads: the same sky the briefs describe. */
export const LISBON_SATURDAY = {
  current: { temperature: 11.4, feelsLike: 10.2, humidity: 71, windSpeed: 14, windGusts: 22, condition: 'clear sky', windDirectionCompass: 'NW', windDirection: 315 },
  days: [
    { condition: 'clear sky', high: 16, low: 9, precipitationChance: 5, precipitation: 0, windMax: 18, windGustsMax: 26, sunrise: '07:40', sunset: '17:15' },
    { condition: 'clear sky', high: 16, low: 9, precipitationChance: 0, precipitation: 0, windMax: 14, windGustsMax: 22, sunrise: '07:41', sunset: '17:15' },
    { condition: 'partly cloudy', high: 16, low: 10, precipitationChance: 10, precipitation: 0, windMax: 16, windGustsMax: 24, sunrise: '07:42', sunset: '17:15' },
  ],
}
export const LISBON_SUNDAY = {
  current: { temperature: 12.1, feelsLike: 11.0, humidity: 68, windSpeed: 12, windGusts: 20, condition: 'clear sky', windDirectionCompass: 'N', windDirection: 0 },
  days: [
    { condition: 'clear sky', high: 16, low: 9, precipitationChance: 0, precipitation: 0, windMax: 14, windGustsMax: 20, sunrise: '07:41', sunset: '17:15' },
    { condition: 'partly cloudy', high: 16, low: 10, precipitationChance: 10, precipitation: 0, windMax: 16, windGustsMax: 24, sunrise: '07:42', sunset: '17:15' },
    { condition: 'clear sky', high: 17, low: 9, precipitationChance: 0, precipitation: 0, windMax: 12, windGustsMax: 18, sunrise: '07:43', sunset: '17:15' },
  ],
}
