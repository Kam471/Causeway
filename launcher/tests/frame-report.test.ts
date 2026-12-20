import { test } from 'node:test'
import assert from 'node:assert/strict'
import { frameReport, reportCaption } from '../src/frame-report.ts'
import type { SessionPerf } from '../src/run-health.ts'

const data = {
  busyMs: 61500, singleMs: 0, overMs: 0, generatingTargetMs: 61500, longestSingleMs: 0, singleOverMs: 0,
  lowestMarginMib: -832,
  baseFps: 30, reportedFps: 120, p95Ms: 38, p99Ms: 40, frames: 1845, over50: 4,
  startOffset: 0, binWidth: 1, bands: [
    { busyMs: 0, singleMs: 0, overMs: 0 },
    { busyMs: 1000, singleMs: 0, overMs: 0, frames: 30, reportedFrames: 120, frameUs: 1e6, over50: 0, longestUs: 40000 },
  ],
  modes: [{provider: 'NGX', target: 4, busyMs: 61500}],
  submissions: [{ provider: 'NGX' as const, target: 4, count: 600, short: 4, long: 5, peakUs: 19201,
    medianMs: 8.3, p95Ms: 10.2, p99Ms: 11.6 }],
  localName: 'private-marker',
}
test('image model contains only the chosen measurements', () => {
  const report = frameReport(data, 30)!
  assert.equal(report.mode, 'NGX 4×')
  assert.equal(report.output99, 11.6)
  assert.equal(report.headroom, -832)
  assert.deepEqual(report.trend, [null, 30])
  const caption = reportCaption([report])
  assert.match(caption, /11.6 ms submission p99/)
  assert.ok(!JSON.stringify(report).includes('private-marker'))
  const mixed = frameReport({ ...data, modes: [
    { provider: 'NGX', target: 4, busyMs: 500 }, { provider: 'Streamline', target: 4, busyMs: 61000 },
  ] })!
  assert.equal(mixed.mode, 'Mixed targets')
  assert.equal(mixed.output95, null)
  assert.match(reportCaption([report, mixed]), /Baseline.*\nComparison/)
})

test('the selected chart uses trusted names, valid pairs and a single verified target', () => {
  const sample = { ...data.submissions[0], pairs: 40, changeUs: 56000, changeMedianMs: 1, changeP95Ms: 4.2 }
  const s = { ...data, submissions: [sample], bands: [data.bands[0], { ...data.bands[1], gaps: sample }] }
  const a = frameReport(s, 30, 'spacing')!
  assert.deepEqual(a.trend, [null, 1.4])
  assert.deepEqual(a.change, { median: 1, p95: 4.2 })
  assert.equal(a.unit, ' ms')
  assert.match(reportCaption([a]), /4.2 ms p95 gap change · Mean gap change by time window/)
  const old = frameReport(s, 30, 'private-marker')!
  assert.equal(old.chart, 'Base FPS')
  assert.equal(old.change?.p95, 4.2)
  assert.ok(!JSON.stringify(old).includes('private-marker'))
  assert.equal(frameReport({ ...s, modes: [] }, 30)?.change, null)
  assert.equal(frameReport(s, 30, 'frame')?.trend[1], 40)
  assert.equal(frameReport(s, 30, 'load')?.trend[1], 30)
})

test('only bounded window dimensions and sample counts enter a report', () => {
  const window = { last: [5120, 1440, 1024, 768], samples: 25, scaledDown: 18, changed: true }
  const report = frameReport({ ...data, window })!
  assert.match(reportCaption([report]), /5120×1440 in a 1024×768 window.*18 of 25 samples/)
  for (const change of [
    { samples: 0 }, { scaledDown: 26 }, { last: [0, 800, 640, 480] },
    { last: [3440, NaN, 1920, 1080] }, { last: Array<number>(4) }, { last: [640, 480] },
  ]) {
    assert.equal(frameReport({ ...data, window: { ...window, ...change } })!.sizes, null)
  }
  assert.equal(frameReport(data)!.sizes, null)
})

test('unverified log labels, invalid rates and unpaired modes stay out of a report', () => {
  const invalid: SessionPerf = { ...data, modes: [{provider: 'private-marker', target: 4, busyMs: 61500}] }
  const r = frameReport(invalid, 70)!
  assert.equal(r.cap, null)
  assert.equal(r.output99, null)
  assert.ok(!JSON.stringify(r).includes('private-marker'))
  assert.equal(frameReport(undefined), null)
  assert.equal(frameReport({ ...data, reportedFps: NaN }), null)
  assert.equal(frameReport({ ...data, p99Ms: 22 }), null)
  assert.equal(frameReport({ ...data, bands: Array(97) }), null)
})
