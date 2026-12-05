import React from 'react'
import { Composition, staticFile } from 'remotion'
import { Cut, filmLength } from './Cut'
import { Kit } from './Kit'
import { Preview } from './Preview'
import { FILM, SOCIAL } from './timeline'
import { FPS, H, W } from './theme'

const exists = (p: string) => p // music paths resolve at render; missing file = silent preview

export const Root: React.FC = () => (
  <>
    <Composition id="Film" component={Cut} durationInFrames={filmLength(FILM)} fps={FPS} width={W} height={H}
      defaultProps={{ specs: FILM, tall: false, music: exists('audio/music/film.wav'), subtitles: false }} />
    <Composition id="FilmSubtitled" component={Cut} durationInFrames={filmLength(FILM)} fps={FPS} width={W} height={H}
      defaultProps={{ specs: FILM, tall: false, music: exists('audio/music/film.wav'), subtitles: true }} />
    <Composition id="Social" component={Cut} durationInFrames={filmLength(SOCIAL)} fps={FPS} width={1080} height={1920}
      defaultProps={{ specs: SOCIAL, tall: true, music: exists('audio/music/social.wav'), subtitles: true }} />
    {FILM.map((s) => (
      <Composition key={`F-${s.id}`} id={`F-${s.id}`} component={Preview} durationInFrames={s.duration} fps={FPS} width={W} height={H} defaultProps={{ spec: s, tall: false }} />
    ))}
    {SOCIAL.map((s) => (
      <Composition key={`S-${s.id}`} id={`S-${s.id}`} component={Preview} durationInFrames={s.duration} fps={FPS} width={1080} height={1920} defaultProps={{ spec: s, tall: true }} />
    ))}
    <Composition id="Kit" component={Kit} durationInFrames={90} fps={FPS} width={W} height={H} />
  </>
)
void staticFile
