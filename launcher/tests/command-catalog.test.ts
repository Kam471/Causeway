// Exercise Ctrl+K using the labels and hints that players see in the shipped script.
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { test } from 'node:test'

import { buildCommandIndex, paletteCurrentValue, searchCommands, shortSwitchName } from '../src/command.ts'
import { macControls, macKeys, macResults } from '../src/macos-index.ts'
import { featureOf, GROUPS, stateText } from '../src/features.ts'
import { parse } from './switch-fixture.ts'
import { framePaths, generatorNotice, savedGenerator, warpHint, warpSource } from '../src/frame-generation.ts'

test('F10 provider requests keep the launcher preference distinct from the runtime', () => {
  for (const [name, numeric, label] of [
    ['dlss', '1', 'NGX'], ['fsr', '2', 'FSR'], ['mvfg', '3', 'MVFG'], ['streamline', '4', 'Streamline'],
  ]) {
    assert.equal(savedGenerator(name.toUpperCase()), label)
    assert.equal(savedGenerator(' ' + numeric + ' '), label)
    assert.ok(generatorNotice('streamline', name).includes(label))
  }
  assert.equal(generatorNotice('ngx', undefined), '')
  assert.equal(savedGenerator('5'), null)
  assert.doesNotMatch(generatorNotice('streamline', '<img>'), /img/)
  assert.match(generatorNotice('ngx', 'Streamline'), /fall back to NGX/)
  assert.deepEqual(warpSource('streamline', '4', 'dlss'), ['ngx', 'dlss'])
  assert.deepEqual(warpSource('ngx', '1', '2'), [null, 'fsr'])
  assert.deepEqual(warpSource('streamline', 'streamline', 'MVFG'), [null, 'mvfg'])
  assert.deepEqual(warpSource(null, 'dlss', '4'), ['streamline', 'streamline'])
  assert.deepEqual(warpSource(null, 'fsr'), [null, 'fsr'])
})

const catalog = parse(readFileSync(new URL('../../package/play/bin/launch.ps1', import.meta.url), 'utf8'))
const index = buildCommandIndex(catalog.map(s => {
  const f = featureOf(s)
  return {
    name: s.name,
    label: f.label,
    hint: f.hint,
    section: GROUPS.find(g => g.id === f.group)?.label ?? s.section,
    currentValue: paletteCurrentValue(s.name, stateText(s, f, s.eff), s.eff.on),
  }
}), [])

test('a frame path alone selects the action and a specific setting stays a switch', () => {
  assert.equal(searchCommands(index, ' StreamLine ')[0]?.action, 'fg-streamline')
  assert.equal(searchCommands(index, 'NGX')[0]?.action, 'fg-ngx')
  assert.equal(searchCommands(index, 'ngx pacing')[0]?.switchName, 'LARP_NGX_PACING')
  assert.equal(searchCommands(index, 'streamline dir')[0]?.switchName, 'LARP_STREAMLINE_DIR')
})

test('every explicit switch name beats all of its neighbors with the real catalog', () => {
  assert.ok(catalog.length > 200)
  for (const { name } of catalog) {
    for (const query of [name, shortSwitchName(name)]) {
      assert.equal(searchCommands(index, query, 1)[0]?.switchName, name, query)
    }
  }
})

test('both frame paths are searchable and edit the same two lines, leaving the multiplier alone', () => {
  const gen = catalog.find(s => s.name === 'LARP_FRAME_GENERATOR')!
  const dir = catalog.find(s => s.name === 'LARP_STREAMLINE_DIR')!
  const start = framePaths(gen, dir, true)
  assert.equal(start.current, 'streamline')
  for (const key of ['ngx', 'streamline'] as const) {
    const hits = searchCommands(index, 'switch frame generation to ' + key)
    assert.equal(hits[0]?.action, 'fg-' + key)
    const ops = start.plans[key]!
    assert.deepEqual(ops.map(o => o.name), [gen.name, dir.name])
    const apply = (s: typeof gen, i: number) => ({ ...s, eff: { on: ops[i].on, val: ops[i].val ?? '' } })
    assert.equal(framePaths(apply(gen, 0), apply(dir, 1), true).current, key)
  }
  assert.deepEqual(start.plans.ngx, [
    { name: gen.name, on: false },
    { name: dir.name, on: true, val: "Join-Path $bin 'no-streamline'" },
  ])
})

