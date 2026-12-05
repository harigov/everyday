import React from 'react'
import { AbsoluteFill, useVideoConfig } from 'remotion'
import { SceneVo } from './components/SceneVo'
import { loadFonts } from './fonts'
import { LayoutProvider } from './lib/layout'
import { SCENES } from './scenes/registry'
import type { SceneSpec } from './timeline'

loadFonts()

/** One scene alone (with its voice, no music): F-<id> (16:9), S-<id> (9:16). */
export const Preview: React.FC<{ spec: SceneSpec; tall: boolean }> = ({ spec, tall }) => {
  const { width, height } = useVideoConfig()
  const C = SCENES[spec.id]
  return (
    <LayoutProvider value={{ tall, W: width, H: height, cut: tall ? 'social' : 'film' }}>
      <AbsoluteFill style={{ backgroundColor: '#05061a' }}>
        <C spec={spec} />
        <SceneVo spec={spec} />
      </AbsoluteFill>
    </LayoutProvider>
  )
}
