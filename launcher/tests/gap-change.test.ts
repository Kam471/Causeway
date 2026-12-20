import { test } from 'node:test'
import assert from 'node:assert/strict'
import { bandText, gapChange, healthCsv, healthLine, runHealth, type SessionPerf } from '../src/run-health.ts'
import { comparisonCsv } from '../src/compare.ts'
import type { SessionRecap } from '../src/recap.ts'

const gaps = {
  provider: 'NGX' as const, target: 4, count: 23, short: 0, long: 0, peakUs: 10000,
  medianMs: 8.5, p95Ms: 10, p99Ms: null, pairs: 20, changeUs: 31000,
  changeMedianMs: 1.3, changeP95Ms: 3.2,
}
const base = { busyMs: 6000, singleMs: 0, overMs: 0 }
const p: SessionPerf = {
  ...base, busyMs: 12000, baseFps: 30, reportedFps: 120, frames: 360, p95Ms: 34, p99Ms: 36, startOffset: 60,
  generatingTargetMs: 12000, longestSingleMs: 0, singleOverMs: 0, lowestMarginMib: null, binWidth: 6,
  bands: [{ ...base, gaps }, { ...base }], submissions: [gaps],
}
const earlier = { ...gaps, pairs: undefined, changeUs: undefined, changeMedianMs: undefined, changeP95Ms: undefined }

test('adjacent pairs determine confidence and zero change is meaningful', () => {
  assert.deepEqual(gapChange(gaps), { pairs: 20, mean: 1.55, median: 1.3, p95: 3.2 })
  assert.equal(gapChange({ ...gaps, pairs: 10 })?.p95, null)
  assert.equal(gapChange({ ...gaps, changeP95Ms: 1 })?.p95, null)
  assert.equal(gapChange({ ...gaps, changeUs: 0, changeP95Ms: 0, changeMedianMs: 0 })?.p95, 0)
  for (const bad of [earlier, { pairs: 9 }, { pairs: 23 }, { pairs: 14.1 }, { changeUs: -1 },
    { changeUs: 200001 }, { changeMedianMs: Infinity }, { changeMedianMs: 11 }]) {
    assert.equal(gapChange({ ...gaps, ...bad }), null)
  }
})

test('per-window mean and session percentiles stay distinct when scrubbing or exporting', () => {
  assert.match(runHealth(p, 3), /Gap change · 1\.3 ms median · 3\.2 ms p95 · 20 pairs/)
  assert.match(runHealth(p, 3), /data-health-jump="0">Most uneven spacing/)
  assert.match(healthLine(p), /Gap change p95 3\.2 ms/)
  assert.match(bandText(p, 0), /1\.6 ms mean gap change/)
  assert.doesNotMatch(bandText(p, 1), /gap change/)
  const [head, a, b] = healthCsv(p).trim().split('\r\n')
  assert.match(head, /dxgi_adjacent_pairs,dxgi_mean_gap_change_ms$/)
  assert.match(a, /,20,1\.550$/)
  assert.match(b, /,,$/)
  for (const row of [a, b]) assert.equal(row.split(',').length, head.split(',').length)
})

test('chart choices follow valid samples and hide empty metrics', () => {
  const html = runHealth(p, 1)
  assert.match(html, /aria-label="Timeline metric"/)
  assert.match(html, /data-health-view="spacing"/)
  assert.doesNotMatch(html, /data-health-view="(fps|frame|memory|reflex)"/)
  const few = { ...gaps, pairs: 19 }
  const sparse = { ...p, bands: [{ ...base, gaps: few }, base] }
  assert.doesNotMatch(runHealth(sparse, 2), /Timeline metric|Most uneven spacing/)
  const single = { ...p, bands: [p.bands[0]] }
  assert.doesNotMatch(runHealth(single, 3), /Timeline metric|Most uneven spacing/)
})

test('comparisons keep the older run blank and older exports keep the same columns', () => {
  const prior = { ...p, submissions: [earlier], bands: [{ ...base, gaps: earlier }] }
  assert.doesNotMatch(healthCsv(prior), /gap_change|adjacent/)
  assert.doesNotMatch(runHealth(prior, 1), /Gap change|Most uneven/)
  const session = (perf: SessionPerf) => ({ perf, cleanEnd: true, seconds: 72, hitches: 0 } as SessionRecap)
  const csv = comparisonCsv(session(prior), session(p))
  assert.match(csv, /NGX 4× gap change median \(ms\),,1\.3,\r\n/)
  assert.match(csv, /NGX 4× gap change p95 \(ms\),,3\.2,\r\n/)
  assert.doesNotMatch(csv, /NaN|undefined/)
})
