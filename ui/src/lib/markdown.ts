// Markdown, for the one place in the application that receives it.
//
// The assistant answers in Markdown -- every model does, whatever it is
// asked -- and the panel was drawing it as `white-space: pre-wrap`. So a
// reply came back reading `**Three things:**` with literal asterisks, its
// numbered list run together, and a snippet of a shell command sitting in
// the same face and colour as the sentence around it. The content was right
// and it was unreadable, which for an answer is the same as being wrong.
//
// # Why this rather than a library
//
// Because of what the input is. This text arrives from a model over the
// network, it is put into the document with `{@html}`, and the vault it is
// describing is the thing being protected. A renderer is therefore a piece
// of security-relevant code, and the property that matters is not "handles
// every corner of CommonMark" but **no path from the input to executable
// markup**. That property is provable here in a way it is not for a
// dependency: the source text is HTML-escaped *first*, before a single
// pattern runs, so no `<` survives to open a tag. Every tag in the output is
// written by this file. There is no sanitiser to keep in step with a parser,
// because there is nothing to sanitise.
//
// The rest of the argument is ordinary: this is a few hundred lines against
// a transitive dependency tree, in an application whose whole premise is
// that your journal never leaves the machine.
//
// # What it covers
//
// What a chat reply actually contains: headings, emphasis, inline code,
// fenced and indented code, ordered and unordered lists (nested), block
// quotes, rules, tables, links and bare URLs -- and what the editor's own
// copy writes besides: `==highlight==`, `<u>underline</u>` and `<https://…>`.
// What it deliberately does not: raw HTML (escaped, on purpose -- the one
// `<u>` is matched after escaping, and the tag put back is this file's),
// reference links, footnotes, and setext headings. Anything unrecognised comes out as the text that was typed,
// which is the correct failure for a renderer nobody can debug from the
// other end of an API.
//
// # Streaming
//
// The panel calls this as a reply arrives -- once a frame, through
// `MarkdownStream` -- so the input is usually a *truncated* document: a
// fence that has not closed, a list mid-item, half a link. Every block below
// therefore terminates at end-of-input rather than requiring its closing
// marker, and the output is always well-formed HTML even when the Markdown is
// not.

import { parseFileLink, type FileLink } from './documents'

export interface RenderOptions {
  /**
   * Draw a list whose every item opens with `[ ]` or `[x]` as the editor's
   * checklist -- TipTap's own `taskList` markup -- rather than as the text
   * it is. Off for a chat reply, which has no boxes to tick; on for a paste
   * into an editor that has checklists.
   */
  taskLists?: boolean
}

/** Turn Markdown into HTML that is safe to put in the document. */
export function renderMarkdown(source: string, options: RenderOptions = {}): string {
  return blocks(prepare(source), options)
}

/**
 * `renderMarkdown`, as the top-level blocks it is made of: joined, they are
 * exactly what it returns. For a reply still streaming in, which is drawn a
 * block at a time so the paragraphs already finished keep their nodes -- and
 * any selection in them -- while only the last one grows.
 */
export function renderMarkdownBlocks(source: string, options: RenderOptions = {}): string[] {
  return blockList(prepare(source), options)
}

/**
 * `renderMarkdownBlocks` for one text that grows at its end, as a streaming
 * reply does: each call reads again only from near the end of the text it was
 * last handed, and keeps the blocks before that as they were. A text that is
 * not the last one with more on the end -- a retry, a reply cut short -- is
 * read whole.
 *
 * What makes keeping them right: the walk below is the same from any line it
 * starts a block on, whatever came before, and decides each block by its own
 * lines and at most one line past the last of them. So a block that starts
 * three lines or more before the old text's last line -- the one still being
 * written -- starts there in the longer text too, and every block before it
 * was decided by lines the longer text has unchanged.
 */
export class MarkdownStream {
  readonly #options: RenderOptions
  #source: string | null = null
  #lines = 0
  /** The line each of `#blocks` starts on. */
  #starts: number[] = []
  #blocks: string[] = []

  constructor(options: RenderOptions = {}) {
    this.#options = options
  }

