import { test } from 'node:test'
import assert from 'node:assert/strict'
import { appendLog, MAX_LOG_LINES } from '../src/log-window.ts'

test('a single read may contain more lines than the engine accepts as arguments', () => {
  const older = [-1]
  const batch = Array.from({ length: 200_000 }, (_, i) => i)
  const { added, replace } = appendLog(older, batch, false)
  assert.ok(replace)
  assert.deepEqual(older, batch.slice(-8_000))
  assert.deepEqual(added, older)
  assert.equal(batch.length, 200_000)
  assert.equal(batch[0], 0)
})

test('only the expired prefix leaves the console on ordinary updates', () => {
  const history = Array.from({ length: MAX_LOG_LINES - 1 }, (_, i) => i)
  const added = [10_001, 10_002, 10_003]
  assert.deepEqual(appendLog(history, added, false), { replace: false, expired: [0, 1], added })
  assert.equal(history.length, MAX_LOG_LINES)
  assert.equal(history[0], 2)
  assert.deepEqual(history.slice(-3), added)
  assert.deepEqual(appendLog(history, [], false), { replace: false, expired: [], added: [] })
  assert.equal(history.length, MAX_LOG_LINES)
  assert.deepEqual(appendLog(history, [], true), { replace: true, expired: [], added: [] })
  assert.equal(history.length, 0)
  assert.equal(appendLog(history, added, true).replace, true)
  assert.deepEqual(history, added)
})
