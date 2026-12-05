// Pictures the roll call needs and the mock does not have: Sam's pencil
// sketches and colour work for the picture book (Files), the show artwork
// for Lantern (the same drawing the media group made, so the podcast looks
// the same on Monday wherever it is seen), and an issue of the fictional
// newsletter The Margin with a drawing in it (Feed). All drawn here as SVG.

// ── A hand-drawn line ────────────────────────────────────────────────────

function rng(seed) {
  let s = seed >>> 0
  return () => {
    s = (s + 0x6d2b79f5) | 0
    let t = Math.imul(s ^ (s >>> 15), 1 | s)
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296
  }
}

const f1 = (n) => Math.round(n * 10) / 10

/** A pencil: strokes that wobble a little and are drawn twice, slightly apart. */
function pencil(seed, ink = '#34302a') {
  const r = rng(seed)
  const j = (a) => (r() - 0.5) * 2 * a
  const out = []
  const P = {
    /** A stroke through points, passes times, wobble px. */
    stroke(pts, { w = 1.6, o = 0.8, passes = 2, wob = 1.6, color = ink } = {}) {
      for (let p = 0; p < passes; p++) {
        const q = pts.map(([x, y]) => [x + j(wob), y + j(wob)])
        let d = `M${f1(q[0][0])} ${f1(q[0][1])}`
        for (let i = 1; i < q.length; i++) {
          const [x0, y0] = q[i - 1]
          const [x1, y1] = q[i]
          const mx = (x0 + x1) / 2 + j(wob * 0.8)
          const my = (y0 + y1) / 2 + j(wob * 0.8)
          d += ` Q${f1(mx)} ${f1(my)} ${f1(x1)} ${f1(y1)}`
        }
        out.push(`<path d="${d}" fill="none" stroke="${color}" stroke-width="${f1(w * (p ? 0.7 : 1))}" stroke-opacity="${f1(o * (p ? 0.55 : 1) * 100) / 100}" stroke-linecap="round" stroke-linejoin="round"/>`)
      }
      return P
    },
    line(x0, y0, x1, y1, opts = {}) {
      const n = Math.max(2, Math.round(Math.hypot(x1 - x0, y1 - y0) / 60))
      const pts = Array.from({ length: n + 1 }, (_, i) => [x0 + ((x1 - x0) * i) / n, y0 + ((y1 - y0) * i) / n])
      return P.stroke(pts, opts)
    },
    poly(pts, opts = {}) {
      return P.stroke([...pts, pts[0]], opts)
    },
    circle(cx, cy, rad, opts = {}) {
      const n = 18
      const pts = Array.from({ length: n + 1 }, (_, i) => {
        const a = (i / n) * Math.PI * 2 + 0.3
        return [cx + Math.cos(a) * rad, cy + Math.sin(a) * rad]
      })
      return P.stroke(pts, opts)
    },
    arc(cx, cy, rx, ry, a0, a1, opts = {}) {
      const n = 14
      const pts = Array.from({ length: n + 1 }, (_, i) => {
        const a = a0 + ((a1 - a0) * i) / n
        return [cx + Math.cos(a) * rx, cy + Math.sin(a) * ry]
      })
      return P.stroke(pts, opts)
    },
    /** Diagonal hatching inside a box. */
    hatch(x, y, w, h, gap = 9, opts = {}) {
      for (let k = -h; k < w; k += gap) {
        const x0 = Math.max(x, x + k)
        const y0 = x + k < x ? y - k : y
        const x1 = Math.min(x + w, x + k + h)
        const y1 = y + (x1 - (x + k))
        P.line(x0, y0 + j(2), x1, y1 + j(2), { w: 1, o: 0.35, passes: 1, wob: 0.8, ...opts })
      }
      return P
    },
    waves(x0, x1, y, amp, len, opts = {}) {
      const pts = []
      for (let x = x0; x <= x1; x += len / 4) pts.push([x, y + Math.sin(((x - x0) / len) * Math.PI * 2) * amp])
      return P.stroke(pts, { w: 1.2, o: 0.55, passes: 1, ...opts })
    },
    /** A cloud-like outline: bumps around an ellipse from a0 to a1. */
    scallop(cx, cy, rx, ry, n, bump = 0.18, { a0 = 0, a1 = Math.PI * 2, w = 1.5, o = 0.75, color = ink } = {}) {
      const pt = (a, k = 1) => [cx + Math.cos(a) * rx * k, cy + Math.sin(a) * ry * k]
      let [x, y] = pt(a0)
      let d = `M${f1(x)} ${f1(y)}`
      for (let i = 1; i <= n; i++) {
        const a = a0 + ((a1 - a0) * i) / n
        const am = a - (a1 - a0) / n / 2
        const [qx, qy] = pt(am, 1 + bump * (0.7 + r() * 0.6))
        ;[x, y] = pt(a, 1 + j(0.03))
        d += ` Q${f1(qx)} ${f1(qy)} ${f1(x)} ${f1(y)}`
      }
      out.push(`<path d="${d}" fill="none" stroke="${color}" stroke-width="${w}" stroke-opacity="${o}" stroke-linecap="round" stroke-linejoin="round"/>`)
      return P
    },
    raw(s) {
      out.push(s)
      return P
    },
    svg: () => out.join(''),
  }
  return P
}

