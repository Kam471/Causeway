import assert from 'node:assert/strict'
import { test } from 'node:test'
import { captureChoices, ChoiceHistory, choiceRequest, type Choices } from '../src/choice-history.ts'
import type { Snapshot } from '../src/types.ts'

const point = (n: number, cap = '30', weather = false): Choices => ({
  key: 'rev' + n, pins: { LARP_TEST: { on: true, val: '"' + n + '"' } },
  seriesS: false, intro: false, cap, weather,
})

test('session history is bounded and a new branch drops redo only after a successful change', () => {
  const h = new ChoiceHistory()
  for (let i = 0; i < 23; i++) h.record(point(i), point(i + 1), 'set_switches', 'Graphics')
  assert.equal(h.count('undo'), 20)
  for (let i = 22; i >= 3; i--) {
    const u = h.next('undo')!
    assert.equal(u.to.key, 'rev' + i)
    assert.ok(h.confirm(u, point(i), 0))
  }
  assert.equal(h.next('undo'), undefined)
  assert.equal(h.count('redo'), 20)
  assert.ok(h.confirm(h.next('redo')!, point(4), 0))
  assert.equal(h.next('undo')!.from.key, 'rev4')
  h.record(point(4), point(4), 'set_switches', 'No change')
  assert.equal(h.count('redo'), 19)
  h.record(point(4), point(24), 'set_switches', 'New choice')
  assert.equal(h.count('redo'), 0)
  assert.equal(h.count('undo'), 2)
})

test('history uses the new revision and cap for each direction and never sends a private pin to a cap-only write', () => {
  const h = new ChoiceHistory()
  h.record(point(1), point(2, '40'), 'apply_profile', 'Profile')
  h.record(point(2, '40'), point(2, '60'), 'set_frame_rate', 'Cap')
  const cap = h.next('undo')!
  assert.deepEqual(choiceRequest(cap), { cmd: 'set_frame_rate', args: { expected: '60', fps: 40 } })
  assert.ok(h.confirm(cap, point(2, '40'), 0))
  const undo = h.next('undo')!
  assert.equal(h.next('undo')?.change, undo.change)
  const q = choiceRequest(undo)
  assert.equal(q.cmd, 'apply_settings_code')
  assert.equal(q.args.expected, 'rev2')
  assert.deepEqual(q.args.restore?.cap, { expected: '40', fps: 30 })
  assert.ok(q.args.restore)
  assert.deepEqual(q.args.switches, point(1).pins)
  assert.ok(h.confirm(undo, point(1), 0))
  const redo = h.next('redo')!
  const p = choiceRequest(redo)
  assert.equal(p.cmd, 'apply_settings_code')
  assert.equal(p.args.expected, 'rev1')
  assert.deepEqual(p.args.restore?.cap, { expected: '30', fps: 40 })
  assert.deepEqual(p.args.switches, point(2).pins)
  assert.ok(h.confirm(redo, point(2, '40'), 0))
  assert.deepEqual(choiceRequest(h.next('redo')!), { cmd: 'set_frame_rate', args: { expected: '40', fps: 60 } })
})

test('a changed script, another write, partial restoration or unsupported cap breaks the chain', () => {
  const h = new ChoiceHistory()
  const add = () => h.record(point(1), point(2), 'set_start', 'Console')
  const empty = () => assert.equal(h.count('undo') + h.count('redo'), 0)
  add()
  assert.equal(h.sync(point(2, '40')), false)
  empty()
  add()
  assert.equal(h.sync(point(3)), false)
  empty()
  add()
  assert.equal(h.confirm(h.next('undo')!, point(1), 1), false)
  empty()
  add()
  assert.equal(h.confirm(h.next('undo')!, point(3), 0), false)
  empty()
  add()
  h.record(point(2), point(3, '60'), 'set_switches', 'External cap change')
  empty()
  h.record(point(4, '22'), point(5), 'apply_profile', 'Unsafe prior cap')
  empty()
  h.record(point(1), point(2, '40'), 'set_frame_rate', 'Other file changed')
  empty()
})

test('only Back to usual can restore a separate weather selection', () => {
  const h = new ChoiceHistory()
  const wet = point(1, '30', true), dry = point(2)
  h.record(wet, dry, 'back_to_daily', 'Reset')
  const q = choiceRequest(h.next('undo')!)
  assert.equal(q.cmd, 'apply_settings_code')
  assert.deepEqual(q.args.restore?.weather, { expected: false, on: true })
  assert.ok(h.confirm(h.next('undo')!, wet, 0))
  const redo = choiceRequest(h.next('redo')!)
  assert.equal(redo.cmd, 'apply_settings_code')
  assert.deepEqual(redo.args.restore?.weather, { expected: true, on: false })
  h.record(wet, dry, 'set_switches', 'Other')
  const other = choiceRequest(h.next('undo')!)
  assert.equal(other.cmd, 'apply_settings_code')
  assert.equal(other.args.restore?.weather, undefined)
})

test('pinned defaults remain independent and an unreadable snapshot cannot start a new history', () => {
  const snap = { reviewKey: 'a', frameRate: '40', error: null, switches: [
    { name: 'LARP_A', configured: true, overridden: false, eff: { on: true, val: '"1"' } },
    { name: 'LARP_B', configured: false, overridden: false, eff: { on: false, val: '"1"' } },
  ] } as Snapshot
  const saved = captureChoices(snap)!
  snap.switches[0].eff.on = false
  assert.deepEqual(saved.pins, { LARP_A: { on: true, val: '"1"' } })
  assert.equal(captureChoices({ ...snap, error: 'unreadable' }), null)
  assert.equal(captureChoices(undefined), null)
})
