// `lib/push-keys.ts`: what a browser is called in Settings' list of phones,
// and the vault's public key as the bytes a push subscription is made with.
// A wrong name is only confusing; a wrong key byte is a phone that never
// gets a notification and no error anywhere to say why.

import assert from 'node:assert/strict'
import { load } from './harness.mjs'

const { module, close } = await load('/src/lib/push-keys.ts')
const { deviceLabel, keyBytes } = module

const IPHONE =
  'Mozilla/5.0 (iPhone; CPU iPhone OS 18_1 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.1 Mobile/15E148 Safari/604.1'
const ANDROID =
  'Mozilla/5.0 (Linux; Android 15; Pixel 9) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Mobile Safari/537.36'
const MAC_EDGE =
  'Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36 Edg/131.0.0.0'
const LINUX_FIREFOX = 'Mozilla/5.0 (X11; Linux x86_64; rv:133.0) Gecko/20100101 Firefox/133.0'

try {
  assert.equal(deviceLabel(IPHONE), 'iPhone · Safari')
  assert.equal(deviceLabel(ANDROID), 'Android · Chrome')
  assert.equal(deviceLabel(MAC_EDGE), 'Mac · Edge')
  assert.equal(deviceLabel(LINUX_FIREFOX), 'Linux · Firefox')
  assert.equal(deviceLabel('something else'), 'Browser')

  // RFC 8291's example user agent key: 65 bytes, uncompressed (0x04 first),
  // whatever padding the base64url arrives with.
  const key =
    'BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4'
  const bytes = keyBytes(key)
  assert.equal(bytes.length, 65)
  assert.equal(bytes[0], 4)
  assert.deepEqual([...keyBytes(key + '=')], [...bytes])
  assert.equal(Buffer.from(bytes).toString('base64url'), key)
  console.log('push-keys: all checks passed')
} finally {
  await close()
}
