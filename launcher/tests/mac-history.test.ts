import assert from 'node:assert/strict'
import { test } from 'node:test'
import { PlayFrames } from '../src/macos-frame-data.ts'
import { importRun, keepRun, readRuns, summarizeRun, type Run } from '../src/macos-history-data.ts'
import { caption, caution, elapsed, rows } from '../src/macos-history-view.ts'
import type { Options, Status } from '../src/macos.ts'

const at = Date.UTC(2026, 11, 1)
const stamp = new Date(at + 2000).toISOString()
const requested = {
  resolution: '1280x720', d3dMetal: true, crossover: true, seriesS: false, borderless: null,
  presentMax: 1080, frameRate: 40, sharedLimits: true, upscaler: 'fsrQuality', rayTracing: 'off', rayWalks: 'auto',
  language: 'no-private-data', controls: { layout: 'no-private-data' },
} as unknown as Options
const done: Status = {
  id: 2, action: 'play', running: false, monitoring: true, trial: true,
  completed: { system: { chip: 'M2 Pro', os: '15.8.3', memoryMib: 16384 }, version: '2.4.0', checkout: null, modified: null,
    limits: { cardMib: 6400, streamMib: 3072, workers: 4 }, at, seconds: 122, clean: true, crossover: false, requested },
  exit: 'no-private-data', output: 'no-private-data',
}

function recorded(count = 100) {
  const data = new PlayFrames()
  const note = (s: string) => stamp + '  INFO larp_gpu::' + s + '\r\n'
  data.update(2, 'no-private-data\n' + note('window: v1 output=1280x720 client=1000x610') +
    note('pacing: v1 path=FSR target=2 us=' + Array(20).fill('11000').join(',')) +
    note('monitor: v1 render=50 output=93 path=FSR target=2 focus=1 gpu=-1 vram=4/8 us=' + Array(count).fill('20000').join(',')),
    { thermal: 'fair', lowPower: false }, at + 2100)
  const background = new Date(at + 3000).toISOString()
  data.update(2, background + '  INFO larp_gpu::monitor: v1 render=5 output=5 path=Off target=1 focus=0 gpu=3 vram=1/2 us=200000\n',
    null, at + 3000)
  return data
}

test('only completed Wine Play records the requested settings and foreground intervals', () => {
  const data = recorded()
  for (const edit of [{ running: true }, { action: 'graphics' as const }, { action: null }, { completed: null }]) {
    assert.equal(summarizeRun({ ...done, ...edit }, data), null)
  }
  const run = summarizeRun(done, data)!
  assert.deepEqual(run.sample, {
    count: 100, fps: 50, low: 50, p99: 20, over50: 0, periodMs: 2000, output: '1280x720',
    window: '1000x610', p95: 11, accepted: 93, reports: 1, provider: 'FSR', target: 2, outside: 1,
  })
  assert.equal(run.system.chip, 'M2 Pro')
  assert.equal(run.trial, true)
  assert.equal(run.frameRate, 40)
  assert.equal(run.thermal, 'fair')
  assert.equal(run.crossover, false)
  assert.equal(run.upscaler, 'fsrQuality')
  const json = JSON.stringify(run)
  assert.doesNotMatch(json, /no-private-data|language|exit|controls|profile|name/)
  assert.deepEqual(importRun(json), run)
  assert.equal(caption(run), '2 min 2 s · 50.0 FPS')
  assert.equal(elapsed(17), '17 s')
  assert.equal(elapsed(3790), '1 h 3 min')
  assert.ok(rows.every(([, get]) => typeof get(run) === 'string'))
})

test('empty and short sessions still report exit, time and power without manufactured lows', () => {
  const data = recorded(5)
  const short = summarizeRun(done, data)!
  assert.equal(short.sample?.low, null)
  assert.match(caution(short, undefined), /100 frames/)
  assert.match(caution(short, summarizeRun(done, recorded())!), /Sample lengths differ/)
  const off = summarizeRun({ ...done, monitoring: false }, data)!
  assert.equal(off.sample, null)
  assert.equal(off.thermal, null)
  assert.match(caption(off), /Monitor off/)
  assert.match(caution(off, short), /No foreground/)
  data.update(3, '', null)
  const no = summarizeRun({ ...done, completed: { ...done.completed!, clean: false } }, data)!
  assert.equal(no.sample, null)
  assert.match(caption(no), /No intervals.*Check exit/)
  assert.ok(rows.every(([, get]) => typeof get(no) === 'string'))
})

test('invalid, stale and excessive data never enters a pasted or saved Mac comparison', () => {
  const valid = summarizeRun(done, recorded())!
  const bad = [
    { system: { ...valid.system, chip: 'M2 Pro private' } }, { modified: true }, { checkout: 'invalid' },
    { system: { ...valid.system, os: '15.2 (private)' } }, { version: 'private' }, { limits: { workers: -1 } },
    { at: 0 }, { format: 'other' }, { seconds: -2 }, { frameRate: 48 }, { resolution: '/private' },
    { d3dMetal: 'true' }, { upscaler: 'dll' }, { extra: 3 }, { monitoring: false }, { thermal: 'fraud' },
    ...[{ p99: null }, { fps: 30 }, { fps: -1 }, { name: 'x' }, { output: '32769x90' }, { over50: 101 },
      { count: 0 }, { outside: 91 }, { reports: 0 }, { accepted: -1 }, { provider: '<img>' }].map(edit => ({ sample: { ...valid.sample, ...edit } })),
  ]
  for (const text of ['', 'x', 'null', '[]', '{}', ' '.repeat(4096) + JSON.stringify(valid), '1e309']) {
    assert.equal(importRun(text), null)
  }
  for (const edit of bad) {
    const value = { ...valid, ...edit }
    assert.equal(importRun(JSON.stringify(value)), null)
    assert.deepEqual(readRuns(JSON.stringify([value, valid])), [valid])
  }
  assert.deepEqual(readRuns(null), [])
  assert.deepEqual(readRuns('not json'), [])
  let runs: Run[] = []
  for (let i = 0; i < 30; ++i) runs = keepRun(runs, { ...valid, at: at + i })
  assert.equal(runs.length, 20)
  assert.equal(runs[0].at, at + 29)
  assert.equal(runs.at(-1)?.at, at + 10)
  assert.equal(keepRun(runs, runs[8]), runs)
  assert.deepEqual(readRuns(JSON.stringify([...runs, valid])), runs)
  assert.deepEqual(readRuns(JSON.stringify([valid, valid])), [valid])
  assert.match(caution(valid, { ...valid, clean: false, thermal: 'critical', frameRate: 60 }), /Graphics.*power.*Wine/)
})