const PAPER = (w, h, tone = '#f3ede1') => `
<defs>
  <filter id="grain" x="0" y="0" width="100%" height="100%">
    <feTurbulence type="fractalNoise" baseFrequency="0.9" numOctaves="2" seed="7" result="n"/>
    <feColorMatrix type="matrix" values="0 0 0 0 0.45  0 0 0 0 0.40  0 0 0 0 0.33  0 0 0 0.10 0"/>
  </filter>
  <radialGradient id="vig" cx="50%" cy="45%" r="75%">
    <stop offset="0.6" stop-color="#000" stop-opacity="0"/>
    <stop offset="1" stop-color="#5a4a30" stop-opacity="0.10"/>
  </radialGradient>
</defs>
<rect width="${w}" height="${h}" fill="${tone}"/>
<rect width="${w}" height="${h}" filter="url(#grain)"/>
<rect width="${w}" height="${h}" fill="url(#vig)"/>`

const svgOpen = (w, h) => `<svg xmlns="http://www.w3.org/2000/svg" width="${w}" height="${h}" viewBox="0 0 ${w} ${h}">`

/** A small hand-lettered note in the margin. */
const note = (x, y, text, size = 22, rot = -2) =>
  `<text x="${x}" y="${y}" transform="rotate(${rot} ${x} ${y})" font-family="'Comic Neue','Patrick Hand','URW Chancery L','Z003',cursive" font-size="${size}" fill="#5b5346" fill-opacity="0.75">${text}</text>`

// ── The sketches ─────────────────────────────────────────────────────────

function boat(P, x, y, s = 1, sail = true) {
  // Hull, mast, sail.
  P.stroke([[x - 60 * s, y], [x - 46 * s, y + 18 * s], [x + 46 * s, y + 18 * s], [x + 64 * s, y - 2 * s]], { w: 2 })
  P.line(x - 60 * s, y, x + 64 * s, y - 2 * s, { w: 1.4, o: 0.6 })
  P.hatch(x - 44 * s, y + 4 * s, 88 * s, 12 * s, 6, { o: 0.3 })
  P.line(x, y, x, y - 110 * s, { w: 1.8 })
  if (sail) {
    P.stroke([[x + 3 * s, y - 104 * s], [x + 52 * s, y - 14 * s], [x + 3 * s, y - 10 * s]], { w: 1.6 })
    P.stroke([[x - 3 * s, y - 96 * s], [x - 38 * s, y - 16 * s], [x - 3 * s, y - 12 * s]], { w: 1.3, o: 0.6 })
  }
  // Reflection.
  P.waves(x - 50 * s, x + 50 * s, y + 30 * s, 2.5, 26 * s, { o: 0.35 })
}

