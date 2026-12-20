import assert from 'node:assert/strict'
import { test } from 'node:test'
import { classifyLogLine, consoleCounts, shownLogIndices, splitLog } from '../src/macos-console.ts'

test('Mac console levels come from log tokens and whole words, not arbitrary text', () => {
  assert.equal(classifyLogLine('2026-12-20T00:00:00Z  INFO larp_gpu::window: v1 output=2560x1440'), 'info')
  assert.equal(classifyLogLine('  WARN larp_gpu::pacing: slow frame'), 'warn')
  assert.equal(classifyLogLine('  ERROR larp_gpu::present: device removed'), 'error')
  assert.equal(classifyLogLine('0123:err:module:import_dll Library missing'), 'error')
  assert.equal(classifyLogLine('0123:warn:seh:setup_exception'), 'warn')
  assert.equal(classifyLogLine('0123:fixme:d3d:something'), 'info')
  assert.equal(classifyLogLine('The transfer failed after 3 tries'), 'error')
  assert.equal(classifyLogLine('v1 render=50 error=0 warnings=2'), 'info')
  assert.equal(classifyLogLine('No errors or warnings in this log.'), 'info')
  assert.equal(classifyLogLine(''), 'info')
})

test('Mac console counts, filters and searches the tail without altering lines', () => {
  const text = 'plain\r\n  INFO one\r\n  WARN two\r\n  ERROR three\n\n'
  const lines = splitLog(text)
  assert.equal(lines.length, 5)
  assert.deepEqual(lines.map(line => line.level), ['info', 'info', 'warn', 'error', 'info'])
  assert.deepEqual(consoleCounts(lines), { all: 5, info: 3, warn: 1, error: 1 })
  assert.deepEqual(shownLogIndices(lines, 'all', ''), [0, 1, 2, 3, 4])
  assert.deepEqual(shownLogIndices(lines, 'info', ''), [0, 1, 4])
  assert.deepEqual(shownLogIndices(lines, 'warn', ''), [2])
  assert.deepEqual(shownLogIndices(lines, 'error', ''), [3])
  assert.deepEqual(shownLogIndices(lines, 'all', 'THREE'), [3])
  assert.deepEqual(shownLogIndices(lines, 'all', '  warn  '), [2])
  assert.deepEqual(shownLogIndices(lines, 'error', 'warn'), [])
  assert.deepEqual(shownLogIndices([], 'all', 'x'), [])
  assert.deepEqual(splitLog(''), [])
  assert.deepEqual(splitLog('\n'), [{ text: '', level: 'info' }])
  assert.deepEqual(splitLog('one').map(line => line.text), ['one'])
})
