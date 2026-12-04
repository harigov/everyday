// The sidebar composer's height: a floor, and growth only while the text grows.

import assert from 'node:assert/strict'
import { load } from './harness.mjs'

const { module: box, close } = await load('/src/lib/boxsize.ts')
const { growingBoxHeight } = box

assert.equal(growingBoxHeight(20, 48, 160, 0, false), 48, 'never under the resting height')
assert.equal(growingBoxHeight(90, 48, 160, 48, true), 90, 'taller text lifts it')
assert.equal(
  growingBoxHeight(40, 48, 160, 90, true),
  90,
  'a collapsed measurement does not shrink a box the text only grew in',
)
assert.equal(
  growingBoxHeight(60, 48, 160, 90, false),
  60,
  'text taken out may come back down, to the floor',
)
assert.equal(growingBoxHeight(400, 48, 160, 90, true), 160, 'and no taller than the cap')
assert.equal(
  growingBoxHeight(20, 48, 160, 200, true),
  160,
  'a previous height past the cap comes back to it',
)
assert.equal(growingBoxHeight(-5, 48, 160, 0, false), 48)

await close()
console.log('boxsize: all checks passed')