function lighthouse(P, x, base, h, w = 70) {
  const top = base - h
  const tw = w * 0.62
  P.stroke([[x - w / 2, base], [x - tw / 2, top]], { w: 2 })
  P.stroke([[x + w / 2, base], [x + tw / 2, top]], { w: 2 })
  // Bands.
  for (let k = 1; k < 4; k++) {
    const yy = base - (h * k) / 4
    const half = w / 2 - ((w - tw) / 2) * (k / 4)
    P.line(x - half, yy, x + half, yy, { w: 1.4, o: 0.7 })
    if (k % 2) P.hatch(x - half + 3, yy, half * 2 - 6, h / 4 - 4, 7, { o: 0.32 })
  }
  // Gallery, lantern, cap.
  P.line(x - tw / 2 - 12, top, x + tw / 2 + 12, top, { w: 2 })
  P.stroke([[x - tw / 2 + 4, top], [x - tw / 2 + 4, top - 34], [x + tw / 2 - 4, top - 34], [x + tw / 2 - 4, top]], { w: 1.6 })
  P.line(x - tw / 2 + 4, top - 17, x + tw / 2 - 4, top - 17, { w: 1, o: 0.5 })
  P.stroke([[x - tw / 2 - 4, top - 34], [x, top - 62], [x + tw / 2 + 4, top - 34]], { w: 1.8 })
  P.line(x, top - 62, x, top - 76, { w: 1.4 })
  // Door and a window.
  P.stroke([[x - 9, base], [x - 9, base - 30], [x + 9, base - 30], [x + 9, base]], { w: 1.4 })
  P.circle(x, base - h * 0.55, 5, { w: 1.2 })
}

function rocks(P, x0, x1, y, seed) {
  const r = rng(seed)
  const pts = []
  for (let x = x0; x <= x1; x += 28) pts.push([x, y - r() * 26])
  P.stroke(pts, { w: 2 })
  for (let i = 0; i < 7; i++) {
    const x = x0 + r() * (x1 - x0)
    P.hatch(x, y - 18, 30, 16, 6, { o: 0.25 })
  }
}

function harbourDawn() {
  const W = 1600
  const H = 1000
  const P = pencil(11)
  const hz = 560
  // Sun on the horizon, rays.
  P.arc(560, hz, 90, 90, Math.PI, Math.PI * 2, { w: 1.8 })
  for (let k = 0; k < 9; k++) {
    const a = Math.PI + (k + 0.5) * (Math.PI / 9)
    P.line(560 + Math.cos(a) * 112, hz + Math.sin(a) * 112, 560 + Math.cos(a) * 170, hz + Math.sin(a) * 170, { w: 1.1, o: 0.45, passes: 1 })
  }
  // Horizon and sea.
  P.line(70, hz, W - 70, hz, { w: 1.6 })
  for (let k = 0; k < 9; k++) P.waves(120 + k * 18, W - 140 - k * 30, hz + 34 + k * 38, 3 + k * 0.6, 60 + k * 10, { o: 0.42 - k * 0.025 })
  // Headland and the lighthouse.
  P.stroke([[1040, hz], [1120, hz - 40], [1230, hz - 70], [1350, hz - 74], [1470, hz - 50], [1540, hz - 20]], { w: 2.2 })
  P.hatch(1130, hz - 52, 380, 46, 8, { o: 0.28 })
  lighthouse(P, 1300, hz - 72, 250, 60)
  // Beam.
  P.line(1330, hz - 380, 1520, hz - 430, { w: 1, o: 0.35, passes: 1 })
  P.line(1330, hz - 362, 1520, hz - 380, { w: 1, o: 0.35, passes: 1 })
  // Harbour wall, front.
  P.stroke([[70, 820], [420, 800], [760, 812]], { w: 2.2 })
  P.stroke([[70, 860], [420, 842], [760, 852]], { w: 1.6, o: 0.6 })
  for (let x = 110; x < 740; x += 70) P.line(x, 805 + (x / 760) * 4, x + 6, 850, { w: 1, o: 0.4, passes: 1 })
  // Boats.
  boat(P, 380, 700, 1.15)
  boat(P, 760, 680, 0.85)
  boat(P, 960, 650, 0.6)
  // Gulls.
  for (const [x, y, s] of [[300, 260, 1], [360, 230, 0.8], [880, 300, 0.7]]) {
    P.stroke([[x - 22 * s, y], [x - 8 * s, y - 10 * s], [x, y]], { w: 1.4, passes: 1 })
    P.stroke([[x, y], [x + 8 * s, y - 10 * s], [x + 22 * s, y]], { w: 1.4, passes: 1 })
  }
  return `${svgOpen(W, H)}${PAPER(W, H)}${P.svg()}${note(1150, 920, 'ch. 4 — harbour at dawn, spread', 30)}${note(1110, 240, 'move lighthouse left?', 24, 3)}</svg>`
}

