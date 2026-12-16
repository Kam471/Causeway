// Exercise Ctrl+K using the labels and hints that players see in the shipped script.
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { test } from 'node:test'

import { buildCommandIndex, paletteCurrentValue, searchCommands, shortSwitchName } from '../src/command.ts'
import { featureOf, GROUPS, stateText } from '../src/features.ts'
import { parse } from './switch-fixture.ts'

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

test('every explicit switch name beats all of its neighbors with the real catalog', () => {
  assert.ok(catalog.length > 200)
  for (const { name } of catalog) {
    for (const query of [name, shortSwitchName(name)]) {
      assert.equal(searchCommands(index, query, 1)[0]?.switchName, name, query)
    }
  }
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