test('other generators, incomplete scripts and missing runtimes do not light the wrong button', () => {
  const gen = catalog.find(s => s.name === 'LARP_FRAME_GENERATOR')!
  const dir = catalog.find(s => s.name === 'LARP_STREAMLINE_DIR')!
  const choose = (val: string) => ({ ...gen, eff: { on: true, val } })
  const direct = { ...dir, eff: { on: true, val: "Join-Path $bin 'no-streamline'" } }
  for (const val of ['"fsr"', '"MVFG"', '2', '3', '"custom"']) {
    assert.equal(framePaths(choose(val), direct, true).current, null)
    assert.equal(framePaths(choose(val), dir, true).current, null)
  }
  assert.equal(framePaths(choose('"dlss"'), direct, false).current, 'ngx')
  assert.equal(framePaths(choose('"dlss"'), dir, true).current, null)
  assert.equal(framePaths(gen, direct, true).current, null)
  assert.equal(framePaths(gen, dir, undefined).current, 'streamline')
  const missing = framePaths(gen, dir, false)
  assert.equal(missing.current, null)
  assert.equal(missing.plans.streamline, null)
  assert.ok(missing.plans.ngx)
  assert.match(missing.hint, /Add-ons/)
  assert.equal(framePaths(gen, undefined, true).plans.ngx, null)
  assert.equal(framePaths(undefined, dir, true).plans.streamline, null)
  const custom = framePaths(gen, { ...dir, lines: [] }, true)
  assert.equal(custom.plans.streamline, null)
  assert.equal(custom.current, null)
  assert.equal(custom.hint, custom.blocked.streamline)
})

test('Frame Warp hints observe both the generation path and the rollback setting', () => {
  assert.match(warpHint('ngx', '', '', true, true), /while NGX/)
  assert.match(warpHint('ngx', '', '', false, true), /Missing .*while NGX/)
  assert.match(warpHint(null, '2', '', true, true), /while FSR/)
  assert.match(warpHint(null, 'mvfg', '', true, false), /while MVFG/)
  assert.match(warpHint('streamline', '4', '', true, true), /Works with Streamline/)
  for (const value of ['off', 'NO', '0', 'false']) {
    assert.match(warpHint('streamline', '4', value, true, true), /only with frame generation off/)
  }
  assert.match(warpHint('streamline', '4', '', false, true), /Inactive/)
})

test('pasted names accept mixed case, whitespace and separators', () => {
  for (const query of [' LARP_UPSCALER_SCALE ', 'larp Upscaler scale', 'upscaler-scale']) {
    assert.equal(searchCommands(index, query)[0]?.switchName, 'LARP_UPSCALER_SCALE', query)
  }
  assert.equal(searchCommands(index, 'LARP_FRAME_GENERATION')[0]?.switchName, 'LARP_FRAME_GENERATION')
  assert.equal(searchCommands(index, 'LARP_FIRST_PERSON')[0]?.switchName, 'LARP_FIRST_PERSON')
  assert.equal(searchCommands(index, 'LARP_RAY_TRACING', 0).length, 0)
})

test('searching again uses the latest text when an entry changes', () => {
  const [entry] = buildCommandIndex([], [{ id: 'info', label: 'Info' }]).filter(row => row.tab === 'info')
  entry.subtitle = 'figgarden'
  assert.equal(searchCommands([entry], 'figgarden').length, 1)
  entry.subtitle = 'seaside'
  assert.equal(searchCommands([entry], 'figgarden').length, 0)
  assert.equal(searchCommands([entry], 'sea').length, 1)
})

test('explicit keys only match the script, even when a hint or command is similar', () => {
  const names = (query: string) => searchCommands(index, query).map(item => item.switchName)
  assert.deepEqual(names('LARP_UPSCALER_SCALE'), ['LARP_UPSCALER_SCALE'])
  assert.deepEqual(names('LARP_NOT_IN_THIS_SCRIPT'), [])
  assert.deepEqual(names('LARP_CHECK_UPDATES'), [])
  const hdr = names('larp hdr')
  assert.equal(hdr[0], 'LARP_HDR')
  assert.ok(hdr.length > 1 && hdr.every(name => name?.startsWith('LARP_HDR')))
  assert.ok(names('larp_').every(Boolean))
})

test('Mac search covers profile choices, deduplicates grouped controls and resolves Windows names', () => {
  const html = readFileSync(new URL('../macos.html', import.meta.url), 'utf8')
  const fields = Object.keys(macKeys)
  const index = fields.flatMap(id => macControls(id, id, 'Settings', ''))
  assert.deepEqual(macControls('save-slot', 'Private', 'Saves', 'slot'), [])
  assert.deepEqual(macControls('__proto__', 'Private', '', ''), [])
  for (const id of fields) {
    assert.ok(html.includes(`id="${id}"`), id)
    if (id !== 'pads-settings') assert.ok(html.includes(`<label for="${id}"`), id)
  }
  for (const item of index) {
    if (!item.switchName) continue
    const [first] = macResults(index, item.switchName)
    assert.equal(first.id, item.id, item.switchName)
    assert.equal(first.switchName, item.switchName)
  }
  const result = macResults(index, '', index.length)
  assert.equal(result.length, fields.length)
  assert.equal(new Set(result.map(item => item.id)).size, result.length)
  assert.deepEqual(macResults(index, 'LARP_MISSING_SETTING'), [])
  assert.equal(macResults(index, 'fps cap')[0].id, 'rate')
  assert.equal(macResults(index, 'larp-soft-rt')[0].id, 'ray-walks')
  assert.equal(macResults(index, 'LARP_PAD_FACE')[0].id, 'pads-settings')
})