function lighthouseStudy() {
  const W = 1000
  const H = 1400
  const P = pencil(23)
  lighthouse(P, 520, 1020, 640, 190)
  rocks(P, 160, 900, 1060, 5)
  for (let k = 0; k < 6; k++) P.waves(110 + k * 10, 900 - k * 20, 1110 + k * 40, 4, 70, { o: 0.4 - k * 0.04 })
  // Keeper's cottage.
  P.stroke([[700, 1030], [700, 930], [770, 880], [840, 930], [840, 1030]], { w: 1.8 })
  P.stroke([[750, 1030], [750, 985], [785, 985], [785, 1030]], { w: 1.3 })
  P.hatch(705, 935, 130, 40, 8, { o: 0.25 })
  // Beam lines.
  for (const dy of [-40, 0, 40]) P.line(600, 330 + dy / 3, 940, 250 + dy, { w: 1, o: 0.32, passes: 1 })
  return `${svgOpen(W, H)}${PAPER(W, H)}${P.svg()}${note(90, 1290, 'Cabo lighthouse, from the rocks', 30)}</svg>`
}

function boatsStudy() {
  const W = 1600
  const H = 1000
  const P = pencil(37)
  const spots = [[260, 390, 1.5], [720, 380, 1.3], [1180, 400, 1.55], [330, 820, 1.35], [800, 840, 1.6], [1290, 820, 1.3]]
  spots.forEach(([x, y, s], i) => {
    boat(P, x, y, s, i % 3 !== 2)
    P.raw(note(x - 70, y + 90, `${i + 1}`, 24, 0))
  })
  return `${svgOpen(W, H)}${PAPER(W, H)}${P.svg()}${note(70, 960, 'boats — studies for spread 2', 30, -1)}</svg>`
}

function coverRough() {
  const W = 1000
  const H = 1400
  const P = pencil(53)
  // Title block, lettered.
  P.raw(`<text x="500" y="200" text-anchor="middle" font-family="C059,'Nimbus Roman',serif" font-size="74" letter-spacing="6" fill="#3a352d" fill-opacity="0.78">THE KEEPER'S</text>`)
  P.raw(`<text x="500" y="290" text-anchor="middle" font-family="C059,'Nimbus Roman',serif" font-size="96" letter-spacing="8" fill="#3a352d" fill-opacity="0.85">DAUGHTER</text>`)
  P.raw(`<text x="500" y="350" text-anchor="middle" font-family="C059,'Nimbus Roman',serif" font-size="30" letter-spacing="6" fill="#3a352d" fill-opacity="0.6">LENA HART · SAM WEATHERBY</text>`)
  // Distant lighthouse, sea, a girl on the rocks from behind, scarf blowing.
  lighthouse(P, 760, 760, 220, 56)
  P.line(60, 770, 940, 770, { w: 1.4 })
  for (let k = 0; k < 7; k++) P.waves(80 + k * 12, 920 - k * 16, 800 + k * 34, 3, 60, { o: 0.4 - k * 0.04 })
  rocks(P, 80, 620, 1150, 9)
  P.hatch(90, 1150, 520, 160, 9, { o: 0.22 })
  // The girl, from behind, on the rocks: hair, a coat, boots; her scarf
  // blowing towards the light, the one colour on the page.
  const x = 330
  const y = 1140
  P.raw(`<path d="M${x + 22} ${y - 262} C ${x + 80} ${y - 290}, ${x + 150} ${y - 250}, ${x + 230} ${y - 284} C ${x + 200} ${y - 252}, ${x + 150} ${y - 226}, ${x + 26} ${y - 240} Z" fill="#d79b3e" fill-opacity="0.85"/>`)
  P.stroke([[x + 22, y - 262], [x + 80, y - 284], [x + 150, y - 254], [x + 230, y - 284]], { w: 1.6 })
  P.stroke([[x + 26, y - 240], [x + 90, y - 236], [x + 150, y - 228], [x + 230, y - 284]], { w: 1.4 })
  P.circle(x, y - 300, 36, { w: 1.8 })
  P.stroke([[x - 34, y - 312], [x - 40, y - 280], [x - 30, y - 262]], { w: 1.6 })
  P.stroke([[x + 34, y - 312], [x + 40, y - 282], [x + 30, y - 264]], { w: 1.6 })
  P.hatch(x - 30, y - 330, 60, 40, 6, { o: 0.45 })
  P.stroke([[x - 30, y - 256], [x - 52, y - 236], [x - 64, y - 150], [x - 78, y - 60]], { w: 2 })
  P.stroke([[x + 30, y - 256], [x + 52, y - 236], [x + 64, y - 150], [x + 78, y - 60]], { w: 2 })
  P.stroke([[x - 78, y - 60], [x, y - 52], [x + 78, y - 60]], { w: 1.8 })
  P.line(x, y - 250, x, y - 56, { w: 1, o: 0.4 })
  P.hatch(x - 66, y - 230, 132, 166, 8, { o: 0.22 })
  P.stroke([[x - 30, y - 56], [x - 32, y - 8], [x - 10, y - 4]], { w: 1.8 })
  P.stroke([[x + 26, y - 56], [x + 30, y - 8], [x + 52, y - 6]], { w: 1.8 })
  return `${svgOpen(W, H)}${PAPER(W, H)}${P.svg()}${note(620, 1320, 'cover, rough 2', 30, -3)}${note(560, 1000, 'scarf: ochre!', 26, 4)}</svg>`
}

