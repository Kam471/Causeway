import assert from 'node:assert/strict'
import { test } from 'node:test'
import { evaluateSwitchGuard, isRtx50Gpu } from '../src/switch-guard.ts'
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

test('detects RTX 50 GPUs accurately', () => {
  assert.equal(isRtx50Gpu('NVIDIA GeForce RTX 5090'), true)
  assert.equal(isRtx50Gpu('NVIDIA GeForce RTX 5070 Ti'), true)
  assert.equal(isRtx50Gpu('NVIDIA GeForce RTX 4090'), false)
  assert.equal(isRtx50Gpu('AMD Radeon RX 7900 XTX'), false)
  assert.equal(isRtx50Gpu(null), false)
})

test('flags RT Ultra + DLSS-RR, Twin Skip + RR, and Beer RR + Alias Share conflicts with fixes', () => {
  const switches = [
    sw('LARP_UPSCALER', true, '"dlss-rr"'),
    sw('LARP_RR_RAW', true, '"1"'),
    sw('LARP_RT_ULTRA', true, '"crisp"'),
    sw('LARP_TWIN_SKIP', true, '"1"'),
    sw('LARP_ALIAS_SHARE', true, '"1"'),
  ]
  const report = evaluateSwitchGuard(switches)
  assert.equal(report.conflictCount, 3)
  assert.deepEqual(report.findings.find(f => f.id === 'rt-ultra-rr')?.fix?.ops, [
    { name: 'LARP_RT_ULTRA', on: false },
  ])
  assert.deepEqual(report.findings.find(f => f.id === 'twin-skip-rr')?.fix?.ops, [
    { name: 'LARP_TWIN_SKIP', on: false },
  ])
  assert.deepEqual(report.findings.find(f => f.id === 'alias-share-rr-raw')?.fix?.ops, [
    { name: 'LARP_ALIAS_SHARE', on: true, val: '"0"' },
  ])
})

test('warns on AVX2 copy off disabling SAFECOPY_NT, reactive mismatch, and 4x FG on non-RTX-50', () => {
  const switches = [
    sw('LARP_VODKA_AVX2_COPY', true, '"0"'),
    sw('LARP_SAFECOPY_NT', false, '"0"'),
    sw('LARP_DLSS_PRESET', true, '"K"'),
    sw('LARP_DLSS_REACTIVE', true, '"1"'),
    sw('LARP_FRAME_GENERATION', true, '"4"'),
    sw('LARP_HDR', true, '"1"'),
    sw('LARP_SHARPEN_HDR_SAFE', false, '"0"'),
    sw('LARP_SHARPENING', true, '"0.5"'),
  ]
  const report = evaluateSwitchGuard(switches, { gpuName: 'NVIDIA GeForce RTX 4080' })
  assert.equal(report.conflictCount, 0)
  assert.equal(report.warnCount, 3)
  assert.ok(report.findings.some(f => f.id === 'avx2-copy-disables-nt'))
  assert.ok(report.findings.some(f => f.id === 'dlss-reactive-mismatch'))
  assert.ok(report.findings.some(f => f.id === 'mfg-4x-non-blackwell'))
  assert.ok(report.findings.some(f => f.id === 'sharpen-hdr-safe' && f.severity === 'info'))
})

test('does not warn on 4x FG on RTX 50 GPU and reports positive synergies', () => {
  const switches = [
    sw('LARP_UPSCALER', true, '"dlss-rr"'),
    sw('LARP_RR_RAW', true, '"1"'),
    sw('LARP_ALIAS_SHARE', true, '"0"'),
    sw('LARP_FRAME_GENERATION', true, '"4"'),
    sw('LARP_HDR', true, '"1"'),
    sw('LARP_HDR_AUTO', false, '"0"'),
    sw('LARP_FED_DIRECT', false, '"auto"'),
    sw('LARP_BUFFER_RADIX', false, '"0"'),
    sw('LARP_DS_HAPTICS', true, '"1"'),
    sw('LARP_DS_BT_HAPTICS', false, '"0"'),
    sw('LARP_DS_BT_BUFFER_MS', true, '"64"'),
  ]
  const report = evaluateSwitchGuard(switches, { gpuName: 'NVIDIA GeForce RTX 5080' })
  assert.equal(report.conflictCount, 0)
  assert.equal(report.warnCount, 0)
  assert.deepEqual(
    report.synergies.map(s => s.id),
    ['beer-rr-dlss-rr', 'hdr-auto', 'ds-low-latency-bt'],
  )

  const report12g = evaluateSwitchGuard(switches, { gpuName: 'NVIDIA GeForce RTX 4070', vramMb: 12288 })
  assert.ok(report12g.synergies.some(s => s.id === 'rebar-radix'))

  const report24g = evaluateSwitchGuard(switches, { gpuName: 'NVIDIA GeForce RTX 4090', vramMb: 24576 })
  assert.ok(!report24g.synergies.some(s => s.id === 'rebar-radix'))
})

test('warns on LARP_COPY_SLABS="verify" with 1-click fix to "1"', () => {
  const report = evaluateSwitchGuard([sw('LARP_COPY_SLABS', true, '"verify"')])
  const finding = report.findings.find(f => f.id === 'copy-slabs-verify')
  assert.ok(finding)
  assert.equal(finding.severity, 'warn')
  assert.deepEqual(finding.fix?.ops, [{ name: 'LARP_COPY_SLABS', on: true, val: '"1"' }])

  const clean = evaluateSwitchGuard([sw('LARP_COPY_SLABS', true, '"1"')])
  assert.ok(!clean.findings.some(f => f.id === 'copy-slabs-verify'))
})

test('gates rebar-radix synergy on VRAM < 16 GiB when LARP_FED_DIRECT is auto/unset, and allows explicit all', () => {
  const base = [sw('LARP_FED_DIRECT', false, '"auto"'), sw('LARP_BUFFER_RADIX', false, '"0"')]
  assert.equal(evaluateSwitchGuard(base, { vramMb: 16384 }).synergies.some(s => s.id === 'rebar-radix'), false)
  assert.equal(evaluateSwitchGuard(base, { vramMb: 15900 }).synergies.some(s => s.id === 'rebar-radix'), true)
  const explicitAll = [sw('LARP_FED_DIRECT', true, '"all"'), sw('LARP_BUFFER_RADIX', false, '"0"')]
  assert.equal(evaluateSwitchGuard(explicitAll, { vramMb: 24576 }).synergies.some(s => s.id === 'rebar-radix'), true)
})
