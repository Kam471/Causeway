import test from 'node:test'
import assert from 'node:assert/strict'
import { category, caution, changed, edits, isBoolChoice, menuLabel, pick, ratePreview, resolveDefault, visible, type MenuChoice } from '../src/f10-choices.ts'

const cap: MenuChoice = { key: 'frame_rate', label: 'Frame-rate cap', variable: 'LARP_FRAME_RATE', choices: ['30','40','60'], selected: '40', repeated: false }
const mouse: MenuChoice = { key: 'mouse_speed', label: 'Mouse speed', variable: null, choices: ['50%', '100%'], selected: 'default', repeated: false }
const unknown: MenuChoice = { key: 'upscaler', label: 'Upscaler', variable: 'LARP_UPSCALER', choices: ['off','dlss','fsr'], selected: null, repeated: true }
const rows = [cap, mouse, unknown]

test('F10 drafts contain only distinct supported changes in menu order', () => {
  const draft = new Map<string,string>()
  pick(mouse, draft, '100%')
  pick(cap, draft, 'default')
  pick(unknown, draft, 'other')
  assert.deepEqual(edits(rows, draft), [{key:'frame_rate',value:'default'},{key:'mouse_speed',value:'100%'}])
  assert.equal(changed(unknown, draft), false)
  pick(cap, draft, '40')
  pick(mouse, draft, 'default')
  pick(unknown, draft, 'dlss')
  assert.deepEqual(edits(rows, draft), [{key:'upscaler', value:'dlss'}])
  pick(unknown, draft, '')
  assert.deepEqual(edits(rows, draft), [])
  draft.set('upscaler','fsr\nbad')
  draft.set('unknown','not allowed')
  assert.deepEqual(edits(rows,draft),[])
})

test('F10 search covers names, menu choices and groups while preserving the pending list', () => {
  const draft = new Map<string,string>()
  assert.deepEqual(visible(rows,draft,'All','  larp_frame_rate   60 '),[cap])
  assert.deepEqual(visible(rows,draft,'All','FSR'),[unknown])
  assert.deepEqual(visible(rows,draft,'Controls','mouse'),[mouse])
  assert.deepEqual(visible(rows,draft,'Overrides',''),[cap,unknown])
  pick(cap,draft,'60')
  assert.deepEqual(visible(rows,draft,'Picture','60'),[])
  assert.deepEqual(visible(rows,draft,'Changes',''),[cap])
  assert.equal(category('reflex'),'Display')
  assert.equal(menuLabel('resolution','5120x1440'),'5120 × 1440')
  assert.equal(menuLabel('frame_generation','4x'),'4×')
  assert.equal(menuLabel('reflex','default'),'Game default')
  assert.match(caution('upscaler_mode','native'),/memory/)
  assert.match(caution('mouse_speed',null),/outside/)
  assert.equal(caution('mouse_speed','default'),'')
})

test('base and generated targets follow edits and resets, never guess unknowns', () => {
  const multi: MenuChoice = { ...cap, key: 'frame_generation', choices: ['off','2x','3x','4x'], selected: '3x' }
  const draft = new Map<string,string>()
  const pair = [cap, multi]
  const output = { cap: '30', multiplier: '4', upscaler: 'dlss', generator: 'streamline', screen: {width: 1920, height: 1080, refresh: 120} }
  const hint = () => ratePreview(pair, draft, output).budget
  assert.match(hint(), /25.0 ms.*120 FPS at 3×/)
  pick(cap, draft, '60')
  assert.match(hint(), /16.7 ms.*180 FPS.*120 Hz/)
  pick(cap, draft, 'default')
  pick(multi, draft, 'default')
  assert.match(hint(), /33.3 ms.*120 FPS at 4×/)
  assert.match(ratePreview(pair, draft, { ...output, generator: 'fsr' }).warning, /up to 2×/)
  assert.match(ratePreview(pair, draft, { ...output, upscaler: 'off' }).warning, /stay at 1×/)
  pick(multi, draft, 'off')
  assert.doesNotMatch(hint(), /Up to/)
  assert.equal(ratePreview([{...cap, selected:null}], new Map(), output).budget, '')
  assert.equal(visible(rows, new Map(), 'All', 'base fps')[0], cap)
  assert.match(menuLabel('frame_generator','dlss'), /Direct NGX/)
})

test('resolveDefault turns opaque defaults into explicit On/Off or launcher labels', () => {
  const boolRow: MenuChoice = { key: 'first_person', label: 'First person', variable: 'LARP_FIRST_PERSON', defaultVal: 'off', choices: ['off', 'on'], selected: 'default', repeated: false }
  assert.equal(isBoolChoice(boolRow), true)
  assert.deepEqual(resolveDefault(boolRow, ''), { token: 'off', label: 'Off (default)', source: 'layer' })
  assert.deepEqual(resolveDefault(boolRow, '1'), { token: 'on', label: 'On (launcher)', source: 'launcher' })
  const multiRow: MenuChoice = { key: 'ray_tracing', label: 'Ray tracing', variable: 'LARP_RAY_TRACING', defaultVal: 'full', choices: ['off', 'reduced', 'full'], selected: 'default', repeated: false }
  assert.equal(isBoolChoice(multiRow), false)
  assert.deepEqual(resolveDefault(multiRow, ''), { token: 'full', label: 'Full (default)', source: 'layer' })
  assert.deepEqual(resolveDefault(multiRow, 'reduced'), { token: 'reduced', label: 'Reduced (launcher)', source: 'launcher' })
  const fieldRow: MenuChoice = { key: 'motion_blur', label: 'Motion blur', variable: null, defaultVal: null, choices: ['off', 'on'], selected: 'default', repeated: false }
  assert.deepEqual(resolveDefault(fieldRow, ''), { token: null, label: 'Game default', source: 'game' })
})
