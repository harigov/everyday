import { continueRender, delayRender, staticFile } from 'remotion'

// Self-hosted fonts (OFL, copied from ui/'s bundled packages). Loaded once,
// rendering waits for them so no frame is set in a fallback face.
const faces: Array<[string, string, string]> = [
  ['Inter Film', 'fonts/inter-latin-opsz-normal.woff2', '100 900'],
  ['Source Sans Film', 'fonts/source-sans-3-latin-wght-normal.woff2', '200 900'],
]

let started = false
export function loadFonts() {
  if (started || typeof document === 'undefined') return
  started = true
  const handle = delayRender('fonts')
  Promise.all(
    faces.map(async ([family, file, weight]) => {
      const face = new FontFace(family, `url(${staticFile(file)}) format('woff2')`, {
        weight,
        style: 'normal',
      })
      await face.load()
      ;(document.fonts as unknown as { add: (f: FontFace) => void }).add(face)
    }),
  )
    .then(() => continueRender(handle))
    .catch((e) => {
      console.error('font load failed', e)
      continueRender(handle)
    })
}
