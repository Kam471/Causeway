import assert from 'node:assert/strict'
import { test } from 'node:test'
import { cacheClearable, cacheDetail, cacheDialogNote, formatBytes } from '../src/macos-cache.ts'
import { uiDensity, uiMotion, uiScale } from '../src/macos-accessibility.ts'

test('cache sizes use readable binary units without changing small counts', () => {
  assert.equal(formatBytes(0), '0 B')
  assert.equal(formatBytes(-5), '0 B')
  assert.equal(formatBytes(Number.NaN), '0 B')
  assert.equal(formatBytes(512), '512 B')
  assert.equal(formatBytes(1023), '1023 B')
  assert.equal(formatBytes(1024), '1.00 KiB')
  assert.equal(formatBytes(1536), '1.50 KiB')
  assert.equal(formatBytes(10 * 1024), '10.0 KiB')
  assert.equal(formatBytes(150 * 1024), '150 KiB')
  assert.equal(formatBytes(2.5 * 1024 * 1024), '2.50 MiB')
  assert.equal(formatBytes(3 * 1024 * 1024 * 1024), '3.00 GiB')
})

test('cache clearing is offered only for real files without links or special items', () => {
  const empty = { label: 'Wine', bytes: 0, files: 0, special: 0 }
  const ready = { label: 'D3DMetal', bytes: 4096, files: 3, special: 0 }
  assert.equal(cacheClearable(empty), false)
  assert.equal(cacheClearable(ready), true)
  assert.equal(cacheClearable({ ...ready, special: 1 }), false)
  assert.match(cacheDetail(empty), /No compiled shaders/)
  assert.match(cacheDetail(ready), /4.00 KiB in 3 files/)
  assert.match(cacheDetail({ ...ready, files: 1 }), /1 file\./)
  assert.match(cacheDetail({ ...ready, special: 2 }), /2 other items.*Finder/)
  assert.match(cacheDialogNote(ready), /removes 4.00 KiB.*D3DMetal cache/)
  assert.match(cacheDialogNote(empty), /already empty/)
  assert.match(cacheDialogNote({ ...ready, special: 1 }), /link or special file/)
  assert.doesNotMatch(cacheDialogNote({ ...ready, special: 1 }), /removes/)
})

test('accessibility preferences accept only known values and fall back safely', () => {
  assert.equal(uiScale('large'), 'large')
  assert.equal(uiScale('larger'), 'larger')
  assert.equal(uiScale('default'), 'default')
  assert.equal(uiScale('huge'), 'default')
  assert.equal(uiScale(null), 'default')
  assert.equal(uiScale('__proto__'), 'default')
  assert.equal(uiDensity('compact'), 'compact')
  assert.equal(uiDensity('roomy'), 'comfortable')
  assert.equal(uiDensity(null), 'comfortable')
  assert.equal(uiMotion('reduce'), 'reduce')
  assert.equal(uiMotion('system'), 'system')
  assert.equal(uiMotion('off'), 'system')
  assert.equal(uiMotion(null), 'system')
})
