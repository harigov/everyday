// Brand + film design tokens. Midnight and gold, from the Jatayu mark
// (crates/jatayu-app/icons) and the Dusk theme the screens are captured in.

export const W = 1920
export const H = 1080
export const FPS = 30

export const color = {
  ink: '#05061a', // deepest backdrop
  midnight: '#161a4d',
  midnightHi: '#2a2f7a',
  midnightLo: '#080a26',
  gold: '#ffb347',
  goldHi: '#fff4cb',
  goldLo: '#ff7424',
  glow: '#ff9a3d',
  text: '#f5f3ee', // warm white for type
  textDim: 'rgba(245, 243, 238, 0.62)',
  textFaint: 'rgba(245, 243, 238, 0.38)',
}

export const font = {
  // Inter for UI-ish captions, Source Sans 3 for the wordmark (matches the
  // app's lock screen: 650, -0.015em).
  sans: '"Inter Film", "Inter", system-ui, sans-serif',
  display: '"Inter Film", "Inter", system-ui, sans-serif',
  word: '"Source Sans Film", "Source Sans 3", system-ui, sans-serif',
}

// Type scale for 1920x1080. Apple-ish: big, tight, few weights.
export const type = {
  hero: { fontSize: 104, fontWeight: 640, letterSpacing: '-0.035em', lineHeight: 1.02 },
  title: { fontSize: 76, fontWeight: 620, letterSpacing: '-0.03em', lineHeight: 1.06 },
  line: { fontSize: 58, fontWeight: 590, letterSpacing: '-0.025em', lineHeight: 1.12 },
  body: { fontSize: 38, fontWeight: 500, letterSpacing: '-0.012em', lineHeight: 1.3 },
  eyebrow: { fontSize: 24, fontWeight: 650, letterSpacing: '0.22em', lineHeight: 1, textTransform: 'uppercase' as const },
  sub: { fontSize: 40, fontWeight: 560, letterSpacing: '-0.01em', lineHeight: 1.25 },
}

// The app window as it sits in the 16:9 frame (captures are 1440x900 CSS at
// 2x = 2880x1800, 16:10).
export const win = {
  w: 1560,
  h: 975,
  radius: 22,
}
