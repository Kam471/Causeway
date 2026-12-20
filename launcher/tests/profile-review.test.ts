import assert from 'node:assert/strict'
import test from 'node:test'
import { canTry, copyName, previewHtml, profileRequest, profileRows, stillCurrent } from '../src/profile-review.ts'

const p = { name: 'Rain', frameRate: 40, revision: 'winter', seriesS: true, intro: true }
const snapshot = { reviewKey: 'today', frameRate: '30', seriesS: false, intro: false, profiles: [p], switches: [] }

test('a one-time launch uses exactly the visible, reviewed profile and warns about F10 priority', () => {
  const request = profileRequest(snapshot, p)
  const preview = { changes: [], skipped: 0 }
  const review = { request, preview }
  assert.ok(canTry(snapshot, review, false))
  assert.match(previewHtml({ ...snapshot, iniShadows: { rows: [{}] } }, p, review, String), /F10 values still take priority/)
  assert.ok(!canTry(undefined, review, false))
  assert.ok(!canTry(snapshot, review, true))
  assert.ok(!canTry(snapshot, { request }, false))
  assert.ok(!canTry({ ...snapshot, profiles: [{ ...p, active: true }] }, review, false))
  for (const delta of [{ skipped: 1 }, { trialBlock: 'Solo only' }]) {
    assert.ok(!canTry(snapshot, { request, preview: { ...preview, ...delta } }, false))
  }
  assert.ok(!canTry({ ...snapshot, frameRate: '60' }, review, false))
  assert.ok(!canTry(snapshot, { ...review, edit: { action: 'rename', draft: 'Dry' } }, false))
})

test('a profile review cannot be reused after an on-disk change', () => {
  const r = { request: profileRequest(snapshot, p) }
  assert.ok(stillCurrent(snapshot, r))
  assert.ok(!stillCurrent(undefined, r))
  for (const delta of [{ frameRate: '60' }, { reviewKey: 'tomorrow' }, { profiles: [] },
    { profiles: [{ ...p, revision: 'spring' }] }, { profiles: [{ ...p, name: 'Rain 2' }] }]) {
    assert.ok(!stillCurrent({ ...snapshot, ...delta }, r))
  }
})

test('copy names handle collisions, spaces and the length limit without splitting a character', () => {
  assert.equal(copyName('Rain', [p, { ...p, name: 'Rain COPY' }]), 'Rain copy 2')
  assert.equal(copyName('q'.repeat(26) + '🌧️', [p]), 'q'.repeat(26) + ' copy')
  assert.equal(copyName('q'.repeat(26) + ' abc', [p]), 'q'.repeat(26) + ' copy')
})

test('preview includes launch flags and cap, distinguishes pins, suspended and private values', () => {
  const plain = { on: true, val: '"3"' }
  const rows = profileRows(snapshot, p, { skipped: 1, changes: [
    { name: 'LARP_COOP', before: null, after: null, pinOnly: false, pinned: true, inactive: false },
    { name: 'LARP_TEST', before: plain, after: plain, pinOnly: true, pinned: false, inactive: true },
  ] })
  assert.deepEqual(rows.slice(0, 3).map(r => r.after), ['40 FPS', 'Series S', 'Play'])
  assert.equal(rows[3].before, 'Hidden')
  assert.match(rows[4].note, /Remove pin.*Inactive/)
  assert.deepEqual(profileRows(snapshot, { ...p, frameRate: null, intro: false, seriesS: false }, { changes: [], skipped: 0 }), [])
})
