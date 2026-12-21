import assert from 'node:assert/strict'
import { test } from 'node:test'
import {
  presetButtonsHtml,
  presetHint,
  presetPreviewHtml,
  presetRestoreButtonHtml,
  presetRows,
  previewPickerHtml,
} from '../src/hardware-presets.ts'
import type { HardwarePresetPreview, HardwarePresetView, Snapshot, SwitchView, SwitchValue } from '../src/types.ts'

const value = (on: boolean, val: string): SwitchValue => ({ on, val })
const sw = (name: string, def: SwitchValue, eff: SwitchValue): SwitchView => ({
  name, note: '', section: '', lines: [], def, eff, overridden: def.on !== eff.on || def.val !== eff.val,
})

const switches: SwitchView[] = [
  sw('LARP_UPSCALER', value(false, '"dlss-rr"'), value(true, '"dlss-rr"')),
  sw('LARP_UPSCALER_SCALE', value(true, '"0.5"'), value(true, '"0.66666667"')),
  sw('LARP_FRAME_GENERATION', value(false, '"4"'), value(true, '"2"')),
  sw('LARP_REFLEX_LIKE', value(false, '"0"'), value(false, '"0"')),
]

const presets: HardwarePresetView[] = [
  { id: 'ps5_pro', label: 'PS5 Pro', tag: '12-16 GB', summary: 'Ray Reconstruction', active: false },
  { id: 'high_end', label: 'High End PC', tag: 'RTX 4080', summary: 'Ultra', active: false },
  { id: 'low_end', label: 'Low End', tag: '6 GB', summary: 'Series S', active: true },
  { id: 'beer-rr', label: 'Beer RR', tag: 'RTX · Raw reflections', summary: 'Beer RR raw reflections with DLSS Ray Reconstruction', active: false },
]

const snapshot = {
  reviewKey: 'rev', frameRate: '30', seriesS: false, intro: false, profiles: [], switches,
  hardwarePresets: presets, presetRestore: 'Low End',
  iniShadows: { path: 'settings.ini', stamp: 'ini-1', rows: [] },
} as unknown as Snapshot

const preview = (over: Partial<HardwarePresetPreview> = {}): HardwarePresetPreview => ({
  id: 'ps5_pro', label: 'PS5 Pro', tag: '12-16 GB', summary: 'Ray Reconstruction',
  switches: [
    { name: 'LARP_UPSCALER', before: { on: false, val: '"dlss-rr"' }, after: { on: true, val: '"dlss-rr"' }, pinned: true },
    { name: 'LARP_UPSCALER_SCALE', before: { on: true, val: '"0.5"' }, after: { on: true, val: '"0.66666667"' }, pinned: true },
  ],
  settings: [
    { key: 'reflex', label: 'NVIDIA Reflex', before: null, after: 'boost' },
    { key: 'upscaler_mode', label: 'Upscaler mode', before: 'performance', after: 'quality' },
  ],
  skipped: 0, seriesSBefore: false, seriesSAfter: false, capBefore: '30', capAfter: '',
  settingsAvailable: true, settingsNote: null, iniStamp: 'ini-1', blocked: null, active: false,
  ...over,
})

test('preset rows explain switch, game setting, console and cap changes with real labels', () => {
  const rows = presetRows(snapshot, preview({
    seriesSBefore: false, seriesSAfter: true, capBefore: '60', capAfter: '30',
  }))
  assert.deepEqual(rows.slice(0, 2).map(r => [r.label, r.before, r.after]), [
    ['Base FPS cap', '60 FPS', '30 FPS'],
    ['Console', 'Series X', 'Series S'],
  ])
  const upscaler = rows.find(r => r.name === 'LARP_UPSCALER')!
  assert.equal(upscaler.label, 'Upscaler')
  assert.equal(upscaler.before, 'Auto')
  assert.equal(upscaler.after, 'Ray Reconstruction')
  const scale = rows.find(r => r.name === 'LARP_UPSCALER_SCALE')!
  assert.equal(scale.label, 'Render scale')
  assert.equal(scale.before, '0.5 x')
  assert.equal(scale.after, '0.66666667 x')
  const reflex = rows.find(r => r.name === 'reflex')!
  assert.deepEqual([reflex.label, reflex.before, reflex.after, reflex.note], ['NVIDIA Reflex', 'Default', 'boost', 'In-game setting'])
})

test('preset buttons are one-click controls that mark the active preset and skip unavailable data', () => {
  const html = presetButtonsHtml(presets, String, false)
  assert.match(html, /data-hw-preset="ps5_pro" aria-pressed="false"/)
  assert.match(html, /data-hw-preset="low_end" aria-pressed="true" disabled/)
  assert.match(html, /data-hw-preset="beer-rr" aria-pressed="false"/)
  assert.match(html, /title="Beer RR raw reflections with DLSS Ray Reconstruction\nRTX · Raw reflections"/)
  assert.match(html, /title="Ray Reconstruction\n12-16 GB"/)
  assert.match(presetButtonsHtml(presets, String, false, 'ps5_pro'), /data-hw-preset="ps5_pro"[^>]*disabled[^>]*>PS5 Pro\.\.\./)
  assert.match(presetButtonsHtml(presets, String, true), /data-hw-preset="ps5_pro"[^>]*disabled/)
  assert.equal(presetButtonsHtml([], String, false), '')
  assert.equal(presetHint(snapshot), 'Low End active · 6 GB')
  assert.match(presetRestoreButtonHtml('Low End', String, false), /data-action="hw-restore"/)
  assert.match(presetRestoreButtonHtml('Low End', String, true), /data-action="hw-restore"[^>]*disabled/)
})

test('preset preview shows current and target values, warnings and a disabled apply when blocked', () => {
  const html = presetPreviewHtml(snapshot, preview({ skipped: 2, settingsNote: 'No settings.ini yet.' }), String, false)
  assert.match(html, /4 changes/)
  assert.match(html, /2 unavailable switches will be skipped/)
  assert.match(html, /No settings\.ini yet\./)
  assert.match(html, /settings\.ini is backed up before applying/)
  assert.match(html, /data-hw-apply="ps5_pro">Apply PS5 Pro/)
  const blocked = presetPreviewHtml(snapshot, preview({ blocked: 'Close the game first.' }), String, true, true)
  assert.match(blocked, /Close the game first\./)
  assert.match(blocked, /data-hw-apply="ps5_pro" disabled>Applying\.\.\./)
  const active = presetPreviewHtml(snapshot, preview({ active: true, switches: [], settings: [] }), String, false)
  assert.match(active, /already active/)
  assert.match(active, /data-hw-apply="ps5_pro" disabled>Already applied/)
  const picker = previewPickerHtml(presets, 'ps5_pro', String, false)
  assert.equal(picker.match(/data-hw-pick=/g)?.length, 4)
  assert.match(picker, /data-hw-pick="beer-rr"[^>]*>Beer RR/)
  const beer = presetPreviewHtml(snapshot, preview({
    id: 'beer-rr',
    label: 'Beer RR',
    tag: 'RTX · Raw reflections',
    summary: 'Beer RR raw reflections with DLSS Ray Reconstruction',
  }), String, false)
  assert.match(beer, /Beer RR raw reflections with DLSS Ray Reconstruction/)
  assert.match(beer, /data-hw-apply="beer-rr">Apply Beer RR/)
})
