// Crash advice, live frame time, the settings re-offer and the cache card: `node --test tests/advice.test.ts`.

import assert from 'node:assert/strict'
import { test } from 'node:test'

import {
  CAUSE_ACCESS,
  CAUSE_GPU,
  CAUSE_MEMORY,
  CAUSE_COMMIT,
  CAUSE_VRAM,
  CAUSE_PANIC,
  CAUSE_TITLE_EXCEPTION,
  crashAdvice,
  driverPage,
  fpsText,
  fromFps,
  parseMeterFps,
  pickSig,
  prepStatsText,
  readPickSeen,
  shouldReoffer,
} from '../src/advice.ts'

test('every known crash cause has one sentence and a button', () => {
  for (const cause of [CAUSE_GPU, CAUSE_MEMORY, CAUSE_COMMIT, CAUSE_VRAM, CAUSE_PANIC, CAUSE_ACCESS, CAUSE_TITLE_EXCEPTION]) {
    const a = crashAdvice(cause)
    assert.ok(a, cause)
    assert.ok(a.text.endsWith('.') && !a.text.includes('—'), a.text)
    assert.equal(a.text.split('. ').length <= 2, true)
    assert.ok(a.label)
  }
  assert.equal(crashAdvice(CAUSE_GPU)?.action, 'open-setup')
  assert.equal(crashAdvice(CAUSE_MEMORY)?.action, 'safe-start')
  assert.equal(crashAdvice(CAUSE_PANIC)?.action, 'safe-start')
  assert.equal(crashAdvice(CAUSE_ACCESS)?.action, 'prepare')
  assert.equal(crashAdvice(CAUSE_TITLE_EXCEPTION)?.action, 'safe-start')
  assert.equal(crashAdvice('something new'), null)
  assert.equal(crashAdvice(''), null)
})

test('pagefile and video memory failures point at the right settings', () => {
  const commit = crashAdvice(CAUSE_COMMIT, true)!
  const vram = crashAdvice(CAUSE_VRAM, true)!
  assert.equal(commit.action, 'open-setup')
  assert.match(commit.text, /pagefile/)
  assert.equal(vram.action, 'safe-start')
  assert.match(vram.text, /resolution/)
  assert.doesNotMatch(vram.text + crashAdvice(CAUSE_MEMORY)!.text, /pagefile/)
})

test('an access violation with a fault site names the offset and guesses no cause', () => {
  const fault = 'larp-image+0x1234'
  const a = crashAdvice(CAUSE_ACCESS, false, fault)
  assert.ok(a)
  assert.equal(a.text, `The game tried to access invalid memory at ${fault}. The cause is unknown.`)
  assert.equal(a.action, 'safe-start')
  assert.equal(a.label, 'Safe start')
  // a different site stays a different sentence: identified, not re-diagnosed
  assert.notEqual(crashAdvice(CAUSE_ACCESS, false, 'larp-image+0x5abc0')?.text, a.text)
  // without a site the old advice stands, and an old driver still comes first
  assert.equal(crashAdvice(CAUSE_ACCESS)?.action, 'prepare')
  assert.equal(crashAdvice(CAUSE_ACCESS, true, fault)?.action, 'driver')
  assert.equal(crashAdvice(CAUSE_GPU, false, fault)?.action, 'open-setup')
})

test('an old driver comes first for a gpu reset', () => {
  assert.equal(crashAdvice(CAUSE_GPU, true)?.action, 'driver')
  assert.equal(crashAdvice(CAUSE_GPU, true)?.label, 'Update your driver')
  assert.equal(crashAdvice(CAUSE_MEMORY, true)?.action, 'safe-start')
})

test('the driver page follows the card name', () => {
  assert.equal(driverPage('NVIDIA GeForce RTX 5070 Ti · driver 621.24 · 16 GB'), 'driver-nvidia')
  assert.equal(driverPage('AMD Radeon RX 9070'), 'driver-amd')
  assert.equal(driverPage('Intel Arc B580'), 'driver-intel')
  assert.equal(driverPage(''), null)
})

test('the meter line gives fps and frame time', () => {
  assert.deepEqual(parseMeterFps('29.5 fps, 33.9 ms/frame (0.4 ms preparing)'), { fps: 29.5, ms: 33.9 })
  // an older layer prints fps only: 1000 / fps
  const old = parseMeterFps('60 fps')!
  assert.equal(old.fps, 60)
  assert.ok(Math.abs(old.ms - 16.667) < 0.01)
  assert.equal(parseMeterFps('times between presents over 177 frames'), null)
  assert.equal(parseMeterFps('0 fps')?.ms, 0)
  assert.equal(fpsText({ fps: 29.5, ms: 33.9 }), '30 FPS · 33.9 ms')
  assert.equal(fpsText({ fps: 0, ms: 0 }), '0 FPS')
  assert.equal(fpsText(fromFps(30)), '30 FPS · 33.3 ms')
  assert.equal(fpsText(fromFps(0)), '0 FPS')
})

test('recommended settings come back only after an update that changes the pick', () => {
  const a = pickSig([{ name: 'B', on: true, val: '1' }, { name: 'A', on: false }], 30)
  assert.equal(a, 'A=off;B=1;cap=30')
  assert.equal(pickSig([{ name: 'A', on: false }, { name: 'B', on: true, val: '1' }], 30), a)
  const before = { version: '1.2.0', build: 'ab1', sig: a }
  // first start: the intro offers them
  assert.equal(shouldReoffer(null, before, 3), false)
  // nothing updated
  assert.equal(shouldReoffer(before, { ...before, sig: 'other' }, 3), false)
  // updated, the pick changed, something to apply
  assert.equal(shouldReoffer(before, { version: '1.3.0', build: 'ab1', sig: 'other' }, 2), true)
  assert.equal(shouldReoffer(before, { version: '1.2.0', build: 'ab2', sig: 'other' }, 1), true)
  // updated, same pick
  assert.equal(shouldReoffer(before, { version: '1.3.0', build: 'ab1', sig: a }, 2), false)
  // updated, new pick, but the settings already match it
  assert.equal(shouldReoffer(before, { version: '1.3.0', build: 'ab1', sig: 'other' }, 0), false)
  assert.deepEqual(readPickSeen(JSON.stringify(before)), before)
  assert.equal(readPickSeen('{"version":1}'), null)
  assert.equal(readPickSeen('nope'), null)
  assert.equal(readPickSeen(null), null)
})

test('the last prepare reads in one line', () => {
  assert.equal(
    prepStatsText({ pipelines: 10738, compiled: 1, cached: 10734, seconds: 51, when: '2026-12-13 21:58' }),
    'Last prepare 12-13 21:58: 10,738 pipelines, 1 compiled, 10,734 cached, 51 s.',
  )
  assert.equal(prepStatsText(null), 'No prepare in the logs yet.')
})