function chapterThreeFinal() {
  const W = 1600
  const H = 1000
  const P = pencil(71, '#2c2a33')
  const hz = 540
  const wash = `
<defs>
  <filter id="bleed" x="-5%" y="-5%" width="110%" height="110%">
    <feTurbulence type="fractalNoise" baseFrequency="0.012" numOctaves="3" seed="3" result="t"/>
    <feDisplacementMap in="SourceGraphic" in2="t" scale="26"/>
  </filter>
  <linearGradient id="sky" x1="0" y1="0" x2="0" y2="1">
    <stop offset="0" stop-color="#7d93c9"/>
    <stop offset="0.6" stop-color="#e8b9a4"/>
    <stop offset="1" stop-color="#f6d9a6"/>
  </linearGradient>
  <linearGradient id="sea" x1="0" y1="0" x2="0" y2="1">
    <stop offset="0" stop-color="#4f8f95"/>
    <stop offset="1" stop-color="#244d63"/>
  </linearGradient>
</defs>
<g filter="url(#bleed)" opacity="0.88">
  <rect x="40" y="40" width="1520" height="${hz - 30}" fill="url(#sky)"/>
  <rect x="40" y="${hz}" width="1520" height="${H - hz - 40}" fill="url(#sea)"/>
  <circle cx="520" cy="${hz}" r="84" fill="#fbe3a3"/>
  <path d="M1040 ${hz} L1120 ${hz - 40} L1230 ${hz - 70} L1350 ${hz - 74} L1470 ${hz - 50} L1560 ${hz - 16} L1560 ${hz} Z" fill="#5b5148"/>
  <rect x="1270" y="${hz - 322}" width="60" height="250" fill="#f4efe6"/>
  <rect x="1270" y="${hz - 260}" width="60" height="60" fill="#c45a3c"/>
  <rect x="1270" y="${hz - 140}" width="60" height="60" fill="#c45a3c"/>
  <path d="M310 700 L330 724 L450 724 L470 696 Z" fill="#c45a3c"/>
  <path d="M700 676 L716 694 L800 694 L816 672 Z" fill="#d79b3e"/>
  <path d="M330 690 L330 590 L380 680 Z" fill="#f4efe6"/>
  <path d="M760 668 L760 590 L800 662 Z" fill="#f4efe6"/>
  <path d="M40 830 C 300 806, 560 806, 820 822 L 820 960 L 40 960 Z" fill="#b5a58d"/>
</g>`
  boat(P, 390, 700, 1.05)
  boat(P, 758, 676, 0.75)
  P.stroke([[40, 830], [300, 806], [560, 806], [820, 822]], { w: 1.8 })
  for (let x = 90; x < 800; x += 64) P.line(x, 818 - Math.sin((x / 820) * Math.PI) * 14, x + 4, 960, { w: 1, o: 0.35, passes: 1 })
  for (let y = 860; y < 960; y += 34) P.line(40, y, 820, y - 4, { w: 1, o: 0.3, passes: 1 })
  lighthouse(P, 1300, hz - 72, 250, 60)
  P.line(40, hz, 1560, hz, { w: 1.2, o: 0.5 })
  return `${svgOpen(W, H)}${PAPER(W, H, '#f4efe4')}${wash}<g opacity="0.75">${P.svg()}</g></svg>`
}

