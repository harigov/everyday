// Thursday's panel cards -- the meeting card before Ana's 11:00 and the notes
// card after it -- drawn by the real panel page (`/panel.html`, PanelStack +
// PanelCard + the real blocks) fed Panel JSON shaped exactly as the desktop
// shell sends it.
//
// How: a stand-in `window.__TAURI_INTERNALS__` is put on the page before any
// of its scripts run. `inShell` is then true, so `source.ts` takes the shell
// source rather than the mock samples (which name the assistant "Alma" and
// word things unlike the shell), and the page talks to this file through the
// same `invoke`/`listen` calls it makes to Tauri. The JSON mirrors
// `crates/jatayu-app/src/offers.rs` (`meeting_panel`, `event_card`,
// `brief_blocks`, `kicker`) and `crates/jatayu-app/src/notescard.rs`
// (`card`, `action_item`, `decide`): the same kickers, headings, buttons,
// tones, the busy flag while a decision is with the service, "All sorted" /
// "N added to your tasks" once every item is decided, and the 4 s expiry
// after that. Nothing in `ui/` is changed.

// ── The cards, as the shell would send them ─────────────────────────────

const ANA = {
  name: 'Ana Ferreira',
  email: 'ana@ferreira.studio',
  status: 'accepted',
  // `person_of` never marks an organiser or the person themself.
  organizer: false,
  you: false,
}

/** `meeting_panel` in the Join phase, an event without a join link, a minute before 11:00. */
export function meetingCard() {
  return {
    id: 'event:c-studio:studio-plans-20261210',
    owner: 'meeting',
    kind: 'meeting',
    tone: 'neutral',
    kicker: 'Meeting · in 1 min',
    title: 'Studio plans',
    meter: false,
    busy: false,
    blocks: [
      // `event_card`: hours in local time, the day from today, the place
      // (the brief's room), the calendar, a face per person (no detail line).
      {
        type: 'event',
        title: 'Studio plans',
        when: '11:00–12:00',
        date: 'Today',
        place: 'Ferreira Studio',
        calendar: 'Studio',
        people: [ANA],
      },
      // `brief_blocks`, in order, empty parts left out: people, the summary
      // with no heading, To raise (boxes, "with {name}" as the point was
      // said), Worth covering (open), Context (folded).
      {
        type: 'people',
        heading: 'Who’s coming',
        folded: false,
        people: [{ ...ANA, detail: 'Designer \u00b7 you last met on 19 November' }],
      },
      {
        type: 'text',
        text: 'Ana wants to settle the spring timeline for the print series before the print test is booked.',
        folded: false,
      },
      {
        type: 'list',
        heading: 'To raise',
        folded: false,
        items: [
          {
            text: 'Seneca: time, not control — from Monday',
            detail: 'with Ana',
            check: { action: 'done:task-seneca-ana', done: false },
          },
        ],
      },
      {
        type: 'list',
        heading: 'Worth covering',
        folded: false,
        items: [{ text: 'Ana is waiting on your reply about the spring schedule' }],
      },
      {
        type: 'list',
        heading: 'Context',
        folded: true,
        items: [
          { text: 'Last time you settled on twelve prints for the series, not eight.' },
        ],
      },
    ],
    // No join link: "Start recording" is the primary, then "Not now".
    actions: [
      { id: 'take', label: 'Start recording', primary: true, danger: false, icon: 'mic' },
      { id: 'notNow', label: 'Not now', primary: false, danger: false, icon: 'close' },
    ],
  }
}

/** `notescard::card` for the recording of Studio plans, with three of Sam's own steps. */
export function notesCard() {
  return {
    id: 'notes:rec-studio-plans',
    owner: 'notes',
    kind: 'notes',
    tone: 'neutral',
    kicker: 'Meeting notes',
    title: 'Studio plans',
    meter: false,
    busy: false,
    blocks: [
      {
        type: 'note',
        title: 'Studio plans',
        // `glance`: the note's first two lines that are not headings, one
        // under the other -- the opening bullets of the note in Notes.
        excerpt:
          'Agreed the timeline: print test in January, drawings by February, launch in April.\nAna leads the prints; you do the drawings.',
      },
      {
        type: 'proposals',
        heading: 'Action items',
        items: [
          // `action_item`: title, `due_words` from the task's due date, no
          // detail line (the why is "From Studio plans", which the card shows).
          { id: 'prop-timeline', title: 'Send Ana the revised spring timeline', due: 'Tomorrow', state: 'pending' },
          { id: 'prop-print-test', title: 'Book the print test at Gráfica Lumen', due: 'Tue', state: 'pending' },
          { id: 'prop-invoice', title: 'Draft the April invoice', state: 'pending' },
        ],
      },
    ],
    actions: [
      { id: 'acceptAll', label: 'Accept all', primary: true, danger: false, icon: 'check' },
      { id: 'open', label: 'Open notes', primary: false, danger: false, icon: 'open' },
    ],
    expires: { afterMs: 120000, action: 'expire', remainingMs: 120000, held: false },
  }
}

// ── The stand-in shell ──────────────────────────────────────────────────

