import test from 'node:test'
import assert from 'node:assert/strict'
import {
  Drift, emptyPad, encode, faceKey, legacyFilter, padOps, preview, rawFilter,
  readFace, readSample, readTune, rounded, tuneKey, type Sample, type Setting,
} from '../src/controller-filter.ts'

const close = (v: number, w: number) => assert.ok(Math.abs(v - w) < 1e-6, v + ' != ' + w)

test('controller choices round-trip and save just the requested fields, including a full reset', () => {
  const before: Setting = { tune: null, face: 'off' }
  const after: Setting = { tune: readTune('08x12x3s'), face: 'xy' }
  assert.deepEqual(after.tune, { left: 8, right: 12, trigger: 3, smooth: true })
  assert.deepEqual(padOps(before, after), [
    { name: tuneKey, on: true, val: '"8x12x3s"' }, { name: faceKey, on: true, val: '"xy"' },
  ])
  assert.deepEqual(padOps(after, before), [{ name: tuneKey, on: false }, { name: faceKey, on: false }])
  assert.deepEqual(padOps(after, structuredClone(after)), [])
  assert.deepEqual(padOps(after, { ...after, face: 'both' }), [{ name: faceKey, on: true, val: '"both"' }])
  for (const raw of ['0x0x0', '90x1x90s', '8x9x4', '8x9x4s']) assert.equal(encode(readTune(raw)!), raw)
  for (const bad of ['', '1', 'x2x3', '1x2x3S', '1x+8x1', '1x2x3.5', '1x2x3x', '1x02x901', '1x2x91s', '1x2x009', '8x9x4s;']) {
    assert.equal(readTune(bad), null)
  }
  assert.throws(() => encode({ ...rawFilter(), trigger: NaN }))
  assert.throws(() => encode({ ...rawFilter(), left: 10.5 }))
  assert.equal(readFace(' ab '), 'ab')
  assert.equal(readFace('AB'), 'off')
})

test('the old filter keeps the XInput minimum, decimal and disabled values distinct', () => {
  for (const s of ['', '0', 'no', 'false', 'NaN', '0xff', '1e200']) assert.deepEqual(legacyFilter(s), rawFilter())
  assert.deepEqual(rounded(legacyFilter('yes')), { left: 24, right: 27, trigger: 12, smooth: false })
  assert.equal(legacyFilter('0.95').left, 90)
  assert.equal(legacyFilter('1.0').left, 90)
  close(legacyFilter('1').left, 7849 / 32767 * 100)
  close(legacyFilter('.02').right, 8689 / 32767 * 100)
  close(legacyFilter('.02').trigger, 30 / 255 * 100)
})

test('preview uses radial thresholds, preserves diagonals and reaches full travel', () => {
  const t = readTune('10x20x40s')!
  const input: Sample = { ...emptyPad(), left: [0.06, 0.08], right: [-0.36, 0.48], triggers: [0.4, 0.7] }
  const out = preview(input, t, 'off')
  assert.deepEqual(out.left, [0, 0])
  close(out.right[0], -0.3)
  close(out.right[1], 0.4)
  assert.equal(out.triggers[0], 0)
  close(out.triggers[1], 0.5)
  assert.deepEqual(preview({ ...emptyPad(), left: [1, -1] }, t, 'ab').left, [1, -1])
  assert.deepEqual(preview(input, { ...t, smooth: false }, 'off').right, input.right)
  for (let min = 0; min <= 90; min++) {
    let last = -1
    for (let i = 0; i <= 100; i++) {
      const p = preview({ ...emptyPad(), left: [i / 100, 0] }, { ...t, left: min }, 'off')
      assert.ok(p.left[0] >= last && p.left[0] <= 1)
      if (i <= min) assert.equal(p.left[0], 0)
      last = p.left[0]
    }
    assert.equal(last, 1)
  }
})

test('face pairs preserve every chord and unrelated buttons', () => {
  for (const face of ['ab', 'xy', 'both', 'off'] as const) {
    for (let buttons = 0; buttons < 256; buttons++) {
      const p = preview({ ...emptyPad(), buttons }, rawFilter(), face)
      const ab = face === 'ab' || face === 'both'
      const xy = face === 'xy' || face === 'both'
      const expected = (buttons & ~15) | (ab ? (buttons & 1) << 1 | (buttons & 2) >> 1 : buttons & 3)
        | (xy ? (buttons & 4) << 1 | (buttons & 8) >> 1 : buttons & 12)
      assert.equal(p.buttons, expected)
      assert.equal(preview(p, rawFilter(), face).buttons, buttons)
    }
  }
})

test('reject incomplete or nonstandard controller input and discard the product ID', () => {
  const pad = {
    connected: true, mapping: 'standard', id: 'private product', axes: [-1, 0, 0.4, 0.6],
    buttons: Array.from({ length: 8 }, (_, i) => ({ pressed: i === 3, value: i / 10 })),
  } as unknown as Gamepad
  assert.deepEqual(readSample(pad), { left: [-1, 0], right: [0.4, 0.6], triggers: [0.6, 0.7], buttons: 8 })
  for (const change of [{ mapping: '' }, { connected: false }, { axes: [] }, { buttons: [] },
    { axes: [0, 0, NaN, 0] }, { axes: [0, 0, 1.01, 0] }]) {
    assert.equal(readSample({ ...pad, ...change } as Gamepad), null)
  }
})

test('drift reads a complete, uninterrupted idle window and suggests peak plus two', () => {
  const d = new Drift(100)
  const idle: Sample = { ...emptyPad(), left: [0.03, 0.04], right: [0.01, 0], triggers: [0.02, 0] }
  for (let i = 0; i < 60; i++) {
    assert.equal(d.read(100 + i * 40, i < 8 ? { ...emptyPad(), buttons: 1 } :
      i === 22 ? { ...idle, triggers: [0, 0.1] } : idle).status, 'measuring')
  }
  assert.deepEqual(d.read(2500, idle), { status: 'done', result: { left: 7, right: 3, trigger: 12, smooth: false } })
  assert.equal(d.read(2510, idle).status, 'interrupted')
  for (const item of [{ ...idle, buttons: 1 }, { ...idle, left: [0.2, 0.2] }, { ...idle, triggers: [0, 0.26] }]) {
    const trace = new Drift(0)
    trace.read(200, idle)
    assert.equal(trace.read(400, item as Sample).status, 'moving')
    assert.equal(trace.read(401, idle).status, 'interrupted')
  }
  assert.equal(new Drift(0).read(251, idle).status, 'interrupted')
  assert.equal(new Drift(0).read(12, null).status, 'interrupted')
  const sparse = new Drift(0)
  for (let t = 200; t < 2400; t += 200) sparse.read(t, idle)
  assert.equal(sparse.read(2400, idle).status, 'interrupted')
})
