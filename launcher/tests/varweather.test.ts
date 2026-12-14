// The "Variable weather" row's words and rules: `node --test tests/varweather.test.ts`.
// The run copy per mode, the ini edits and the manifest pin are tested in Rust
// (src-tauri/src/varweather.rs and deps.rs).

import assert from 'node:assert/strict'
import { test } from 'node:test'

import { canRemove } from '../src/addons-data.ts'
import type { Addon } from '../src/addons-data.ts'
import {
  VARIANCES,
  WEATHER_COOP_HINT,
  WEATHER_HINT,
  WEATHER_LABEL,
  WEATHER_MISSING_HINT,
  WEATHER_OFFER,
  WEATHER_SETTINGS_NOTE,
  multiplayerOn,
  onNeedsInstall,
  stepShare,
  weatherRow,
} from '../src/varweather-data.ts'
import type { WeatherView } from '../src/varweather-data.ts'

const installed: WeatherView = { mode: 'on', chosen: true, installed: true, settings: { fairShare: 40, variance: 'high', hurricanes: true } }
const off: WeatherView = { mode: 'off', chosen: false, installed: true, settings: { fairShare: 40, variance: 'high', hurricanes: true } }
const missing: WeatherView = { mode: 'missing', chosen: true, installed: false, settings: null }

test('the words are sentence case, without em dashes, as asked', () => {
  assert.equal(WEATHER_LABEL, 'Variable weather')
  assert.equal(WEATHER_HINT, "More varied weather and storms. Solo only: co-op uses the server's weather.")
  assert.equal(WEATHER_COOP_HINT, "Off in co-op: the server sets everyone's weather")
  for (const t of [WEATHER_LABEL, WEATHER_HINT, WEATHER_COOP_HINT, WEATHER_MISSING_HINT, WEATHER_OFFER, WEATHER_SETTINGS_NOTE, ...VARIANCES.map(v => v[1])]) {
    assert.match(t, /^[A-Z]/, t)
    assert.ok(!/[–—]/.test(t), t)
  }
  assert.deepEqual(VARIANCES.map(v => v[0]), ['low', 'medium', 'high', 'extreme'])
})

test('solo: on when chosen and installed, off otherwise, the settings fold once installed', () => {
  assert.deepEqual(weatherRow(installed, false, false), { checked: true, disabled: false, hint: WEATHER_HINT, dim: false, settings: true })
  assert.equal(weatherRow(off, false, false).checked, false)
  assert.equal(weatherRow(off, false, false).settings, true)
  const m = weatherRow(missing, false, false)
  assert.ok(!m.checked && !m.disabled && !m.settings)
  assert.equal(m.hint, WEATHER_MISSING_HINT)
  // the game running: shown, not changed
  assert.ok(weatherRow(installed, false, true).disabled)
})

test('co-op: greyed out and off, whatever was chosen', () => {
  for (const v of [installed, off, missing, null]) {
    const r = weatherRow(v, true, false)
    assert.deepEqual(r, { checked: false, disabled: true, hint: WEATHER_COOP_HINT, dim: true, settings: false })
  }
})

test('co-op is read from the switches as the backend reads them', () => {
  assert.ok(!multiplayerOn(null, null))
  assert.ok(!multiplayerOn({ on: false, val: '"1"' }, { on: false, val: '"host"' }))
  assert.ok(multiplayerOn({ on: true, val: '"1"' }, null))
  assert.ok(!multiplayerOn({ on: true, val: '"0"' }, null))
  assert.ok(multiplayerOn(null, { on: true, val: '"host"' }))
  assert.ok(multiplayerOn(null, { on: true, val: '"sixm-abcd-efgh-jkmn"' }))
  for (const v of ['""', '"0"', '"off"', '"OFF"']) assert.ok(!multiplayerOn(null, { on: true, val: v }), v)
})

test('turning it on asks to install first when the add-on is missing', () => {
  assert.ok(onNeedsInstall(missing))
  assert.ok(onNeedsInstall(null))
  assert.ok(!onNeedsInstall(off))
})

test('fair weather steps in tens from 0 to 100', () => {
  assert.equal(stepShare(40, 10), 50)
  assert.equal(stepShare(40, -10), 30)
  assert.equal(stepShare(95, 10), 100)
  assert.equal(stepShare(100, 10), 100)
  assert.equal(stepShare(0, -10), 0)
  assert.equal(stepShare(33, 10), 40)
  assert.equal(stepShare(Number.NaN, 10), 50)
})

test('an add-on with its own files listed gets a remove button once installed', () => {
  const row = (status: Addon['status'], removable: boolean, byGame = false): Addon => ({ id: 'variable-weather', name: 'w', why: '', size: 1, status, needed: false, byGame, removable })
  assert.ok(canRemove(row('installed', true)))
  assert.ok(canRemove(row('update', true)))
  assert.ok(!canRemove(row('missing', true)))
  assert.ok(!canRemove(row('installed', false)))
  assert.ok(!canRemove(row('installed', true, true)))
})
