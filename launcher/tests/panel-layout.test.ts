import { test } from 'node:test'
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { anchors, defaultLayout, dragAxis, panelEdits, panelKeys, percent, readLayout, swatches } from '../src/panel-layout.ts'

test('GPU sensors are optional and change in one supported operation', () => {
  for (const raw of ['', 'never', '2']) assert.equal(read({ SENSORS: raw }).sensors, '0')
  for (const value of ['temp', 'power', '1']) {
    const withSensors = read({ SENSORS: value })
    assert.equal(withSensors.sensors, value)
    assert.deepEqual(panelEdits(defaultLayout, withSensors), [
      { name: 'LARP_PANEL_SENSORS', on: true, val: '"' + value + '"' },
    ])
    assert.deepEqual(panelEdits(withSensors, defaultLayout), [
      { name: 'LARP_PANEL_SENSORS', on: false, val: null },
    ])
  }
})

const read = (raw: Record<string, string>) => readLayout(key => raw[key.slice('LARP_PANEL_'.length)] ?? '')

test('graph history accepts supported windows and restores the frame count', () => {
  for (const invalid of ['', '0', '12.5', '10', '060']) assert.equal(read({ SECONDS: invalid }).seconds, '0')
  for (const value of ['6', '12', '30']) {
    const next = read({ SECONDS: value })
    assert.equal(next.seconds, value)
    assert.deepEqual(panelEdits(defaultLayout, next), [{ name: 'LARP_PANEL_SECONDS', on: true, val: '"' + value + '"' }])
    assert.deepEqual(panelEdits(next, defaultLayout), [{ name: 'LARP_PANEL_SECONDS', on: false, val: null }])
  }
})

test('all F9 controls exist in the shipped script and match the native palette', () => {
  const script = readFileSync(new URL('../../package/play/bin/launch.ps1', import.meta.url), 'utf8')
  const source = readFileSync(new URL('../../crates/larp-gpu/src/overlay/panels.rs', import.meta.url), 'utf8')
  for (const key of panelKeys) assert.ok(script.includes('# $env:' + key + ' = '))
  for (const [tint, colors] of Object.entries(swatches)) {
    const line = source.split('\n').find(l => l.includes('("' + tint + '", [['))
    assert.ok(line)
    for (const color of colors) {
      const rgb = color.slice(1).match(/../g)!.map(hex => Number.parseInt(hex, 16).toFixed(1))
      assert.ok(line.includes('[' + rgb.join(', ') + ']'))
    }
  }
})

test('F9 defaults and malformed script values leave unrelated edits alone', () => {
  assert.deepEqual(defaultLayout, { x: 0, y: 0, scale: 100, opacity: 50, tint: 'black', rows: 'full', detail: true, pacing: false, sensors: '0', seconds: '0' })
  const malformed = read({ COLOR: '__proto__', CORNER: '111x1', SCALE: '-3', OPACITY: '1.2', ROWS: 'g', SMALL_DETAIL: 'yes' })
  assert.deepEqual(malformed, defaultLayout)
  assert.deepEqual(panelEdits(malformed, { ...malformed, tint: 'navy' }), [
    { name: 'LARP_PANEL_COLOR', on: true, val: '"navy"' },
  ])
  assert.equal(read({ COLOR: 'constructor' }).tint, 'black')
  assert.equal(read({ SCALE: '40' }).scale, 50)
  assert.equal(read({ SCALE: '230' }).scale, 200)
  assert.equal(read({ OPACITY: '0' }).opacity, 0)
  assert.equal(read({ OPACITY: '2048' }).opacity, 100)
  assert.equal(read({ OPACITY: '18446744073709551616' }).opacity, 50)
  assert.equal(read({ SMALL_DETAIL: 'off' }).detail, false)
  assert.equal(read({ SMALL_DETAIL: 'false' }).detail, false)
  assert.equal(read({ CORNER: 'right' }).x, 100)
  assert.deepEqual(panelEdits(defaultLayout, defaultLayout), [])
})

test('monitor timing is optional and saves separately from the rest of the layout', () => {
  const draft = read({ PACING: '1' })
  assert.ok(draft.pacing)
  assert.deepEqual(panelEdits(defaultLayout, draft), [{name: 'LARP_PANEL_PACING', on: true, val: '"1"'}])
  assert.deepEqual(panelEdits(draft, defaultLayout), [{name: 'LARP_PANEL_PACING', on: false, val: null}])
  for (const raw of ['0', '', 'on', '9', 'yes']) assert.deepEqual(read({ PACING: raw }), defaultLayout)
})

test('F9 layouts round trip free placements and corners, clearing only changed overrides', () => {
  for (const [x, y] of [...anchors.map(([, x, y]) => [x, y]), [74, 31], [0, 1], [100, 67]]) {
    const draft = read({ CORNER: x + 'x' + y, OPACITY: '0', SCALE: '144', COLOR: 'navy', ROWS: 'graph', SMALL_DETAIL: '0' })
    assert.equal(draft.x, x)
    assert.equal(draft.y, y)
    const ops = panelEdits(defaultLayout, draft)
    const values = new Map(ops.map(op => [op.name, JSON.parse(op.val!)]))
    assert.deepEqual(readLayout(key => values.get(key) ?? ''), draft)
    assert.deepEqual(panelEdits(draft, defaultLayout), ops.map(op => ({ name: op.name, on: false, val: null })))
    assert.equal(values.get('LARP_PANEL_CORNER'), x === 50 && y === 50 ? '50x50' :
      x === 0 && y === 0 ? undefined : anchors.find(([, i, j]) => i === x && j === y)?.[0] ?? (x + 'x' + y))
  }
})

test('F9 dragging preserves the grab offset and clamps the whole panel to its bounds', () => {
  assert.equal(dragAxis(228, 53, 25, 300, 0), 50)
  assert.equal(dragAxis(200, 53, 25, 0, 27), 27)
  assert.equal(dragAxis(-10, 53, 25, 300, 50), 0)
  assert.equal(dragAxis(550, 53, 25, 300, 50), 100)
  assert.equal(percent(49.5), 50)
  assert.equal(percent(105), 100)
  assert.equal(percent(-1), 0)
})
