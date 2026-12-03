// A question asked in the browser about a page ends with a fenced block
// naming the page (`PageContext::for_thread` in the service):
//
//   <question>
//
//   [[ BEGIN TEXT WRITTEN BY SOMEBODY ELSE (the web page this was asked about): ...
//   <title>
//   <url>
//   END TEXT WRITTEN BY SOMEBODY ELSE ]]
//
// The thread view draws that block as a small line, not as the raw fence.
// Anything that does not have exactly this shape is left as it was.

const BEGIN = '[[ BEGIN TEXT WRITTEN BY SOMEBODY ELSE (the web page this was asked about):'
const END = 'END TEXT WRITTEN BY SOMEBODY ELSE ]]'

export interface PageAsk {
  /** The person's own words, without the block. */
  text: string
  title: string
  url: string
}

/** The question and the page it was about, or `null` when `content` does not
 *  end with a well-formed block. */
export function splitPageAsk(content: string): PageAsk | null {
  const lines = content.split('\n')
  let end = lines.length - 1
  while (end >= 0 && lines[end]!.trim() === '') end -= 1
  if (end < 3 || lines[end]!.trim() !== END) return null
  // The last begin line ahead of the end: the page's own words cannot start
  // a block that ends this one, because the block is only three lines long.
  const begin = end - 3
  if (!lines[begin]!.startsWith(BEGIN)) return null
  const title = lines[begin + 1]!.trim()
  const url = lines[begin + 2]!.trim()
  if (url === '' || /\s/.test(url)) return null
  return { text: lines.slice(0, begin).join('\n').trimEnd(), title, url }
}

/** What the muted line says: the title, or the address when it has none. */
export function pageAskLabel(ask: PageAsk): string {
  return `Asked about ${ask.title || ask.url}`
}

/** Only a web address is made a link. */
export function isWebUrl(url: string): boolean {
  return /^https?:\/\/\S+$/i.test(url)
}
