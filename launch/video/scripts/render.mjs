#!/usr/bin/env node
// Render and encode the launch film.
//
//   node scripts/render.mjs [film] [social] [encode] [vtt] [--concurrency=N]
//
// film    → out/jatayu-film-master.mp4 (1920x1080, H.264 CRF 16, AAC 320k)
// social  → out/jatayu-social.mp4      (1080x1920, burned-in subtitles)
// encode  → out/web/: jatayu-film.mp4 (web, faststart), jatayu-film.webm (VP9),
//           poster.jpg, hero-loop.mp4 (silent, ~8 s), jatayu-film.vtt,
//           jatayu-social.vtt -- the files the site's launch-film release wants.
//
// Uses the Remotion CLI (local), ffmpeg from PATH. Run from launch/video/.

import { execFileSync, spawnSync } from 'node:child_process'
import { existsSync, mkdirSync, writeFileSync } from 'node:fs'
import { build } from 'esbuild'

const args = process.argv.slice(2)
const want = (k) => args.includes(k) || !args.some((a) => ['film', 'social', 'encode', 'vtt'].includes(a))
const conc = (args.find((a) => a.startsWith('--concurrency=')) ?? '--concurrency=6').split('=')[1]
mkdirSync('out/web', { recursive: true })

function run(cmd, argv) {
  console.log('$', cmd, argv.join(' '))
  const r = spawnSync(cmd, argv, { stdio: 'inherit' })
  if (r.status !== 0) throw new Error(`${cmd} failed (${r.status})`)
}

// Timeline (TS + JSON import) → plain JS, to compute caption cues here.
async function timeline() {
  const out = 'out/.timeline.mjs'
  await build({ entryPoints: ['src/timeline.ts'], bundle: true, format: 'esm', platform: 'node', outfile: out, logLevel: 'silent' })
  return import(`../${out}?t=${Date.now()}`)
}

function vttTime(s) {
  const h = Math.floor(s / 3600)
  const m = Math.floor((s % 3600) / 60)
  const sec = (s % 60).toFixed(3).padStart(6, '0')
  return `${String(h).padStart(2, '0')}:${String(m).padStart(2, '0')}:${sec}`
}

async function vtt(specs, file) {
  const t = await timeline()
  const { default: manifest } = await import('../public/audio/manifest.json', { with: { type: 'json' } })
  const WHO = { j: 'Jatayu', s: 'Sam', p: 'Podcast' }
  const { readFileSync } = await import('node:fs')
  const cues = t.absoluteVo(t[specs]).map((c) => {
    let text = manifest.vo[c.id].text.replace(/--/g, '—')
    if (c.trim) {
      // A trimmed clip: only the words that start inside the trim (as Cut.tsx burns them in).
      const words = JSON.parse(readFileSync(`public/audio/vo/${c.id}.json`, 'utf8')).words
      const kept = words.filter((w) => w.start * 30 < c.trim - 2).map((w) => w.word)
      if (kept.length) text = kept.join(' ').replace(/[—-]+$/, '') + '—'
    }
    return { start: c.start / 30, end: c.end / 30, text: `<v ${WHO[c.id[0]]}>${text}` }
  })
  const body = ['WEBVTT', '', ...cues.flatMap((c, i) => [String(i + 1), `${vttTime(c.start)} --> ${vttTime(c.end)}`, c.text, ''])].join('\n')
  writeFileSync(file, body)
  console.log('wrote', file, cues.length, 'cues')
}

const remotion = ['npx', 'remotion']

if (want('film')) {
  run(remotion[0], [remotion[1], 'render', 'src/index.ts', 'Film', 'out/jatayu-film-master.mp4',
    '--codec=h264', '--crf=16', '--audio-codec=aac', '--audio-bitrate=320k', `--concurrency=${conc}`,
    '--pixel-format=yuv420p', '--color-space=bt709'])
}
if (want('social')) {
  run(remotion[0], [remotion[1], 'render', 'src/index.ts', 'Social', 'out/jatayu-social.mp4',
    '--codec=h264', '--crf=18', '--audio-codec=aac', '--audio-bitrate=256k', `--concurrency=${conc}`,
    '--pixel-format=yuv420p', '--color-space=bt709'])
}
if (args.includes('vtt')) {
  await vtt('FILM', 'out/web/jatayu-film.vtt')
  await vtt('SOCIAL', 'out/web/jatayu-social.vtt')
}
if (want('encode')) {
  const m = 'out/jatayu-film-master.mp4'
  if (!existsSync(m)) throw new Error('render the film first')
  // Web H.264: CRF 21, slow preset, faststart so it streams from the first byte.
  run('ffmpeg', ['-v', 'error', '-y', '-i', m, '-c:v', 'libx264', '-preset', 'slow', '-crf', '21', '-profile:v', 'high',
    '-pix_fmt', 'yuv420p', '-movflags', '+faststart', '-c:a', 'aac', '-b:a', '192k', 'out/web/jatayu-film.mp4'])
  // VP9 two-pass for browsers that prefer it.
  run('ffmpeg', ['-v', 'error', '-y', '-i', m, '-c:v', 'libvpx-vp9', '-b:v', '0', '-crf', '32', '-row-mt', '1',
    '-deadline', 'good', '-cpu-used', '2', '-c:a', 'libopus', '-b:a', '160k', 'out/web/jatayu-film.webm'])
  // Poster: the turn -- "Everything you do, in one place." over the mosaic of
  // the apps, 40 frames into the scene -- as a high-quality JPEG.
  const tl = await timeline()
  const posterAt = (tl.starts(tl.FILM).turn + 40) / 30
  run('ffmpeg', ['-v', 'error', '-y', '-ss', posterAt.toFixed(3), '-i', m, '-frames:v', '1', '-q:v', '2', 'out/web/poster.jpg'])
  void execFileSync
  // Hero loop: the roll call (silent, 1280 wide, ~9 s), seamless-ish via a short fade at both ends.
  const t = await timeline()
  const st = t.starts(t.FILM)
  const a = st.roll / 30 + 0.3
  const len = 9
  run('ffmpeg', ['-v', 'error', '-y', '-ss', String(a), '-t', String(len), '-i', m, '-an', '-vf',
    `scale=1280:-2:flags=lanczos,fade=t=in:st=0:d=0.4,fade=t=out:st=${len - 0.4}:d=0.4`,
    '-c:v', 'libx264', '-preset', 'slow', '-crf', '26', '-pix_fmt', 'yuv420p', '-movflags', '+faststart', 'out/web/hero-loop.mp4'])
  await vtt('FILM', 'out/web/jatayu-film.vtt')
  await vtt('SOCIAL', 'out/web/jatayu-social.vtt')
  if (existsSync('out/jatayu-social.mp4')) {
    run('ffmpeg', ['-v', 'error', '-y', '-i', 'out/jatayu-social.mp4', '-c', 'copy', '-movflags', '+faststart', 'out/web/jatayu-social.mp4'])
  }
  run('ls', ['-la', 'out/web'])
}
