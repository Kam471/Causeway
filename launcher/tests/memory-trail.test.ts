import { test } from 'node:test'
import assert from 'node:assert/strict'
import { memoryFacts, memoryTrail, memoryTrailLine, type MemoryTrail } from '../src/memory-trail.ts'

function data(): MemoryTrail {
  return {
    reports: 7, firstUsed: 10923, lastUsed: 12807,
    tightest: {
      used: 13450, budget: 13210, tracked: 9240, free: 1038, kept: 2100, shared: 1020, sharedBudget: 16270,
    },
  }
}

test('local totals already include free space and kept mips', () => {
  const d = data()
  const c = memoryFacts(d)!
  assert.equal(c.residual, 4210)
  assert.equal(c.change, 1884)
  assert.equal(c.margin, -240)
  assert.match(memoryTrail(d), /≈ 4,210 MiB/)
  assert.match(memoryTrailLine(d), /240 MiB over budget/)
  assert.match(memoryTrail(d), /10,923 → 12,807 MiB/)
  d.tightest.tracked = 16000
  assert.equal(memoryFacts(d)?.residual, null)
  assert.match(memoryTrail(d), /Unavailable/)
})

test('older runs and invalid or unpaired memory snapshots do not show invented data', () => {
  assert.equal(memoryTrail(), '')
  assert.equal(memoryTrailLine(), '')
  for (const n of [0, -1, Infinity, 4.2, 5e6, '<b>' as unknown as number]) {
    const d = data()
    d.tightest.budget = n
    assert.equal(memoryTrail(d), '')
    assert.equal(memoryTrailLine(d), '')
  }
  const d = data()
  d.reports = 1
  assert.equal(memoryTrail(d), '')
  d.firstUsed = d.lastUsed = d.tightest.used
  assert.ok(!memoryTrail(d).includes('First to last'))
  assert.match(memoryTrail(d), /1 VRAM snapshot /)
})
