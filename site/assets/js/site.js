// Jatayu, the site: the few things a static page cannot do by itself.
//
// - Find out whether the film has been published yet (assets/film/ is filled
//   from a GitHub release at deploy time, so it may well be empty) and show
//   the player, the poster alone, or nothing.
// - Play the hero's silent loop when motion is welcome, with a pause button;
//   leave it paused on its poster when reduced motion is asked for.
// - Reveal sections as they scroll in, and give the bar a hairline once the
//   page has moved.
//
// No dependencies, no network beyond this site's own files, no storage.
(() => {
  'use strict'

  const doc = document.documentElement
  const reduce = window.matchMedia('(prefers-reduced-motion: reduce)')
  const saveData = !!(navigator.connection && navigator.connection.saveData)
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

  // ---- The film ----
  async function film() {
    const section = document.querySelector('[data-film]')
    const video = section && section.querySelector('[data-film-video]')
    if (!video) return
    const links = document.querySelectorAll('[data-film-link]')
    const note = section.querySelector('[data-film-note]')

    const hide = () => {
      section.hidden = true
      links.forEach((l) => (l.hidden = true))
    }
    // The poster alone, in the player's place, with a line saying more is coming.
    const still = () => {
      const img = document.createElement('img')
      img.className = 'film-still'
      img.src = FILM + 'poster.jpg'
      img.alt = 'A still from the Jatayu film.'
      img.width = 1920
      img.height = 1080
      img.decoding = 'async'
      video.replaceWith(img)
      if (note) note.hidden = false
      // Nothing to play yet: the section stays, the "Watch" buttons go.
      links.forEach((l) => l.classList.contains('btn') && (l.hidden = true))
    }

    const sources = [...video.querySelectorAll('source')]
    const found = await Promise.all(sources.map((s) => exists(s.getAttribute('src'))))
    const poster = await exists(FILM + 'poster.jpg')

    if (found.every((f) => f === false)) {
      if (poster === true) still()
      else hide()
      return
    }
    // Only what is there: no wasted requests, no broken poster frame.
    sources.forEach((s, i) => found[i] === false && s.remove())
    if (poster === false) video.removeAttribute('poster')
    const track = video.querySelector('track')
    if (track && (await exists(track.getAttribute('src'))) === false) track.remove()

    // Where HEAD could not tell (opened from disk), the media's own error says.
    const last = video.querySelector('source:last-of-type')
    if (last) {
      last.addEventListener('error', () => {
        if (poster === true) still()
        else hide()
      })
    }
  }

  // ---- The hero loop ----
  async function loop() {
    const stage = document.querySelector('[data-hero-stage]')
    const video = stage && stage.querySelector('video')
    const toggle = stage && stage.querySelector('[data-loop-toggle]')
    if (!video || !toggle) return

    const src = video.dataset.src
    const there = await exists(src)
    if (there === false) {
      video.remove()
      return
    }
    const posterUrl = video.dataset.poster
    const poster = posterUrl ? await exists(posterUrl) : false
    if (poster === true) video.poster = posterUrl

    const gone = () => {
      video.remove()
      toggle.hidden = true
      stage.classList.remove('is-playing', 'is-poster')
    }
    video.addEventListener('error', gone)
    video.addEventListener('playing', () => {
      stage.classList.add('is-playing')
      stage.classList.remove('is-poster')
      toggle.setAttribute('aria-pressed', 'false')
      toggle.setAttribute('aria-label', 'Pause the video')
    })
    video.addEventListener('pause', () => {
      toggle.setAttribute('aria-pressed', 'true')
      toggle.setAttribute('aria-label', 'Play the video')
    })

    let wanted = !(reduce.matches || saveData)
    const play = () => {
      if (!video.getAttribute('src')) video.src = src
      const p = video.play()
      if (p && p.catch) p.catch(() => {})
    }
    toggle.addEventListener('click', () => {
      if (video.paused) {
        wanted = true
        play()
      } else {
        wanted = false
        video.pause()
      }
    })

    toggle.hidden = false
    if (wanted) {
      play()
    } else {
      // Paused, on its poster when there is one; the still stays otherwise.
      toggle.setAttribute('aria-pressed', 'true')
      toggle.setAttribute('aria-label', 'Play the video')
      if (poster === true) stage.classList.add('is-poster')
    }

    reduce.addEventListener?.('change', (m) => {
      if (m.matches) {
        wanted = false
        video.pause()
      }
    })
    // Off screen, rest; back on screen, carry on if it was playing.
    if ('IntersectionObserver' in window) {
      new IntersectionObserver(([e]) => {
        if (!e.isIntersecting) {
          if (!video.paused) video.pause()
        } else if (wanted && video.paused) {
          play()
        }
      }).observe(stage)
    }
  }

  film()
  loop()
})()
