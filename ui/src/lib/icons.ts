// The application's icon set.
//
// Drawn rather than typed. The toolbar and sidebar used to be built from
// whatever Unicode symbols came closest -- ▨ for highlight, ❝ for quote, ⌁
// for lock -- which meant their size, weight and baseline were decided by
// whichever font on the user's machine happened to claim that codepoint.
// The result was a row of mismatched glyphs that no amount of CSS could
// align, and on a machine missing one of them, a tofu box.
//
// These are inline SVG instead: one geometry, one stroke weight, one
// baseline, everywhere, and they inherit `currentColor` so hover, active and
// disabled states come for free.
//
// House rules, so additions stay consistent:
//   - 24×24 viewBox, artwork inset to roughly a 20×20 live area.
//   - Strokes only, no fills, except where a filled state is meaningful
//     (a starred entry). `Icon` supplies stroke, cap and join.
//   - Round caps and joins, and geometry snapped to whole or half units so
//     horizontal and vertical strokes land on pixel boundaries at 1x.
//
// Geometry follows the Lucide conventions (ISC licensed) so the shapes are
// the ones people already recognise from every other editor they use.

export type IconName = keyof typeof ICONS

/** The star's outline on the 24-unit grid. `Rating` draws a read-only row of
 *  them as paths of its own, so the shape is said once, here. */
export const STAR_PATH =
  'M11.53 2.3a.53.53 0 0 1 .94 0l2.6 5.26a.53.53 0 0 0 .4.29l5.81.85a.53.53 0 0 1 .3.9l-4.2 4.1a.53.53 0 0 0-.15.46l.99 5.78a.53.53 0 0 1-.77.56l-5.2-2.73a.53.53 0 0 0-.5 0l-5.2 2.73a.53.53 0 0 1-.76-.56l.99-5.78a.53.53 0 0 0-.16-.47l-4.2-4.09a.53.53 0 0 1 .3-.9l5.8-.85a.53.53 0 0 0 .4-.3Z'

