// Jatayu, the site: the few things a static page cannot do by itself.
//
// - Find out whether the film has been published yet (assets/film/ is filled
//   from a GitHub release at deploy time, so it may well be empty) and put
//   it in the hero, or leave the still of the app there.
// - Reveal sections as they scroll in, and give the bar a hairline once the
//   page has moved.
//
// No dependencies, no network beyond this site's own files, no storage.
(() => {
  'use strict'

  const doc = document.documentElement
  const reduce = window.matchMedia('(prefers-reduced-motion: reduce)')
  const FILM = 'assets/film/'

  // true: there; false: not there; null: cannot tell (file://, offline).
  const cache = new Map()
  function exists(url) {
    if (!cache.has(url)) {
      cache.set(
        url,
        fetch(url, { method: 'HEAD', cache: 'no-cache' })
          .then((r) => r.ok)
          .catch(() => null),
      )
    }
    return cache.get(url)
  }

  // ---- The bar ----
  const nav = document.querySelector('[data-nav]')
  const hero = document.querySelector('.hero')
  if (nav && hero && 'IntersectionObserver' in window) {
    const sentinel = document.createElement('div')
    sentinel.setAttribute('aria-hidden', 'true')
    sentinel.style.cssText = 'position:absolute;top:0;left:0;width:1px;height:8px;pointer-events:none'
    hero.prepend(sentinel)
    new IntersectionObserver(([e]) => nav.classList.toggle('scrolled', !e.isIntersecting)).observe(sentinel)
  }

  // ---- Reveal on scroll ----
  const revealables = document.querySelectorAll('[data-reveal]')
  if (!reduce.matches && 'IntersectionObserver' in window && revealables.length) {
    const io = new IntersectionObserver(
      (entries) => {
        for (const e of entries) {
          if (e.isIntersecting) {
            e.target.classList.add('in')
            io.unobserve(e.target)
          }
        }
      },
      { rootMargin: '0px 0px -6% 0px', threshold: 0.08 },
    )
    revealables.forEach((el) => io.observe(el))
    doc.classList.add('motion')
    // Never leave anything hidden: a print, a find-in-page or a long jump
    // straight to the bottom should still find every word.
    const showAll = () => revealables.forEach((el) => el.classList.add('in'))
    window.addEventListener('beforeprint', showAll)
    reduce.addEventListener?.('change', (m) => m.matches && showAll())
  }

  // ---- The film, in the hero ----
  async function film() {
    const stage = document.querySelector('[data-film]')
    const video = stage && stage.querySelector('[data-film-video]')
    if (!video) return
    const still = stage.querySelector('[data-film-still]')
    const play = stage.querySelector('[data-film-play]')
    const caption = stage.querySelector('[data-film-caption]')

    // No film: the still stays, and nothing else shows.
    const without = () => {
      video.remove()
      if (play) play.remove()
      if (caption) caption.remove()
      if (still) still.hidden = false
    }

    const sources = [...video.querySelectorAll('source')]
    const found = await Promise.all(sources.map((s) => exists(s.getAttribute('src'))))
    if (found.every((f) => f === false)) return without()

    // Only what is there: no wasted requests, no broken poster frame.
    sources.forEach((s, i) => found[i] === false && s.remove())
    const poster = await exists(FILM + 'poster.jpg')
    if (poster === false) {
      video.removeAttribute('poster')
      video.preload = 'metadata' // the first frame, in the poster's place
    }
    const track = video.querySelector('track')
    if (track && (await exists(track.getAttribute('src'))) === false) track.remove()

    // Where HEAD could not tell (opened from disk), the media's own error says.
    const last = video.querySelector('source:last-of-type')
    if (last) last.addEventListener('error', without)

    video.hidden = false
    if (still) still.hidden = true
    if (caption) caption.hidden = false
    if (play) {
      // The big button stands alone on the poster; the player's own controls
      // come back the moment it plays.
      video.controls = false
      play.hidden = false
      play.addEventListener('click', () => {
        video.controls = true
        const p = video.play()
        if (p && p.catch) p.catch(() => {})
        video.focus()
      })
      video.addEventListener('play', () => {
        play.hidden = true
        video.controls = true
      })
    }
  }

  film()
})()
