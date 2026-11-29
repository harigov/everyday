// A person's month in the server's models, and the sentence they are told when
// their share is used up.
//
// Mirrors `jatayu_core::usage` where it crosses the wire: `UsageSummary` is
// what `usage_this_month` answers, and `QuotaReached`'s text is what a refused
// request comes back as. Only counts, never what was asked. On a personal
// installation the summary says `shared: false` and the interface draws
// nothing.

import { plural } from './format'
import { locale } from './time'

/** A use as a share of a cap, 0 to 1, for a bar. A missing or zero cap draws none. */
export function usageShare(used: number, cap: number | null | undefined): number {
  if (!cap || cap <= 0) return 0
  return Math.min(1, Math.max(0, used / cap))
}

/** A token count short enough for a table cell: 1.2k, 3.4M. */
export function tokenLabel(n: number): string {
  if (n < 1000) return String(n)
  if (n < 1_000_000) return `${(n / 1000).toFixed(n < 10_000 ? 1 : 0)}k`
  return `${(n / 1_000_000).toFixed(n < 10_000_000 ? 1 : 0)}M`
}

/** Which model a count is for, as the limits tell them apart. */
export const USAGE_KINDS = [
  'large',
  'medium',
  'small',
  'decision',
  'speech',
  'voice',
  'image',
] as const
export type UsageKind = (typeof USAGE_KINDS)[number]

/** What a limit counts: the unit it is written in. */
export const USAGE_METRICS = ['units', 'heavy', 'requests', 'seconds', 'chars', 'images'] as const
export type UsageMetric = (typeof USAGE_METRICS)[number]

/** What one stretch of use adds up to. Every field may be missing. */
export interface UsageCounts {
  requests?: number
  inputTokens?: number
  cachedTokens?: number
  outputTokens?: number
  heavyUnits?: number
  audioMs?: number
  chars?: number
  images?: number
}

/** One kind's use against its limit, in the limit's own unit. */
export interface KindUsage {
  kind: UsageKind
  counts: UsageCounts
  used: number
  /** `null` or absent: no limit. */
  cap?: number | null
  metric: UsageMetric
}

/** What `usage_this_month` answers. */
export interface UsageSummary {
  /** The server's models are in play. False on a personal installation. */
  shared: boolean
  /** `2026-11`, UTC. */
  month: string
  /** RFC 3339: when the counts start again. */
  resetsAt: string
  kinds: KindUsage[]
  /** Work at the highest reasoning effort, over every language tier. */
  heavyUsed?: number
  heavyCap?: number | null
}

const KIND_LABELS: Record<UsageKind, string> = {
  large: 'Large model',
  medium: 'Medium model',
  small: 'Small model',
  decision: 'Mail sorting model',
  speech: 'Speech recognition',
  voice: 'Voice',
  image: 'Pictures',
}

/** What a kind is called on the card. */
export function kindLabel(kind: UsageKind): string {
  return KIND_LABELS[kind] ?? kind
}

/** An amount in the unit its limit is written in: "1.2M tokens", "40 minutes". */
export function amountLabel(metric: UsageMetric, n: number): string {
  switch (metric) {
    case 'units':
    case 'heavy':
      return `${tokenLabel(n)} tokens`
    case 'requests':
      return plural(n, 'request')
    case 'seconds':
      return plural(Math.round(n / 60), 'minute')
    case 'chars':
      return `${tokenLabel(n)} characters`
    case 'images':
      return plural(n, 'picture')
    default:
      return String(n)
  }
}

/** How full a bar is: quiet until four fifths, amber then, full at the limit. */
export function usageTone(used: number, cap: number | null | undefined): 'ok' | 'warn' | 'full' {
  const share = usageShare(used, cap)
  if (!cap) return 'ok'
  if (share >= 1) return 'full'
  return share >= 0.8 ? 'warn' : 'ok'
}

/** One row of the card. */
export interface UsageRow {
  key: string
  label: string
  used: string
  cap: string | null
  share: number
  tone: 'ok' | 'warn' | 'full'
}

/**
 * The rows worth drawing: every kind with a limit or any use, and the deep
 * thinking line when it has either. A kind nobody used and nothing limits is
 * left out, so the card says what matters.
 */
export function usageRows(summary: UsageSummary): UsageRow[] {
  const rows: UsageRow[] = summary.kinds
    .filter((k) => k.used > 0 || k.cap != null)
    .map((k) => ({
      key: k.kind,
      label: kindLabel(k.kind),
      used: amountLabel(k.metric, k.used),
      cap: k.cap != null ? amountLabel(k.metric, k.cap) : null,
      share: usageShare(k.used, k.cap),
      tone: usageTone(k.used, k.cap),
    }))
  const heavyUsed = summary.heavyUsed ?? 0
  if (heavyUsed > 0 || summary.heavyCap != null) {
    rows.push({
      key: 'heavy',
      label: 'Deep thinking',
      used: amountLabel('heavy', heavyUsed),
      cap: summary.heavyCap != null ? amountLabel('heavy', summary.heavyCap) : null,
      share: usageShare(heavyUsed, summary.heavyCap),
      tone: usageTone(heavyUsed, summary.heavyCap),
    })
  }
  return rows
}

/** "It starts again on 1 December.", or nothing if the date is unreadable. */
export function resetSentence(resetsAt: string): string {
  const at = new Date(resetsAt)
  if (Number.isNaN(at.getTime())) return ''
  const when = at.toLocaleDateString(locale(), { day: 'numeric', month: 'long', timeZone: 'UTC' })
  return `Starts again on ${when}.`
}

/** The mark a refusal's text carries, as `jatayu_core::usage::QUOTA_MARK`. */
export const QUOTA_MARK = 'quota_reached:'

/** Whether a failure's text is the server saying a share is used up. */
export function isQuotaText(text: string): boolean {
  return text.includes(QUOTA_MARK)
}

/**
 * The sentence in a refusal's text -- the mark and anything a wrapper put in
 * front of it taken off -- or `null` for a message that is not one.
 */
export function quotaSentence(text: string): string | null {
  const at = text.indexOf(QUOTA_MARK)
  if (at < 0) return null
  const rest = text.slice(at + QUOTA_MARK.length).trim()
  const line = (rest.split('\n')[0] ?? '').trim()
  return line === '' ? null : line
}
