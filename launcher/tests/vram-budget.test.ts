import assert from 'node:assert/strict'
import { test } from 'node:test'
import { estimateVramBudget } from '../src/vram-budget.ts'
import type { SwitchView } from '../src/types.ts'

function sw(name: string, on: boolean, val: string): SwitchView {
  return {
    name,
    note: '',
    section: '',
    lines: [{ index: 0, off: !on, val, note: '' }],
    def: { on: false, val },
    eff: { on, val },
    overridden: on,
  }
}

test('estimates comfortable VRAM headroom on a 16 GB card at 1440p', () => {
  const b = estimateVramBudget([
    sw('LARP_RESOLUTION', true, '"2560x1440"'),
    sw('LARP_UPSCALER_SCALE', true, '"0.58"'),
    sw('LARP_RAY_TRACING', true, '"reduced"'),
    sw('LARP_FRAME_GENERATION', true, '"2"'),
    sw('LARP_KEPT_MIPS_MB', true, '"512"'),
  ], 16384)
  assert.equal(b.detected, true)
  assert.equal(b.status, 'ok')
  assert.ok(b.freeGb > 3)
  assert.equal(b.segments.length, 5)
  assert.equal(Math.round((b.baseGb + b.rtRrGb + b.fgGb + b.keptMipsGb) * 100) / 100, b.usedGb)
})

test('detects over-budget VRAM on an 8 GB card with heavy settings', () => {
  const b = estimateVramBudget([
    sw('LARP_RESOLUTION', true, '"3840x2160"'),
    sw('LARP_UPSCALER_SCALE', true, '"0.67"'),
    sw('LARP_UPSCALER', true, '"dlss-rr"'),
    sw('LARP_RR_RAW', true, '"1"'),
    sw('LARP_ALIAS_SHARE', true, '"0"'),
    sw('LARP_RAY_TRACING', true, '"full"'),
    sw('LARP_RT_PRESET', true, '"ultra"'),
    sw('LARP_FRAME_GENERATION', true, '"4"'),
    sw('LARP_KEPT_MIPS_MB', true, '"2048"'),
  ], 8192)
  assert.equal(b.status, 'over')
  assert.equal(b.freeGb, 0)
  assert.ok(b.usedGb > b.budgetGb)
})

test('falls back safely when VRAM is undetected', () => {
  const b = estimateVramBudget([], null)
  assert.equal(b.detected, false)
  assert.ok(b.budgetGb > 14)
  assert.equal(b.fgGb, 0)
  assert.equal(b.copySlabsMb, 1024)
  assert.equal(b.directSlabMb, 0)
})

test('includes LARP_COPY_SLABS_CARD_MB, directslab under 16 GiB, and primary screen resolution fallback', () => {
  const base1080 = estimateVramBudget([sw('LARP_COPY_SLABS_CARD_MB', true, '"512"')], 12288, { width: 1920, height: 1080 })
  assert.equal(base1080.copySlabsMb, 512)
  assert.equal(base1080.directSlabMb, 64)

  const default24g = estimateVramBudget([], 24576, { width: 1920, height: 1080 })
  assert.equal(default24g.copySlabsMb, 1024)
  assert.equal(default24g.directSlabMb, 0)

  const bigScreen = estimateVramBudget([], 24576, { width: 3840, height: 2160 })
  assert.ok(bigScreen.baseGb > default24g.baseGb)
})