  render(source: string): string[] {
    if (source === this.#source) return this.#blocks
    const lines = prepare(source)
    // The last block whose lines, and the one after them, were whole before.
    let keep = -1
    if (this.#source !== null && source.startsWith(this.#source)) {
      const settled = this.#lines - 3
      for (let k = 0; k < this.#starts.length && this.#starts[k]! <= settled; k++) keep = k
    }
    const from = keep < 0 ? 0 : this.#starts[keep]!
    const kept = Math.max(0, keep)
    const starts: number[] = []
    const tail = blockList(from === 0 ? lines : lines.slice(from), this.#options, starts)
    this.#blocks = [...this.#blocks.slice(0, kept), ...tail]
    this.#starts = [...this.#starts.slice(0, kept), ...starts.map((line) => line + from)]
    this.#source = source
    this.#lines = lines.length
    return this.#blocks
  }
}

/**
 * The escaping the safety of the whole module rests on.
 *
 * Runs before anything else looks at the text, so no pattern below can ever
 * be handed a `<`. `&` goes first or it would double-escape the entities the
 * later replacements introduce.
 */
export function escapeHtml(text: string): string {
  return text
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;')
    .replace(/'/g, '&#39;')
}

/** Normalise line endings, tabs and the sentinel this module reserves. */
function prepare(source: string): string[] {
  return (
    source
      .replace(/\r\n?/g, '\n')
      // Inline code is lifted out into `\u0000n\u0000` slots while emphasis
      // runs, so a NUL arriving in the text would be able to point at a slot
      // it does not own. There is no legitimate NUL in a chat reply.
      //
      // The rule below is right in general -- a control character in a
      // pattern is nearly always a typo -- and this is the reserved
      // sentinel, being stripped from the input so that it cannot be one.
      // eslint-disable-next-line no-control-regex
      .replace(/\u0000/g, '')
      .replace(/\t/g, '    ')
      .split('\n')
  )
}

// ── Block level ──────────────────────────────────────────────────────────

// Exported for `markdown-paste.ts`, which has to recognise the same blocks
// this draws; a second copy of any of them would drift from this one.
export const FENCE = /^ {0,3}(`{3,}|~{3,})\s*([^`]*)$/
export const HEADING = /^ {0,3}(#{1,6})\s+(.*?)\s*#*\s*$/
const RULE = /^ {0,3}([-*_])(?:\s*\1){2,}\s*$/
export const QUOTE = /^ {0,3}> ?(.*)$/
export const BULLET = /^(\s*)([-*+])\s+(.*)$/
export const NUMBER = /^(\s*)(\d{1,9})[.)]\s+(.*)$/
const TABLE_RULE = /^ {0,3}\|?\s*:?-{1,}:?\s*(\|\s*:?-{1,}:?\s*)*\|?\s*$/
const TASK = /^\[([ xX])\]\s+/

/**
 * Does a pipe table start at `at`: a line with a pipe in it, and under it a
 * rule with one `---` for every cell of that line?
 *
 * The count is what keeps `a | b` over a lone `---` a line of prose with a
 * rule under it, and it is the same test `richtext.rs` applies, so the
 * editor and the Markdown it exports agree about what is a table.
 */
export function isTableStart(lines: string[], at: number): boolean {
  const line = lines[at]!
  const rule = lines[at + 1]
  if (rule === undefined || !line.includes('|') || !TABLE_RULE.test(rule)) return false
  return tableCells(rule).length === tableCells(line).length
}

/** A table row's cells. `\|` is a pipe inside a cell rather than the end of one. */
function tableCells(line: string): string[] {
  return line
    .trim()
    .replace(/^\|/, '')
    .replace(/(?<!\\)\|$/, '')
    .split(/(?<!\\)\|/)
    .map((cell) => cell.trim().replace(/\\\|/g, '|'))
}

/**
 * Walk the lines, emitting one block at a time.
 *
 * A plain index-and-`while` loop rather than a recursive-descent parser,
 * because every construct here is decided by the first line of it. The one
 * thing that nests is a list, and that recurses through `listBlock`.
 */
function blocks(lines: string[], options: RenderOptions): string {
  return blockList(lines, options).join('')
}

/**
 * The walk itself, one finished block of HTML per entry -- and, into
 * `starts` when it is given, the line each one starts on.
 */
function blockList(lines: string[], options: RenderOptions, starts?: number[]): string[] {
  const out: string[] = []
  let i = 0

  while (i < lines.length) {
    const line = lines[i]!

    if (!line.trim()) {
      i++
      continue
    }
    // Every branch below adds exactly one block.
    starts?.push(i)

    const fence = FENCE.exec(line)
    if (fence) {
      const marker = fence[1]![0]!
      const body: string[] = []
      i++
      // An unterminated fence runs to the end of the input rather than
      // being abandoned: mid-stream, that is every fence.
      while (i < lines.length && !new RegExp(`^ {0,3}${marker}{3,}\\s*$`).test(lines[i]!)) {
        body.push(lines[i]!)
        i++
      }
      if (i < lines.length) i++
      const language = fence[2]!.trim().split(/\s+/)[0] ?? ''
      const attribute = language ? ` class="language-${escapeHtml(language)}"` : ''
      out.push(`<pre><code${attribute}>${escapeHtml(body.join('\n'))}</code></pre>`)
      continue
    }

    const heading = HEADING.exec(line)
    if (heading) {
      const level = heading[1]!.length
      out.push(`<h${level}>${inline(heading[2]!)}</h${level}>`)
      i++
      continue
    }

    if (RULE.test(line)) {
      out.push('<hr>')
      i++
      continue
    }

    if (QUOTE.test(line)) {
      const body: string[] = []
      while (i < lines.length && (QUOTE.test(lines[i]!) || bodyOfQuoteContinues(lines, i))) {
        const match = QUOTE.exec(lines[i]!)
        body.push(match ? match[1]! : lines[i]!)
        i++
      }
      out.push(`<blockquote>${blocks(body, options)}</blockquote>`)
      continue
    }

    if (BULLET.test(line) || NUMBER.test(line)) {
      const [html, next] = listBlock(lines, i, options)
      out.push(html)
      i = next
      continue
    }

    // Four spaces of indent is a code block, but only where a list is not
    // already the reason for the indent -- which the branch above has
    // already taken.
    if (/^ {4}\S/.test(line)) {
      const body: string[] = []
      while (i < lines.length && (/^ {4}/.test(lines[i]!) || !lines[i]!.trim())) {
        body.push(lines[i]!.slice(4))
        i++
      }
      while (body.length && !body[body.length - 1]!.trim()) body.pop()
      out.push(`<pre><code>${escapeHtml(body.join('\n'))}</code></pre>`)
      continue
    }

    if (isTableStart(lines, i)) {
      const [html, next] = tableBlock(lines, i)
      out.push(html)
      i = next
      continue
    }

    // Everything else is a paragraph, running to the next blank line or the
    // start of a block that outranks it.
    const body: string[] = []
    while (i < lines.length && lines[i]!.trim() && !startsBlock(lines, i)) {
      body.push(lines[i]!.trim())
      i++
    }
    out.push(`<p>${inline(body.join('\n'))}</p>`)
  }

  return out
}

/** Would this line begin a block that interrupts a paragraph? */
function startsBlock(lines: string[], at: number): boolean {
  const line = lines[at]!
  return (
    FENCE.test(line) ||
    HEADING.test(line) ||
    RULE.test(line) ||
    QUOTE.test(line) ||
    BULLET.test(line) ||
    NUMBER.test(line) ||
    isTableStart(lines, at)
  )
}

/**
 * A quote's lazy continuation: an unmarked line directly under a quoted one.
 *
 * Markdown allows the `>` to be dropped after the first line of a paragraph
 * inside a quote, and models drop it constantly.
 */
function bodyOfQuoteContinues(lines: string[], at: number): boolean {
  if (at === 0 || !lines[at]!.trim()) return false
  return QUOTE.test(lines[at - 1]!) && !startsBlock(lines, at)
}

interface Item {
  content: string[]
  indent: number
}

/**
 * One list, with whatever nests inside it.
 *
 * Returns the HTML and the line to carry on from. Nesting is by indent: a
 * line indented past the item it follows belongs to that item, and is handed
 * back to `blocks` with the indent removed -- which is what makes a nested
 * list, a paragraph or a fenced block inside an item all work without this
 * function knowing about any of them.
 */
function listBlock(lines: string[], start: number, options: RenderOptions): [string, number] {
  const first = BULLET.exec(lines[start]!) ?? NUMBER.exec(lines[start]!)!
  const ordered = !BULLET.test(lines[start]!)
  const baseIndent = first[1]!.length
  const items: Item[] = []
  let i = start
  let loose = false
  let blanks = 0

  while (i < lines.length) {
    const line = lines[i]!
    if (!line.trim()) {
      blanks++
      i++
      continue
    }
    const bullet = BULLET.exec(line)
    const numbered = NUMBER.exec(line)
    const match = bullet ?? numbered
    const indent = match ? match[1]!.length : leadingSpaces(line)

    if (match && indent <= baseIndent) {
      // A different marker at the same level starts a different list.
      if (indent === baseIndent && ordered === !!bullet) break
      if (items.length && blanks) loose = true
      items.push({ content: [match[3]!], indent: baseIndent })
      blanks = 0
      i++
      continue
    }

    if (!items.length) break
    // Anything indented past the marker continues the item it follows. So
    // does a lazy continuation -- an unindented line right under one -- which
    // is how models write a wrapped bullet.
    if (indent > baseIndent || (!match && !blanks && !startsBlock(lines, i))) {
      if (blanks) {
        loose = true
        items[items.length - 1]!.content.push('')
      }
      items[items.length - 1]!.content.push(line.slice(Math.min(indent, baseIndent + 2)))
      blanks = 0
      i++
      continue
    }
    break
  }

  // A checklist only when every item has a box: one item without would be
  // a list item inside a checklist, which the editor has no shape for.
  const tasks =
    !ordered && !!options.taskLists && items.every((item) => TASK.test(item.content[0]!))
  const rendered = items.map((item) => {
    let open = '<li>'
    if (tasks) {
      const checked = TASK.exec(item.content[0]!)![1] !== ' '
      item.content[0] = item.content[0]!.replace(TASK, '')
      open = `<li data-type="taskItem" data-checked="${checked}">`
    }
    const inner = blocks(item.content, options)
    // A tight list is `<li>text</li>`; a loose one keeps its paragraphs,
    // which is what puts the air between items that a blank line asked for.
    // Only the item's *first* paragraph is unwrapped, so a bullet with a
    // nested list under it still reads as one line with a list beneath.
    const lead = loose ? null : /^<p>([^]*?)<\/p>/.exec(inner)
    return `${open}${lead ? lead[1]! + inner.slice(lead[0].length) : inner}</li>`
  })

  const tag = ordered ? 'ol' : 'ul'
  const startAt = ordered && first[2] !== '1' ? ` start="${Number(first[2])}"` : ''
  const type = tasks ? ' data-type="taskList"' : ''
  return [`<${tag}${startAt}${type}>${rendered.join('')}</${tag}>`, i]
}

function leadingSpaces(line: string): number {
  return /^ */.exec(line)![0].length
}

/** A pipe table: a header row, an alignment rule, and the body. */
function tableBlock(lines: string[], start: number): [string, number] {
  // Left is drawn as it would be anyway, but said all the same: the editor
  // keeps a column's alignment, and copies it back out as the `:---` it was.
  const alignments = tableCells(lines[start + 1]!).map((spec) =>
    spec.startsWith(':') && spec.endsWith(':')
      ? ' style="text-align:center"'
      : spec.endsWith(':')
        ? ' style="text-align:right"'
        : spec.startsWith(':')
          ? ' style="text-align:left"'
          : '',
  )
  const head = tableCells(lines[start]!)
    .map((cell, n) => `<th${alignments[n] ?? ''}>${inline(cell)}</th>`)
    .join('')

  const body: string[] = []
  let i = start + 2
  // The body runs to the first line without a pipe -- or with one, but
  // that starts something else: `- note | aside` is a list item.
  while (
    i < lines.length &&
    lines[i]!.trim() &&
    lines[i]!.includes('|') &&
    !startsBlock(lines, i)
  ) {
    const row = tableCells(lines[i]!)
      .map((cell, n) => `<td${alignments[n] ?? ''}>${inline(cell)}</td>`)
      .join('')
    body.push(`<tr>${row}</tr>`)
    i++
  }

  return [`<table><thead><tr>${head}</tr></thead><tbody>${body.join('')}</tbody></table>`, i]
}

// ── Inline level ─────────────────────────────────────────────────────────

/** Schemes a link is allowed to have. Everything else is drawn as text. */
const SAFE_SCHEME = /^(https?:\/\/|mailto:)/i

// A link to a file in the files catalog, which is how the assistant is told
// to name one it has found or saved: `[plan.pdf](files:<id>)`. The id is a
// UUID and nothing else is accepted, so what follows the scheme can never
// be more than hex digits and hyphens. A place in a document may follow it
// -- `files:<id>#p=47` for a page, `files:<id>#b=812` for a block,
// `files:<id>#t=754` for a second in a recording -- and is accepted only as
// plain digits. `documents.ts` reads the link; this file
// only draws what it found.
//
// It is not an address, so it is not drawn as one. An `<a href="files:…">`
// would be a navigation the webview has nowhere to go with; it is a button
// that carries the id and the place, and the panel that drew it opens the
// file when it is pressed (see `ChatThread.svelte`). Anywhere nothing is
// listening, it does nothing, which is the right thing for it to do.

/**
 * Emphasis, code, links and the rest, in the one order that works.
 *
 * Everything that is *markup* -- a code span's contents, a link's tags -- is
 * lifted out into numbered slots before the emphasis patterns run, and put
 * back after. Two bugs are avoided by that, and both had to be met before it
 * was obvious:
 *
 *   - `**` inside a backtick pair is two asterisks and not a bold marker. No
 *     ordering of the emphasis patterns fixes that; the contents have to be
 *     out of their reach.
 *   - `target="_blank"` on one link and the same on the next is a pair of
 *     underscores with words between them, so the italic pattern matched
 *     across two anchors and wrote an `<em>` into the middle of the markup.
 *
 * A link's *label* stays in the text between its two slots, so emphasis
 * inside it still renders. A bare URL goes into one slot whole, because
 * there is no Markdown inside a URL and plenty of underscores.
 */
function inline(text: string): string {
  const slots: string[] = []
  /** Park a fragment of finished HTML where no later pattern can see it. */
  const park = (html: string) => {
    slots.push(html)
    return `\u0000${slots.length - 1}\u0000`
  }

  let out = escapeHtml(text).replace(/(`+)([^]*?)\1/g, (_all, _ticks: string, body: string) =>
    park(`<code>${body.trim()}</code>`),
  )

  // `<https://...>`: an address written as its own link, which is how the
  // editor's copy writes one. Escaped by now, so its brackets are entities.
  out = out.replace(/&lt;((?:https?:\/\/|mailto:)(?:(?!&lt;|&gt;)\S)+)&gt;/g, (all, href) => {
    const url = decodeEntities(String(href))
    return SAFE_SCHEME.test(url) ? park(`${anchor(url)}${escapeHtml(url)}</a>`) : all
  })

  out = out.replace(/\[([^\]]*)\]\(([^\s)]+)(?:\s+&quot;[^)]*&quot;)?\)/g, (all, label, href) => {
    const url = decodeEntities(String(href))
    const file = parseFileLink(url)
    if (file) {
      return `${park(fileChip(file))}${String(label) || 'File'}${park('</button>')}`
    }
    if (!SAFE_SCHEME.test(url)) return all
    return `${park(anchor(url))}${String(label)}${park('</a>')}`
  })

  // A bare URL. Anything already inside an anchor is parked and therefore
  // invisible here, which is what stops a link being wrapped twice.
  //
  // The awkward part is that this runs on *escaped* text, where an ampersand
  // is five characters. Excluding `&` from the run -- the obvious way to stop
  // a URL swallowing the `&quot;` that closes a quotation -- silently cut
  // every query string in half: `?a=1&b=2` became a link to `?a=1` with
  // `&b=2` left as prose beside it, pointing at a different page. So the run
  // allows an ampersand and refuses only the four entities that genuinely end
  // a URL in running text, and the address is decoded before it is measured
  // for trailing punctuation -- trimming `;` off an escaped string would
  // otherwise cut `&amp;` down to `&amp`.
  out = out.replace(
    /(^|[\s(])(https?:\/\/(?:(?!&quot;|&#39;|&lt;|&gt;)[^\s<>"')\]])+)/g,
    (_all, before: string, url: string) => {
      const address = decodeEntities(url)
      // Trailing punctuation belongs to the sentence, not to the address.
      const trimmed = address.replace(/[.,;:!?]+$/, '')
      const tail = address.slice(trimmed.length)
      const link = `${anchor(trimmed)}${escapeHtml(trimmed)}</a>`
      return `${before}${park(link)}${escapeHtml(tail)}`
    },
  )

  out = out
    .replace(/(\*\*\*|___)(?=\S)([^]*?\S)\1/g, '<strong><em>$2</em></strong>')
    .replace(/(\*\*|__)(?=\S)([^]*?\S)\1/g, '<strong>$2</strong>')
    .replace(/(?<![\w*])\*(?=\S)([^*\n]*?\S)\*(?![\w*])/g, '<em>$1</em>')
    .replace(/(?<![\w_])_(?=\S)([^_\n]*?\S)_(?![\w_])/g, '<em>$1</em>')
    .replace(/~~(?=\S)([^]*?\S)~~/g, '<del>$1</del>')
    .replace(/==(?=\S)([^]*?\S)==/g, '<mark>$1</mark>')
    // Markdown has no underline, so the editor's copy writes the one tag.
    // It is matched in its escaped form, and the tags put back are these.
    .replace(/&lt;u&gt;([^]*?)&lt;\/u&gt;/g, '<u>$1</u>')

  // Two trailing spaces, or a bare newline inside a paragraph: both are a
  // line the writer meant to break. Markdown says only the first is, and
  // nobody typing into a chat box believes that.
  out = out.replace(/ {2,}\n/g, '<br>').replace(/\n/g, '<br>')

  // The other half of the sentinel; see `prepare` for why the rule is off.
  // eslint-disable-next-line no-control-regex
  return out.replace(/\u0000(\d+)\u0000/g, (_all, n: string) => slots[Number(n)] ?? '')
}

/** The opening tag of a link. External by definition -- see `SAFE_SCHEME`. */
function anchor(url: string): string {
  return `<a href="${escapeHtml(url)}" target="_blank" rel="noreferrer noopener">`
}

/** The opening tag of a link to a file; see `fileLink` in `documents.ts`. The
 *  id has been checked against a pattern that allows no character HTML treats
 *  specially, and comes back written the way the catalog writes ids --
 *  lower-case, with hyphens -- so that it finds the file whichever way the
 *  model wrote it. A page or a block is a run of digits, nothing else. */
function fileChip({ file, page, block, seconds }: FileLink): string {
  const at =
    (page !== undefined ? ` data-page="${page}"` : '') +
    (block !== undefined ? ` data-block="${block}"` : '') +
    (seconds !== undefined ? ` data-seconds="${seconds}"` : '')
  return `<button type="button" class="file-chip" data-file="${file}"${at}>`
}

/** Undo the escaping for a URL, which is compared against a scheme list. */
function decodeEntities(text: string): string {
  return text
    .replace(/&lt;/g, '<')
    .replace(/&gt;/g, '>')
    .replace(/&quot;/g, '"')
    .replace(/&#39;/g, "'")
    .replace(/&amp;/g, '&')
}
