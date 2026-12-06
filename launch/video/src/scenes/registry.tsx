import React from 'react'
import type { SceneId, SceneSpec } from '../timeline'
import { Open } from './Open'
import { Roll } from './Roll'
import { Turn } from './Turn'
import { Sunday } from './Sunday'
import { Monday } from './Monday'
import { Tuesday } from './Tuesday'
import { Thursday } from './Thursday'
import { Friday } from './Friday'
import { Private } from './Private'
import { Close } from './Close'

export type SceneProps = { spec: SceneSpec }
export const SCENES: Record<SceneId, React.FC<SceneProps>> = {
  open: Open,
  roll: Roll,
  turn: Turn,
  sunday: Sunday,
  monday: Monday,
  tuesday: Tuesday,
  thursday: Thursday,
  friday: Friday,
  private: Private,
  close: Close,
}
