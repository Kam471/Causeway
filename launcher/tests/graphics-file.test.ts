import assert from 'node:assert/strict'
import test from 'node:test'
import { fileCurrent, freshName, graphicsRows, graphicsHtml } from '../src/graphics-file.ts'

const from = { name: 'City', revision: 'new' }
const s = { reviewKey: 'A', profiles: [from], switches: [], frameRate: '30' }

test('export tracks the selected profile or the current cap and rejects stale previews', () => {
  const request = { expected: 'A', mode: 'out', cap: '30' }
  assert.ok(fileCurrent(s, {}))
  assert.ok(fileCurrent(s, { request }))
  assert.ok(!fileCurrent({ ...s, frameRate: '40' }, { request }))
  assert.ok(fileCurrent({ ...s, frameRate: '40' }, { request: { ...request, from } }))
  assert.ok(!fileCurrent(s, { request: { ...request, from: { ...from, revision: 'old' } } }))
  assert.ok(!fileCurrent({ ...s, profiles: [] }, { request: { ...request, from } }))
  assert.ok(!fileCurrent({ ...s, reviewKey: 'B' }, { request: { ...request, mode: 'in' } }))
})

test('files take a new local name and label caps separately from multipliers', () => {
  assert.equal(freshName(s), 'Imported graphics')
  assert.equal(freshName({ ...s, profiles: [{ name: 'Imported Graphics' }, { name: 'IMPORTED GRAPHICS 2' }] }), 'Imported graphics 3')
  const file = { choices: [{ name: 'LARP_FRAME_GENERATOR', value: 'ngx' }, { name: 'LARP_UPSCALER_SCALE', value: '0.55' }] }
  assert.deepEqual(graphicsRows(s, file).map(row => row[1]), ['Direct NGX', '55%'])
  assert.deepEqual(graphicsRows(s, { ...file, frameRate: 30 }).at(-1), ['Base frame cap', '30 FPS'])
  const html = graphicsHtml({ ...s, profiles: [{ name: '<unsupported>' }] }, { source: 'stale' }, v => v.replaceAll('<', '&lt;'))
  assert.doesNotMatch(html, /<unsupported>/)
  assert.match(html, /Profile unavailable/)
})