export const ICONS = {
  // ── Formatting marks ───────────────────────────────────────────────────
  bold: '<path d="M6 12h9a4 4 0 0 1 0 8H7a1 1 0 0 1-1-1V5a1 1 0 0 1 1-1h7a4 4 0 0 1 0 8"/>',

  italic: '<path d="M19 4h-9"/><path d="M14 20H5"/><path d="m15 4-6 16"/>',

  underline: '<path d="M6 4v6a6 6 0 0 0 12 0V4"/><path d="M4 20h16"/>',

  // An S with a line struck through its middle -- the letter and the mark,
  // as `underline` draws a U over its rule.
  strike:
    '<path d="M16 4H9a3 3 0 0 0-2.83 4"/><path d="M14 12a4 4 0 0 1 0 8H6"/><path d="M4 12h16"/>',

  // A marker pen mid-stroke, with the wet edge it just laid down.
  highlight:
    '<path d="m9 11-6 6v3h9l3-3"/>' +
    '<path d="m22 12-4.6 4.6a2 2 0 0 1-2.8 0l-5.2-5.2a2 2 0 0 1 0-2.8L14 4"/>',

  // ── Blocks ─────────────────────────────────────────────────────────────
  heading: '<path d="M6 12h12"/><path d="M6 20V4"/><path d="M18 20V4"/>',

  // A full-height rule with the text indented beside it: what a blockquote
  // looks like on the page, rather than a pair of quotation marks, whose
  // shape and weight would be whatever the font decided.
  quote: '<path d="M4 5.5v13"/><path d="M9.5 7h11"/><path d="M9.5 12h11"/><path d="M9.5 17h11"/>',

  code: '<path d="m16 18 6-6-6-6"/><path d="m8 6-6 6 6 6"/>',

  bulletList:
    '<path d="M8 6h13"/><path d="M8 12h13"/><path d="M8 18h13"/>' +
    '<path d="M3.5 6h.01"/><path d="M3.5 12h.01"/><path d="M3.5 18h.01"/>',

  orderedList:
    '<path d="M10 6h11"/><path d="M10 12h11"/><path d="M10 18h11"/>' +
    '<path d="M4 6h1v4"/><path d="M4 10h2"/>' +
    '<path d="M6 18H4c0-1 2-2 2-3s-1-1.5-2-1"/>',

  taskList:
    '<rect width="7" height="7" x="3" y="3.5" rx="1.5"/>' +
    '<path d="m3.5 17 2 2 4-4"/>' +
    '<path d="M14 7h7"/><path d="M14 13h7"/><path d="M14 19h7"/>',

  // The rule itself, with the paragraphs it separates ghosted above and
  // below. A bare line in the middle of the box would read as a minus sign.
  divider:
    '<path d="M6 6h12" opacity=".4"/>' +
    '<path d="M3 12h18"/>' +
    '<path d="M6 18h12" opacity=".4"/>',

  link:
    '<path d="M10 13a5 5 0 0 0 7.54.54l3-3a5 5 0 0 0-7.07-7.07l-1.72 1.71"/>' +
    '<path d="M14 11a5 5 0 0 0-7.54-.54l-3 3a5 5 0 0 0 7.07 7.07l1.71-1.71"/>',

  // ── Navigation and chrome ──────────────────────────────────────────────
  layers:
    '<path d="M12.83 2.18a2 2 0 0 0-1.66 0L2.6 6.08a1 1 0 0 0 0 1.83l8.58 3.91a2 2 0 0 0 1.66 0l8.58-3.9a1 1 0 0 0 0-1.83Z"/>' +
    '<path d="m6.08 9.5-3.5 1.6a1 1 0 0 0 0 1.81l8.6 3.91a2 2 0 0 0 1.65 0l8.58-3.9a1 1 0 0 0 0-1.83l-3.5-1.59"/>' +
    '<path d="m6.08 15-3.5 1.6a1 1 0 0 0 0 1.81l8.6 3.91a2 2 0 0 0 1.65 0l8.58-3.9a1 1 0 0 0 0-1.83L17.9 15"/>',

  star: `<path d="${STAR_PATH}"/>`,

  pin:
    '<path d="M12 17v5"/>' +
    '<path d="M9 10.76a2 2 0 0 1-1.11 1.79l-1.78.9A2 2 0 0 0 5 15.24V16a1 1 0 0 0 1 1h12a1 1 0 0 0 1-1v-.76a2 2 0 0 0-1.11-1.79l-1.78-.9A2 2 0 0 1 15 10.76V7a1 1 0 0 1 1-1 2 2 0 0 0 0-4H8a2 2 0 0 0 0 4 1 1 0 0 1 1 1Z"/>',

  place:
    '<path d="M20 10c0 4.99-5.54 10.19-7.4 11.8a1 1 0 0 1-1.2 0C9.54 20.19 4 14.99 4 10a8 8 0 0 1 16 0"/>' +
    '<circle cx="12" cy="10" r="3"/>',

  search: '<circle cx="11" cy="11" r="7.5"/><path d="m21 21-4.35-4.35"/>',

  // Drawn, not the ⚠ codepoint, which most platforms substitute with a
  // full-colour emoji that ignores `color` entirely.
  alert:
    '<path d="m21.73 18-8-14a2 2 0 0 0-3.46 0l-8 14A2 2 0 0 0 4 21h16a2 2 0 0 0 1.73-3"/>' +
    '<path d="M12 9.5v4"/><path d="M12 17.2h.01"/>',

  // The quiet counterpart to `alert`, on the same 8.5-radius circle as
  // `check` and `clock` so a stack of notifications lines up.
  info: '<circle cx="12" cy="12" r="8.5"/><path d="M12 11.5V16"/><path d="M12 8h.01"/>',

  plus: '<path d="M5 12h14"/><path d="M12 5v14"/>',

  // A file attached to a message: the compose sheet's attach button, and
  // the mark on a thread or message that carries one.
  paperclip:
    '<path d="m21.44 11.05-9.19 9.19a6 6 0 0 1-8.49-8.49l8.57-8.57A4 4 0 1 1 18 8.84l-8.59 8.57a2 2 0 0 1-2.83-2.83l8.49-8.48"/>',

  // Another computer, and the act of reaching one. Used by the connect screen
  // and by the sharing panel in settings.
  monitor:
    '<rect x="2.5" y="4" width="19" height="12.5" rx="2"/>' +
    '<path d="M8.5 20.5h7"/><path d="M12 16.5v4"/>',
  // A phone: a device in Screen time whose usage the phone app sends, and a
  // Health source the phone app reads.
  smartphone: '<rect x="5.5" y="2" width="13" height="20" rx="2.5"/><path d="M11 18.5h2"/>',
  share:
    '<path d="M12 3.5v11"/><path d="m8.5 7 3.5-3.5L15.5 7"/>' +
    '<path d="M5 13.5v5a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2v-5"/>',

  minus: '<path d="M5 12h14"/>',

  // A pencil at the angle every editor draws one, with the ferrule marked so
  // it still reads as a pencil rather than a stroke at 14px.
  pencil: '<path d="M17 3a2.83 2.83 0 0 1 4 4L7.5 20.5 2 22l1.5-5.5Z"/>' + '<path d="m15 5 4 4"/>',

  trash:
    '<path d="M3.5 6h17"/>' +
    '<path d="M19 6v13a2.5 2.5 0 0 1-2.5 2.5h-9A2.5 2.5 0 0 1 5 19V6"/>' +
    '<path d="M8.5 6V4.5A2 2 0 0 1 10.5 2.5h3a2 2 0 0 1 2 2V6"/>' +
    '<path d="M10 11v6"/><path d="M14 11v6"/>',

  // A broom standing on its bristles: Mail's Quick cleanup, which clears a
  // whole sender out of the Inbox at once. Not `trash`, which is one thing
  // thrown away, nor `sparkle`, which means the assistant is doing the work.
  broom:
    '<path d="M19 14a1 1 0 0 0 1-1v-1a2 2 0 0 0-2-2h-3a1 1 0 0 1-1-1V4a2 2 0 0 0-4 0v5' +
    'a1 1 0 0 1-1 1H6a2 2 0 0 0-2 2v1a1 1 0 0 0 1 1"/>' +
    '<path d="M5 14h14l1.97 6.77A1 1 0 0 1 20 22H4a1 1 0 0 1-.97-1.23Z"/>' +
    '<path d="m8 22 1-4"/><path d="m16 22-1-4"/>',

  close: '<path d="M18 6 6 18"/><path d="m6 6 12 12"/>',

  // The window's own maximise and restore, beside `minus` and `close` in
  // `WindowControls`: one square, then the same square with a second behind
  // it -- the glyphs every desktop draws for these two.
  maximize: '<rect width="14" height="14" x="5" y="5" rx="2"/>',
  restore:
    '<rect width="11" height="11" x="5" y="8" rx="2"/>' +
    '<path d="M8 8V7a2 2 0 0 1 2-2h7a2 2 0 0 1 2 2v7a2 2 0 0 1-2 2h-1"/>',

  lock:
    '<rect width="16" height="11" x="4" y="10.5" rx="2.5"/>' +
    '<path d="M7.5 10.5V7a4.5 4.5 0 0 1 9 0v3.5"/>',

  // ── The todo app ───────────────────────────────────────────────────────

  // An empty checkbox and a ticked one. Circles rather than squares: the
  // tick target sits in a text line beside a title, and a round target reads
  // as "toggle me" where a square reads as part of the layout.
  circle: '<circle cx="12" cy="12" r="8.5"/>',

  check: '<circle cx="12" cy="12" r="8.5"/><path d="m8.5 12 2.5 2.5 4.5-5"/>',

  // A bare tick, for the places that already have their own container.
  tick: '<path d="M20 6 9 17l-5-5"/>',

  // Three columns with cards stacked to different heights: the shape of a
  // kanban board rather than of a table.
  board:
    '<rect width="5" height="16" x="3" y="4" rx="1.5"/>' +
    '<rect width="5" height="11" x="9.5" y="4" rx="1.5"/>' +
    '<rect width="5" height="7" x="16" y="4" rx="1.5"/>',

  // Rows with their checkboxes: a task list, distinct from `bulletList`,
  // which is a formatting mark in the editor.
  list:
    '<path d="M10 6h11"/><path d="M10 12h11"/><path d="M10 18h11"/>' +
    '<path d="m3 6 1.5 1.5L7 5"/><path d="m3 12 1.5 1.5L7 11"/><path d="m3 18 1.5 1.5L7 17"/>',

  calendar:
    '<rect width="18" height="17" x="3" y="4" rx="2.5"/>' +
    '<path d="M3 9.5h18"/><path d="M8 2.5v4"/><path d="M16 2.5v4"/>',

  clock: '<circle cx="12" cy="12" r="8.5"/><path d="M12 7.5V12l3 1.8"/>',

  // The sleep timer: a crescent, which every player's timer wears.
  moon: '<path d="M20 14.6A8.5 8.5 0 1 1 9.4 4a6.8 6.8 0 0 0 10.6 10.6z"/>',

  // Today: a sun over the horizon. Reads at 16px where a calendar with a
  // number in it does not.
  sun:
    '<circle cx="12" cy="12" r="4"/>' +
    '<path d="M12 3v2"/><path d="M12 19v2"/><path d="M5.6 5.6l1.4 1.4"/>' +
    '<path d="M17 17l1.4 1.4"/><path d="M3 12h2"/><path d="M19 12h2"/>' +
    '<path d="M5.6 18.4 7 17"/><path d="M17 7l1.4-1.4"/>',

  // A tray with the lip drawn in: where captured-but-unfiled things land.
  inbox:
    '<path d="M21 12v6a2.5 2.5 0 0 1-2.5 2.5h-13A2.5 2.5 0 0 1 3 18v-6"/>' +
    '<path d="M3 12h5l1.5 2.5h5L16 12h5"/>' +
    '<path d="M5.5 12 8 4.5a1 1 0 0 1 1-.7h6a1 1 0 0 1 1 .7L18.5 12"/>',

  flag: '<path d="M4 21V4.5"/><path d="M4 5h13l-2.5 4 2.5 4H4"/>',

  tag:
    '<path d="M11.6 3.5H19a1.5 1.5 0 0 1 1.5 1.5v7.4a2 2 0 0 1-.6 1.4l-6.6 6.6a2 2 0 0 1-2.8 0l-6-6a2 2 0 0 1 0-2.8l6.6-6.6a2 2 0 0 1 1.5-.5"/>' +
    '<path d="M16.5 7.5h.01"/>',

  // Disclosure. Drawn pointing right; the views rotate it for "open", so
  // there is one shape and one animation rather than two glyphs.
  chevron: '<path d="m9.5 5 7 7-7 7"/>',

  // ── The calendar app ───────────────────────────────────────────────────

  // A month grid: the week rows drawn, rather than a page with a number on
  // it. Distinct from `calendar`, which is the "a date is involved" glyph.
  month:
    '<rect width="18" height="17" x="3" y="4" rx="2.5"/>' +
    '<path d="M3 9.5h18"/><path d="M9 9.5v11"/><path d="M15 9.5v11"/>' +
    '<path d="M3 15h18"/>',

  // Seven day columns, of which one is emphasised: a week.
  week:
    '<rect width="18" height="17" x="3" y="4" rx="2.5"/>' +
    '<path d="M3 9.5h18"/><path d="M9 9.5v11"/><path d="M15 9.5v11"/>',

  // One column, with the day's hours ruled across it.
  day:
    '<rect width="18" height="17" x="3" y="4" rx="2.5"/>' +
    '<path d="M3 9.5h18"/><path d="M7 13h10"/><path d="M7 16.5h10"/>',

  // Start tracking. A triangle, drawn as a stroke like everything else, so
  // it carries the same weight as the icons beside it.
  play: '<path d="M8 5.5v13l11-6.5Z"/>',

  // Stop. A square, so the pair reads as a transport control.
  stop: '<rect width="12" height="12" x="6" y="6" rx="2"/>',

  // Pause: two bars, the play triangle's partner in the player.
  pause:
    '<rect width="4" height="14" x="6" y="5" rx="1"/><rect width="4" height="14" x="14" y="5" rx="1"/>',

  // Skip back and forward: an arc turning the way time goes, the way every
  // podcast player draws "15 seconds back" and "30 forward".
  'skip-back': '<path d="M3 12a9 9 0 1 0 3-6.7"/><path d="M3 4v5h5"/>',
  'skip-forward': '<path d="M21 12a9 9 0 1 1-3-6.7"/><path d="M21 4v5h-5"/>',

  // A podcast: a microphone in a broadcast arc, so it is not the plain mic
  // voice mode uses.
  podcast:
    '<path d="M12 13v8"/><circle cx="12" cy="9" r="3"/>' +
    '<path d="M5.6 15.4a9 9 0 1 1 12.8 0"/><path d="M8.5 12.5a5 5 0 1 1 7 0"/>',

  // Add to Up Next: a list with a plus where its last line would be.
  'queue-add':
    '<path d="M4 6h12"/><path d="M4 11h12"/><path d="M4 16h7"/><path d="M17 14v6"/><path d="M14 17h6"/>',

  // Volume, and volume off.
  volume:
    '<path d="M11 5 6 9H3v6h3l5 4Z"/><path d="M15.5 8.5a5 5 0 0 1 0 7"/><path d="M18.5 5.5a9 9 0 0 1 0 13"/>',
  'volume-off': '<path d="M11 5 6 9H3v6h3l5 4Z"/><path d="m16 9 5 6"/><path d="m21 9-5 6"/>',

  // Refresh: an arc with an arrowhead, not a closed circle -- a closed one
  // reads as "loading" and this is something you press.
  refresh: '<path d="M20.5 12a8.5 8.5 0 1 1-2.5-6"/>' + '<path d="M20.5 4.5V10H15"/>',

  // A subscribed calendar comes from somewhere else. Meridians and a
  // parallel, which reads as "the network" at 15px where a cloud does not.
  globe:
    '<circle cx="12" cy="12" r="8.5"/>' +
    '<path d="M3.5 12h17"/>' +
    '<path d="M12 3.5a13 13 0 0 1 0 17a13 13 0 0 1 0-17"/>',

  // The open eye: something that is being shown, or seen -- what the
  // assistant's composer says is going along with a message.
  eye: '<path d="M3 12s4-6 9-6 9 6 9 6-4 6-9 6-9-6-9-6Z"/>' + '<circle cx="12" cy="12" r="2.5"/>',

  // A window with its left-hand panel ruled off: the sidebar, for the
  // button that folds it away and brings it back.
  sidebar: '<rect x="3" y="4" width="18" height="16" rx="2"/>' + '<path d="M9.5 4v16"/>',

  // Hidden: the eye with the stroke through it. For a calendar that is
  // still subscribed but not drawn.
  hidden:
    '<path d="M10.7 6.2A9 9 0 0 1 12 6c5 0 9 6 9 6a15 15 0 0 1-2.4 2.9"/>' +
    '<path d="M6.6 6.9A15 15 0 0 0 3 12s4 6 9 6a9 9 0 0 0 3.6-.8"/>' +
    '<path d="M9.9 9.9a3 3 0 0 0 4.2 4.2"/>' +
    '<path d="M3 3l18 18"/>',

  // A file being read in, for importing an .ics.
  upload:
    '<path d="M21 15v3.5a2.5 2.5 0 0 1-2.5 2.5h-13A2.5 2.5 0 0 1 3 18.5V15"/>' +
    '<path d="M8 8.5 12 4.5l4 4"/><path d="M12 4.5V16"/>',

  // The same tray with the arrow coming in: saving an attachment.
  download:
    '<path d="M21 15v3.5a2.5 2.5 0 0 1-2.5 2.5h-13A2.5 2.5 0 0 1 3 18.5V15"/>' +
    '<path d="M8 12 12 16l4-4"/><path d="M12 16V4.5"/>',

  // Two dots over two: the handle you grab to drag a card.
  grip:
    '<circle cx="9.5" cy="6.5" r="1.1"/><circle cx="14.5" cy="6.5" r="1.1"/>' +
    '<circle cx="9.5" cy="12" r="1.1"/><circle cx="14.5" cy="12" r="1.1"/>' +
    '<circle cx="9.5" cy="17.5" r="1.1"/><circle cx="14.5" cy="17.5" r="1.1"/>',

  // Three dots in a row: the rest of what a row's menu has.
  more:
    '<circle cx="5.5" cy="12" r="1.1"/><circle cx="12" cy="12" r="1.1"/>' +
    '<circle cx="18.5" cy="12" r="1.1"/>',

  // Two tracks with a handle on each: legible at 16px in a way that a
  // twelve-toothed cogwheel is not.
  // A closed book seen from the spine side, which is what a shelf of them
  // looks like -- rather than an open one, which reads as "read now".
  book:
    '<path d="M4 4.5A1.5 1.5 0 0 1 5.5 3H19a1 1 0 0 1 1 1v13"/>' +
    '<path d="M4 4.5v13A1.5 1.5 0 0 0 5.5 19H20"/>' +
    '<path d="M20 17H5.5A1.5 1.5 0 0 0 4 18.5"/>',

  // Four cards. The library's other view, beside the list the todo app uses.
  grid:
    '<rect width="7" height="7" x="3.5" y="3.5" rx="1.5"/>' +
    '<rect width="7" height="7" x="13.5" y="3.5" rx="1.5"/>' +
    '<rect width="7" height="7" x="3.5" y="13.5" rx="1.5"/>' +
    '<rect width="7" height="7" x="13.5" y="13.5" rx="1.5"/>',

  // A picture: the frame, the sun and the hill. Stands in for a cover that
  // has not arrived, and labels the button that goes and gets one.
  image:
    '<rect width="17" height="17" x="3.5" y="3.5" rx="2.5"/>' +
    '<circle cx="8.5" cy="8.5" r="1.5"/>' +
    '<path d="m20.5 15-4-4L7 20.5"/>',

  // The Files app and a folder in it: a tabbed folder, closed.
  folder:
    '<path d="M20 20a2 2 0 0 0 2-2V8a2 2 0 0 0-2-2h-7.9a2 2 0 0 1-1.7-.9L9.6 3.9A2 2 0 0 0 7.9 3H4a2 2 0 0 0-2 2v13a2 2 0 0 0 2 2Z"/>',

  // A page with its corner turned: a file that is not a picture, a film or
  // a recording -- a document, or anything else.
  file:
    '<path d="M15 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V7Z"/>' +
    '<path d="M14 2v4a2 2 0 0 0 2 2h4"/>',

  // A strip of film with its sprocket holes: a video.
  film:
    '<rect width="18" height="18" x="3" y="3" rx="2"/>' +
    '<path d="M7 3v18"/><path d="M17 3v18"/><path d="M3 12h18"/>' +
    '<path d="M3 7.5h4"/><path d="M3 16.5h4"/><path d="M17 7.5h4"/><path d="M17 16.5h4"/>',

  // A pair of notes: a recording or a song.
  music: '<path d="M9 18V5l12-2v13"/><circle cx="6" cy="18" r="3"/><circle cx="18" cy="16" r="3"/>',

  // A four-pointed star with a smaller one beside it: the mark every
  // interface now uses for "go and work this out for me". Not the five-
  // pointed `star`, which already means "I liked this".
  sparkle:
    '<path d="M11 3.5 12.8 8.2 17.5 10 12.8 11.8 11 16.5 9.2 11.8 4.5 10 9.2 8.2Z"/>' +
    '<path d="m18 15 .9 2.1L21 18l-2.1.9L18 21l-.9-2.1L15 18l2.1-.9Z"/>',

  // Jatayu's wing, the application's mark, for the assistant itself -- the
  // app bar, the button that opens it, what it made. Line art: the long front
  // feather drawn whole, and the edges of three behind it fanning back. `sparkle`
  // stays for the assistant doing a piece of work inside another app.
  wing:
    '<path d="M6.5 20.5c1.3-7.4 5.8-13.4 13.5-17-2.3 6.8-6.6 12.7-13.5 17Z"/>' +
    '<path d="M6.5 20.5c-1.1-5.8 1-11.2 6.2-15"/>' +
    '<path d="M6.5 20.5c-2.9-4.1-3.2-8.6-1.1-12.6"/>' +
    '<path d="M6.5 20.5C3.6 18.8 2.4 16.2 2.6 13"/>',

  settings:
    '<path d="M20 7h-8"/><path d="M6 7H4"/><path d="M20 17h-2"/><path d="M12 17H4"/>' +
    '<circle cx="9" cy="7" r="3"/><circle cx="15" cy="17" r="3"/>',

  // Send. Up rather than right, which is what every composer with a box
  // above it now uses -- the message goes up into the conversation.
  'arrow-up': '<path d="M12 20V4"/><path d="m5 11 7-7 7 7"/>',

  // Two sheets, one behind the other. Copy, on an assistant's reply.
  copy:
    '<rect width="12" height="12" x="8.5" y="8.5" rx="2.5"/>' +
    '<path d="M5.5 15.5H5a2 2 0 0 1-2-2v-8a2 2 0 0 1 2-2h8a2 2 0 0 1 2 2v.5"/>',

  // ── Purpose ────────────────────────────────────────────────────────────

  // A compass, for the Overview. Not a chart: what that app is for is
  // knowing which way you are facing, and a bar chart on the bar would
  // promise a report rather than a place to start the day.
  compass: '<circle cx="12" cy="12" r="9"/>' + '<path d="m15.5 8.5-2 5-5 2 2-5Z"/>',

  // A target, for a goal. Two rings and a centre, so it reads at 14px.
  target:
    '<circle cx="12" cy="12" r="8.5"/><circle cx="12" cy="12" r="4.5"/>' +
    '<circle cx="12" cy="12" r="1"/>',

  // ── Mail ───────────────────────────────────────────────────────────────

  // An envelope: the body, and the flap drawn as the one diagonal fold every
  // reader already parses as "this is a letter". Distinct from `inbox`, which
  // is the tray a thing lands in rather than the thing itself.
  mail: '<rect width="18" height="14" x="3" y="5" rx="2.5"/>' + '<path d="m4 7 8 6 8-6"/>',

  // Lucide's "mail-x" on `mail`'s own envelope: the corner left open for a
  // cross, for unsubscribing -- no more of this mail, rather than "delete".
  'mail-x':
    '<path d="M21 12.5v-5A2.5 2.5 0 0 0 18.5 5h-13A2.5 2.5 0 0 0 3 7.5v9"/>' +
    '<path d="M3 16.5A2.5 2.5 0 0 0 5.5 19H13"/>' +
    '<path d="m4 7 8 6 8-6"/>' +
    '<path d="m17 16 4 4"/><path d="m21 16-4 4"/>',

  // ── Feed ───────────────────────────────────────────────────────────────

  // Lucide's "rss": two arcs spreading from a dot, the mark every feed reader
  // and every browser's address bar has used for twenty years. Drawn from
  // Lucide's own geometry rather than redrawn, for the reason the header
  // gives -- people already know this shape.
  rss:
    '<path d="M4 11a9 9 0 0 1 9 9"/><path d="M4 4a16 16 0 0 1 16 16"/>' +
    '<circle cx="5" cy="19" r="1"/>',

  // ── Money ──────────────────────────────────────────────────────────────
  //
  // Lucide's geometry throughout, for the reason the header gives. The app
  // itself is a wallet; a bank is the columned building every banking app
  // draws; a transaction is a receipt with its torn edge.

  /** Lucide's "wallet": the Money app. */
  wallet:
    '<path d="M19 7V4a1 1 0 0 0-1-1H5a2 2 0 0 0 0 4h15a1 1 0 0 1 1 1v4h-3a2 2 0 0 0 0 4h3a1 1 0 0 0 1-1v-2a1 1 0 0 0-1-1"/>' +
    '<path d="M3 5v14a2 2 0 0 0 2 2h15a1 1 0 0 0 1-1v-4"/>',

  /** Lucide's "landmark": a bank, and the Accounts pane. */
  landmark:
    '<path d="M3 22h18"/><path d="M6 18v-7"/><path d="M10 18v-7"/><path d="M14 18v-7"/>' +
    '<path d="M18 18v-7"/>' +
    '<path d="M11.12 2.2a2 2 0 0 1 1.76 0l7.87 3.85c.47.23.31.95-.22.95H3.47c-.53 0-.7-.72-.22-.95z"/>',

  /** Lucide's "receipt": a transaction, and the Transactions pane. */
  receipt:
    '<path d="M4 2v20l2-1 2 1 2-1 2 1 2-1 2 1 2-1 2 1V2l-2 1-2-1-2 1-2-1-2 1-2-1-2 1Z"/>' +
    '<path d="M16 8h-6a2 2 0 1 0 0 4h4a2 2 0 1 1 0 4H8"/><path d="M12 17.5v-11"/>',

  /** Lucide's "chart-column": bars on an axis, for the Reports pane. */
  chart:
    '<path d="M3 3v16a2 2 0 0 0 2 2h16"/><path d="M18 17V9"/><path d="M13 17V5"/>' +
    '<path d="M8 17v-3"/>',

  /** Lucide's "repeat": what comes round again -- rent, a subscription. */
  repeat:
    '<path d="m17 2 4 4-4 4"/><path d="M3 11v-1a4 4 0 0 1 4-4h14"/>' +
    '<path d="m7 22-4-4 4-4"/><path d="M21 13v1a4 4 0 0 1-4 4H3"/>',

  /** Lucide's "arrow-up-down": ordering a list, for the sort control. */
  sort: '<path d="m21 16-4 4-4-4"/><path d="M17 20V4"/><path d="m3 8 4-4 4 4"/><path d="M7 4v16"/>',

  /** Lucide's "list-filter": three narrowing lines, for the Rules pane. */
  filter: '<path d="M3 6h18"/><path d="M7 12h10"/><path d="M10 18h4"/>',

  // ── Screen time ────────────────────────────────────────────────────────

  /** Lucide's "hourglass": the Screen time app -- time running through, not
   *  a clock, which the routines and reminders already wear. */
  hourglass:
    '<path d="M5 22h14"/><path d="M5 2h14"/>' +
    '<path d="M17 22v-4.172a2 2 0 0 0-.586-1.414L12 12l-4.414 4.414A2 2 0 0 0 7 17.828V22"/>' +
    '<path d="M7 2v4.172a2 2 0 0 0 .586 1.414L12 12l4.414-4.414A2 2 0 0 0 17 6.172V2"/>',

  // ── Health ─────────────────────────────────────────────────────────────

  /** Lucide's "heart-pulse": the Health app -- a heart with the line a
   *  monitor draws across it, which says "the body" and "being watched
   *  over" at once and has no other use in the app. */
  'heart-pulse':
    '<path d="M19 14c1.49-1.46 3-3.21 3-5.5A5.5 5.5 0 0 0 16.5 3c-1.76 0-3 .5-4.5 2-1.5-1.5-2.74-2-4.5-2A5.5 5.5 0 0 0 2 8.5c0 2.3 1.5 4.05 3 5.5l7 7Z"/>' +
    '<path d="M3.22 12H9.5l.5-1 2 4.5 2-7 1.5 3.5h5.27"/>',

  /** Lucide's "users": the Overview's people widgets. */
  people:
    '<path d="M16 21v-2a4 4 0 0 0-4-4H6a4 4 0 0 0-4 4v2"/><circle cx="9" cy="7" r="4"/>' +
    '<path d="M22 21v-2a4 4 0 0 0-3-3.87"/><path d="M16 3.13a4 4 0 0 1 0 7.75"/>',

  // The reading pane's toolbar: answering, and putting away. An arrow that
  // bends back is a reply the world over; a doubled one is everyone on it;
  // the same bend forwards passes it on.
  reply: '<path d="M9 17 4 12l5-5"/><path d="M20 18v-2a4 4 0 0 0-4-4H4"/>',
  'reply-all':
    '<path d="M7 17 2 12l5-5"/><path d="m12 17-5-5 5-5"/><path d="M22 18v-2a4 4 0 0 0-4-4H7"/>',
  forward: '<path d="m15 17 5-5-5-5"/><path d="M4 18v-2a4 4 0 0 1 4-4h12"/>',

  /** Lucide's "archive": a box with its lid, for putting a thread away --
   *  the list's own `layers` mark stays the Archive *folder*. */
  archive:
    '<rect width="20" height="5" x="2" y="3" rx="1"/>' +
    '<path d="M4 8v11a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8"/><path d="M10 12h4"/>',

  /** One person: the Important tab, which is mail written to you by
   *  someone, as against `people`, the Overview's "who you see". */
  user: '<circle cx="12" cy="8" r="4.5"/><path d="M20 21a8 8 0 0 0-16 0"/>',

  /** Lucide's "bell": the Notifications tab. */
  bell:
    '<path d="M10.27 21a2 2 0 0 0 3.46 0"/>' +
    '<path d="M3.26 15.33A1 1 0 0 0 4 17h16a1 1 0 0 0 .74-1.67C19.41 13.96 18 12.5 18 8A6 6 0 0 0 6 8c0 4.5-1.41 5.96-2.74 7.33"/>',

  /** Lucide's "newspaper": the Newsletters tab. */
  newspaper:
    '<path d="M15 18h-5"/><path d="M18 14h-8"/><rect width="8" height="4" x="10" y="6" rx="1"/>' +
    '<path d="M4 22h16a2 2 0 0 0 2-2V4a2 2 0 0 0-2-2H8a2 2 0 0 0-2 2v16a2 2 0 0 1-4 0v-9a2 2 0 0 1 2-2h2"/>',

  // ── Meeting notes ──────────────────────────────────────────────────────

  // A microphone: the capsule, and the stand it is never drawn without --
  // the stand is what stops it reading as a rounded rectangle at 16px. Used
  // by the Meetings settings tab and the recording pill.
  mic:
    '<rect width="6" height="12" x="9" y="2.5" rx="3"/>' +
    '<path d="M5.5 11a6.5 6.5 0 0 0 13 0"/>' +
    '<path d="M12 17.5v4"/><path d="M8.5 21.5h7"/>',

  // The same microphone struck through, for one that is switched off: the
  // voice bar's mute. The slash is the whole difference.
  'mic-off':
    '<rect width="6" height="12" x="9" y="2.5" rx="3"/>' +
    '<path d="M5.5 11a6.5 6.5 0 0 0 13 0"/>' +
    '<path d="M12 17.5v4"/><path d="M8.5 21.5h7"/>' +
    '<path d="M3.5 3.5l17 17"/>',

  // ── Weather ────────────────────────────────────────────────────────────
  //
  // `sun`, above, already draws "clear" -- the Overview's Weather widget and
  // the assistant's own `get_weather` card (see `ToolCard.svelte`'s `ICONS`)
  // reuse it rather than this file keeping two. The rest of
  // `dashboard.ts`'s `weatherIcon` picks between these by condition word.

  // A single cloud, for "overcast" and "partly cloudy" alike -- the widget
  // does not also draw a sun peeking out from behind it, which would be a
  // second shape to keep aligned with this one at 16px for no real gain in
  // what it tells you over the condition's own words beside it.
  cloud: '<path d="M17.5 19H9a7 7 0 1 1 6.71-9h1.79a4.5 4.5 0 1 1 0 9Z"/>',

  // The same cloud, with three drops: drizzle, rain and rain showers all
  // read as this one shape, the way `describe` in `jatayu_core::weather`
  // reads eleven WMO codes down into "light rain" and friends.
  rain:
    '<path d="M4 14.9A7 7 0 1 1 15.71 8h1.79a4.5 4.5 0 0 1 2.5 8.24"/>' +
    '<path d="M8 17v3"/><path d="M12 18v3"/><path d="M16 17v3"/>',

  // The same cloud again, with flakes for dots: snow, snow grains and snow
  // showers.
  snow:
    '<path d="M4 14.9A7 7 0 1 1 15.71 8h1.79a4.5 4.5 0 0 1 2.5 8.24"/>' +
    '<path d="M8 18h.01"/><path d="M12 19h.01"/><path d="M16 18h.01"/>',

  // The cloud with a bolt rather than drops: thunderstorms, with or without
  // hail -- `describe` does not distinguish the two in words either.
  storm:
    '<path d="M6 16.3A7 7 0 1 1 15.71 8h1.79a4.5 4.5 0 0 1 .5 8.97"/>' +
    '<path d="m13 12-3 5h4l-3 5"/>',

  // Not a cloud at all: fog sits on the ground rather than overhead, which
  // is what the two bars without a cloud above them say.
  fog:
    '<path d="M17.5 13H9a5.5 5.5 0 1 1 5.5-6.4"/>' + '<path d="M4.5 17h15"/><path d="M6.5 21h11"/>',

  // Three swooshes of falling length: the widget's wind row, not tied to
  // any one condition the way the clouds above are.
  wind:
    '<path d="M12.8 18.6a2 2 0 1 0 1.2-3.6H3"/>' +
    '<path d="M17.5 8.5a2.5 2.5 0 1 1 2 4H3"/>' +
    '<path d="M9.8 5.4a2 2 0 1 1 1.2 3.6H3"/>',
} as const
