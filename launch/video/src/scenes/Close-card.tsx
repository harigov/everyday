// The end card's parts: the three pillars (a line icon that draws itself, a
// short bold title, a small sublabel) and the platform row (icons with small
// labels; the phone apps marked "soon", as they are not released yet).
import React from 'react'
import { interpolate, useCurrentFrame } from 'remotion'
import { siAndroid, siApple, siLinux } from 'simple-icons'
import { clamp, glide, prog, rise } from '../lib/ease'
import { color, font } from '../theme'

// ------------------------------------------------------------------ pillars

/** Line icons on a 24x24 grid; every element is drawn with pathLength 1. */
const PILLAR_ICONS: Record<'lock' | 'code' | 'chip', React.ReactNode[]> = {
  lock: [
    <path key="s" d="M8 11V8a4 4 0 0 1 8 0v3" />,
    <rect key="b" x={5} y={11} width={14} height={10} rx={2.6} />,
    <path key="k" d="M12 14.8v2.6" />,
  ],
  code: [<path key="l" d="M8.5 7.5 4 12l4.5 4.5" />, <path key="r" d="M15.5 7.5 20 12l-4.5 4.5" />, <path key="s" d="M13.6 5.2 10.4 18.8" />],
  chip: [
    <rect key="o" x={6.5} y={6.5} width={11} height={11} rx={2.2} />,
    <rect key="i" x={9.75} y={9.75} width={4.5} height={4.5} rx={0.9} />,
    <path key="p" d="M10 3.5v3M14 3.5v3M10 17.5v3M14 17.5v3M3.5 10h3M3.5 14h3M17.5 10h3M17.5 14h3" />,
  ],
}

export type PillarSpec = { icon: keyof typeof PILLAR_ICONS; title: string; sub: string }
export const PILLARS: PillarSpec[] = [
  { icon: 'lock', title: 'Private and encrypted', sub: 'Your vault, sealed with your key' },
  { icon: 'code', title: 'Free and open source', sub: 'MIT licence' },
  { icon: 'chip', title: 'Fully local', sub: 'Run every model on your own machine' },
]

const PillarIcon: React.FC<{ kind: PillarSpec['icon']; size: number; draw: number }> = ({ kind, size, draw }) => (
  <svg
    width={size}
    height={size}
    viewBox="0 0 24 24"
    fill="none"
    stroke={color.gold}
    strokeWidth={1.5}
    strokeLinecap="round"
    strokeLinejoin="round"
    style={{ overflow: 'visible', filter: `drop-shadow(0 0 ${size * 0.18}px rgba(255,154,61,${0.35 * draw}))` }}
  >
    {PILLAR_ICONS[kind].map((el) =>
      React.cloneElement(el as React.ReactElement<React.SVGProps<SVGElement>>, { pathLength: 1, strokeDasharray: 1, strokeDashoffset: 1 - draw }),
    )}
  </svg>
)

/**
 * One pillar, starting at `at`: the icon draws itself while the title rises,
 * then the sublabel comes up under it. `row`: icon beside the words (tall
 * cut) instead of above them.
 */
export const Pillar: React.FC<{
  p: PillarSpec
  at: number
  pace: number
  icon: number
  title: number
  sub: number
  row?: boolean
  width?: number
}> = ({ p, at, pace, icon, title, sub, row = false, width }) => {
  const f = useCurrentFrame()
  const draw = prog(f, at, 26 * pace, glide)
  const iconIn = prog(f, at, 16 * pace, rise)
  const tIn = prog(f, at + 4 * pace, 22 * pace, rise)
  const sIn = prog(f, at + 10 * pace, 20 * pace, rise)
  const words = (
    <div style={{ display: 'flex', flexDirection: 'column', alignItems: row ? 'flex-start' : 'center', gap: row ? sub * 0.32 : sub * 0.42 }}>
      <div
        style={{
          fontFamily: font.display,
          fontSize: title,
          fontWeight: 650,
          letterSpacing: '-0.022em',
          lineHeight: 1.1,
          color: color.text,
          whiteSpace: 'nowrap',
          opacity: tIn,
          transform: `translateY(${(1 - tIn) * 14}px)`,
          filter: tIn < 1 ? `blur(${(1 - tIn) * 7}px)` : undefined,
        }}
      >
        {p.title}
      </div>
      <div
        style={{
          fontFamily: font.sans,
          fontSize: sub,
          fontWeight: 480,
          letterSpacing: '-0.004em',
          lineHeight: 1.25,
          color: color.textDim,
          whiteSpace: 'nowrap',
          opacity: sIn,
          transform: `translateY(${(1 - sIn) * 10}px)`,
        }}
      >
        {p.sub}
      </div>
    </div>
  )
  return (
    <div
      style={{
        width,
        display: 'flex',
        flexDirection: row ? 'row' : 'column',
        alignItems: 'center',
        gap: row ? icon * 0.62 : icon * 0.42,
      }}
    >
      <div style={{ opacity: iconIn, transform: `scale(${0.9 + 0.1 * iconIn})`, flex: 'none', height: icon }}>
        <PillarIcon kind={p.icon} size={icon} draw={draw} />
      </div>
      {words}
    </div>
  )
}