/**
 * An init script (a string, so the cards can be baked in) that plays the
 * desktop shell for the panel page: the `invoke` commands `panel.ts` names,
 * the event plugin's `listen`, and the owners' answers to presses --
 * `notescard.rs`'s `decide` for accept/reject (busy while the call is out,
 * then the item's new state; "All sorted" once none is pending) and
 * `offers.rs`'s `complete_point` for a ticked talking point.
 */
export function shellScript(stack, { theme = 'dusk', answerMs = 380, manual = false } = {}) {
  return `(() => {
  const THEME = ${JSON.stringify(theme)};
  const ANSWER_MS = ${answerMs};
  // manual: the service's answers wait for window.__filmFlush(), so a capture
  // that takes far longer than film time per frame can place them by frame.
  const MANUAL = ${manual};
  const queued = [];
  const later = (fn) => (MANUAL ? queued.push(fn) : setTimeout(fn, ANSWER_MS));
  window.__filmFlush = () => { while (queued.length) queued.shift()(); };
  let stack = ${JSON.stringify(stack)};
  const cbs = new Map();
  let next = 1;
  const listeners = {};
  const emit = (event, payload) => {
    for (const h of listeners[event] ?? []) cbs.get(h)?.({ event, id: 0, payload });
  };
  const push = (s) => { stack = s; window.__filmStack = s; emit('jatayu://panel/state', s); };
  window.__filmPush = push;
  window.__filmStack = stack;
  window.__filmActions = [];
  const clone = (x) => JSON.parse(JSON.stringify(x));
  const models = {};

  function notesAnswer(card, action) {
    const m = /^(accept|reject):(.+)$/.exec(action);
    const list = card.blocks.find((b) => b.type === 'proposals');
    if (action === 'acceptAll') {
      for (const it of list.items) if (it.state === 'pending') it.__deciding = 'accepted';
    } else if (m) {
      const it = list.items.find((i) => i.id === m[2]);
      if (!it || it.state !== 'pending' || it.__deciding) return;
      it.__deciding = m[1] === 'accept' ? 'accepted' : 'rejected';
    } else return;
    // deciding: busy, and no expiry while an answer is out
    const draw = () => {
      const c = clone(card);
      const l = c.blocks.find((b) => b.type === 'proposals');
      const deciding = l.items.some((i) => i.__deciding);
      for (const i of l.items) delete i.__deciding;
      const left = l.items.filter((i) => i.state === 'pending').length;
      c.busy = deciding;
      if (left === 0) {
        const taken = l.items.filter((i) => i.state === 'accepted').length;
        c.tone = 'success';
        c.title = 'All sorted';
        if (taken === 1) c.body = '1 added to your tasks';
        else if (taken > 1) c.body = taken + ' added to your tasks';
        c.actions = [{ id: 'open', label: 'Open notes', primary: false, danger: false, icon: 'open' }];
        c.expires = { afterMs: 4000, action: 'expire', remainingMs: 4000, held: false };
      } else {
        c.actions = [
          { id: 'acceptAll', label: left === 1 ? 'Accept' : 'Accept all', primary: true, danger: false, icon: 'check' },
          { id: 'open', label: 'Open notes', primary: false, danger: false, icon: 'open' },
        ];
        if (deciding) delete c.expires;
        else c.expires = { afterMs: 120000, action: 'expire', remainingMs: 120000, held: false };
      }
      return c;
    };
    push(stack.map((c) => (c.id === card.id ? draw() : c)));
    later(() => {
      for (const it of list.items) if (it.__deciding) { it.state = it.__deciding; delete it.__deciding; }
      push(stack.map((c) => (c.id === card.id ? draw() : c)));
    });
  }

  function meetingAnswer(card, action) {
    const m = /^done:(.+)$/.exec(action);
    if (!m) return;
    later(() => {
      for (const b of card.blocks) if (b.type === 'list') for (const it of b.items) if (it.check?.action === action) it.check.done = true;
      push(stack.map((c) => (c.id === card.id ? clone(card) : c)));
    });
  }

  window.__TAURI_INTERNALS__ = {
    transformCallback(cb, once) { const id = next++; cbs.set(id, cb); return id; },
    unregisterCallback(id) { cbs.delete(id); },
    convertFileSrc(p) { return p; },
    async invoke(cmd, args) {
      switch (cmd) {
        case 'plugin:event|listen':
          (listeners[args.event] ??= []).push(args.handler);
          return args.handler;
        case 'plugin:event|unlisten':
          return null;
        case 'panel_state':
          return clone(stack);
        case 'panel_theme':
          return THEME;
        case 'panel_resize':
          document.documentElement.dataset.panelHeight = String(args.height);
          return null;
        case 'panel_action': {
          window.__filmActions.push(args);
          // The owner's own copy of the card, kept across presses as the
          // shell's \`Held\` is: decisions in flight are marked on it.
          const card = (models[args.id] ??= clone(stack.find((c) => c.id === args.id) ?? null));
          if (!card) return null;
          if (card.owner === 'notes') notesAnswer(card, args.action);
          else if (card.owner === 'meeting') meetingAnswer(card, args.action);
          return null;
        }
        default:
          return null; // panel_focus, panel_hold, panel_drag, panel_reset_place
      }
    },
    metadata: { currentWindow: { label: 'panel' }, currentWebview: { windowLabel: 'panel', label: 'panel' } },
  };
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
})();`
}
