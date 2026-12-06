import React from 'react'
import { Audio, interpolate, Sequence, staticFile } from 'remotion'
import { voFile, voFrames, type SceneSpec } from '../timeline'

/** Plays a scene's voice lines at their cues (added by the film, not the scene). */
export const SceneVo: React.FC<{ spec: SceneSpec }> = ({ spec }) => (
  <>
    {spec.vo.map((c, i) => {
      const len = c.trim ?? voFrames(c.id, c.phone, c.speaker)
      return (
        <Sequence key={i} from={c.at} durationInFrames={len + 2} layout="none" name={`vo:${c.id}`}>
          <Audio
            src={staticFile(voFile(c.id, c.phone, c.speaker))}
            volume={(f) => (c.trim ? interpolate(f, [len - 5, len], [1, 0], { extrapolateLeft: 'clamp', extrapolateRight: 'clamp' }) : 1)}
          />
        </Sequence>
      )
    })}
  </>
)