function palette() {
  const W = 1200
  const H = 1200
  const swatches = [
    ['#d79b3e', 'scarf ochre'],
    ['#4f8f95', 'harbour green'],
    ['#244d63', 'night sea'],
    ['#e8b9a4', 'dawn pink'],
    ['#c45a3c', 'lighthouse red'],
    ['#7d93c9', 'morning blue'],
    ['#5b5148', 'rock'],
    ['#f4efe6', 'lamp white'],
    ['#2c2a33', 'ink'],
  ]
  const defs = `<defs><filter id="bleed" x="-20%" y="-20%" width="140%" height="140%"><feTurbulence type="fractalNoise" baseFrequency="0.03" numOctaves="3" seed="9" result="t"/><feDisplacementMap in="SourceGraphic" in2="t" scale="22"/></filter></defs>`
  const cells = swatches
    .map(([c, label], i) => {
      const x = 230 + (i % 3) * 370
      const y = 260 + Math.floor(i / 3) * 330
      return `<circle cx="${x}" cy="${y}" r="118" fill="${c}" filter="url(#bleed)" opacity="0.92"/>${note(x - 100, y + 170, label, 30, 0)}`
    })
    .join('')
  return `${svgOpen(W, H)}${PAPER(W, H)}${defs}${cells}${note(70, 90, 'The Keeper’s Daughter — palette', 38, -1)}</svg>`
}

/** Sam's project folder: name, svg, size in px. */
export const sketches = [
  { name: 'Ch 4 — harbour.png', svg: harbourDawn(), w: 1600, h: 1000 },
  { name: 'Ch 4 — lighthouse.png', svg: lighthouseStudy(), w: 1000, h: 1400 },
  { name: 'Ch 4 — boats.png', svg: boatsStudy(), w: 1600, h: 1000 },
  { name: 'Ch 3 — final.png', svg: chapterThreeFinal(), w: 1600, h: 1000 },
  { name: 'Cover, rough 2.png', svg: coverRough(), w: 1000, h: 1400 },
  { name: 'Palette.png', svg: palette(), w: 1200, h: 1200 },
]

// ── Lantern ──────────────────────────────────────────────────────────────

/** The media group's drawing when it is there, so Lantern looks the same in every scene. */
async function lanternSvg() {
  try {
    const m = await import('./media-art.mjs')
    if (m.LANTERN_SVG) return m.LANTERN_SVG
  } catch {}
  return `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1000 1000" width="1000" height="1000"><defs><radialGradient id="bg" cx="50%" cy="40%" r="75%"><stop offset="0" stop-color="#2b2f7e"/><stop offset="1" stop-color="#080a26"/></radialGradient></defs><rect width="1000" height="1000" fill="url(#bg)"/><circle cx="500" cy="470" r="300" fill="#ffb04a" opacity=".15"/><rect x="404" y="326" width="192" height="262" rx="10" fill="none" stroke="#ffc06a" stroke-width="12"/><path d="M500 392 C530 436 548 466 548 498 C548 530 526 548 500 548 C474 548 452 530 452 498 C452 466 470 436 500 392 Z" fill="#ffd27a"/><text x="500" y="810" text-anchor="middle" font-family="serif" font-weight="700" font-size="104" letter-spacing="22" fill="#ffc06a">LANTERN</text></svg>`
}

/** Lantern's artwork as a PNG data URL, rendered by `browser` at `size`. */
export async function lanternPng(browser, size = 800) {
  const svg = (await lanternSvg()).replace(/width="1000" height="1000"/, `width="${size}" height="${size}"`)
  const context = await browser.newContext({ viewport: { width: size, height: size }, deviceScaleFactor: 1 })
  const page = await context.newPage()
  await page.setContent(`<html><body style="margin:0;background:#000">${svg}</body></html>`)
  await page.evaluate(() => document.fonts.ready)
  const png = await page.screenshot({ clip: { x: 0, y: 0, width: size, height: size } })
  await context.close()
  return { png, dataUrl: `data:image/png;base64,${png.toString('base64')}` }
}

// ── The Margin: one issue ────────────────────────────────────────────────

