import { test } from 'node:test'
import assert from 'node:assert/strict'
import { capReference, capLine, gapReference, gapLine, healthLine, submissionGroups, type SessionPerf } from '../src/run-health.ts'
import { comparisonCsv } from '../src/compare.ts'
import type { SessionRecap } from '../src/recap.ts'

function perf(): SessionPerf {
  return {
    busyMs: 30000, singleMs: 0, generatingTargetMs: 30000, longestSingleMs: 0,
    overMs: 0, singleOverMs: 0, lowestMarginMib: null,
    baseFps: 28.4, reportedFps: 113.6, p95Ms: 37.4, p99Ms: 43, frames: 852,
    startOffset: 0, binWidth: 1, bands: [],
    submissions: [{
      provider: 'NGX', target: 4, count: 2000, short: 0, long: 1, peakUs: 17500,
      medianMs: 8.4, p95Ms: 10.5, p99Ms: 12.1,
      gapsByCap: [
        { belowHalf: 4, aboveOneAndAHalf: 12 },
        { belowHalf: 2, aboveOneAndAHalf: 360 },
        { belowHalf: 1, aboveOneAndAHalf: 1911 },
      ],
    }],
  }
}

test('frame budget follows the starting base cap, regardless of generated output', () => {
  const f = perf()
  assert.match(capLine(f, 30), /Starting cap 30 FPS · 33.3 ms .*p95 over by 4.1 ms/)
  assert.equal(capReference(f, 40)?.budget, 25)
  assert.equal(capLine(f, 44), '')
  assert.equal(capLine({ ...f, busyMs: 14999 }, 30), '')
  assert.equal(capLine({ ...f, p95Ms: Infinity }, 30), '')
  assert.match(capLine({ ...f, p95Ms: 22.2 }, 40), /within budget/)
  const stream = healthLine({ ...f, submissions: [] }, 30)
  assert.ok(!stream.includes('DXGI'))
  assert.match(stream, /Starting cap 30/)
})

test('submission tails honor target, cap, sample count and old records', () => {
  const s = perf()
  const g = submissionGroups(s)[0]
  assert.match(gapLine(g, 30), /120 FPS reference .* 12 over 12.5 ms \(0.60%\)/)
  assert.equal(gapReference(g, 40)?.hz, 160)
  assert.equal(gapReference({ ...g, target: 3 }, 40)?.hz, 120)
  assert.equal(gapReference(g, 60)?.long, 1911)
  assert.equal(gapLine(g, 180), '')
  assert.equal(gapLine({ ...g, gapsByCap: undefined }, 30), '')
  assert.equal(gapLine({ ...g, count: 99 }, 30), '')
  g.gapsByCap![0].belowHalf = 1999
  assert.equal(gapLine(g, 30), '')
  g.gapsByCap![0].belowHalf = -1
  assert.equal(gapLine(g, 30), '')
})

test('comparison CSV keeps reference counts separate when starting caps differ', () => {
  const run = (frameCap: number) => ({
    sourceName: 'private-name.log', resolution: '1920x1080', seconds: 100, cleanEnd: true,
    upscaler: 'dlss', upscalerScale: '0.5', rayTracing: 'reduced', hdr: 'off',
    frameCap, hitches: 0, perf: perf(),
  }) as SessionRecap
  const same = comparisonCsv(run(30), run(30))
  assert.match(same, /NGX 4× gap p99/)
  assert.match(same, /120 FPS gaps above 1½ intervals/)
  assert.match(same, /Starting frame budget/)
  assert.ok(!same.includes('private-name'))
  assert.ok(!comparisonCsv(run(30), run(40)).includes('gaps above 1½'))
})
