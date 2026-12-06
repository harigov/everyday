# Film design guide (for scene builders)

The film should feel like an Apple product film: calm, confident, *snappy*.
Nothing lingers, nothing is cluttered, every second shows something real.

## Frame and ground
- 1920x1080, 30 fps (`theme.ts`). The 9:16 social cut is 1080x1920; read
  `useLayout()` (`lib/layout.tsx`) and lay out for `tall` too.
- Ground: `<Backdrop>` (midnight + a slow drifting gold glow). Never flat black,
  never busy.
- The app lives in `<AppWindow>`: a captured still or frame sequence with a
  continuous camera (`cam` keyframes in *image px*: `{at, rect, pad}` frames a
  rect, `{at, cx, cy, zoom}` explicit, `{at, full:true}`) and an optional
  pointer (`cursor` keyframes in image px; `click: true` plays the press + ring).
  Captures are 2880x1800 (1440x900 CSS at 2x). Zoom stays crisp up to ~1.8;
  never above 2.4.
- Default window: 1560x975 centred. When a caption shares the frame, scale the
  window down (0.82-0.9) and give the caption the top band (y 70-200) or the
  left third. In tall layout, use the window as a cropped viewport (e.g.
  1000x1240) framing the relevant rect, captions above/below.

## Motion
- Easing: `glide` for camera, `rise` for things arriving, `fall` for leaving
  (`lib/ease.ts`). No linear moves, no bounces except tiny UI pops.
- Every shot breathes: a slow push-in (zoom +3-6% over the shot) or a glide to
  the next point of interest. Never a dead static frame > 1 s.
- Cuts: prefer motivated moves (window scales/slides into the next) or a 6-10
  frame crossfade with a slight scale (0.985→1). Avoid wipes, spins, flashy
  transitions.
- Roll call is rhythmic: ~2.4-2.8 s per app, on the music's pulse.
- Only show the pointer for real human actions (a click, a drag, typing).

## Type
- `<Caption>` (words rise and un-blur, then drift up and fade); `<Eyebrow>`
  for the gold day labels (SUNDAY...). One idea per caption, ≤ 8 words,
  sentence case, one gold accent word at most.
- Variants: `hero` (104), `title` (76), `line` (58), `sub` (40), `eyebrow`.
- Captions and VO never compete: a caption sits before or after a spoken line,
  or is the line's 2-3 key words, never a long text while someone talks.

## Sound
- VO clips from `public/audio/vo/*.wav` (manifest `public/audio/manifest.json`)
  at the cue frames the timeline gives you; phone-band versions on the call.
- SFX sit under everything (volume 0.25-0.6): `ui_click` on pointer clicks,
  `key_typing` while typing, `card_pop` when a card lands, `whoosh_soft` on
  big moves, `phone_ring` on the call, `sent_swoosh`, `lock_click`.
- Music is one track under the film (added at the top level, ducked under VO).

## Truth
- Every screen is the real app (captured). Motion graphics may frame, zoom,
  point and caption -- never invent app UI. The phone screens are neutral
  phone/Matrix-chat UI (`components/Phone.tsx`), not a "Jatayu phone app".
- Captions and VO are exactly the storyboard v2 lines (`../../storyboard.md`).
