import { test } from 'node:test'
import assert from 'node:assert/strict'
import { monitorHint, monitorNote, type MonitorCoverage, type SessionPerf } from '../src/run-health.ts'

const short: MonitorCoverage = {
  lastSecond: 52, samples: 53, afterWarmup: 0, knownFocus: 0,
  focused: 0, knownGpu: 0, peakGpu: 0,
}
const warm = { ...short, lastSecond: 72, samples: 65, afterWarmup: 5 }
const focused = { ...warm, knownFocus: 4, focused: 2 }
const note = (monitorCoverage: MonitorCoverage) => monitorNote({ monitorCoverage })

test('history explains the first minute and the last paired window without scoring the run', () => {
  assert.match(note(short), /52 s.*60 s/)
  assert.match(note({ ...short, lastSecond: 0, samples: 1 }), /first second/)
  const r = { ...short, window: { last: [5120, 1440, 1024, 768], samples: 31, scaledDown: 29, changed: true } }
  assert.match(note(r), /5120×1440.*1024×768.*29 of 31/)
  assert.doesNotMatch(note(r), /FPS|p95|p99/)
  assert.match(monitorHint({ monitorCoverage: r }), /No frame report/)
})

test('history distinguishes missing focus, background, missing GPU and low measured load', () => {
  assert.match(note(warm), /focus was unavailable/)
  assert.match(note({ ...warm, knownFocus: 4 }), /no confirmed foreground/)
  assert.match(note(focused), /GPU usage was unavailable/)
  assert.match(note({ ...focused, knownGpu: 1, peakGpu: 84 }), /84%.*85%/)
  assert.match(note({ ...focused, knownGpu: 1, peakGpu: 0 }), /0%/)
})

test('partial and old sessions, contradictory counts and bad dimensions cannot produce a false diagnosis', () => {
  assert.equal(monitorNote({}), '')
  assert.equal(monitorNote({ partial: true, monitorCoverage: short }), '')
  assert.equal(monitorHint({ perf: {} as SessionPerf, monitorCoverage: short }), '')
  for (const patch of [
    { peakGpu: 85, knownGpu: 1 }, { peakGpu: NaN }, { peakGpu: 13 }, { lastSecond: 59 },
    { afterWarmup: 66 }, { knownGpu: 3 }, { focused: 5 }, { samples: -1 },
    { knownFocus: 1.25 }, { samples: '10<script>' as unknown as number }, { lastSecond: 604801 },
  ]) assert.equal(note({ ...focused, ...patch }), '')
  assert.doesNotMatch(note({ ...short, window: {
    last: ['<img>' as unknown as number, 1080, 800, 600], samples: 2, scaledDown: 1, changed: false,
  } }), /<img>|output/)
})
