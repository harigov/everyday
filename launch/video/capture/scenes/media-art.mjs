// Lantern's show artwork (the fictional podcast in the Monday beat): a lantern
// glyph in warm amber on deep indigo, drawn as SVG and rendered to a PNG by
// headless Chrome. Written to public/shots/monday/lantern-artwork.{svg,png};
// the Monday capture uploads the PNG as the show's icon (a mock blob), so the
// player, the Feed and Up Next all draw it.

export const LANTERN_SVG = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1000 1000" width="1000" height="1000">
  <defs>
    <radialGradient id="bg" cx="50%" cy="40%" r="75%">
      <stop offset="0" stop-color="#2b2f7e"/>
      <stop offset="0.55" stop-color="#161a52"/>
      <stop offset="1" stop-color="#080a26"/>
    </radialGradient>
    <radialGradient id="glow" cx="50%" cy="50%" r="50%">
      <stop offset="0" stop-color="#ffb04a" stop-opacity="0.5"/>
      <stop offset="0.35" stop-color="#ff9a3d" stop-opacity="0.16"/>
      <stop offset="1" stop-color="#ff8a2e" stop-opacity="0"/>
    </radialGradient>
    <linearGradient id="metal" x1="0" y1="0" x2="0" y2="1">
      <stop offset="0" stop-color="#ffd27a"/>
      <stop offset="1" stop-color="#f08a2c"/>
    </linearGradient>
    <linearGradient id="glass" x1="0" y1="0" x2="0" y2="1">
      <stop offset="0" stop-color="#ffcf7a" stop-opacity="0.16"/>
      <stop offset="1" stop-color="#ff9a3d" stop-opacity="0.30"/>
    </linearGradient>
    <radialGradient id="flame" cx="50%" cy="72%" r="65%">
      <stop offset="0" stop-color="#fffbe8"/>
      <stop offset="0.35" stop-color="#ffe3a0"/>
      <stop offset="0.75" stop-color="#ffab45"/>
      <stop offset="1" stop-color="#ff7424"/>
    </radialGradient>
  </defs>
  <rect width="1000" height="1000" fill="url(#bg)"/>
  <circle cx="500" cy="470" r="330" fill="url(#glow)"/>
  <!-- handle -->
  <path d="M452 238 C452 178 548 178 548 238" fill="none" stroke="url(#metal)" stroke-width="16" stroke-linecap="round"/>
  <!-- cap -->
  <path d="M468 236 H532 L556 262 H444 Z" fill="url(#metal)"/>
  <path d="M424 268 H576 Q584 268 588 276 L612 318 H388 L412 276 Q416 268 424 268 Z" fill="url(#metal)"/>
  <!-- glass -->
  <rect x="404" y="326" width="192" height="262" rx="10" fill="url(#glass)"/>
  <!-- frame -->
  <rect x="404" y="326" width="192" height="262" rx="10" fill="none" stroke="url(#metal)" stroke-width="12"/>
  <line x1="404" y1="352" x2="596" y2="352" stroke="url(#metal)" stroke-width="8"/>
  <line x1="404" y1="562" x2="596" y2="562" stroke="url(#metal)" stroke-width="8"/>
  <!-- flame -->
  <path d="M500 392 C530 436 548 466 548 498 C548 530 526 548 500 548 C474 548 452 530 452 498 C452 466 470 436 500 392 Z" fill="url(#flame)"/>
  <path d="M500 452 C512 472 520 486 520 502 C520 518 511 528 500 528 C489 528 480 518 480 502 C480 486 488 472 500 452 Z" fill="#fffdf4" opacity="0.85"/>
  <!-- base -->
  <path d="M388 596 H612 L592 640 Q588 648 578 648 H422 Q412 648 408 640 Z" fill="url(#metal)"/>
  <text x="511" y="810" text-anchor="middle" font-family="C059, 'Nimbus Roman', serif" font-weight="700" font-size="104" letter-spacing="22" fill="#ffc06a">LANTERN</text>
  <text x="504.5" y="878" text-anchor="middle" font-family="Inter, 'DejaVu Sans', sans-serif" font-weight="500" font-size="29" letter-spacing="9" fill="#f3d9b0" fill-opacity="0.72">OLD IDEAS FOR MODERN LIVES</text>
</svg>`

/** Render the artwork with an open browser; returns the PNG bytes. */
export async function renderArtwork(browser, size = 1200) {
  const context = await browser.newContext({ viewport: { width: size, height: size }, deviceScaleFactor: 1 })
  const page = await context.newPage()
  const svg = LANTERN_SVG.replace('width="1000" height="1000"', `width="${size}" height="${size}"`)
  await page.setContent(`<html><body style="margin:0;background:#000">${svg}</body></html>`)
  await page.evaluate(() => document.fonts.ready)
  const png = await page.screenshot({ clip: { x: 0, y: 0, width: size, height: size } })
  await context.close()
  return png
}
