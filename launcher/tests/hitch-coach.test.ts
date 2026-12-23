import assert from 'node:assert/strict'
import { test } from 'node:test'
import { diagnoseHitches } from '../src/hitch-coach.ts'
import type { SessionRecap } from '../src/recap.ts'

function baseRecap(overrides: Partial<SessionRecap> = {}): SessionRecap {
  return {
    sourceName: 'play.log',
    exists: true,
    started: '2026-12-22T12:00:00Z',
    ended: '2026-12-22T12:05:00Z',
    seconds: 300,
    outcome: 'clean',
    cleanEnd: true,
    errors: 0,
    warns: 0,
    firstError: '',
    lines: 100,
    resolution: '2560x1440',
    upscaler: 'DLSS',
    upscalerScale: '0.67',
    hdr: 'on',
    rayTracing: 'full',
    fpsMedian: 55,
    fpsLow: 38,
    fgPresentedEachLast: 2,
    fgPresentedEachMax: 2,
    fgResult39Lines: 0,
    fgResult39Episodes: 0,
    fgPausedLines: 0,
    frameWarpWarped: 0,
    warpOrbit: null,
    warpStickPitch: null,
    warpEdgePad: null,
    distortionField: 'not_seen',
    distortionLines: 0,
    rrFallbacks: 0,
    hitches: 0,
    ...overrides,
  }
}

test('returns empty array when no session exists', () => {
  assert.deepEqual(diagnoseHitches({ recap: baseRecap({ exists: false }) }), [])
})

test('ranks Confirmed VRAM exhaustion above Watch cards and caps at 2', () => {
  const cards = diagnoseHitches({
    recap: baseRecap({
      fgResult39Episodes: 2,
      fgResult39Lines: 4,
      perf: {
        busyMs: 60000, generatingTargetMs: 60000, singleMs: 4000, longestSingleMs: 4000,
        overMs: 10000, singleOverMs: 2000, lowestMarginMib: -320, baseFps: 50,
        reportedFps: 90, p95Ms: 25, p99Ms: 35, frames: 3000, startOffset: 0, binWidth: 30, bands: [],
      },
      rrFallbacks: 5,
    }),
    pad: 'retry',
    otherVramApps: 1,
  })
  assert.equal(cards.length, 2)
  assert.equal(cards[0].id, 'vram-pressure')
  assert.equal(cards[0].confidence, 'Confirmed')
  assert.equal(cards[0].action?.kind, 'check-gpu-apps')
  assert.equal(cards[1].id, 'pad-bt-hitch')
  assert.equal(cards[1].confidence, 'Likely')
})

test('suggests preparing shaders on severe hitch burst with healthy VRAM', () => {
  const cards = diagnoseHitches({
    recap: baseRecap({
      hitches: 8,
      longestHitchMs: 420,
      memoryTrail: {
        reports: 4, firstUsed: 10000, lastUsed: 10200,
        tightest: { used: 10500, budget: 14000, tracked: 9000, free: 3500, kept: 500, shared: 100, sharedBudget: 16000 },
      },
    }),
  })
  assert.equal(cards.length, 1)
  assert.equal(cards[0].id, 'shader-compile-spike')
  assert.equal(cards[0].action?.kind, 'prepare-shaders')
})

test('adds diagnostic tips for copy-slabs verify mode and frequent FG continuity resets', () => {
  const cards = diagnoseHitches({
    recap: baseRecap({ fgResumeResets: 12, fgGapResets: 6 }),
    copySlabsVerify: true,
  })
  assert.equal(cards.length, 2)
  assert.equal(cards[0].id, 'fg-continuity-resets')
  assert.equal(cards[1].id, 'copy-slabs-verify')
})
