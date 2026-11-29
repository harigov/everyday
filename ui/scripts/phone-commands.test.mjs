// The phone shell's commands, on both sides: `mobile.rs`'s `invoke_handler`
// and `api.ts`'s `PHONE_SHELL_COMMANDS`, which decides what the interface on
// a phone sends to the shell and what it refuses as "needs a computer".
//
// They drifted twice while the server grew several people: commands listed
// for the phone that the phone never registered (a "command not found" from
// Tauri on Connect), and commands registered that the list never named (a
// panel that silently never drew). One set, read from both files.

import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { fileURLToPath } from 'node:url'
import { dirname, join } from 'node:path'

const here = dirname(fileURLToPath(import.meta.url))
const mobile = readFileSync(join(here, '../../crates/jatayu-app/src/mobile.rs'), 'utf8')
const api = readFileSync(join(here, '../src/lib/api.ts'), 'utf8')

/** The last path segment of every entry in `generate_handler![...]`. */
function registered(source) {
  const start = source.indexOf('generate_handler![')
  assert.ok(start >= 0, 'mobile.rs has a generate_handler!')
  const body = source.slice(start, source.indexOf(']', start))
  return new Set(
    body
      .split('\n')
      .map((line) => line.replace(/\/\/.*$/, '').trim())
      .filter((line) => /^[\w:]+,?$/.test(line))
      .map((line) => line.replace(/,$/, '').split('::').pop()),
  )
}

/** The quoted names inside `const PHONE_SHELL_COMMANDS = new Set([...])`. */
function listed(source) {
  const start = source.indexOf('const PHONE_SHELL_COMMANDS = new Set([')
  assert.ok(start >= 0, 'api.ts has PHONE_SHELL_COMMANDS')
  const body = source.slice(start, source.indexOf('])', start))
  return new Set([...body.matchAll(/'([a-z_]+)'/g)].map((m) => m[1]))
}

const shell = registered(mobile)
const ui = listed(api)
assert.ok(shell.size > 5, `read ${shell.size} commands from mobile.rs`)

const missingInShell = [...ui].filter((c) => !shell.has(c))
const missingInUi = [...shell].filter((c) => !ui.has(c))
assert.deepEqual(missingInShell, [], 'listed for the phone but not registered in mobile.rs')
assert.deepEqual(missingInUi, [], 'registered in mobile.rs but not in PHONE_SHELL_COMMANDS')

console.log('phone-commands: all checks passed')
