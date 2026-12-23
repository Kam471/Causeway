// Auto settings, the pick: `node --test tests/autoset.test.ts` (Node 22.18+ strips the types).

import assert from 'node:assert/strict'
import { test } from 'node:test'

import { META } from '../src/features.ts'
import {
  AUTO_SWITCHES,
  CAP_KEY,
  NOT_NVIDIA_NOTE,
  REFLEX_NOTE,
  WHY,
  changesOnly,
  detectedText,
  pickFrameCap,
  pickNotes,
  pickProfile,
  reviewedChanges,
} from '../src/autoset-pick.ts'
import type { Detected, Series, Vendor } from '../src/autoset-pick.ts'

test('a review edits only checked names still in the current plan, with a separate cap', () => {
  const ops = [{ name: 'LARP_FRAME_GENERATION', on: true, val: '"4"' }, { name: 'LARP_ULTRAWIDE_HUD', on: false }]
  const selected = new Set(['LARP_ULTRAWIDE_HUD', 'LARP_UPSCALER'])
  assert.deepEqual(reviewedChanges(ops, 60, selected), { ops: [ops[1]], fps: null, count: 1 })
  selected.add(CAP_KEY)
  assert.deepEqual(reviewedChanges(ops, 60, selected), { ops: [ops[1]], fps: 60, count: 2 })
  assert.deepEqual(reviewedChanges([], 30, selected), { ops: [], fps: 30, count: 1 })
  assert.deepEqual(reviewedChanges([], null, selected), { ops: [], fps: null, count: 0 })
  assert.deepEqual(reviewedChanges(ops, 60, new Set()), { ops: [], fps: null, count: 0 })
  for (const message of [...Object.values(WHY), REFLEX_NOTE]) assert.doesNotMatch(message, /\d+\s*(%|FPS|ms)/)
})

const pc = (name: string, vendor: Vendor, series: Series, gb: number, w: number, h: number, cores = 8): Detected => ({
  gpu: { name, vendor, vramMb: gb * 1024, series },
  cores,
  threads: cores * 2,
  ramMb: 32 * 1024,
  width: w,
  height: h,
  refresh: 144,
})

const ALL = [...AUTO_SWITCHES, 'LARP_REFLEX_SLEEP']

test('unsupported desktop modes leave output size and HUD alone, including in remote sessions', () => {
  const select = (w: number, h: number, wide: boolean) => pickProfile(
    pc('RTX 5070 Ti', 'nvidia', 'rtx50', 16, w, h), wide ? [...ALL, 'LARP_CARD_COPY_INDEX'] : ALL,
  ).filter(o => o.name === 'LARP_RESOLUTION' || o.name === 'LARP_ULTRAWIDE_HUD')
  assert.deepEqual(select(1024, 768, true), [])
  assert.deepEqual(select(3840, 1080, false), [])
  assert.deepEqual(select(1366, 768, false), [])
  assert.equal(select(3840, 1080, true)[0].val, '"3840x1080"')
  assert.equal(select(2560, 1080, true).length, 2)
})
const byName = (ops: ReturnType<typeof pickProfile>) => Object.fromEntries(ops.map(o => [o.name, o.on ? o.val : 'off']))

test('every switch the pick sets is a known feature', () => {
  for (const n of AUTO_SWITCHES) assert.ok(n in META, n)
})

test('rtx 5070 ti at 32:9: 4x frames, fast rt, model k, half scale for the wide screen', () => {
  const d = pc('NVIDIA GeForce RTX 5070 Ti', 'nvidia', 'rtx50', 16, 5120, 1440, 20)
  assert.deepEqual(byName(pickProfile(d, ALL)), {
    LARP_RESOLUTION: '"5120x1440"',
    LARP_ULTRAWIDE_HUD: '"1"',
    LARP_FRAME_GENERATION: '"4"',
    LARP_RT_PRESET: '"fast"',
    LARP_DLSS_PRESET: '"K"',
    LARP_UPSCALER_SCALE: '"0.5"',
  })
  assert.equal(pickFrameCap(d), 60)
  assert.equal(detectedText(d), 'RTX 5070 Ti, 16 GB, 5120x1440, 32:9')
  assert.deepEqual(pickNotes(d), [REFLEX_NOTE])
})

test('rtx 3060 8 gb at 16:9: no frame generation, fast rt, half scale, 30 fps', () => {
  const d = pc('NVIDIA GeForce RTX 3060', 'nvidia', 'rtx30', 8, 1920, 1080, 6)
  assert.deepEqual(byName(pickProfile(d, ALL)), {
    LARP_RESOLUTION: '"1920x1080"',
    LARP_ULTRAWIDE_HUD: 'off',
    LARP_FRAME_GENERATION: 'off',
    LARP_RT_PRESET: '"fast"',
    LARP_UPSCALER_SCALE: '"0.5"',
    LARP_RAY_TRACING: '"reduced"',
    LARP_KEPT_MIPS_MB: 'off',
  })
  assert.equal(pickFrameCap(d), 30)
})