function tree() {
  const W = 1200
  const H = 760
  const P = pencil(91)
  const g = 650
  // Trunk: flared at the root, leaning, splitting into two limbs.
  P.stroke([[540, g], [566, g - 40], [578, g - 130], [566, g - 220], [520, g - 300], [430, g - 360]], { w: 2.6 })
  P.stroke([[680, g], [650, g - 44], [640, g - 140], [652, g - 220], [700, g - 300], [800, g - 350]], { w: 2.6 })
  P.stroke([[566, g - 220], [600, g - 250], [620, g - 330], [610, g - 400]], { w: 2 })
  P.stroke([[652, g - 220], [640, g - 260], [646, g - 340], [660, g - 410]], { w: 2 })
  // Cork bark: short broken strokes down the trunk.
  const r = rng(4)
  for (let i = 0; i < 26; i++) {
    const y = g - 20 - r() * 200
    const x = 585 + r() * 50
    P.line(x, y, x + (r() - 0.5) * 8, y - 14 - r() * 12, { w: 1.2, o: 0.5, passes: 1, wob: 0.6 })
  }
  P.hatch(600, g - 200, 40, 190, 6, { o: 0.32 })
  // Crown: one broad outline and a few inner masses, shadowed underneath.
  P.scallop(615, g - 420, 400, 150, 26, 0.12, { w: 1.7 })
  P.scallop(470, g - 440, 170, 80, 9, 0.2, { a0: Math.PI * 0.9, a1: Math.PI * 2.05, w: 1.2, o: 0.5 })
  P.scallop(760, g - 450, 190, 78, 9, 0.2, { a0: Math.PI * 0.95, a1: Math.PI * 2.1, w: 1.2, o: 0.5 })
  P.scallop(620, g - 500, 150, 60, 7, 0.22, { a0: Math.PI, a1: Math.PI * 2, w: 1.1, o: 0.45 })
  for (let k = 0; k < 34; k++) {
    const x = 270 + k * 20
    const y0 = g - 330 + Math.abs(k - 17) * 2.2
    P.line(x, y0, x + 26, y0 - 34, { w: 1, o: 0.3, passes: 1, wob: 0.8 })
  }
  // Ground, the bench, a few tufts.
  P.line(80, g, 1120, g, { w: 1.6 })
  P.line(150, g - 52, 350, g - 52, { w: 2.2 })
  P.line(158, g - 52, 158, g, { w: 1.6 })
  P.line(342, g - 52, 342, g, { w: 1.6 })
  P.line(170, g - 52, 170, g - 96, { w: 1.4 })
  P.line(330, g - 52, 330, g - 96, { w: 1.4 })
  P.line(160, g - 96, 340, g - 96, { w: 1.8 })
  P.line(160, g - 78, 340, g - 78, { w: 1.2, o: 0.6 })
  for (const x of [420, 470, 760, 900, 1010]) P.stroke([[x, g], [x + 4, g - 14], [x + 8, g]], { w: 1, o: 0.5, passes: 1 })
  return `${svgOpen(W, H)}${PAPER(W, H)}${P.svg()}${note(820, 720, 'week 31, a windy one', 28)}</svg>`
}

const svgData = (svg) => `data:image/svg+xml;charset=utf-8,${encodeURIComponent(svg)}`

export const newsletterHtml = `
<p><strong>Once a week, the same cork oak from the same bench. What changes when the subject stays still, and why the drawings got worse before they got better.</strong></p>
<figure><img src="${svgData(tree())}" alt="A pencil drawing of a cork oak beside a bench" width="1200" height="760"><figcaption>Week 31. The wind did most of the drawing.</figcaption></figure>
<p>Last January I made a promise I was sure I would break: every Sunday morning, before anything else, I would walk to the bench at the top of the park and draw the cork oak that leans over it. Same tree, same bench, same soft pencil. Fifty-two drawings.</p>
<p>For the first month they were good, in the way that drawings are good when you already know what you are going to do. I drew the tree I had in my head. By March they were terrible. I had run out of the tree I knew, and I had not yet started looking at the one in front of me.</p>
<h3>What changed</h3>
<p>Somewhere around week twenty I stopped drawing the oak and started drawing the light on it. The bark is never the same grey twice. In August the crown is a single dark mass; in November it comes apart into a hundred small shapes, each with its own edge.</p>
<blockquote>The subject stayed still, so I had to move. Not my feet — my attention.</blockquote>
<p>I am not suggesting you draw a tree for a year. But pick one thing you see every day, and draw it more than once. The second drawing is where the looking starts.</p>
<p>Until next week,<br>Odile</p>
`