/** A hairline that grows from its centre (between pillars). */
export const Hairline: React.FC<{ at: number; dur: number; vertical: boolean; length: number }> = ({ at, dur, vertical, length }) => {
  const f = useCurrentFrame()
  const t = prog(f, at, dur, glide)
  const fade = vertical ? 'to bottom' : 'to right'
  return (
    <div
      style={{
        width: vertical ? 1.5 : length * t,
        height: vertical ? length * t : 1.5,
        background: `linear-gradient(${fade}, transparent, rgba(245,243,238,0.16) 30%, rgba(245,243,238,0.16) 70%, transparent)`,
        opacity: t,
      }}
    />
  )
}

// ---------------------------------------------------------------- platforms

// The Windows four panes (not in simple-icons), on the same 24x24 grid.
const WINDOWS_PATH = 'M2.5 2.5h8.9v8.9H2.5zM12.6 2.5h8.9v8.9h-8.9zM2.5 12.6h8.9v8.9H2.5zM12.6 12.6h8.9v8.9h-8.9z'

export const PLATFORMS: Array<{ label: string; path: string; soon?: boolean }> = [
  { label: 'macOS', path: siApple.path },
  { label: 'Windows', path: WINDOWS_PATH },
  { label: 'Linux', path: siLinux.path },
  { label: 'iOS', path: siApple.path, soon: true },
  { label: 'Android', path: siAndroid.path, soon: true },
]

/** A small "soon" tag: hairline gold outline, quiet gold text. */
const Soon: React.FC<{ size: number }> = ({ size }) => (
  <span
    style={{
      display: 'inline-block',
      fontFamily: font.sans,
      fontSize: size,
      fontWeight: 600,
      letterSpacing: '0.08em',
      textTransform: 'uppercase',
      lineHeight: 1,
      color: 'rgba(255,179,71,0.82)',
      padding: `${size * 0.32}px ${size * 0.55}px ${size * 0.28}px`,
      borderRadius: size,
      border: '1px solid rgba(255,179,71,0.38)',
    }}
  >
    soon
  </span>
)

/**
 * The platforms in a row: each icon in warm white with its label under it,
 * the phones tagged "soon"; a short divider between the computers and the
 * phones. Item j starts at at + j * stagger.
 */
export const Platforms: React.FC<{ at: number; pace: number; icon: number; label: number; gap: number; tag: number }> = ({ at, pace, icon, label, gap, tag }) => {
  const f = useCurrentFrame()
  const stagger = 4 * pace
  const divT = prog(f, at + 3 * stagger, 20 * pace, glide)
  const items = PLATFORMS.map((p, j) => {
    const t = prog(f, at + j * stagger, 20 * pace, rise)
    return (
      <div
        key={p.label}
        style={{
          width: icon * 2.3,
          display: 'flex',
          flexDirection: 'column',
          alignItems: 'center',
          gap: label * 0.6,
          opacity: t,
          transform: `translateY(${(1 - t) * 12}px)`,
          filter: t < 1 ? `blur(${(1 - t) * 5}px)` : undefined,
        }}
      >
        <svg width={icon} height={icon} viewBox="0 0 24 24" style={{ display: 'block' }}>
          <path d={p.path} fill={color.text} fillOpacity={0.85} />
        </svg>
        <div style={{ position: 'relative', fontFamily: font.sans, fontSize: label, fontWeight: 520, letterSpacing: '-0.002em', lineHeight: 1, color: color.textDim, whiteSpace: 'nowrap' }}>
          {p.label}
          {p.soon && (
            <div style={{ position: 'absolute', left: '50%', top: `calc(100% + ${label * 0.55}px)`, transform: 'translateX(-50%)' }}>
              <Soon size={tag} />
            </div>
          )}
        </div>
      </div>
    )
  })
  return (
    <div style={{ display: 'flex', alignItems: 'flex-start', justifyContent: 'center', gap }}>
      {items.slice(0, 3)}
      <div style={{ alignSelf: 'flex-start', height: icon, display: 'flex', alignItems: 'center' }}>
        <div style={{ width: 1, height: icon * 1.1 * divT, background: 'rgba(245,243,238,0.18)', opacity: divT }} />
      </div>
      {items.slice(3)}
    </div>
  )
}

/** Fade + rise for a simple block, from `at` over `dur`. */
export function arrive(f: number, at: number, dur: number, dy = 14): React.CSSProperties {
  const t = interpolate(f, [at, at + Math.max(1, dur)], [0, 1], { ...clamp, easing: rise })
  return { opacity: t, transform: `translateY(${(1 - t) * dy}px)`, filter: t < 1 ? `blur(${(1 - t) * 6}px)` : undefined }
}