test('gtx 1660: no frame generation, no ray reconstruction, 30 fps', () => {
  const d = pc('NVIDIA GeForce GTX 1660 SUPER', 'nvidia', 'gtx', 6, 1920, 1080, 6)
  const ops = byName(pickProfile(d, ALL))
  assert.equal(ops.LARP_FRAME_GENERATION, 'off')
  assert.equal(ops.LARP_UPSCALER, 'off')
  assert.equal(ops.LARP_RT_PRESET, '"fast"')
  assert.equal(ops.LARP_UPSCALER_SCALE, '"0.5"')
  assert.equal(ops.LARP_DLSS_PRESET, undefined)
  assert.equal(pickFrameCap(d), 30)
})

test('amd 7800 xt at 21:9: frame generation and ray reconstruction off, a note', () => {
  const d = pc('AMD Radeon RX 7800 XT', 'amd', '', 16, 3440, 1440, 8)
  assert.deepEqual(byName(pickProfile(d, ALL)), {
    LARP_RESOLUTION: '"3440x1440"',
    LARP_ULTRAWIDE_HUD: '"1"',
    LARP_FRAME_GENERATION: 'off',
    LARP_RT_PRESET: '"fast"',
    LARP_UPSCALER_SCALE: '"0.58"',
    LARP_UPSCALER: 'off',
  })
  assert.equal(pickFrameCap(d), 60)
  assert.equal(pickNotes(d)[0], NOT_NVIDIA_NOTE)
  assert.equal(detectedText(d), 'Radeon RX 7800 XT, 16 GB, 3440x1440, 21:9')
})

test('a big rtx 40 keeps the daily rt and gets 2x frames and 0.67 at 1440p', () => {
  const d = pc('NVIDIA GeForce RTX 4080 SUPER', 'nvidia', 'rtx40', 16, 2560, 1440, 8)
  const ops = byName(pickProfile(d, ALL))
  assert.equal(ops.LARP_RT_PRESET, undefined)
  assert.equal(ops.LARP_FRAME_GENERATION, '"2"')
  assert.equal(ops.LARP_UPSCALER_SCALE, '"0.67"')
  assert.equal(pickProfile(pc('NVIDIA GeForce RTX 4070', 'nvidia', 'rtx40', 12, 2560, 1440), ALL).find(o => o.name === 'LARP_UPSCALER_SCALE')?.val, '"0.58"')
  // a 12 GB card gets a 1 GiB kept-mip cap instead of the daily 2 GiB meant for 16 GB cards
  assert.equal(pickProfile(pc('NVIDIA GeForce RTX 4070', 'nvidia', 'rtx40', 12, 2560, 1440), ALL).find(o => o.name === 'LARP_KEPT_MIPS_MB')?.val, '"1024"')
})

test('only switches the script has are set, and unchanged ones are left out', () => {
  const d = pc('NVIDIA GeForce RTX 5070 Ti', 'nvidia', 'rtx50', 16, 5120, 1440, 20)
  assert.deepEqual(pickProfile(d, ['LARP_DLSS_PRESET']).map(o => o.name), ['LARP_DLSS_PRESET'])
  const ops = pickProfile(d, ALL)
  const now = {
    LARP_RESOLUTION: { on: true, val: '"5120x1440"' },
    LARP_ULTRAWIDE_HUD: { on: true, val: '"1"' },
    LARP_FRAME_GENERATION: { on: true, val: '"4"' },
    LARP_RT_PRESET: { on: true, val: '"fast"' },
    LARP_DLSS_PRESET: { on: true, val: '"K"' },
    LARP_UPSCALER_SCALE: { on: true, val: '"0.5"' },
  }
  assert.deepEqual(changesOnly(ops, now), [])
  assert.deepEqual(changesOnly(ops, { ...now, LARP_DLSS_PRESET: { on: false, val: '"K"' } }).map(o => o.name), ['LARP_DLSS_PRESET'])
})

test('auto settings leaves the FSR version and exposure rows alone', () => {
  const amd = pc('AMD Radeon RX 7800 XT', 'amd', '', 16, 3440, 1440, 8)
  const nv = pc('NVIDIA GeForce RTX 5070 Ti', 'nvidia', 'rtx50', 16, 5120, 1440, 20)
  const all = [...AUTO_SWITCHES, 'LARP_FSR_VERSION', 'LARP_FSR_AUTO_EXPOSURE', 'LARP_FSR_PRE_EXPOSURE']
  for (const d of [amd, nv]) {
    assert.ok(pickProfile(d, all).every(o => !o.name.startsWith('LARP_FSR_')), 'no automatic FSR version or exposure ops')
  }
  assert.equal(pickNotes(amd)[0], NOT_NVIDIA_NOTE)
  assert.match(NOT_NVIDIA_NOTE, /FSR/)
  assert.match(NOT_NVIDIA_NOTE, /version\/exposure untested/)
})

test('the words are short, start with a capital or a digit and have no dashes', () => {
  for (const t of [...Object.values(WHY), REFLEX_NOTE, NOT_NVIDIA_NOTE]) {
    assert.match(t, /^[A-Z0-9]/)
    assert.ok(!/[–—]/.test(t))
    assert.ok(t.length <= 80)
  }
})
